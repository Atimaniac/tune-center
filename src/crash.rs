//! Raport awarii programu.
//!
//! - Panika (błąd w kodzie Rust): zapis do `tunecenter-crash.log` obok
//!   programu i okno z opisem błędu.
//! - Awaria natywna (np. naruszenie dostępu w bibliotece sterownika NVIDIA
//!   `nvml.dll` przy przeładowaniu sterownika): filtr nieobsłużonych wyjątków
//!   Windows zapisuje kod wyjątku, adres i moduł, pokazuje okno i kończy proces.
//! - Przy następnym starcie program pokazuje ostatni raport w swoim oknie
//!   (gdyby okno awarii się nie pokazało, np. przy autostarcie w zasobniku),
//!   po czym zmienia nazwę pliku na `tunecenter-crash-previous.log`.

use std::path::PathBuf;

const FILE: &str = "tunecenter-crash.log";
const PREVIOUS: &str = "tunecenter-crash-previous.log";

fn dir() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.to_path_buf())
}

fn header() -> String {
    format!(
        "Tune Center {} - {} ({})\n",
        env!("CARGO_PKG_VERSION"),
        crate::bench::now_text(),
        std::env::consts::ARCH
    )
}

/// Dopisuje raport do pliku (ostatnia awaria na końcu).
fn write(report: &str) {
    if let Some(path) = dir().map(|d| d.join(FILE)) {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(f, "{report}\n----------------------------------------");
        }
    }
}

/// Okno systemowe z opisem błędu (działa też, gdy okno programu już nie żyje).
#[cfg(windows)]
pub(crate) fn message_box(title: &str, text: &str) {
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(hwnd: isize, text: *const u16, caption: *const u16, kind: u32) -> i32;
    }
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    const MB_ICONERROR: u32 = 0x10;
    const MB_TOPMOST: u32 = 0x40000;
    const MB_SETFOREGROUND: u32 = 0x10000;
    // SAFETY: wskaźniki na zakończone zerem bufory UTF-16 żyjące do końca wywołania.
    unsafe {
        MessageBoxW(
            0,
            wide(text).as_ptr(),
            wide(title).as_ptr(),
            MB_ICONERROR | MB_TOPMOST | MB_SETFOREGROUND,
        );
    }
}

#[cfg(not(windows))]
pub(crate) fn message_box(_: &str, _: &str) {}

fn show(report: &str, closing: bool) {
    let title = crate::i18n::tr("Tune Center - błąd programu", "Tune Center - program error");
    let tail = if closing {
        crate::i18n::tr(
            "Program zostanie zamknięty. Raport zapisano w pliku tunecenter-crash.log obok programu - dołącz go do zgłoszenia na GitHubie.",
            "The program will close. The report was saved to tunecenter-crash.log next to the program - attach it to a GitHub issue.",
        )
    } else {
        crate::i18n::tr(
            "Program działa dalej, ale ta funkcja mogła przestać działać. Raport zapisano w pliku tunecenter-crash.log obok programu.",
            "The program keeps running, but this feature may have stopped. The report was saved to tunecenter-crash.log next to the program.",
        )
    };
    message_box(title, &format!("{report}\n\n{tail}"));
}

/// Instaluje obsługę paniki i awarii natywnych. Wołane na początku `main`.
pub fn install() {
    std::panic::set_hook(Box::new(|info| {
        // Najpierw oddajemy wentylatory płycie - dalej może już nie być okazji.
        crate::hw::service::emergency_restore();
        // Karta nie może zostać z zegarami planu Eco.
        crate::gpu::eco::release();
        // Sesje śledzenia (analizator DPC, nauka Fast Load) nie mogą zostać po programie.
        #[cfg(windows)]
        {
            crate::dpc::stop_sessions();
            crate::fastload_trace::stop_stale();
            crate::fps::stop_stale();
        }
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("?").to_owned();
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "?".into());
        let location = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_default();
        // Bez symboli (wersja wydaniowa bez .pdb) ramki to "<unknown>" - pomijamy je.
        let backtrace: String = std::backtrace::Backtrace::force_capture()
            .to_string()
            .lines()
            .filter(|l| !l.contains("<unknown>"))
            .collect::<Vec<_>>()
            .join(
                "
",
            );
        let report = format!(
            "{}Panika w wątku \"{name}\": {message}\nMiejsce: {location}\n\n{backtrace}",
            header()
        );
        write(&report);
        // Panika w głównym wątku kończy program; w innym - tylko ten wątek.
        let main = name == "main";
        show(
            &crate::trf!(
                "{}\n({}, wątek \"{}\")",
                "{}\n({}, thread \"{}\")",
                message,
                location,
                name
            ),
            main,
        );
    }));
    #[cfg(windows)]
    native::install();
}

