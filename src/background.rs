//! Programy w tle na czas gry: niski priorytet dysku i pamięci.
//!
//! Operacje dyskowe dostają priorytet „niski” i strony pamięci „niski”, więc
//! odczyty gry idą pierwsze, a przy braku RAM Windows najpierw zabiera pamięć
//! programom w tle. Zmierzone na NVMe przy programie czytającym ten sam dysk
//! bez przerwy: odczyt 64 KB 5,3 ms -> 0,37 ms (bez obciążenia 0,38 ms).
//!
//! Przenoszenie tła na rdzenie E (CPU Sets) też było sprawdzone i nie weszło:
//! Tune Mark z 8 wątkami w tle, A-B-B-A, i7-13850HX: średni FPS -1,0 %,
//! 1% low -2,5 % (grudzień 2026).
//!
//! Każdy proces dostaje z powrotem swoje wcześniejsze wartości (Drop). Po
//! awarii programu w trakcie gry sprząta `recover` przy następnym starcie.

use std::collections::HashMap;
use std::ffi::c_void;

#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
    fn CloseHandle(handle: isize) -> i32;
    fn GetProcessInformation(process: isize, class: i32, info: *mut c_void, size: u32) -> i32;
    fn SetProcessInformation(process: isize, class: i32, info: *const c_void, size: u32) -> i32;
}
#[link(name = "ntdll")]
extern "system" {
    fn NtSetInformationProcess(process: isize, class: u32, info: *const c_void, size: u32) -> i32;
    fn NtQueryInformationProcess(process: isize, class: u32, info: *mut c_void, size: u32, needed: *mut u32) -> i32;
}

/// SET_INFORMATION, QUERY_INFORMATION i QUERY_LIMITED.
const ACCESS: u32 = 0x0200 | 0x0400 | 0x1000;
const IO_PRIORITY: u32 = 33;
const IO_LOW: u32 = 1;
const IO_NORMAL: u32 = 2;
/// ProcessMemoryPriority: 2 - niski, 5 - zwykły.
const MEMORY_PRIORITY: i32 = 0;
const MEMORY_LOW: u32 = 2;
const MEMORY_NORMAL: u32 = 5;
/// Znacznik w kopii ustawień: programy w tle są ograniczone.
const MARK: &str = "background_restrained";

struct Process(isize);

impl Process {
    fn open(pid: u32) -> Option<Self> {
        // SAFETY: zwykłe otwarcie; zamyka Drop.
        let h = unsafe { OpenProcess(ACCESS, 0, pid) };
        (h != 0).then_some(Self(h))
    }

    fn io(&self) -> Option<u32> {
        let mut v = 0u32;
        // SAFETY: wskaźnik na zmienną lokalną z podanym rozmiarem.
        (unsafe { NtQueryInformationProcess(self.0, IO_PRIORITY, (&mut v as *mut u32).cast(), 4, std::ptr::null_mut()) } >= 0).then_some(v)
    }

    fn set_io(&self, v: u32) -> bool {
        // SAFETY: jak wyżej.
        unsafe { NtSetInformationProcess(self.0, IO_PRIORITY, (&v as *const u32).cast(), 4) >= 0 }
    }

    fn memory(&self) -> Option<u32> {
        let mut v = 0u32;
        // SAFETY: jak wyżej.
        (unsafe { GetProcessInformation(self.0, MEMORY_PRIORITY, (&mut v as *mut u32).cast(), 4) } != 0).then_some(v)
    }

    fn set_memory(&self, v: u32) -> bool {
        // SAFETY: jak wyżej.
        unsafe { SetProcessInformation(self.0, MEMORY_PRIORITY, (&v as *const u32).cast(), 4) != 0 }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: uchwyt z OpenProcess.
        unsafe { CloseHandle(self.0) };
    }
}

struct Saved {
    io: Option<u32>,
    memory: Option<u32>,
}

fn put_back(p: &Process, s: &Saved) {
    if let Some(v) = s.io {
        p.set_io(v);
    }
    if let Some(v) = s.memory {
        p.set_memory(v);
    }
}

/// Programy w tle z niskim priorytetem i ich poprzednie wartości.
#[derive(Default)]
pub struct Restrained {
    saved: HashMap<u32, Saved>,
}

impl Restrained {
    pub fn new() -> Self {
        crate::tune::remember(MARK, true.into());
        Self::default()
    }

    /// Ogranicza nowe programy w tle (te same zasady co priorytet karty:
    /// ta sama sesja, poza grą, nagrywaniem, powłoką i tym programem).
    pub fn update(&mut self, game: &[u32]) -> usize {
        let pids = crate::power_plan::gpu_bg::background(game);
        // Także Steam: pobieranie gier nie powinno wyprzedzać odczytów gry.
        let steam = crate::power_plan::gpu_bg::named("steam.exe");
        self.saved.retain(|pid, _| pids.contains(pid) || steam.contains(pid));
        for pid in pids.into_iter().chain(steam) {
            if !self.saved.contains_key(&pid) {
                self.add(pid);
            }
        }
        self.saved.len()
    }

    fn add(&mut self, pid: u32) {
        let Some(p) = Process::open(pid) else { return };
        // Niższych wartości nie podnosimy.
        let s = Saved { io: p.io().filter(|v| *v > IO_LOW && p.set_io(IO_LOW)), memory: p.memory().filter(|v| *v > MEMORY_LOW && p.set_memory(MEMORY_LOW)) };
        if s.io.is_some() || s.memory.is_some() {
            self.saved.insert(pid, s);
        }
    }

