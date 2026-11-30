//! Systemowe śledzenie odczytów plików (ETW, dostawca
//! Microsoft-Windows-Kernel-File). Tylko obserwacja: nic nie jest zmieniane
//! ani wstrzykiwane do innych programów. Wymaga uprawnień administratora.

use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use windows::core::{GUID, HSTRING, PWSTR};
use windows::Win32::System::Diagnostics::Etw::{
    CloseTrace, ControlTraceW, EnableTraceEx2, OpenTraceW, ProcessTrace, StartTraceW, CONTROLTRACE_HANDLE,
    EVENT_CONTROL_CODE_ENABLE_PROVIDER, EVENT_RECORD, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_LOGFILEW,
    EVENT_TRACE_PROPERTIES, EVENT_TRACE_REAL_TIME_MODE, PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_REAL_TIME,
    WNODE_FLAG_TRACED_GUID,
};

use crate::heat::Tracker;

/// Microsoft-Windows-Kernel-File.
const KERNEL_FILE: GUID = GUID::from_u128(0xEDD08927_9CC4_4E65_B970_C2560FB5C289);
/// Słowa kluczowe dostawcy: otwarcia plików i odczyty.
const KEYWORD_CREATE: u64 = 0x80;
const KEYWORD_READ: u64 = 0x100;
const EVENT_CREATE: u16 = 12;
const EVENT_READ: u16 = 15;
const NAME: &str = "TuneCacheReads";
const ERROR_ALREADY_EXISTS: u32 = 183;

/// Bufor EVENT_TRACE_PROPERTIES z miejscem na nazwę sesji.
#[repr(C)]
struct Props {
    p: EVENT_TRACE_PROPERTIES,
    name: [u16; 128],
}

fn props() -> Props {
    let mut props = Props { p: EVENT_TRACE_PROPERTIES::default(), name: [0; 128] };
    props.p.Wnode.BufferSize = size_of::<Props>() as u32;
    props.p.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    // Znaczniki czasu z licznika wydajności.
    props.p.Wnode.ClientContext = 1;
    props.p.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
    props.p.BufferSize = 256;
    props.p.MinimumBuffers = 16;
    props.p.MaximumBuffers = 128;
    props.p.LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;
    props
}

fn u64_at(d: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(d.get(at..at + 8)?.try_into().ok()?))
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

/// Nazwa pliku ze zdarzenia Create: napis UTF-16 zakończony zerem po stałych
/// polach (Irp, FileObject, wątek i opcje - 32 bajty).
fn create_name(d: &[u8]) -> Option<String> {
    let units: Vec<u16> =
        d.get(32..)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
    Some(String::from_utf16_lossy(&units))
}

unsafe extern "system" fn callback(record: *mut EVENT_RECORD) {
    let r = unsafe { &*record };
    if r.EventHeader.ProviderId != KERNEL_FILE || r.UserContext.is_null() || r.UserData.is_null() {
        return;
    }
    let data = unsafe { std::slice::from_raw_parts(r.UserData as *const u8, r.UserDataLength as usize) };
    let tracker = unsafe { &*(r.UserContext as *const Mutex<Tracker>) };
    match r.EventHeader.EventDescriptor.Id {
        // Create: Irp, FileObject, IssuingThreadId, CreateOptions,
        // CreateAttributes, ShareAccess, FileName.
        EVENT_CREATE => {
            if let (Some(object), Some(name)) = (u64_at(data, 8), create_name(data)) {
                if let Ok(mut t) = tracker.lock() {
                    t.on_create(r.EventHeader.ProcessId, object, &name);
                }
            }
        }
        // Read: ByteOffset, Irp, FileObject, FileKey, IssuingThreadId, IOSize, IOFlags.
        EVENT_READ => {
            if let (Some(offset), Some(object), Some(size)) = (u64_at(data, 0), u64_at(data, 16), u32_at(data, 36)) {
                if let Ok(mut t) = tracker.lock() {
                    t.on_read(object, offset, size as u64);
                }
            }
        }
        _ => {}
    }
}

fn stop_session(handle: CONTROLTRACE_HANDLE) {
    let mut p = props();
    unsafe {
        let _ = ControlTraceW(handle, &HSTRING::from(NAME), &mut p.p, EVENT_TRACE_CONTROL_STOP);
    }
}