#[cfg(windows)]
mod native {
    use std::ffi::c_void;

    #[repr(C)]
    struct ExceptionRecord {
        code: u32,
        flags: u32,
        next: *mut ExceptionRecord,
        address: *mut c_void,
        params: u32,
        info: [usize; 15],
    }

    #[repr(C)]
    struct ExceptionPointers {
        record: *const ExceptionRecord,
        context: *mut c_void,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn SetUnhandledExceptionFilter(
            filter: Option<unsafe extern "system" fn(*const ExceptionPointers) -> i32>,
        ) -> *mut c_void;
        fn GetModuleHandleExW(flags: u32, address: *const c_void, module: *mut isize) -> i32;
        fn GetModuleFileNameW(module: isize, name: *mut u16, size: u32) -> u32;
    }

    pub fn install() {
        // SAFETY: rejestracja funkcji wołanej przez system przy nieobsłużonym wyjątku.
        unsafe {
            SetUnhandledExceptionFilter(Some(filter));
        }
    }

    /// Moduł (DLL/EXE), w którym leży adres.
    unsafe fn module_of(address: *const c_void) -> String {
        const FROM_ADDRESS: u32 = 0x4;
        const UNCHANGED_REFCOUNT: u32 = 0x2;
        let mut module = 0isize;
        if GetModuleHandleExW(FROM_ADDRESS | UNCHANGED_REFCOUNT, address, &mut module) == 0 {
            return "?".into();
        }
        let mut buf = [0u16; 512];
        let n = GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) as usize;
        let path = String::from_utf16_lossy(&buf[..n]);
        let offset = address as usize - module as usize;
        format!("{path} + 0x{offset:X}")
    }

    use super::describe;

    unsafe extern "system" fn filter(info: *const ExceptionPointers) -> i32 {
        crate::hw::service::emergency_restore();
        // Sesje śledzenia (analizator DPC, nauka Fast Load) nie mogą zostać po programie.
        #[cfg(windows)]
        {
            crate::dpc::stop_sessions();
            crate::fastload_trace::stop_stale();
            crate::fps::stop_stale();
        }
        let (code, address) = match info.as_ref().and_then(|i| i.record.as_ref()) {
            Some(r) => (r.code, r.address as *const c_void),
            None => (0, std::ptr::null()),
        };
        let module = module_of(address);
        let hint = if module.to_lowercase().contains("nvml")
            || module.to_lowercase().contains("nvapi")
        {
            crate::i18n::tr(
                "\nBłąd w bibliotece sterownika NVIDIA - zwykle przy instalacji lub przeładowaniu sterownika karty.",
                "\nError in the NVIDIA driver library - usually while the graphics driver is being installed or reloaded.",
            )
        } else {
            ""
        };
        let report = format!(
            "{}Awaria: kod 0x{code:08X} - {}\nAdres: {module}{hint}",
            super::header(),
            describe(code)
        );
        super::write(&report);
        // Po zapisie raportu: awaria mogła być w samym NVML.
        crate::gpu::eco::release();
        super::show(
            &crate::trf!(
                "Kod 0x{:08X} - {}\n{}{}",
                "Code 0x{:08X} - {}\n{}{}",
                code,
                describe(code),
                module,
                hint
            ),
            true,
        );
        1 // EXCEPTION_EXECUTE_HANDLER: proces się kończy
    }
}

/// Opis kodu wyjątku / kodu wyjścia procesu Windows.
pub fn describe(code: u32) -> &'static str {
    match code {
        0xC000_0005 => crate::i18n::tr(
            "naruszenie dostępu do pamięci (access violation)",
            "access violation",
        ),
        0xC000_00FD => crate::i18n::tr("przepełnienie stosu (stack overflow)", "stack overflow"),
        0xC000_001D => crate::i18n::tr("niedozwolona instrukcja", "illegal instruction"),
        0xC000_0094 => crate::i18n::tr("dzielenie przez zero", "integer division by zero"),
        0xC000_0409 => crate::i18n::tr(
            "przekroczenie bufora / przerwanie programu (fail fast)",
            "buffer overrun / fail fast",
        ),
        0xC000_0374 => crate::i18n::tr("uszkodzenie sterty (heap corruption)", "heap corruption"),
        0xE043_4352 => crate::i18n::tr("nieobsłużony wyjątek .NET", "unhandled .NET exception"),
        0x8000_4005 => crate::i18n::tr(
            "nieobsłużony wyjątek .NET (E_FAIL)",
            "unhandled .NET exception (E_FAIL)",
        ),
        _ => crate::i18n::tr("wyjątek / błąd procesu", "exception / process error"),
    }
}