    pub fn count(&self) -> usize {
        self.saved.len()
    }

    #[cfg(test)]
    pub fn only(pids: &[u32]) -> Self {
        let mut r = Self::new();
        for pid in pids {
            r.add(*pid);
        }
        r
    }
}

impl Drop for Restrained {
    fn drop(&mut self) {
        for (pid, s) in self.saved.drain() {
            if let Some(p) = Process::open(pid) {
                put_back(&p, &s);
            }
        }
        crate::tune::forget(MARK);
    }
}

/// Po awarii programu w trakcie gry: zdejmuje ograniczenia z działających
/// jeszcze programów w tle.
pub fn recover() {
    if crate::tune::original(MARK).is_none() {
        return;
    }
    for pid in crate::power_plan::gpu_bg::background(&[]).into_iter().chain(crate::power_plan::gpu_bg::named("steam.exe")) {
        let Some(p) = Process::open(pid) else { continue };
        if p.io() == Some(IO_LOW) && p.memory() == Some(MEMORY_LOW) {
            p.set_io(IO_NORMAL);
            p.set_memory(MEMORY_NORMAL);
        }
    }
    crate::tune::forget(MARK);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Proces pomocniczy: śpi albo (TC_DISK) bez przerwy czyta plik.
    #[test]
    #[ignore]
    fn background_helper() {
        let Ok(mode) = std::env::var("TC_BACKGROUND") else { return };
        if mode != "disk" {
            std::thread::sleep(std::time::Duration::from_secs(30));
            return;
        }
        let path = std::env::var("TC_FILE").unwrap();
        for i in 0..8u64 {
            let path = path.clone();
            std::thread::spawn(move || {
                let mut r = Reader::open(&path, 1 << 20);
                let mut x = i * 977 + 13;
                loop {
                    x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                    r.read(x >> 20);
                }
            });
        }
        std::thread::sleep(std::time::Duration::from_secs(60));
    }

    /// Odczyty z dysku z pominięciem pamięci podręcznej Windows.
    struct Reader {
        file: std::fs::File,
        buf: Vec<u8>,
        blocks: u64,
        size: usize,
    }

    impl Reader {
        fn open(path: &str, size: usize) -> Self {
            use std::os::windows::fs::OpenOptionsExt;
            let file = std::fs::OpenOptions::new().read(true).custom_flags(0x2000_0000).open(path).unwrap();
            let blocks = file.metadata().unwrap().len() / size as u64;
            Self { file, buf: vec![0; size + 4096], blocks, size }
        }

        fn read(&mut self, n: u64) {
            use std::os::windows::fs::FileExt;
            let skip = self.buf.as_ptr().align_offset(4096);
            let _ = self.file.seek_read(&mut self.buf[skip..skip + self.size], n % self.blocks * self.size as u64);
        }
    }

    fn helper(mode: &str, file: &str) -> std::process::Child {
        std::process::Command::new(std::env::current_exe().unwrap())
            .args(["background::tests::background_helper", "--exact", "--ignored", "--nocapture"])
            .env("TC_BACKGROUND", mode)
            .env("TC_FILE", file)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap()
    }

    /// Ograniczenie i powrót na procesie pomocniczym:
    /// `cargo test background_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn background_live() {
        let mut child = helper("sleep", "");
        std::thread::sleep(std::time::Duration::from_millis(500));
        let state = |pid| {
            let p = Process::open(pid).unwrap();
            (p.io(), p.memory())
        };
        let before = state(child.id());
        let r = Restrained::only(&[child.id()]);
        let during = state(child.id());
        println!("przed {before:?}\nw grze {during:?}");
        assert_eq!(during, (Some(IO_LOW), Some(MEMORY_LOW)));
        drop(r);
        assert_eq!(state(child.id()), before);
        let _ = child.kill();
    }

    /// Czas odczytu 64 KB „gry”, gdy program w tle czyta ten sam dysk bez
    /// przerwy: zwykły priorytet (A) i niski (B), kolejność A-B-B-A:
    /// `TC_FILE=D:\\duzy.plik cargo test background_disk_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn background_disk_live() {
        let path = std::env::var("TC_FILE").unwrap();
        let measure = || {
            let mut r = Reader::open(&path, 64 << 10);
            let (mut ms, mut x) = (Vec::new(), 99u64);
            let t = std::time::Instant::now();
            while t.elapsed().as_secs() < 5 {
                x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                let one = std::time::Instant::now();
                r.read(x >> 20);
                ms.push(one.elapsed().as_secs_f64() * 1000.0);
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            ms.sort_by(f64::total_cmp);
            (ms.len(), ms[ms.len() / 2], ms[ms.len() * 99 / 100])
        };
        println!("bez obciążenia: {:?}", measure());
        let mut child = helper("disk", &path);
        std::thread::sleep(std::time::Duration::from_secs(2));
        for low in [false, true, true, false] {
            let r = low.then(|| Restrained::only(&[child.id()]));
            std::thread::sleep(std::time::Duration::from_millis(500));
            println!("{}: {:?}", if low { "B niski" } else { "A zwykły" }, measure());
            drop(r);
        }
        let _ = child.kill();
    }
}