/// Działające śledzenie odczytów; zdarzenia trafiają do `Tracker`.
pub struct Trace {
    handle: CONTROLTRACE_HANDLE,
    consumer: Option<std::thread::JoinHandle<()>>,
}

impl Trace {
    pub fn start(tracker: Arc<Mutex<Tracker>>) -> Result<Self, String> {
        let name = HSTRING::from(NAME);
        let mut handle = CONTROLTRACE_HANDLE::default();
        let mut p = props();
        let mut code = unsafe { StartTraceW(&mut handle, &name, &mut p.p) }.0;
        if code == ERROR_ALREADY_EXISTS {
            // Sesja po poprzednim uruchomieniu programu (awaria) - zamykamy ją.
            stop_session(CONTROLTRACE_HANDLE::default());
            p = props();
            code = unsafe { StartTraceW(&mut handle, &name, &mut p.p) }.0;
        }
        match code {
            0 => {}
            5 => {
                return Err(crate::i18n::tr("wymaga uprawnień administratora", "needs administrator rights").into());
            }
            c => return Err(format!("StartTrace: {c}")),
        }
        let code = unsafe {
            EnableTraceEx2(
                handle,
                &KERNEL_FILE,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
                4,
                KEYWORD_CREATE | KEYWORD_READ,
                0,
                0,
                None,
            )
        }
        .0;
        if code != 0 {
            stop_session(handle);
            return Err(format!("EnableTrace: {code}"));
        }
        // Wątek odbierający zdarzenia; kończy się po zatrzymaniu sesji.
        // Trzyma `tracker`, więc wskaźnik w `Context` jest ważny do końca.
        let consumer = crate::spawn("trace", move || {
            let mut name: Vec<u16> = NAME.encode_utf16().chain([0]).collect();
            let mut log = EVENT_TRACE_LOGFILEW { LoggerName: PWSTR(name.as_mut_ptr()), ..Default::default() };
            log.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
            log.Anonymous2.EventRecordCallback = Some(callback);
            log.Context = Arc::as_ptr(&tracker) as *mut c_void;
            unsafe {
                let h = OpenTraceW(&mut log);
                if h.Value != u64::MAX {
                    let _ = ProcessTrace(&[h], None, None);
                    let _ = CloseTrace(h);
                }
            }
        });
        Ok(Self { handle, consumer: Some(consumer) })
    }
}

impl Drop for Trace {
    fn drop(&mut self) {
        if let Some(consumer) = self.consumer.take() {
            stop_session(self.handle);
            let _ = consumer.join();
        }
    }
}

// Uchwyt sesji to liczba.
unsafe impl Send for Trace {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heat::{Map, Root, CHUNK};

    /// Śledzenie na tym komputerze (administrator): odczyt znanego miejsca w
    /// pliku musi trafić do mapy.
    /// `cargo test -p tunecache trace_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn trace_live() {
        use std::io::{Read, Seek, SeekFrom};
        let dir = std::env::temp_dir().join(format!("tunecache-trace-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("data.bin");
        std::fs::write(&file, vec![5u8; 6 * CHUNK as usize]).unwrap();
        // Własny proces jest pomijany - na czas testu udajemy inny.
        let tracker = Arc::new(Mutex::new(Tracker::new(Map::default(), 0)));
        let roots = crate::sys::volumes().iter().map(|v| Root::new(&v.device, &v.letter)).collect();
        tracker.lock().unwrap().configure(roots, &[], &[]);
        let trace = Trace::start(tracker.clone()).expect("trace");
        std::thread::sleep(std::time::Duration::from_millis(500));
        let mut f = std::fs::File::open(&file).unwrap();
        f.seek(SeekFrom::Start(4 * CHUNK + 100)).unwrap();
        let mut buf = vec![0u8; 1000];
        f.read_exact(&mut buf).unwrap();
        drop(f);
        std::thread::sleep(std::time::Duration::from_millis(1500));
        drop(trace);
        let wanted = file.to_string_lossy().to_lowercase();
        let t = tracker.lock().unwrap();
        let plan = t.map.plan(u64::MAX);
        eprintln!("files: {}, read {} bytes", t.map.files(), t.stats.read);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(plan.iter().any(|(f, chunks)| **f == *wanted && chunks.contains(&4)), "no read recorded");
    }
}