// ------------------- zakończenie bez raportu -------------------------------
//
// Część awarii omija obie obsługi powyżej: przepełnienie stosu, przerwanie
// programu (abort), brak pamięci i natychmiastowe zakończenie (fail fast)
// kończą proces od razu. Dlatego program trzyma plik „działa” z ostatnim
// stanem; gdy przy następnym starcie plik wciąż jest, a komputer nie był w
// międzyczasie uruchamiany ponownie, program zakończył się nieoczekiwanie.
// Komunikaty biblioteki Rust o takich awariach trafiają na standardowe
// wyjście błędów - przekierowane do pliku, żeby zostały.

const RUNNING: &str = "tunecenter-running.txt";
const STDERR: &str = "tunecenter-stderr.log";
const STDERR_PREVIOUS: &str = "tunecenter-stderr-previous.log";
/// Wyjście błędów rośnie najwyżej do tylu bajtów.
const STDERR_MAX: u64 = 1 << 20;

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Chwila uruchomienia Windows (sekundy od 1970).
#[cfg(windows)]
pub fn boot_unix() -> u64 {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetTickCount64() -> u64;
    }
    // SAFETY: bez argumentów.
    unix_now().saturating_sub(unsafe { GetTickCount64() } / 1000)
}

#[cfg(not(windows))]
pub fn boot_unix() -> u64 {
    0
}

/// Treść pliku „działa”: start programu, uruchomienie Windows i ostatni stan.
fn running_text(started: u64, boot: u64, state: &str) -> String {
    format!("started={started}\nboot={boot}\nseen={}\n{state}", unix_now())
}

fn field(text: &str, name: &str) -> Option<u64> {
    text.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix('=')?.trim().parse().ok())
}

/// Raport o nieoczekiwanym zakończeniu z pliku „działa” poprzedniego
/// uruchomienia; `None`, gdy komputer był w międzyczasie uruchamiany
/// ponownie (wyłączenie w trakcie pracy programu to nie awaria).
fn unexpected_end(previous: &str, boot: u64, stderr_tail: &str) -> Option<String> {
    let (started, seen) = (field(previous, "started")?, field(previous, "seen")?);
    if field(previous, "boot").is_none_or(|b| b.abs_diff(boot) > 120) {
        return None;
    }
    let state: Vec<&str> = previous.lines().filter(|l| !l.contains('=')).collect();
    let mut report = crate::trf!(
        "Program zakończył się nieoczekiwanie po {} min pracy, bez raportu błędu (np. przepełnienie stosu, przerwanie albo zamknięcie z zewnątrz).\nOstatni stan ({} s przed końcem albo mniej): {}",
        "The program ended unexpectedly after {} min of running, without an error report (e.g. a stack overflow, an abort or being closed from outside).\nLast state (up to {} s before the end): {}",
        seen.saturating_sub(started) / 60,
        HEARTBEAT_SECS,
        state.join(", ")
    );
    if !stderr_tail.trim().is_empty() {
        report.push_str(&crate::trf!("\nKomunikaty programu:\n{}", "\nProgram messages:\n{}", stderr_tail.trim()));
    }
    Some(report)
}

/// Co ile sekund zapisywany jest ostatni stan.
pub const HEARTBEAT_SECS: u64 = 30;

static STARTED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Po sprawdzeniu, że to jedyna kopia programu: raport o poprzednim
/// nieoczekiwanym zakończeniu, przekierowanie wyjścia błędów i plik „działa”.
pub fn watch_start() {
    let Some(d) = dir() else { return };
    let boot = boot_unix();
    let tail = std::fs::read_to_string(d.join(STDERR))
        .map(|t| t.lines().rev().take(15).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n"))
        .unwrap_or_default();
    if let Some(report) = std::fs::read_to_string(d.join(RUNNING)).ok().and_then(|p| unexpected_end(&p, boot, &tail)) {
        write(&format!("{}{report}", header()));
    }
    // Poprzednie wyjście błędów zostaje obok, nowe zaczyna się od zera.
    let _ = std::fs::rename(d.join(STDERR), d.join(STDERR_PREVIOUS));
    #[cfg(windows)]
    if let Ok(file) = std::fs::File::create(d.join(STDERR)) {
        use std::os::windows::io::IntoRawHandle;
        #[link(name = "kernel32")]
        extern "system" {
            fn SetStdHandle(which: u32, handle: *mut std::ffi::c_void) -> i32;
        }
        const STD_ERROR_HANDLE: u32 = -12i32 as u32;
        // SAFETY: uchwyt pliku zostaje otwarty do końca procesu.
        unsafe { SetStdHandle(STD_ERROR_HANDLE, file.into_raw_handle()) };
    }
    let started = unix_now();
    STARTED.store(started, std::sync::atomic::Ordering::Relaxed);
    let _ = std::fs::write(d.join(RUNNING), running_text(started, boot, ""));
}

/// Zapisuje ostatni stan programu (wołane co `HEARTBEAT_SECS`); przy okazji
/// pilnuje wielkości pliku wyjścia błędów.
pub fn heartbeat(state: &str) {
    let Some(d) = dir() else { return };
    let started = STARTED.load(std::sync::atomic::Ordering::Relaxed);
    if started == 0 {
        return;
    }
    let _ = std::fs::write(d.join(RUNNING), running_text(started, boot_unix(), state));
    if std::fs::metadata(d.join(STDERR)).is_ok_and(|m| m.len() > STDERR_MAX) {
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(d.join(STDERR)) {
            let _ = f.set_len(0);
        }
    }
}

/// Zwykłe zamknięcie programu: plik „działa” znika.
pub fn watch_end() {
    if let Some(d) = dir() {
        let _ = std::fs::remove_file(d.join(RUNNING));
    }
}

/// Pamięć programu w RAM (MB).
#[cfg(windows)]
pub fn memory_mb() -> u64 {
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        cb: u32,
        faults: u32,
        peak_ws: usize,
        ws: usize,
        rest: [usize; 6],
    }
    #[link(name = "psapi")]
    extern "system" {
        fn GetProcessMemoryInfo(process: isize, counters: *mut Counters, cb: u32) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> isize;
    }
    let mut c = Counters { cb: size_of::<Counters>() as u32, ..Default::default() };
    // SAFETY: struktura z podanym rozmiarem.
    unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    (c.ws >> 20) as u64
}

/// Raport z poprzedniego uruchomienia (do pokazania w oknie programu).
pub fn previous() -> Option<String> {
    let path = dir()?.join(FILE);
    let text = std::fs::read_to_string(&path).ok()?;
    // Ostatni raport z pliku.
    let last = text
        .split("----------------------------------------")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .last()?
        .to_owned();
    Some(last)
}

/// Po pokazaniu raport trafia do pliku z poprzednimi awariami.
pub fn acknowledge() {
    if let Some(d) = dir() {
        let (from, to) = (d.join(FILE), d.join(PREVIOUS));
        if let Ok(text) = std::fs::read_to_string(&from) {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&to)
            {
                let _ = f.write_all(text.as_bytes());
            }
        }
        let _ = std::fs::remove_file(from);
    }
}

/// Folder programu (przycisk „Otwórz folder”).
pub fn folder() -> Option<PathBuf> {
    dir()
}

#[cfg(test)]
mod watch_tests {
    use super::*;

    #[test]
    fn unexpected_end_only_without_restart() {
        let text = "started=1000\nboot=500\nseen=1600\nOSD: włączony\ngra: PathOfExile";
        let r = unexpected_end(text, 530, "thread 'x' has overflowed its stack").unwrap();
        assert!(r.contains("10 min") && r.contains("OSD: włączony, gra: PathOfExile") && r.contains("overflowed"), "{r}");
        // Komputer uruchomiony od nowa w międzyczasie: to nie awaria.
        assert_eq!(unexpected_end(text, 9000, ""), None);
        // Uszkodzony plik.
        assert_eq!(unexpected_end("x", 500, ""), None);
        assert_eq!(field(&running_text(7, 8, "a"), "boot"), Some(8));
    }
}

#[cfg(all(test, windows))]
mod watch_live {
    use super::*;

    /// Proces pomocniczy: start śladu, stan, potem przepełnienie stosu.
    #[test]
    #[ignore]
    fn watch_helper() {
        if std::env::var("TC_WATCH_HELPER").is_err() {
            return;
        }
        watch_start();
        heartbeat("OSD: on\ngame: test");
        fn deep(n: u64) -> u64 {
            let pad = [n; 512];
            std::hint::black_box(&pad);
            deep(n + 1) + pad[3]
        }
        std::thread::Builder::new().stack_size(64 << 10).spawn(|| deep(0)).unwrap().join().unwrap();
    }

    /// Awaria bez raportu (przepełnienie stosu) w procesie pomocniczym i jej
    /// wykrycie przy następnym starcie: `cargo test watch_crash_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn watch_crash_live() {
        let d = dir().unwrap();
        for f in [FILE, RUNNING, STDERR, STDERR_PREVIOUS] {
            let _ = std::fs::remove_file(d.join(f));
        }
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["crash::watch_live::watch_helper", "--exact", "--ignored"])
            .env("TC_WATCH_HELPER", "1")
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        println!("kod pomocnika: {:?} (0x{:08X})", status.code(), status.code().unwrap_or(0) as u32);
        watch_start();
        let report = previous().expect("brak raportu");
        println!("{report}");
        assert!(report.contains("OSD: on") && report.contains("overflowed"));
        watch_end();
        for f in [FILE, RUNNING, STDERR, STDERR_PREVIOUS] {
            let _ = std::fs::remove_file(d.join(f));
        }
    }
}
