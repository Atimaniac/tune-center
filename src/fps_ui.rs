//! Strona FPS w zakładce TUNE: pomiar klatek gry (średnia, 1% low, 0,1% low)
//! od przycisku Start do Stop i historia pomiarów.

use eframe::egui::{self, RichText};

use crate::fps::{BackgroundApp, Cause, CauseCount, Graph, LogNote, MemoryPeak, Meter, Run};
use crate::hitch_apps::Hook;
use crate::i18n::tr;
use crate::icons::Icon;
use crate::present_mode::{Mode, Modes};
use crate::theme;

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Independent => tr("bezpośrednio", "directly"),
        Mode::Legacy => tr("pełny ekran wyłączny", "exclusive full screen"),
        Mode::Composed => tr("przez kompozycję pulpitu", "through desktop composition"),
        Mode::Copy => tr("kopia przez pulpit", "copied through the desktop"),
    }
}

/// Jak klatki trafiały na ekran: "bezpośrednio 97 %, przez kompozycję
/// pulpitu 3 %, odrzucone 12". Pusty tekst - brak danych.
fn display_text(m: &Modes) -> String {
    let mut parts: Vec<String> = m.shares().iter().map(|(mode, pct)| format!("{} {pct:.0} %", mode_name(*mode))).collect();
    if m.dropped > 0 {
        parts.push(crate::trf!("odrzucone klatki: {}", "dropped frames: {}", m.dropped));
    }
    parts.join(", ")
}

/// Obraz szedł głównie przez pulpit (kompozycja albo kopia) - warto to poprawić.
fn display_warn(m: &Modes) -> bool {
    m.composed_pct() >= 50.0
}

fn display_hint(m: &Modes) -> String {
    let mut text = vec![tr(
        "Jak klatki gry trafiały na ekran (dane Windows o ramkach pulpitu):\n- bezpośrednio (flip niezależny): z pominięciem kompozycji pulpitu - najmniejsze opóźnienie, działa G-SYNC / FreeSync; tak powinno być w grze na pełnym ekranie i w oknie bez ramek,\n- pełny ekran wyłączny: gra sama przełącza obraz, też bez kompozycji,\n- przez kompozycję pulpitu: Windows (DWM) składa klatkę gry z resztą pulpitu - zwykle o jedną klatkę większe opóźnienie i często bez G-SYNC (w pomiarze analizatorem Reflex: 30,5 ms zamiast 20,2 ms i 15 % mniej FPS),\n- kopia przez pulpit: starszy model wyświetlania - klatka jest kopiowana, największe opóźnienie.\nOdrzucone klatki gra wyrenderowała, ale nie zostały pokazane (zastąpiła je nowsza klatka przed odświeżeniem ekranu) - przy wyłączonej synchronizacji to normalne.",
        "How the game's frames reached the screen (Windows data about desktop frames):\n- directly (independent flip): bypassing desktop composition - the lowest latency, G-SYNC / FreeSync work; this is what a game in full screen or a borderless window should get,\n- exclusive full screen: the game flips the picture itself, also without composition,\n- through desktop composition: Windows (DWM) puts the game's frame together with the rest of the desktop - usually one frame more latency and often no G-SYNC (measured with a Reflex analyzer: 30.5 ms instead of 20.2 ms and 15 % fewer FPS),\n- copied through the desktop: an older presentation model - the frame is copied, the highest latency.\nDropped frames were rendered by the game but never shown (a newer frame replaced them before the screen refreshed) - normal with sync turned off.",
    )
    .to_owned()];
    if display_warn(m) {
        text.push(
            tr(
                "Większość klatek szła przez pulpit. Pomaga: pełny ekran albo okno bez ramek zamiast okna z ramką, zamknięcie nakładek rysowanych nad grą (Discord, Steam, nagrywanie, liczniki FPS), wyłączenie powiadomień i okien na wierzchu, włączenie MPO, jeśli zostało wyłączone (TUNE > System), a dla starszych gier DirectX 11 - opcja „Optymalizacje dla okien” w Ustawieniach Windows (Ekran > Grafika).",
                "Most frames went through the desktop. What helps: full screen or a borderless window instead of a window with a frame, closing overlays drawn over the game (Discord, Steam, recording, FPS counters), turning off notifications and windows on top, turning MPO back on if it was turned off (TUNE > System), and for older DirectX 11 games the \"Optimizations for windowed games\" option in Windows Settings (Display > Graphics).",
            )
            .to_owned(),
        );
    }
    text.join("\n\n")
}

fn fps(v: f32) -> String {
    if v >= 100.0 {
        format!("{v:.0}")
    } else {
        format!("{v:.1}")
    }
}

/// Główna miara opóźnienia: PC Latency (gry z NVIDIA Reflex, które wysyłają
/// sygnały wejścia), początek klatki → ekran (pozostałe gry z Reflex) albo
/// Present → ekran. Zwraca (ms, rodzaj miary: 0, 1, 2).
fn latency_value(l: &crate::latency::Summary) -> Option<(f32, u8)> {
    l.headline()
}

/// "23,4 ms" albo "Present → ekran 9,1 ms".
fn latency_text(l: &crate::latency::Summary) -> String {
    match latency_value(l) {
        Some((v, 0)) => format!("{v:.1} ms"),
        Some((v, 1)) => crate::trf!("klatka → ekran {v:.1} ms", "frame → screen {v:.1} ms", v = v),
        Some((v, _)) => crate::trf!("Present → ekran {v:.1} ms", "Present → screen {v:.1} ms", v = v),
        None if l.reflex => tr("Reflex - czekam na próbki", "Reflex - waiting for samples").to_owned(),
        None => "-".to_owned(),
    }
}

/// Mysz lub klawiatura → ekran: opis miary.
fn input_hint(l: &crate::latency::Summary) -> String {
    let ms = |v: Option<f32>| v.map_or("-".to_owned(), |v| format!("{v:.1} ms"));
    crate::trf!(
        "Od odczytu myszy lub klawiatury przez Windows do pojawienia się na ekranie pierwszej klatki, która mogła go użyć: średnio {}, 95. percentyl {}, klatek z ruchem: {}. Liczy się najświeższy ruch przed klatką. Działa także w grach bez NVIDIA Reflex. Nie obejmuje czasu w samej myszy i w matrycy monitora, a gra, która przygotowuje klatkę z wyprzedzeniem, może mieć o jedną klatkę więcej.",
        "From Windows reading the mouse or keyboard to the first frame that could use it appearing on screen: {} on average, 95th percentile {}, frames with input: {}. The newest input before a frame counts. Works in games without NVIDIA Reflex too. Excludes the time inside the mouse and the monitor panel, and a game that prepares frames ahead can have one frame more.",
        ms(l.input_to_display),
        ms(l.input_to_display_p95),
        l.input_frames
    )
}

/// Na jakich rdzeniach działał główny wątek gry: tekst i opis.
fn cores_text(share: f32) -> (String, &'static str) {
    let block = crate::irq::game_cores().is_some_and(|g| g.1 == crate::irq::GameCores::CacheBlock);
    let text = if block {
        crate::trf!("Główny wątek gry: {:.0} % czasu na bloku rdzeni z największą L3", "The game's main thread: {:.0} % of the time on the core block with the largest L3", share * 100.0)
    } else {
        crate::trf!("Główny wątek gry: {:.0} % czasu na rdzeniach P", "The game's main thread: {:.0} % of the time on P cores", share * 100.0)
    };
    (
        text,
        tr(
            "Zmierzone z przełączeń wątków w Windows: gdzie naprawdę działał wątek, który oddaje klatki. Pokazuje, czy przypisanie gry do rdzeni (strona Power plan) działa, a bez niego - czy Windows sam nie przenosi gry na wolniejsze rdzenie. Poniżej 80 % warto włączyć przypisanie i porównać pomiary.",
            "Measured from thread switches in Windows: where the thread that hands over frames really ran. It shows whether assigning the game to cores (Power plan page) works, and without it whether Windows moves the game to slower cores by itself. Below 80 % it is worth turning the assignment on and comparing runs.",
        ),
    )
}

/// Rozbicie opóźnienia i opis miary.
fn latency_hint(l: &crate::latency::Summary) -> String {
    let ms = |v: Option<f32>| v.map_or("-".to_owned(), |v| format!("{v:.1} ms"));
    let mut lines = Vec::new();
    if l.reflex && l.frame_to_display.is_some() {
        lines.push(crate::trf!(
            "Klatka → ekran: {} (95. percentyl {}) - od początku symulacji klatki w grze (w grach z Reflex to chwila odczytu myszy i klawiatury) do wstawienia klatki na ekran: procesor, render na karcie, kolejka i kompozycja. Mierzone dla każdej klatki ze znaczników NVIDIA Reflex.",
            "Frame → screen: {} (95th percentile {}) - from the start of the frame's simulation in the game (in Reflex games the moment mouse and keyboard are read) to the frame being put on screen: CPU, GPU render, queue and composition. Measured for every frame from the NVIDIA Reflex markers.",
            ms(l.frame_to_display),
            ms(l.frame_to_display_p95)
        ));
    }
    if l.reflex && l.samples == 0 {
        lines.push(
            tr(
                "Ta gra nie wysyła sygnałów wejścia biblioteki Reflex (PCLStatsInput), więc pełnego PC Latency nie da się policzyć - brakuje czasu od ruchu myszy do początku klatki, zwykle około połowy czasu klatki.",
                "This game does not send the Reflex library's input signals (PCLStatsInput), so the full PC Latency cannot be calculated - the time from mouse movement to the frame start is missing, usually about half a frame time.",
            )
            .to_owned(),
        );
    }
    if l.reflex && l.samples > 0 {
        lines.push(crate::trf!(
            "PC Latency (jak w NVIDIA FrameView): {} (95. percentyl {}), próbek: {}.",
            "PC Latency (as in NVIDIA FrameView): {} (95th percentile {}), samples: {}.",
            ms(l.pc_latency),
            ms(l.pc_latency_p95),
            l.samples
        ));
        if l.input_estimated {
            lines.push(crate::trf!(
                "  wejście → początek klatki: {} (szacunek: pół odstępu między klatkami gry - gra nie zapisuje chwili wysłania sygnału)",
                "  input → frame start: {} (estimate: half the interval between the game's frames - the game does not log when the signal was sent)",
                ms(l.input_to_start)
            ));
        } else {
            lines.push(crate::trf!("  wejście → początek klatki: {}", "  input → frame start: {}", ms(l.input_to_start)));
        }
        lines.push(crate::trf!("  początek klatki → Present (procesor): {}", "  frame start → Present (CPU): {}", ms(l.start_to_present)));
        lines.push(crate::trf!("  Present → ekran (karta, kolejka, kompozycja): {}", "  Present → screen (GPU, queue, composition): {}", ms(l.present_to_display)));
        lines.push(
            tr(
                "Gra ma NVIDIA Reflex: w trakcie pomiaru biblioteka gry sama wysyła co 100-300 ms sygnał wejścia i oznacza klatkę, która go obsłużyła. Bez czasu rysowania obrazu przez monitor. W pełnym ekranie wyłącznym Windows nie podaje chwili wyświetlenia - wtedy jest tylko część do Present.",
                "The game has NVIDIA Reflex: during the run the game's library sends an input signal every 100-300 ms and marks the frame that handled it. Excludes the monitor's scan-out. In exclusive fullscreen Windows does not report when a frame is shown - then only the part up to Present is available.",
            )
            .to_owned(),
        );
    }
    if let Some(q) = l.queue_to_display {
        lines.push(crate::trf!(
            "Present → ekran: {q:.1} ms - od oddania klatki przez grę do wstawienia jej na ekran: render na karcie, kolejka klatek i kompozycja pulpitu. Mniej = mniejsze opóźnienie; zmieniają to m.in. Low Latency, limit FPS, V-Sync i tryb okna. Mierzone w każdej grze, która nie jest w pełnym ekranie wyłącznym.",
            "Present → screen: {q:.1} ms - from the game handing over a frame to it being put on screen: GPU render, frame queue and desktop composition. Lower = less latency; it changes with Low Latency, FPS limits, V-Sync and window mode. Measured in every game that is not in exclusive fullscreen.",
            q = q
        ));
    }
    if l.input_to_display.is_some() {
        lines.push(format!("{} {}", tr("Mysz → ekran.", "Mouse → screen."), input_hint(l)));
    }
    lines.push(tr("W historii w nawiasie zmiana wobec poprzedniego pomiaru tej gry (ujemna = mniejsze opóźnienie).", "In the history, the change against the previous run of the same game is in brackets (negative = lower latency).").to_owned());
    lines.join("\n")
}

/// Czy działało zmienne odświeżanie (G-SYNC / FreeSync): tekst, ostrzeżenie, opis.
pub(crate) fn vrr_text(v: &crate::latency::Vrr) -> Option<(String, bool, &'static str)> {
    let hint = tr(
        "Z odstępów między pokazaniami klatek na ekranie: przy działającym G-SYNC / FreeSync klatka wolniejsza niż odświeżanie trafia na ekran w dowolnej chwili, a z V-Sync bez VRR czeka na pełne odświeżenie i dokłada opóźnienie. W dowolnej chwili trafia też przy wyłączonym V-Sync bez VRR - wtedy obraz się rwie, więc wysoki wynik bez VRR w monitorze oznacza rwanie, nie VRR. Gdy gra ma więcej FPS niż odświeżanie, VRR nie działa - pomaga limit FPS kilka klatek poniżej odświeżania. Częste przyczyny braku VRR: G-SYNC włączony tylko dla pełnego ekranu, gra w oknie składana przez pulpit, FPS poniżej dolnej granicy monitora.",
        "From the intervals between frames appearing on screen: with G-SYNC / FreeSync working, a frame slower than the refresh rate goes on screen at any moment, while with V-Sync and no VRR it waits for a full refresh and adds latency. It also goes on screen at any moment with V-Sync off and no VRR - then the picture tears, so a high value without VRR on the monitor means tearing, not VRR. When the game runs faster than the refresh rate, VRR is not active - an FPS cap a few frames below the refresh rate helps. Common reasons for no VRR: G-SYNC enabled for full screen only, a windowed game composed by the desktop, FPS below the monitor's lower limit.",
    );
    match v.active {
        Some(a) => Some((crate::trf!("Bez czekania na pełne odświeżenie (VRR albo wyłączony V-Sync): {:.0} % wolniejszych klatek", "Without waiting for a full refresh (VRR or V-Sync off): {:.0} % of slower frames", a * 100.0), a < 0.5, hint)),
        None if v.above >= 0.8 => Some((crate::trf!("{:.0} % klatek szybszych niż odświeżanie - VRR wtedy nie działa", "{:.0} % of frames faster than the refresh rate - VRR is not active then", v.above * 100.0), true, hint)),
        None => None,
    }
}

/// Generowanie klatek: gra liczy mniej klatek, niż trafia na ekran.
pub(crate) fn generated_text(rendered: f32, shown: f32, low1: Option<f32>) -> Option<(String, &'static str)> {
    let ratio = shown / rendered.max(1.0);
    (rendered > 0.0 && ratio >= 1.5).then(|| {
        // 1% low z samych klatek gry: to ono mówi o płynności sterowania.
        let low = low1.map(|l| crate::trf!(", 1% low gry {l:.0}", ", game 1% low {l:.0}", l = l)).unwrap_or_default();
        (
            crate::trf!("Generowanie klatek: gra liczy {rendered:.0} FPS{low}, na ekran trafia {shown:.0} (×{ratio:.1})", "Frame generation: the game computes {rendered:.0} FPS{low}, {shown:.0} reach the screen (×{ratio:.1})", rendered = rendered, shown = shown, ratio = ratio, low = low),
            tr(
                "Z odstępów między znacznikami NVIDIA Reflex: tyle klatek liczy sama gra. Resztę dokłada DLSS Frame Generation albo sterownik (Smooth Motion). Opóźnienie i reakcja na mysz zależą od klatek gry, nie od tych na ekranie, więc średni FPS i 1% low wyglądają lepiej niż sterowanie. Przy zbyt niskim FPS gry (poniżej ok. 50-60) generowanie dokłada wyczuwalne opóźnienie.",
                "From the intervals between NVIDIA Reflex markers: this is how many frames the game itself computes. The rest is added by DLSS Frame Generation or the driver (Smooth Motion). Latency and mouse response depend on the game's frames, not the ones on screen, so average FPS and 1% low look better than the controls feel. With too low a game frame rate (below about 50-60) generation adds noticeable latency.",
            ),
        )
    })
}

/// Kolejka klatek i ogranicznik: tekst porady i opis. `frame_ms` - średni
/// czas klatki, `gpu` - część czasu, w której karta ograniczała FPS (0-1).
pub(crate) fn queue_advice(l: &crate::latency::Summary, frame_ms: f32, gpu: Option<f32>) -> Option<(String, &'static str)> {
    if frame_ms <= 0.0 {
        return None;
    }
    let waiting = l.present_to_display.or(l.queue_to_display);
    let gpu_bound = gpu.is_some_and(|g| g >= 0.95);
    if let (true, Some(q)) = (gpu_bound, waiting.filter(|q| *q >= frame_ms * 2.0)) {
        if l.reflex {
            return Some((
                crate::trf!("Reflex wygląda na wyłączony w grze: klatka czeka {q:.0} ms (≈{:.1} klatki) między Present a ekranem", "Reflex looks off in the game: a frame waits {q:.0} ms (≈{:.1} frames) between Present and the screen", q / frame_ms, q = q),
                tr(
                    "Gra wysyła znaczniki NVIDIA Reflex, ale karta jest zajęta cały czas, a klatki czekają w kolejce co najmniej dwie klatki - tak wygląda gra z wyłączonym Reflex (znaczniki są wysyłane także wtedy). Włącz w ustawieniach gry NVIDIA Reflex Low Latency (On albo On + Boost) i porównaj opóźnienie.",
                    "The game sends NVIDIA Reflex markers, but the card is busy all the time and frames wait in the queue for at least two frames - that is how a game with Reflex off looks (the markers are sent then too). Turn on NVIDIA Reflex Low Latency (On or On + Boost) in the game's settings and compare the latency.",
                ),
            ));
        }
        return Some((
            crate::trf!("Kolejka klatek pełna: klatka czeka {q:.0} ms (≈{:.1} klatki) między Present a ekranem", "Frame queue full: a frame waits {q:.0} ms (≈{:.1} frames) between Present and the screen", q / frame_ms, q = q),
            tr(
                "Karta jest zajęta cały czas, więc gra przygotowuje klatki z wyprzedzeniem i każda czeka w kolejce - to dokłada 1-3 klatki opóźnienia. Pomaga NVIDIA Reflex w grze (jeśli jest), Low Latency Mode Ultra w sterowniku albo limit FPS kilka procent poniżej tego, co karta daje radę utrzymać.",
                "The card is busy all the time, so the game prepares frames ahead and each one waits in the queue - this adds 1-3 frames of latency. NVIDIA Reflex in the game (if available), Low Latency Mode Ultra in the driver, or an FPS cap a few percent below what the card can sustain help.",
            ),
        ));
    }
    let inside = l.in_present.filter(|p| *p >= frame_ms * 0.5)?;
    Some((
        crate::trf!("Gra czeka w Present {inside:.1} ms na klatkę - limit FPS albo V-Sync poza grą", "The game waits {inside:.1} ms per frame inside Present - an FPS cap or V-Sync outside the game", inside = inside),
        tr(
            "Ponad połowę czasu klatki gra spędza w wywołaniu Present: czeka tam V-Sync, ogranicznik w sterowniku albo RTSS. Taki ogranicznik czeka już po odczycie myszy, więc dokłada opóźnienie. Mniej opóźnienia daje limit FPS w samej grze albo NVIDIA Reflex (ogranicza przed odczytem wejścia), a przy G-SYNC - limit kilka klatek poniżej odświeżania.",
            "The game spends over half of each frame inside the Present call: V-Sync, the driver's limiter or RTSS waits there. Such a limiter waits after the mouse was read, so it adds latency. An FPS cap inside the game itself or NVIDIA Reflex (which waits before reading input) gives lower latency, and with G-SYNC a cap a few frames below the refresh rate.",
        ),
    ))
}

/// Płynność: "0,42 ms".
fn jitter_text(ms: f32) -> String {
    format!("{ms:.2} ms")
}

/// Opis miary płynności.
fn jitter_hint() -> &'static str {
    tr(
        "Średnia różnica czasu między kolejnymi klatkami. Im mniej, tym równiejsze tempo klatek i płynniejszy obraz - nawet przy tym samym średnim FPS i 1% low. Na przykład klatki po 4 i 6 ms na zmianę dają 200 FPS, ale płynność 2 ms; równe klatki po 5 ms - 0 ms. W historii w nawiasie zmiana wobec poprzedniego pomiaru tej gry (ujemna = płynniej).",
        "The average difference in time between consecutive frames. The lower, the more even the frame pacing and the smoother the picture - even at the same average FPS and 1% low. For example, frames alternating 4 and 6 ms give 200 FPS but 2 ms here; even 5 ms frames give 0 ms. In the history, the change against the previous run of the same game is in brackets (negative = smoother).",
    )
}

fn duration(secs: f32) -> String {
    let s = secs as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Nazwa przyczyny zacięcia.
pub(crate) fn cause_name(cause: &Cause) -> String {
    match cause {
        Cause::Shader => tr("kompilacja shaderów", "shader compilation").to_owned(),
        Cause::Driver(name) => crate::trf!("sterownik {name}", "driver {name}"),
        Cause::Paging => tr("stronicowanie pamięci", "memory paging").to_owned(),
        Cause::DiskRead => tr("doczytywanie z dysku", "loading from disk").to_owned(),
        Cause::DiskWrite => tr("zapis na dysk", "writing to disk").to_owned(),
        Cause::Unknown => tr("nieustalona", "undetermined").to_owned(),
        Cause::Vram => tr("brak pamięci karty", "out of video memory").to_owned(),
        Cause::Antivirus => tr("skanowanie antywirusa", "antivirus scan").to_owned(),
        Cause::Throttle => tr("ograniczenie procesora", "processor throttling").to_owned(),
        Cause::Overheat => tr("dławienie termiczne procesora", "processor thermal throttling").to_owned(),
        Cause::PowerLimit(name) => crate::trf!("limit mocy procesora ({name})", "processor power limit ({name})"),
        Cause::LowMemory => tr("brak pamięci RAM / wirtualnej", "out of RAM / virtual memory").to_owned(),
        Cause::GpuBusy(name) => crate::trf!("karta graficzna zajęta przez {name}", "graphics card taken by {name}"),
        Cause::GpuReset => tr("reset karty graficznej", "graphics card reset").to_owned(),
        Cause::MemoryDump => tr("Windows zapisywał zrzut pamięci", "Windows was saving a memory dump").to_owned(),
        Cause::DisplayMode => tr("zmiana trybu ekranu", "display mode change").to_owned(),
        Cause::SwapChain => tr("gra przebudowała obraz", "the game rebuilt its picture").to_owned(),
        Cause::Focus(name) => crate::trf!("przejście do okna {name}", "switch to the {name} window"),
        Cause::Device(name) => crate::trf!("urządzenie {name}", "device {name}"),
        Cause::DiskStall => tr("dysk przestał odpowiadać", "drive stopped responding").to_owned(),
        Cause::SlowDisk => tr("długi odczyt z dysku", "slow disk read").to_owned(),
        Cause::App(name) => crate::trf!("program {name}", "program {name}"),
        Cause::ShaderLoad => tr("wczytywanie gotowych shaderów", "loading ready shaders").to_owned(),
        Cause::Freeze => tr("stał cały komputer", "the whole computer stopped").to_owned(),
        Cause::DiskQueue => tr("odczyt czekał w kolejce Windows", "a read waited in the Windows queue").to_owned(),
        Cause::Network => tr("przerwa w sieci", "network gap").to_owned(),
        Cause::GameWork => tr("sama gra: długie obliczenia", "the game itself: long computation").to_owned(),
        Cause::GameWait => tr("sama gra: czekanie na własny wątek", "the game itself: waiting for its own thread").to_owned(),
        Cause::WaitedFor(name) => crate::trf!("gra czekała na {name}", "the game waited for {name}"),
        Cause::Trimmed => tr("Windows zabrał grze pamięć RAM", "Windows took RAM from the game").to_owned(),
        Cause::VramMove => tr("porządkowanie pamięci karty", "video memory being rearranged").to_owned(),
        Cause::Log(label) => crate::trf!("dziennik Windows: {label}", "Windows log: {label}"),
        Cause::Background(name) => crate::trf!("program w tle {name}", "background program {name}"),
        Cause::GpuSlow(key) => match key.as_str() {
            "power-brake" => tr("karta zwolniła: hamulec zasilania", "graphics card slowed: power brake").to_owned(),
            "thermal" => tr("karta zwolniła: temperatura", "graphics card slowed: temperature").to_owned(),
            _ => tr("karta zwolniła: spowolnienie sprzętowe", "graphics card slowed: hardware slowdown").to_owned(),
        },
        Cause::ECore => tr("wątek gry na rdzeniach E", "game thread on E-cores").to_owned(),
        Cause::Flip(true) => tr("obraz gry wrócił na ekran bezpośrednio", "game picture went back to direct display").to_owned(),
        Cause::Flip(false) => tr("obraz gry przeszedł przez pulpit", "game picture moved to desktop composition").to_owned(),
        Cause::Started(name) => crate::trf!("uruchomił się {name}", "{name} started"),
        Cause::DllLoad(name) => crate::trf!("gra wczytała {name}", "the game loaded {name}"),
        Cause::DwmLate => tr("pulpit Windows (DWM) spóźnił się", "Windows desktop (DWM) was late").to_owned(),
        Cause::GpuFrame => tr("długa praca karty nad klatką", "long GPU work on the frame").to_owned(),
        Cause::GpuSync => tr("gra czekała na kartę", "the game waited for the GPU").to_owned(),
        Cause::Stage(key) => match key.as_str() {
            "simulation" => tr("sama gra: logika (Reflex)", "the game itself: game logic (Reflex)").to_owned(),
            "render" => tr("sama gra: wysyłanie renderowania (Reflex)", "the game itself: render submission (Reflex)").to_owned(),
            _ => tr("Present: sterownik i system (Reflex)", "Present: driver and system (Reflex)").to_owned(),
        },
        Cause::VSync => tr("V-Sync: czekanie na odświeżenie", "V-Sync: waiting for the next refresh").to_owned(),
        Cause::MouseFlood => tr("mysz o bardzo wysokiej częstotliwości", "very high polling rate mouse").to_owned(),
        Cause::CoarseTimer => tr("gruby zegar Windows (15,6 ms)", "coarse Windows timer (15.6 ms)").to_owned(),
        Cause::DeviceScan(name) => crate::trf!("{name} skanował urządzenia", "{name} scanned devices"),
        Cause::GameFrozen => tr("gra zamrożona przez inny program", "the game was frozen by another program").to_owned(),
        Cause::Snapshot => tr("migawka dysku (VSS) wstrzymała zapisy", "a disk snapshot (VSS) held writes").to_owned(),
        Cause::AudioDevice(name) if name.is_empty() => tr("zmiana domyślnego urządzenia dźwięku", "default audio device changed").to_owned(),
        Cause::AudioDevice(name) => crate::trf!("zmiana urządzenia dźwięku {name}", "audio device change {name}"),
        Cause::Acpi(name) => crate::trf!("firmware ACPI: metoda {name}", "ACPI firmware: method {name}"),
        Cause::MemoryAlloc => tr("sterownik przydzielał pamięć RAM", "a driver was allocating RAM").to_owned(),
        Cause::Usb(kind) if kind == "reset" => tr("reset urządzenia USB", "USB device reset").to_owned(),
        Cause::Usb(_) => tr("urządzenie USB budziło się z uśpienia", "a USB device was waking from sleep").to_owned(),
        Cause::VramBudget => tr("Windows obciął grze pamięć karty", "Windows cut the game's video memory budget").to_owned(),
        Cause::Capture => tr("przechwytywanie ekranu", "screen capture").to_owned(),
        Cause::WifiScan => tr("skanowanie Wi-Fi", "Wi-Fi scan").to_owned(),
        Cause::GamePriority(kind) => match kind.as_str() {
            "io" => tr("obniżony priorytet dysku gry", "the game's disk priority was lowered").to_owned(),
            "page" => tr("obniżony priorytet pamięci gry", "the game's memory priority was lowered").to_owned(),
            _ => tr("obniżony priorytet procesora gry", "the game's processor priority was lowered").to_owned(),
        },
        Cause::TraceSession(name) => crate::trf!("program uruchomił śledzenie {name}", "a program started tracing {name}"),
        Cause::PowerChange(name) if name == "energy-saver" => tr("oszczędzanie energii Windows", "Windows energy saver").to_owned(),
        Cause::PowerChange(name) => crate::trf!("{name} zmienił plan zasilania", "{name} changed the power plan"),
        Cause::CpuCap(kind) => match kind.as_str() {
            "bios" => tr("BIOS ograniczył procesor", "the BIOS capped the processor").to_owned(),
            "platform" => tr("platforma ograniczyła procesor", "the platform capped the processor").to_owned(),
            _ => tr("ograniczenie termiczne procesora (firmware)", "processor thermal cap (firmware)").to_owned(),
        },
        Cause::ThermalZone(name) => crate::trf!("strefa termiczna {name} chłodzi", "thermal zone {name} cooling"),
        Cause::IrqMoved(name) => crate::trf!("przerwanie {name} przeniesione na inny rdzeń", "{name} interrupt moved to another core"),
        Cause::Profile(name) => crate::trf!("profil procesora {name}", "processor profile {name}"),
        Cause::LiveDump(code) if code.is_empty() => tr("Windows zatrzymał system dla zrzutu pamięci", "Windows paused the system for a memory dump").to_owned(),
        Cause::LiveDump(code) => crate::trf!("zrzut pamięci na żywo (błąd {code})", "live memory dump (error {code})"),
        Cause::GarbageCollection(g) => crate::trf!("odśmiecanie pamięci gry (.NET, generacja {g})", "game garbage collection (.NET, generation {g})"),
        Cause::ModeRebuild => tr("Windows odbudowywał tryby ekranu", "Windows rebuilt the display modes").to_owned(),
        Cause::AdapterLock(name) if name.is_empty() => tr("gra czekała na blokadę sterownika karty", "the game waited for the graphics driver lock").to_owned(),
        Cause::AdapterLock(name) => crate::trf!("{name} trzymał blokadę sterownika karty", "{name} held the graphics driver lock"),
        Cause::VramManager => tr("Windows porządkował pamięć karty", "Windows was reorganising video memory").to_owned(),
        Cause::Residency(true) => tr("przenoszenie danych do pamięci karty (ponad budżet)", "moving data into video memory (over budget)").to_owned(),
        Cause::Residency(false) => tr("przenoszenie danych do pamięci karty", "moving data into video memory").to_owned(),
        Cause::VramFull => tr("pamięć karty zapełniona przez grę", "video memory filled by the game").to_owned(),
        Cause::GpuAlloc => tr("gra przydzielała pamięć karty", "the game was allocating video memory").to_owned(),
        Cause::CodeIntegrity(name) => crate::trf!("sprawdzanie podpisu {name}", "signature check of {name}"),
        Cause::RegistryWait => tr("gra czekała na zapis rejestru", "the game waited for a registry flush").to_owned(),
        Cause::Pnp(name) if name.is_empty() => tr("Windows wykrywał urządzenia", "Windows was detecting devices").to_owned(),
        Cause::Pnp(name) => crate::trf!("urządzenie {name} (wykrywanie, start albo reset)", "device {name} (detection, start or reset)"),
        Cause::GpuPreempt => tr("karta nie przełączyła się na czas na grę", "the GPU did not switch to the game in time").to_owned(),
        Cause::DwmChange => tr("pulpit Windows zmienił odświeżanie albo urządzenie", "the Windows desktop changed its refresh rate or device").to_owned(),
        Cause::Mpo => tr("zmiana warstw obrazu (MPO)", "display plane change (MPO)").to_owned(),
        Cause::CoreParking => tr("zaparkowane rdzenie procesora", "parked processor cores").to_owned(),
        Cause::Submit => tr("długie wysyłanie poleceń do karty", "long command submission to the GPU").to_owned(),
        Cause::DriverWork => tr("sterownik karty pracował w tle dla gry", "the graphics driver worked in the background for the game").to_owned(),
        Cause::FramePacing => tr("sterownik wstrzymał klatkę (generowanie klatek)", "the driver held a frame (frame generation)").to_owned(),
        Cause::BufferWait => tr("Present czekał na zwolnienie bufora", "Present waited for a buffer to be released").to_owned(),
        Cause::EngineLog(kind) => match kind.as_str() {
            "unload" => tr("silnik gry zwalniał zasoby (Unity)", "the game engine unloaded assets (Unity)").to_owned(),
            "async-flush" => tr("silnik gry czekał na wczytanie (Unreal)", "the game engine waited for loading (Unreal)").to_owned(),
            "pso" => tr("silnik gry tworzył potok grafiki (Unreal)", "the game engine was creating a pipeline (Unreal)").to_owned(),
            _ => tr("zacięcie zapisane przez silnik gry", "hitch logged by the game engine").to_owned(),
        },
        Cause::Wmi(name) => crate::trf!("zapytanie WMI: {name}", "WMI query: {name}"),
        Cause::ShaderCacheFull => tr("pamięć podręczna shaderów Windows pełna", "Windows shader cache full").to_owned(),
        Cause::UiLock(name) if name.is_empty() => tr("gra czekała na blokadę interfejsu Windows", "the game waited for the Windows UI lock").to_owned(),
        Cause::UiLock(name) => crate::trf!("{name} trzymał blokadę interfejsu Windows", "{name} held the Windows UI lock"),
        Cause::Dns(name) => crate::trf!("gra czekała na DNS ({name})", "the game waited for DNS ({name})"),
        Cause::Trim => tr("dysk wykonywał TRIM (usuwanie plików)", "the drive was running TRIM (file deletion)").to_owned(),
        Cause::OneDrive => tr("plik gry w folderze OneDrive", "a game file in the OneDrive folder").to_owned(),
        Cause::ServerSilent => tr("serwer gry przestał odpowiadać", "the game server went silent").to_owned(),
        Cause::GpuLowClock => tr("karta w niskim stanie zasilania", "graphics card in a low power state").to_owned(),
        Cause::DiskHot(name) => crate::trf!("dysk {name} blisko przegrzania", "drive {name} close to overheating"),
        Cause::DeviceWake(name) if name.is_empty() => tr("urządzenie budziło się z oszczędzania energii", "a device was waking from power saving").to_owned(),
        Cause::DeviceWake(name) => crate::trf!("urządzenie {name} budziło się z oszczędzania energii", "device {name} was waking from power saving"),
        Cause::DiskWake => tr("dysk budził się z oszczędzania energii", "the drive was waking from power saving").to_owned(),
        Cause::DiskSpinUp => tr("dysk talerzowy rozpędzał się po uśpieniu", "the hard disk was spinning up after sleep").to_owned(),
        Cause::DiskPause => tr("sterownik dysku wstrzymał dysk", "the storage driver paused the drive").to_owned(),
        Cause::PowerSource(true) => tr("podłączono ładowarkę", "the charger was plugged in").to_owned(),
        Cause::PowerSource(false) => tr("odłączono ładowarkę", "the charger was unplugged").to_owned(),
        Cause::Hdcp(name) => crate::trf!("{name} włączył ochronę HDCP", "{name} turned on HDCP protection"),
        Cause::SecureBoot => tr("aktualizacja Secure Boot", "Secure Boot update").to_owned(),
        Cause::GpuWake => tr("karta zmieniała stan zasilania", "the graphics card changed its power state").to_owned(),
        Cause::WifiBtCoex => tr("Wi-Fi 2,4 GHz i Bluetooth dzielą pasmo", "2.4 GHz Wi-Fi and Bluetooth share the band").to_owned(),
        Cause::CcdHop => tr("wątek gry przeskakiwał między blokami rdzeni", "the game thread hopped between core blocks").to_owned(),
        Cause::SecurityModule(name) => crate::trf!("moduł zabezpieczeń {name}", "security module {name}"),
        Cause::Starved(name) if name.is_empty() => tr("budzenie rdzenia procesora", "processor core waking up").to_owned(),
        Cause::Starved(name) => crate::trf!("procesor zajęty przez {name}", "processor taken by {name}"),
    }
}

/// Wyjaśnienie przyczyny do podpowiedzi.
fn cause_hint(cause: &Cause) -> &'static str {
    match cause {
        Cause::Shader => tr(
            "W trakcie długiej klatki gra czytała albo zapisywała pamięć podręczną shaderów sterownika karty albo (Direct3D 12) tworzyła potoki graficzne przez co najmniej 5 ms i 20 % czasu klatki - trwała kompilacja shaderów. Pomaga wcześniejsza kompilacja (NVIDIA > Shader compilation) i zwykle samo powtórzenie tej samej sceny.",
            "During the long frame the game read or wrote the graphics driver's shader cache or (Direct3D 12) was creating pipeline states for at least 5 ms and 20 % of the frame time - shaders were being compiled. Precompiling helps (NVIDIA > Shader compilation), and usually so does simply replaying the same scene.",
        ),
        Cause::Vram => tr(
            "W trakcie długiej klatki sterownik przenosił zasoby gry z pamięci karty graficznej do pamięci RAM - zabrakło VRAM. Pomaga niższa jakość tekstur albo rozdzielczość i zamknięcie programów używających karty.",
            "During the long frame the driver was moving the game's resources from video memory to RAM - VRAM ran out. Lower texture quality or resolution helps, and so does closing programs that use the graphics card.",
        ),
        Cause::ShaderLoad => tr(
            "W trakcie długiej klatki gra tworzyła potoki graficzne, ale według Direct3D wszystkie potrzebne shadery były już gotowe w pamięci podręcznej. To nie kompilacja, tylko samo wczytywanie i przygotowanie gotowych - potrafi trwać kilka milisekund i zwykle nie powtarza się w tej samej scenie. Kompilowanie z góry tu nie pomoże.",
            "During the long frame the game was creating pipeline states, but according to Direct3D every shader it needed was already in the cache. This is not compilation, only loading and preparing ready ones - it can take a few milliseconds and usually does not repeat in the same scene. Precompiling will not help here.",
        ),
        Cause::Freeze => tr(
            "Przez co najmniej 30 % długiej klatki na żadnym rdzeniu procesora nic się nie działo: nie pracował żaden program ani sterownik. Coś zatrzymało cały komputer na poziomie niższym niż Windows: firmware płyty (SMI), maszyna wirtualna albo sprzęt. Program nie wie, co dokładnie, więc nikogo nie obwinia. Sprawdź aktualizację BIOS-u, wyłącz na próbę programy producenta płyty głównej i podkręcanie.",
            "For at least 30 % of the long frame nothing happened on any processor core: no program and no driver was working. Something stopped the whole computer at a level below Windows: motherboard firmware (SMI), a virtual machine or hardware. The program does not know exactly what, so it blames no one. Look for a BIOS update, and try without the motherboard vendor's programs and without overclocking.",
        ),
        Cause::DiskQueue => tr(
            "Odczyt, na który czekała gra, trwał co najmniej 8 ms, ale sam dysk zajął najwyżej trzecią część tego czasu. Resztę zlecenie czekało w Windows: w kolejce za innymi operacjami, w antywirusie albo w sterowniku szyfrowania. Szybszy dysk tego nie poprawi; sprawdź, co jeszcze używa dysku w trakcie gry, i wykluczenia antywirusa.",
            "The read the game was waiting for took at least 8 ms, but the drive itself needed at most a third of that time. The rest of it the request waited inside Windows: queued behind other operations, in the antivirus or in an encryption driver. A faster drive will not fix it; check what else uses the drive while playing, and the antivirus exclusions.",
        ),
        Cause::Network => tr(
            "Zacięcie przypadło na przerwę w sieci: Twój router przestał odpowiadać (zwykły ping w sieci domowej) albo gra musiała w ciągu sekundy kilka razy wysłać pakiety ponownie. Gra online czeka wtedy na serwer, a potem nadrabia zaległości. Uruchom router ponownie, zmień kabel lub gniazdo, sprawdź, czy inny komputer nie obciąża sieci. W grze bez sieci to raczej zbieg okoliczności.",
            "The hitch fell on a network gap: your router stopped answering (an ordinary ping inside the home network) or the game had to send packets again several times within a second. An online game then waits for its server and catches up afterwards. Restart the router, change the cable or port, check whether another computer is loading the network. In an offline game this is more likely a coincidence.",
        ),
        Cause::GameWork => tr(
            "Program nie zobaczył żadnej przyczyny poza grą, a wątek gry oddający klatki liczył prawie bez przerwy przez co najmniej 60 % długiej klatki. To praca samej gry: fizyka, pojawianie się postaci, sprzątanie pamięci albo sterownik karty działający w tym wątku. Pomaga aktualizacja gry i niższe ustawienia obciążające procesor.",
            "The program saw no cause outside the game, and the game thread that delivers frames was computing almost without a break for at least 60 % of the long frame. This is the game's own work: physics, spawning characters, memory clean-up, or the graphics driver running in that thread. A game update and lower settings that load the processor help.",
        ),
        Cause::GameWait => tr(
            "Program nie zobaczył żadnej przyczyny poza grą, a wątek oddający klatki przez co najmniej połowę długiej klatki czekał, aż obudzi go inny wątek tej samej gry. Zator powstał więc wewnątrz gry (wczytywanie, logika, obliczenia w tle). Zmiana ustawień Windows raczej tego nie usunie; pomaga aktualizacja gry i niższe ustawienia obciążające procesor.",
            "The program saw no cause outside the game, and the thread that delivers frames waited for at least half of the long frame until another thread of the same game woke it. The jam formed inside the game (loading, logic, background computation). Changing Windows settings is unlikely to remove it; a game update and lower settings that load the processor help.",
        ),
        Cause::WaitedFor(_) => tr(
            "Wątek gry oddający klatki przez co najmniej połowę długiej klatki czekał i obudził go dopiero ten program. Gra była więc od niego zależna: dźwięk, nakładka, launcher albo zabezpieczenie gry. Sprawdź, czy zacięcie znika po jego zamknięciu albo wyłączeniu jego nakładki.",
            "The game thread that delivers frames was waiting for at least half of the long frame and only this program woke it. So the game depended on it: sound, an overlay, a launcher or the game's protection. Check whether the hitch goes away after closing it or turning off its overlay.",
        ),
        Cause::Trimmed => tr(
            "Tuż przed zacięciem gra straciła naraz co najmniej 256 MB i jedną piątą swojej pamięci RAM, choć sama jej nie zwolniła. Robią to programy „czyszczące RAM” i Windows przy braku pamięci. Gra musi potem te dane odzyskać. Wyłącz programy czyszczące pamięć.",
            "Just before the hitch the game lost at least 256 MB and a fifth of its RAM at once, although it did not free it. \"RAM cleaner\" programs do this, and so does Windows when memory is short. The game then has to get the data back. Turn off memory cleaning programs.",
        ),
        Cause::VramMove => tr(
            "W trakcie długiej klatki Windows przenosił dane w pamięci karty graficznej dużo częściej niż zwykle w tym pomiarze. Na czas przenoszenia praca karty jest wstrzymywana. Dzieje się tak, gdy pamięć karty jest prawie pełna albo pofragmentowana. Pomaga niższa jakość tekstur, zamknięcie programów używających karty i ponowne uruchomienie gry po długiej sesji.",
            "During the long frame Windows was moving data inside video memory far more often than usual in this measurement. The card's work is suspended while data is moved. It happens when video memory is nearly full or fragmented. Lower texture quality, closing programs that use the card and restarting the game after a long session help.",
        ),
        Cause::Antivirus => tr(
            "W trakcie długiej klatki antywirus Windows skanował pliki przez co najmniej 5 ms i 20 % czasu klatki albo proces antywirusa (także innego producenta) zajmował co najmniej pół rdzenia procesora. Może pomóc dodanie folderu gry do wykluczeń.",
            "During the long frame Windows antivirus was scanning files for at least 5 ms and 20 % of the frame time, or an antivirus process (also a third-party one) was using at least half a processor core. Adding the game's folder to the exclusions may help.",
        ),
        Cause::Throttle => tr(
            "W czasie tej klatki firmware ograniczał szybkość procesora (Windows zgłasza to po fakcie), a program nie ustalił powodu - zwykle to temperatura albo limit mocy. Sprawdź chłodzenie procesora i temperatury na stronie SENSORS.",
            "At the time of this frame firmware was limiting processor speed (Windows reports it afterwards) and the program could not tell why - usually temperature or a power limit. Check processor cooling and the temperatures on the SENSORS page.",
        ),
        Cause::Overheat => tr(
            "W czasie tej klatki procesor zwalniał z powodu temperatury: Intel zgłaszał ograniczenie termiczne (PROCHOT, temperatura rdzeni albo układu zasilania), a w procesorze AMD temperatura Tctl była przy swoim limicie. Sprawdź chłodzenie, pastę i przepływ powietrza; temperatury są na stronie SENSORS.",
            "At the time of this frame the processor was slowing down because of temperature: Intel reported a thermal limit (PROCHOT, core or voltage regulator temperature), and on AMD the Tctl temperature was at its limit. Check the cooler, thermal paste and airflow; temperatures are on the SENSORS page.",
        ),
        Cause::PowerLimit(_) => tr(
            "W czasie tej klatki procesor pracował na limicie mocy albo prądu: Intel - PL1 (moc długotrwała), PL2 (moc chwilowa) lub prąd układu zasilania (ICC/VR); AMD - PPT (moc gniazda), TDC (prąd długotrwały) lub EDC (prąd chwilowy). Zbyt niski limit obniża zegary pod obciążeniem. Limity ustawisz w zakładce CPU; w laptopie zależą też od trybu zasilania i zasilacza.",
            "At the time of this frame the processor was running at a power or current limit: Intel - PL1 (sustained power), PL2 (short-term power) or voltage regulator current (ICC/VR); AMD - PPT (socket power), TDC (sustained current) or EDC (peak current). A limit set too low lowers clock speeds under load. The limits are set on the CPU tab; on a laptop they also depend on the power mode and the charger.",
        ),
        Cause::LowMemory => tr(
            "W czasie tej klatki brakowało pamięci: wolnego RAM było poniżej 5 % albo pamięć wirtualna (RAM + plik stronicowania) była zajęta w co najmniej 95 %, a system doczytywał strony z dysku lub kompresował pamięć. Zamknij przeglądarkę i programy w tle, zostaw plik stronicowania zarządzany przez system albo dołóż RAM.",
            "At the time of this frame memory was short: free RAM was below 5 % or virtual memory (RAM + page file) was at least 95 % used, while the system was reading pages back from disk or compressing memory. Close the browser and background programs, leave the page file system-managed or add RAM.",
        ),
        Cause::GpuBusy(_) => tr(
            "W trakcie długiej klatki ten program pracował na tym samym silniku karty graficznej co gra przez co najmniej 4 ms i 30 % czasu klatki, więc gra czekała na kartę. Włącz pierwszeństwo gry na karcie przed programami w tle (TUNE > Power plan, GPU Power Plan) albo zamknij program na czas gry. „dwm.exe” to pulpit Windows: animowane tapety, drugi ekran z filmem, okna nad grą.",
            "During the long frame this program was working on the same graphics card engine as the game for at least 4 ms and 30 % of the frame time, so the game waited for the card. Give the game priority on the card over background programs (TUNE > Power plan, GPU Power Plan) or close the program while playing. \"dwm.exe\" is the Windows desktop: animated wallpapers, a second screen with video, windows over the game.",
        ),
        Cause::GpuReset => tr(
            "Karta graficzna przestała odpowiadać i Windows uruchomił jej sterownik od nowa (TDR, domyślnie po 2 sekundach). Najczęstsze powody: zbyt duże podkręcenie albo za niskie napięcie karty, błąd sterownika, zasilanie. Cofnij podkręcenie i undervolt, a jeśli to nie pomoże - zainstaluj inny sterownik.",
            "The graphics card stopped responding and Windows restarted its driver (TDR, after 2 seconds by default). The most common reasons: too much overclocking or too low a voltage, a driver bug, the power supply. Undo the overclock and undervolt, and if that does not help, install another driver.",
        ),
        Cause::MemoryDump => tr(
            "Windows zatrzymał wszystkie rdzenie procesora, żeby zapisać zrzut pamięci do diagnozy. Robi to po poważnym błędzie sterownika, najczęściej karty graficznej - szukaj przyczyny tam.",
            "Windows stopped every processor core to save a memory dump for diagnosis. It does that after a serious driver error, most often of the graphics card - look for the cause there.",
        ),
        Cause::DisplayMode => tr(
            "W tym czasie zmieniał się tryb ekranu: rozdzielczość, odświeżanie, HDR albo podłączenie lub wybudzenie monitora. Sprawdź kabel, automatyczny wybór wejścia i głęboki sen monitora; w grze pomaga okno bez ramek.",
            "At that time the display mode was changing: resolution, refresh rate, HDR, or a monitor being connected or woken up. Check the cable, the monitor's automatic input selection and deep sleep; a borderless window helps in the game.",
        ),
        Cause::SwapChain => tr(
            "Gra przebudowywała swój obraz: zmiana rozdzielczości, rozmiaru okna albo wejście lub wyjście z pełnego ekranu (DXGI). Normalne po zmianie ustawień i Alt+Tab; jeśli powtarza się w trakcie gry, użyj okna bez ramek.",
            "The game was rebuilding its picture: a change of resolution or window size, or entering or leaving full screen (DXGI). Normal after changing settings and Alt+Tab; if it repeats while playing, use a borderless window.",
        ),
        Cause::Focus(_) => tr(
            "W chwili zacięcia aktywne okno przeszło z gry do tego programu albo z powrotem. Jeśli to nie był Twój Alt+Tab, ten program zabiera grze pierwszy plan: wyłącz jego powiadomienia albo zamknij go na czas gry.",
            "At the moment of the hitch the active window switched from the game to this program or back. If it was not your Alt+Tab, this program takes the foreground from the game: turn off its notifications or close it while playing.",
        ),
        Cause::Device(_) => tr(
            "W tym czasie Windows podłączał albo odłączał to urządzenie, albo jego sterownik blokował obsługę urządzeń. Wiele gier sprawdza wtedy na nowo pady i dźwięk. Zmień port lub kabel USB, omiń hub, zaktualizuj sterownik urządzenia.",
            "At that time Windows was connecting or disconnecting this device, or its driver was blocking device handling. Many games then look for controllers and sound devices again. Change the USB port or cable, avoid a hub, update the device's driver.",
        ),
        Cause::DiskStall => tr(
            "Windows zapisał, że dysk nie odpowiedział w terminie albo został zresetowany. To zwykle problem samego dysku, jego firmware, przegrzania albo połączenia. Zrób kopię ważnych danych, sprawdź stan dysku (SMART) i aktualizację firmware.",
            "Windows recorded that the drive did not answer in time or was reset. That usually points to the drive itself, its firmware, overheating or its connection. Back up important data, check the drive's health (SMART) and look for a firmware update.",
        ),
        Cause::SlowDisk => tr(
            "W trakcie długiej klatki gra czekała na dysk: pojedynczy odczyt trwał co najmniej 8 ms i 20 % czasu klatki. Typowe dla dysku talerzowego, zapełnionego albo przegrzanego SSD i dysku zajętego przez inny program. Pomaga przeniesienie gry na szybszy dysk albo Fast Load.",
            "During the long frame the game was waiting for the drive: a single read took at least 8 ms and 20 % of the frame time. Typical of a hard disk, a full or overheated SSD and a drive busy with another program. Moving the game to a faster drive or Fast Load helps.",
        ),
        Cause::App(_) => tr(
            "W czasie tej klatki procesor był zajęty w co najmniej 80 %, a ten program (nie gra) zużywał co najmniej 20 % całego procesora. Zamknij go albo wstrzymaj na czas gry (aktualizacje, kopie zapasowe, przeglądarka, nagrywanie).",
            "At the time of this frame the processor was at least 80 % busy and this program (not the game) was using at least 20 % of the whole processor. Close it or pause it while playing (updates, backups, browser, recording).",
        ),
        Cause::Log(label) if label == "WHEA-Logger 19" || label == "WHEA-Logger 18" => tr(
            "Procesor zgłosił błąd sprzętowy: 19 - naprawiony, 18 - krytyczny. Na Ryzenach powtarzający się błąd 19 magistrali (bus/interconnect) często znaczy za szybkie Infinity Fabric (FCLK), a błędy pamięci podręcznej rdzenia (cache hierarchy) - za mocny Curve Optimizer albo PBO na rdzeniu o podanym numerze APIC. Na Intelu: za niskie napięcie albo za duże podkręcenie. Wróć do ustawień fabrycznych i sprawdź, czy błędy znikają.",
            "The processor reported a hardware error: 19 - corrected, 18 - fatal. On Ryzen a repeating bus/interconnect error 19 often means Infinity Fabric (FCLK) set too fast, and core cache errors (cache hierarchy) mean Curve Optimizer or PBO too aggressive on the core with the given APIC number. On Intel: too low a voltage or too much overclocking. Go back to factory settings and see whether the errors stop.",
        ),
        Cause::Log(label) if label == "WHEA-Logger 17" => tr(
            "Naprawiony błąd połączenia PCI Express; szczegół wpisu podaje urządzenie. Wciśnij kartę lub dysk jeszcze raz w gniazdo, usuń przedłużacz (riser), a jeśli błędy wracają, ustaw w BIOS-ie o jedną generację PCIe niżej.",
            "A corrected PCI Express link error; the entry's detail names the device. Reseat the card or drive, remove the riser, and if the errors return set one PCIe generation lower in the BIOS.",
        ),
        Cause::Log(_) => tr(
            "W chwili zacięcia Windows zapisał w dzienniku ostrzeżenie albo błąd tego źródła: błąd sprzętowy (WHEA), sterownik karty graficznej, dysk lub system plików, brak pamięci albo awaria programu. Szczegóły: Podgląd zdarzeń > Dzienniki systemu Windows (System, Aplikacja).",
            "At the moment of the hitch Windows logged a warning or an error from this source: a hardware error (WHEA), the graphics driver, a drive or the file system, low memory or a program crash. Details: Event Viewer > Windows Logs (System, Application).",
        ),
        Cause::Background(name) => match crate::hitch_apps::group_of(name) {
            Some(group) => group.hint(),
            None => tr(
                "W czasie tej klatki pracował program w tle znany z powodowania zacięć. Zamknij go na czas gry.",
                "At the time of this frame a background program known to cause hitches was working. Close it while playing.",
            ),
        },
        Cause::GpuSlow(_) => tr(
            "W czasie tej klatki karta graficzna sama obniżyła zegary (odczyt sterownika NVIDIA co pół sekundy): hamulec zasilania - zasilacz albo złącze 12V-2x6 zgłosiło przeciążenie; temperatura - karta albo jej pamięć osiągnęła limit; spowolnienie sprzętowe - zasilanie albo temperatura poza normą. Sprawdź zasilacz i wtyczkę karty, przepływ powietrza w obudowie i krzywą wentylatorów karty.",
            "During this frame the graphics card lowered its own clocks (NVIDIA driver reading every half second): power brake - the PSU or the 12V-2x6 connector reported an overload; temperature - the card or its memory hit its limit; hardware slowdown - power or temperature out of range. Check the PSU and the card's power plug, case airflow and the card's fan curve.",
        ),
        Cause::ECore => tr(
            "Główny wątek gry pracował w tej klatce co najmniej pół czasu, z czego większość na rdzeniach energooszczędnych (E), wolniejszych od rdzeni P. Pomaga przypisanie gry do rdzeni P (opcja trybu gry w Tune Center), plan zasilania bez oszczędzania energii i nieminimalizowanie gry.",
            "In this frame the game's main thread worked at least half the time, mostly on efficiency cores (E), which are slower than P-cores. Assigning the game to P-cores (a game mode option in Tune Center), a power plan without power saving and not minimising the game help.",
        ),
        Cause::Flip(_) => tr(
            "Klatki gry zmieniły drogę na ekran: z bezpośredniej (flip niezależny, najmniejsze opóźnienie) na składanie przez pulpit Windows albo z powrotem. Zwykle powoduje to coś nad grą: powiadomienie, regulacja głośności, Game Bar, nakładka albo okno innego programu. Wyłącz powiadomienia na czas gry (Nie przeszkadzać) i nakładki, których nie używasz.",
            "The game's frames changed their path to the screen: from direct (independent flip, lowest latency) to composition by the Windows desktop, or back. Usually something on top of the game causes it: a notification, the volume pop-up, Game Bar, an overlay or another program's window. Turn off notifications while playing (Do not disturb) and overlays you do not use.",
        ),
        Cause::Started(_) => tr(
            "Ten program uruchomił się do 2 s przed zacięciem i od razu zajmował co najmniej ćwierć rdzenia procesora. W nawiasie nazwa zadania Windows, jeśli uruchomił go Harmonogram zadań (np. skan Defendera, telemetria, aktualizacje). Zadania konserwacji można przesunąć na czas, gdy nie grasz.",
            "This program started up to 2 s before the hitch and immediately used at least a quarter of a processor core. In brackets is the Windows task, if Task Scheduler started it (e.g. a Defender scan, telemetry, updates). Maintenance tasks can be moved to times you are not playing.",
        ),
        Cause::DllLoad(_) => tr(
            "W trakcie długiej klatki gra wczytała tę bibliotekę DLL. Wczytywanie blokuje wątki gry, czyta plik z dysku i często uruchamia sprawdzanie przez antywirus. Jeśli to biblioteka nakładki lub programu z zewnątrz, wyłącz go; jeśli gry - zwykle zdarza się tylko raz.",
            "During the long frame the game loaded this DLL. Loading blocks the game's threads, reads the file from disk and often triggers an antivirus check. If it belongs to an overlay or an outside program, turn that off; if it is the game's own - it usually happens only once.",
        ),
        Cause::DwmLate => tr(
            "Klatki gry szły przez kompozycję pulpitu, a kompozytor Windows (DWM) zgłosił, że spóźnił się z obrazem. W trybie okna bez ramki pomaga pełny ekran albo flip niezależny (bez nakładek nad grą), zamknięcie programów przechwytujących ekran i ponowne uruchomienie komputera po wielu dniach pracy.",
            "The game's frames went through desktop composition and the Windows compositor (DWM) reported it was late with the picture. In borderless window mode, full screen or independent flip (no overlays on top of the game) helps, as does closing screen capture programs and restarting a computer that has been running for days.",
        ),
        Cause::GpuFrame => tr(
            "Karta graficzna liczyła klatkę gry przez co najmniej 70 % zacięcia: ta klatka była dla karty wyjątkowo ciężka (efekt, wybuch, doczytanie tekstur). Pomaga niższa jakość najcięższych efektów albo DLSS / niższa rozdzielczość.",
            "The graphics card worked on the game's frame for at least 70 % of the hitch: this frame was unusually heavy for the card (an effect, an explosion, streamed textures). Lower settings for the heaviest effects or DLSS / a lower resolution help.",
        ),
        Cause::GpuSync => tr(
            "Główny wątek gry czekał co najmniej pół klatki, aż obudzi go przerwanie, a karta w tym czasie liczyła klatkę gry: procesor czekał na koniec pracy karty (odczyt wyników z karty, synchronizacja). Zwykle to sposób działania gry; pomaga mniejsze obciążenie karty i limit FPS.",
            "The game's main thread waited at least half the frame to be woken by an interrupt while the card was working on the game's frame: the processor waited for the GPU to finish (reading results back, synchronisation). Usually this is how the game works; less GPU load and an FPS cap help.",
        ),
        Cause::Stage(_) => tr(
            "Gra wysyła znaczniki NVIDIA Reflex, więc wiadomo, który etap klatki trwał co najmniej pół zacięcia: logika gry (symulacja świata), wysyłanie renderowania (przygotowanie poleceń dla karty) albo Present (sterownik karty i system). Logika i renderowanie to praca samej gry.",
            "The game sends NVIDIA Reflex markers, so it is known which stage of the frame took at least half the hitch: game logic (world simulation), render submission (preparing commands for the card) or Present (the graphics driver and the system). Logic and rendering are the game's own work.",
        ),
        Cause::VSync => tr(
            "Gra szła równo z odświeżaniem ekranu, a ta klatka trwała prawie dokładnie dwa (lub więcej) odświeżenia: przy V-Sync klatka spóźniona o chwilę czeka na kolejne odświeżenie. Pomaga G-SYNC / FreeSync z limitem FPS kilka klatek poniżej odświeżania albo niższe ustawienia.",
            "The game ran in step with the display refresh and this frame took almost exactly two (or more) refreshes: with V-Sync a frame that is slightly late waits for the next refresh. G-SYNC / FreeSync with an FPS cap a few frames below the refresh rate, or lower settings, help.",
        ),
        Cause::MouseFlood => tr(
            "Główny wątek gry pracował przez większość klatki, a Windows odczytywał mysz co najmniej 4000 razy na sekundę. Część gier nie radzi sobie z myszami 4000-8000 Hz. Ustaw w programie myszy 1000 Hz (albo 2000 Hz) i sprawdź, czy zacięcia znikną.",
            "The game's main thread worked through most of the frame while Windows read the mouse at least 4000 times a second. Some games cannot cope with 4000-8000 Hz mice. Set 1000 Hz (or 2000 Hz) in the mouse software and check whether the hitches go away.",
        ),
        Cause::CoarseTimer => tr(
            "Główny wątek gry spał (zwykle ogranicznik FPS gry) i obudził się po czasie bliskim 15,6 ms lub jego wielokrotności - Windows obudził go zegarem o grubej rozdzielczości. Pomaga limit FPS w sterowniku zamiast w grze albo tryb okna, w którym gra nie jest zakryta.",
            "The game's main thread was sleeping (usually the game's FPS limiter) and woke after close to 15.6 ms or a multiple of it - Windows woke it with the coarse timer. An FPS cap in the driver instead of the game, or keeping the game window uncovered, helps.",
        ),
        Cause::DeviceScan(_) => tr(
            "W trakcie długiej klatki ten program otworzył co najmniej 5 urządzeń HID (pady, myszy, klawiatury) - przeglądał podłączone kontrolery. Znane z Steam Input i niektórych gier. Wyłącz Steam Input dla tej gry albo odłącz nieużywane kontrolery.",
            "During the long frame this program opened at least 5 HID devices (gamepads, mice, keyboards) - it was scanning connected controllers. Known from Steam Input and some games. Turn off Steam Input for this game or unplug controllers you do not use.",
        ),
        Cause::GameFrozen => tr(
            "Windows zgłosił zamrożenie procesu gry w trakcie klatki albo tuż przed nią. Zamraża go inny program (tzw. przyspieszacze gier, zarządzanie procesami, część anti-cheatów) albo system przy przejściu w tło. Wyłącz programy, które zarządzają procesami gry.",
            "Windows reported the game process being frozen during or just before the frame. Another program freezes it (so-called game boosters, process managers, some anti-cheats) or the system does when it goes to the background. Turn off programs that manage the game's processes.",
        ),
        Cause::Snapshot => tr(
            "Zacięcie przypadło na czas, gdy migawka dysku (VSS) wstrzymywała zapisy - tworzył się punkt przywracania, kopia zapasowa albo pracował instalator. Zapisy gry (zapis stanu, shadery, logi) czekały. Zaplanuj kopie i punkty przywracania na czas bez gry.",
            "The hitch fell while a disk snapshot (VSS) was holding writes - a restore point, a backup or an installer was running. The game's writes (saves, shaders, logs) waited. Schedule backups and restore points for times you are not playing.",
        ),
        Cause::AudioDevice(_) => tr(
            "Do 1 s przed zacięciem zmieniło się domyślne urządzenie dźwięku albo jego stan (np. słuchawki Bluetooth przełączyły się na tryb z mikrofonem, monitor HDMI pojawił się jako głośnik). Silnik dźwięku gry przebudowuje się wtedy nawet przez 50-300 ms. Ustaw stałe urządzenie dźwięku i wyłącz w komunikatorach przejmowanie mikrofonu słuchawek.",
            "Up to 1 s before the hitch the default audio device or its state changed (e.g. Bluetooth headphones switched to headset mode with the mic, an HDMI monitor appeared as a speaker). The game's audio engine then rebuilds itself, for 50-300 ms. Set a fixed audio device and stop chat apps from taking over the headset microphone.",
        ),
        Cause::Acpi(_) => tr(
            "W trakcie klatki procesor przez co najmniej 2 ms wykonywał tę metodę firmware ACPI (kod BIOS-u płyty albo laptopa: kontroler wbudowany, bateria, czujniki). Zwykle powtarza się co kilkadziesiąt sekund i nasila przy programach producenta, które odpytują czujniki. Pomaga aktualizacja BIOS-u i wyłączenie programów producenta (np. Armoury Crate, Vantage).",
            "During the frame the processor spent at least 2 ms running this ACPI firmware method (the board's or laptop's BIOS code: the embedded controller, battery, sensors). It usually repeats every few tens of seconds and gets worse with vendor programs that poll sensors. A BIOS update and turning off vendor programs (e.g. Armoury Crate, Vantage) help.",
        ),
        Cause::MemoryAlloc => tr(
            "W trakcie klatki sterownik przez co najmniej 1 ms szukał ciągłego obszaru pamięci RAM - przy pofragmentowanej pamięci Windows musi przenosić strony. Zdarza się przy zmianie ustawień karty, dźwięku albo przechwytywania. Pomaga więcej wolnej pamięci RAM i ponowne uruchomienie komputera po wielu dniach pracy.",
            "During the frame a driver spent at least 1 ms looking for a contiguous block of RAM - with fragmented memory Windows has to move pages. It happens when graphics, audio or capture settings change. More free RAM and restarting a computer that has been running for days help.",
        ),
        Cause::Usb(_) => tr(
            "W trakcie klatki urządzenie USB budziło się z uśpienia albo port, hub lub kontroler USB został zresetowany. Wejście i przerwania stoją wtedy przez chwilę. Przy resetach sprawdź kabel, hub i inny port; przy budzeniu - wyłączenie usypiania USB (Tune > System).",
            "During the frame a USB device was waking from sleep, or a USB port, hub or controller was reset. Input and interrupts stall for a moment. For resets check the cable, the hub and another port; for waking - turning off USB selective suspend (Tune > System).",
        ),
        Cause::VramBudget => tr(
            "Do 1 s przed zacięciem Windows zmniejszył grze przydział pamięci karty graficznej (inny program jej potrzebował albo gra straciła pierwszy plan). Gra musi wtedy wyrzucić część danych z karty. Zamknij programy używające karty (przeglądarka z wideo, nagrywanie) albo obniż jakość tekstur.",
            "Up to 1 s before the hitch Windows cut the game's video memory budget (another program needed it or the game lost the foreground). The game then has to evict some data from the card. Close programs that use the card (a browser with video, recording) or lower texture quality.",
        ),
        Cause::Capture => tr(
            "Tuż przed klatką rozpoczęło się albo zakończyło przechwytywanie ekranu (OBS, udostępnianie ekranu w komunikatorze, Parsec, programy podświetlenia z ekranu). Potrafi to wymusić składanie obrazu przez pulpit. Przechwytuj okno gry zamiast całego ekranu albo włączaj je przed grą.",
            "Right before the frame screen capture started or stopped (OBS, screen sharing in a chat app, Parsec, screen-based lighting programs). It can force the picture through desktop composition. Capture the game window instead of the whole screen, or start capture before playing.",
        ),
        Cause::WifiScan => tr(
            "W czasie przerwy w sieci karta Wi-Fi skanowała kanały - na chwilę opuszcza wtedy swój kanał. Pomaga kabel Ethernet, a na Wi-Fi opcja trybu gry ograniczająca skanowanie w tle i wyłączenie usług lokalizacji.",
            "During the network gap the Wi-Fi adapter was scanning channels - it briefly leaves its own channel. An Ethernet cable helps, and on Wi-Fi the game mode option that limits background scans and turning off location services.",
        ),
        Cause::GamePriority(_) => tr(
            "Do 1 s przed zacięciem coś obniżyło grze priorytet procesora, dysku albo pamięci - zwykle program do zarządzania procesami albo przejście gry w tło. Gra przegrywa wtedy z innymi programami. Wyłącz programy ustawiające priorytety i nie minimalizuj gry.",
            "Up to 1 s before the hitch something lowered the game's processor, disk or memory priority - usually a process manager or the game going to the background. The game then loses out to other programs. Turn off programs that set priorities and do not minimise the game.",
        ),
        Cause::TraceSession(_) => tr(
            "Tuż przed zacięciem inny program uruchomił śledzenie zdarzeń Windows (anti-cheat, Game Bar, zabezpieczenia, narzędzia producenta). Start śledzenia na chwilę obciąża wszystkie rdzenie. Jeśli powtarza się podczas gry, sprawdź, który program to robi (nazwa sesji).",
            "Right before the hitch another program started tracing Windows events (anti-cheat, Game Bar, security software, vendor tools). Starting a trace briefly loads every core. If it repeats while playing, find the program behind it (the session name).",
        ),
        Cause::PowerChange(_) => tr(
            "Do 0,5 s przed zacięciem ten program zmienił plan zasilania (albo włączyło się oszczędzanie energii Windows). Procesor przestawia wtedy zegary i parkowanie rdzeni. Wyłącz automatyczne przełączanie planów w programach producenta, przyspieszaczach gier i Process Lasso.",
            "Up to 0.5 s before the hitch this program changed the power plan (or Windows energy saver turned on). The processor then re-tunes its clocks and core parking. Turn off automatic plan switching in vendor programs, game boosters and Process Lasso.",
        ),
        Cause::CpuCap(_) => tr(
            "W chwili zacięcia firmware ograniczył szybkość procesora: temperatura (strefa termiczna), limit z BIOS-u (_PPC) albo z platformy (PCC). To zdarzenie przychodzi od razu, a nie po fakcie. Sprawdź chłodzenie, ustawienia BIOS-u i tryb zasilania laptopa.",
            "At the moment of the hitch the firmware capped the processor's speed: temperature (a thermal zone), a BIOS limit (_PPC) or a platform limit (PCC). This event arrives immediately, not after the fact. Check cooling, BIOS settings and the laptop's power mode.",
        ),
        Cause::ThermalZone(_) => tr(
            "Do 1 s przed zacięciem strefa termiczna ACPI płyty lub laptopa zaczęła chłodzenie pasywne - Windows zwalnia wtedy procesor. Czujniki procesora tego nie pokazują. Sprawdź przepływ powietrza i temperaturę w obudowie albo pod laptopem.",
            "Up to 1 s before the hitch an ACPI thermal zone of the board or laptop started passive cooling - Windows then slows the processor. The processor's own sensors do not show it. Check airflow and the temperature inside the case or under the laptop.",
        ),
        Cause::IrqMoved(_) => tr(
            "W trakcie klatki Windows przeniósł przerwanie tego urządzenia na inny rdzeń (przekierowanie przerwań w Windows 11). Może trafić na rdzeń gry. Pomaga przypisanie przerwań urządzeń do stałych rdzeni (Tune > Stutter).",
            "During the frame Windows moved this device's interrupt to another core (interrupt steering in Windows 11). It can land on the game's core. Assigning device interrupts to fixed cores (Tune > Stutter) helps.",
        ),
        Cause::Profile(_) => tr(
            "Tuż przed zacięciem Windows przełączył profil zarządzania procesorem (np. tryb gry, niskie opóźnienie, oszczędny). Każdy profil ma inne zegary i parkowanie rdzeni. Słaby ślad - wskazywany tylko, gdy nic innego nie tłumaczy zacięcia.",
            "Right before the hitch Windows switched the processor power profile (e.g. game mode, low latency, eco). Each profile has different clocks and core parking. A weak trace - shown only when nothing else explains the hitch.",
        ),
        Cause::LiveDump(_) => tr(
            "Windows zapisywał zrzut pamięci na żywo (bez niebieskiego ekranu) - zatrzymuje wtedy wszystkie rdzenie. Zwykle po tym, jak sterownik karty, USB albo sieci przestał odpowiadać (np. błąd 141/117 - karta). Częste zrzuty to znak niestabilności: sterownik, podkręcanie albo undervolt karty.",
            "Windows was writing a live memory dump (without a blue screen) - it stops every core meanwhile. Usually after the graphics, USB or network driver stopped responding (e.g. error 141/117 - graphics card). Frequent dumps point to instability: the driver, overclocking or a GPU undervolt.",
        ),
        Cause::GarbageCollection(_) => tr(
            "Gra działa na .NET (np. MonoGame, FNA, część gier niezależnych) i w trakcie klatki odśmiecała pamięć: wszystkie jej wątki stały co najmniej 4 ms i 30 % klatki. Generacja 2 to pełne odśmiecanie, najdłuższe. To sposób działania gry; pomaga czasem więcej wolnej pamięci RAM i mody/łatki gry.",
            "The game runs on .NET (e.g. MonoGame, FNA, some indie games) and collected garbage during the frame: all its threads stopped for at least 4 ms and 30 % of the frame. Generation 2 is a full, the longest collection. This is how the game works; more free RAM and game patches or mods sometimes help.",
        ),
        Cause::ModeRebuild => tr(
            "W trakcie klatki Windows odbudowywał listę trybów ekranu - zwykle przy wykrywaniu monitora (budzenie, przełącznik KVM, kabel, odczyt EDID przez program). Sprawdź kabel i wyłącz programy, które odpytują monitory.",
            "During the frame Windows rebuilt the list of display modes - usually while detecting a monitor (wake-up, a KVM switch, a cable, a program reading the EDID). Check the cable and turn off programs that poll monitors.",
        ),
        Cause::AdapterLock(_) => tr(
            "Wątek gry czekał co najmniej 2 ms na blokadę sterownika karty, którą w tym czasie trzymał inny proces (gdy znany - jego nazwa). Tak działają m.in. programy monitorujące, które często odpytują kartę. Zmniejsz częstotliwość odczytów w programach monitorujących albo zamknij je na czas gry.",
            "The game thread waited at least 2 ms for the graphics driver lock that another process held meanwhile (its name when known). Monitoring programs that poll the card often do this. Lower the polling rate of monitoring programs or close them while playing.",
        ),
        Cause::VramManager => tr(
            "W trakcie klatki menedżer pamięci karty Windows wstrzymał urządzenie albo porządkował pamięć karty - dzieje się tak, gdy brakuje VRAM. Obniż jakość tekstur albo zamknij programy używające karty.",
            "During the frame the Windows video memory manager suspended a device or reorganised video memory - this happens when VRAM runs short. Lower texture quality or close programs that use the card.",
        ),
        Cause::Residency(_) => tr(
            "Wątek gry czekał co najmniej 2 ms, aż Windows przeniesie jej dane do pamięci karty (MakeResident). „Ponad budżet” - gra używała więcej VRAM, niż Windows jej przydzielił. Pomaga niższa jakość tekstur.",
            "The game thread waited at least 2 ms for Windows to move its data into video memory (MakeResident). \"Over budget\" - the game used more VRAM than Windows granted it. Lower texture quality helps.",
        ),
        Cause::VramFull => tr(
            "Gra używała co najmniej 95 % pamięci karty, którą przydzielił jej Windows - każde doczytanie wymaga wyrzucenia czegoś innego. Obniż jakość tekstur, rozdzielczość albo włącz DLSS.",
            "The game used at least 95 % of the video memory Windows granted it - every new load requires evicting something else. Lower texture quality or resolution, or enable DLSS.",
        ),
        Cause::GpuAlloc => tr(
            "W trakcie klatki gra przydzieliła co najmniej 64 MB albo 32 bloki pamięci karty - przydział i zerowanie pamięci wstrzymują wątek. Typowe przy doczytywaniu nowej okolicy; zwykle mija po chwili gry.",
            "During the frame the game allocated at least 64 MB or 32 blocks of video memory - allocating and zeroing memory stalls the thread. Typical when a new area streams in; it usually passes after a while.",
        ),
        Cause::CodeIntegrity(_) => tr(
            "Wątek gry czekał co najmniej 2 ms, aż Windows sprawdzi podpis wczytywanej biblioteki. Dłużej trwa przy bibliotekach bez podpisu i przy włączonej integralności pamięci (HVCI). Zwykle zdarza się raz na uruchomienie gry.",
            "The game thread waited at least 2 ms for Windows to check the signature of a library being loaded. It takes longer for unsigned libraries and with memory integrity (HVCI) on. It usually happens once per game launch.",
        ),
        Cause::RegistryWait => tr(
            "Wątek gry czekał co najmniej 2 ms, aż Windows zapisze rejestr na dysk. Zwykle gra lub jej launcher często zmienia ustawienia w rejestrze.",
            "The game thread waited at least 2 ms for Windows to write the registry to disk. Usually the game or its launcher changes registry settings often.",
        ),
        Cause::Pnp(_) => tr(
            "W trakcie klatki Windows ponownie wykrywał urządzenia, uruchamiał, usuwał albo resetował urządzenie (nazwa). Robią to programy, które „szukają zmian sprzętu” (RGB, sterowniki peryferiów), i luźne połączenia. Sprawdź podłączenie urządzenia i programy producentów.",
            "During the frame Windows re-detected devices, or started, removed or reset a device (the name). Programs that \"scan for hardware changes\" (RGB, peripheral drivers) do this, and so do loose connections. Check the device's connection and vendor programs.",
        ),
        Cause::GpuPreempt => tr(
            "Harmonogram karty Windows zgłosił, że praca gry czekała, bo karta nie przełączyła się na czas z innego zadania (wywłaszczanie). Zwykle inny program używa karty w tym samym czasie. Zamknij programy z akceleracją grafiki.",
            "The Windows GPU scheduler reported that the game's work waited because the card did not switch away from another task in time (preemption). Usually another program uses the card at the same time. Close programs with graphics acceleration.",
        ),
        Cause::DwmChange => tr(
            "Do 0,5 s przed zacięciem pulpit Windows zmienił okres odświeżania (dynamiczne odświeżanie, przełączanie VRR) albo odbudował swoje urządzenie grafiki. Na laptopie wyłącz dynamiczne odświeżanie (DRR) w Ustawieniach ekranu.",
            "Up to 0.5 s before the hitch the Windows desktop changed its refresh period (dynamic refresh rate, VRR switching) or rebuilt its graphics device. On a laptop, turn off dynamic refresh rate (DRR) in Display settings.",
        ),
        Cause::Mpo => tr(
            "Tuż przed zacięciem Windows zmienił albo wyłączył warstwy obrazu (MPO) - np. przez nakładkę, odtwarzacz wideo albo zmianę okna. Zmiana warstw potrafi zgubić klatkę.",
            "Right before the hitch Windows changed or disabled the display planes (MPO) - e.g. because of an overlay, a video player or a window change. A plane change can drop a frame.",
        ),
        Cause::CoreParking => tr(
            "Wątek gry czekał na procesor, a do 0,1 s wcześniej Windows zaparkował rdzenie albo zawęził pracę do mniejszej liczby rdzeni wydajnych. Pomaga plan zasilania bez parkowania rdzeni na czas gry (strona Power plan).",
            "The game thread waited for the processor, and up to 0.1 s earlier Windows parked cores or narrowed the work down to fewer performance cores. A power plan without core parking while playing (Power plan page) helps.",
        ),
        Cause::Submit => tr(
            "Wywołania ExecuteCommandLists (Direct3D 12) w wątkach gry zajęły co najmniej 4 ms i 20 % klatki: sterownik karty przygotowywał polecenia albo czekał na miejsce w kolejce. Pomaga niższe obciążenie karty, limit FPS albo nowszy sterownik.",
            "ExecuteCommandLists calls (Direct3D 12) on the game's threads took at least 4 ms and 20 % of the frame: the graphics driver prepared commands or waited for room in the queue. Less GPU load, an FPS cap or a newer driver help.",
        ),
        Cause::DriverWork => tr(
            "Sterownik karty pracował w tle dla gry (Direct3D 12 - np. ponowna optymalizacja shaderów) przez co najmniej 30 % klatki i zabierał procesor wątkom gry.",
            "The graphics driver worked in the background for the game (Direct3D 12 - e.g. re-optimising shaders) for at least 30 % of the frame and took processor time from the game's threads.",
        ),
        Cause::FramePacing => tr(
            "Sterownik NVIDIA wstrzymywał flipy przez co najmniej pół zacięcia - tak równa tempo klatek przy generowaniu klatek (DLSS Frame Generation, Smooth Motion). Przy niskim FPS gry albo limicie FPS wyższym niż monitor potrafi to szarpać.",
            "The NVIDIA driver held flips back for at least half the hitch - this is how it paces frames with frame generation (DLSS Frame Generation, Smooth Motion). With a low game frame rate or an FPS cap above the monitor's refresh it can stutter.",
        ),
        Cause::BufferWait => tr(
            "Wywołanie Present gry przekroczyło czas oczekiwania na zwolnienie bufora obrazu (DXGI FlipCPUSyncTimeout) - kolejka obrazu była pełna. Pomaga limit FPS, Low Latency albo Reflex.",
            "The game's Present call timed out waiting for a picture buffer to be released (DXGI FlipCPUSyncTimeout) - the picture queue was full. An FPS cap, Low Latency or Reflex help.",
        ),
        Cause::EngineLog(_) => tr(
            "Silnik gry sam zapisał w swoim logu (Unity Player.log, Unreal Saved\\Logs) przyczynę zacięcia, do 250 ms od klatki: zwalnianie nieużywanych zasobów (Unity), czekanie na wczytanie (Unreal FlushAsyncLoading) albo tworzenie potoku grafiki (PSO). Program tylko czyta log.",
            "The game engine itself logged the cause of the hitch (Unity Player.log, Unreal Saved\\Logs) within 250 ms of the frame: unloading unused assets (Unity), waiting for loading (Unreal FlushAsyncLoading) or creating a graphics pipeline (PSO). The program only reads the log.",
        ),
        Cause::Wmi(_) => tr(
            "W trakcie klatki ten program pytał Windows przez WMI (np. o czujniki, baterię, sprzęt). Odpowiedź często wymaga kodu BIOS-u albo sterowników i wstrzymuje rdzeń. Słaby ślad - wskazywany, gdy nic innego nie tłumaczy zacięcia. Zmniejsz częstotliwość odczytów w tym programie.",
            "During the frame this program queried Windows through WMI (e.g. sensors, battery, hardware). Answering often runs BIOS or driver code and stalls a core. A weak trace - shown when nothing else explains the hitch. Lower the polling rate in that program.",
        ),
        Cause::ShaderCacheFull => tr(
            "Gra kompilowała shadery, a pamięć podręczna shaderów Windows (D3DSCache) zgłosiła, że jest pełna - nowe shadery nie są zapisywane i kompilują się przy każdym uruchomieniu. Wyczyść pamięć podręczną DirectX w Oczyszczaniu dysku albo zwiększ jej rozmiar w panelu sterownika (Shader Cache Size).",
            "The game compiled shaders and the Windows shader cache (D3DSCache) reported it is full - new shaders are not saved and compile on every launch. Clear the DirectX shader cache in Disk Cleanup or raise its size in the driver panel (Shader Cache Size).",
        ),
        Cause::UiLock(_) => tr(
            "Wątek gry czekał co najmniej 4 ms i 30 % klatki na globalną blokadę interfejsu Windows (UserCrit), którą trzymał inny proces - najczęściej program, który właśnie się zamykał i sprzątał swoje okna. Na tej blokadzie stoją wtedy wszystkie programy, także pobieranie wejścia przez grę. Pomaga niezamykanie ciężkich programów w trakcie gry.",
            "The game thread waited at least 4 ms and 30 % of the frame for the global Windows UI lock (UserCrit) that another process held - most often a program that was just closing and cleaning up its windows. Every program waits on that lock, including the game taking input. Not closing heavy programs while playing helps.",
        ),
        Cause::Dns(_) => tr(
            "Wątek gry czekał na odpowiedź DNS (zamiana nazwy serwera na adres) przez co najmniej pół klatki - gra pytała o nazwę w głównym wątku. Pomaga szybszy serwer DNS (np. routera albo 1.1.1.1) i stabilne łącze; przyczyna leży w samej grze.",
            "The game thread waited for a DNS answer (turning a server name into an address) for at least half the frame - the game looked a name up on its main thread. A faster DNS server (e.g. the router's or 1.1.1.1) and a stable connection help; the root cause is in the game.",
        ),
        Cause::Trim => tr(
            "Gra czekała na dysk, a dysk wykonywał w tym czasie TRIM dużego obszaru (od 64 MB) - zwykle po usunięciu dużych plików (aktualizacja, instalator, kosz). Na części dysków TRIM wstrzymuje inne operacje. Nie usuwaj dużych plików w trakcie gry.",
            "The game waited for the drive while the drive ran TRIM over a large area (64 MB or more) - usually after deleting large files (an update, an installer, the recycle bin). On some drives TRIM stalls other operations. Do not delete large files while playing.",
        ),
        Cause::OneDrive => tr(
            "W trakcie klatki gra czytała albo zapisywała plik w folderze synchronizowanym przez OneDrive (np. Dokumenty\\My Games: zapisy, ustawienia, pamięć shaderów). OneDrive synchronizuje go w tym samym czasie. Wyłącz synchronizację folderu Dokumenty albo przenieś dane gry poza OneDrive.",
            "During the frame the game read or wrote a file in a folder synced by OneDrive (e.g. Documents\\My Games: saves, settings, shader cache). OneDrive syncs it at the same time. Turn off syncing of the Documents folder or move the game data out of OneDrive.",
        ),
        Cause::ServerSilent => tr(
            "Gra wysyłała pakiety, ale przez co najmniej 150 ms (i 4 razy dłużej niż zwykle) nic nie przychodziło od serwera, a router odpowiadał normalnie - przerwa jest dalej w sieci albo na serwerze gry. W grze sieciowej obraz staje albo postać się cofa.",
            "The game kept sending packets, but for at least 150 ms (and 4 times longer than usual) nothing came back from the server, while the router answered normally - the gap is further out in the network or on the game server. In an online game the picture stops or the character rubber-bands.",
        ),
        Cause::GpuLowClock => tr(
            "Ta klatka długo liczyła się na karcie albo gra czekała na kartę, a do 0,3 s wcześniej karta była w niskim stanie zasilania (P5 i niżej) albo z niskim zegarem pamięci i musiała przyspieszyć. Pomaga tryb zasilania karty „maksymalna wydajność” na czas gry.",
            "This frame took long on the graphics card or the game waited for it, and up to 0.3 s earlier the card was in a low power state (P5 or lower) or had a low memory clock and had to speed up. The card's \"prefer maximum performance\" power mode while playing helps.",
        ),
        Cause::DiskHot(_) => tr(
            "Gra czekała na dysk, a dysk był w granicach 2 °C od swojej temperatury ostrzegawczej - przy niej dyski NVMe same zwalniają. Pomaga radiator na dysk i przepływ powietrza w obudowie.",
            "The game waited for the drive while the drive was within 2 °C of its warning temperature - NVMe drives slow themselves down there. A heatsink on the drive and case airflow help.",
        ),
        Cause::DeviceWake(_) => tr(
            "W trakcie klatki albo tuż przed nią urządzenie wróciło z oszczędzania energii (np. kodek dźwięku, karta sieciowa, Bluetooth). Pierwsze użycie czeka, aż urządzenie się obudzi. Najczęściej na laptopach; pomaga plan zasilania bez usypiania urządzeń na czas gry.",
            "During the frame or just before it a device came back from power saving (e.g. the audio codec, network adapter, Bluetooth). The first use waits for the device to wake. Most common on laptops; a power plan that does not put devices to sleep while playing helps.",
        ),
        Cause::DiskWake => tr(
            "Gra czekała na dysk, a do 0,3 s wcześniej dysk budził się z oszczędzania energii (stany zasilania NVMe/SATA). Pomaga wyłączenie usypiania dysku w planie zasilania na czas gry.",
            "The game waited for the drive, and up to 0.3 s earlier the drive was waking from power saving (NVMe/SATA power states). Turning off drive sleep in the power plan while playing helps.",
        ),
        Cause::DiskSpinUp => tr(
            "Gra czekała co najmniej 1,5 s na odczyt, a w komputerze jest dysk talerzowy - po uśpieniu rozpędza się 2-8 s. Ustaw w planie zasilania „Wyłącz dysk twardy po” na Nigdy albo przenieś grę na SSD.",
            "The game waited at least 1.5 s for a read and the computer has a hard disk - after sleeping it takes 2-8 s to spin up. Set \"Turn off hard disk after\" to Never in the power plan, or move the game to an SSD.",
        ),
        Cause::DiskPause => tr(
            "Sterownik dysku wstrzymał port albo urządzenie (reset, odzyskiwanie po błędzie, utrata łącza SATA) - wszystkie odczyty czekały. Sprawdź kabel, złącze i oprogramowanie dysku; powtarzające się resety to znak problemu z dyskiem.",
            "The storage driver paused a port or device (a reset, error recovery, a lost SATA link) - every read waited. Check the cable, the slot and the drive firmware; repeated resets point to a drive problem.",
        ),
        Cause::PowerSource(_) => tr(
            "Do 2 s przed zacięciem ładowarkę laptopa podłączono albo odłączono. Windows przełącza wtedy ustawienia zasilania: limity mocy procesora i karty, odświeżanie, parkowanie rdzeni.",
            "Up to 2 s before the hitch the laptop charger was plugged in or unplugged. Windows then switches power settings: processor and GPU power limits, refresh rate, core parking.",
        ),
        Cause::Hdcp(_) => tr(
            "Do 0,5 s przed zacięciem ten program włączył albo zmienił ochronę HDCP - zwykle wideo z zabezpieczeniem (Netflix, Disney+) na drugim monitorze. Łącze z monitorem negocjuje się wtedy od nowa. Zatrzymaj takie wideo na czas gry.",
            "Up to 0.5 s before the hitch this program turned on or changed HDCP protection - usually protected video (Netflix, Disney+) on a second monitor. The link to the monitor renegotiates. Pause such video while playing.",
        ),
        Cause::SecureBoot => tr(
            "Do 30 s przed zacięciem uruchomiło się zadanie Windows aktualizujące certyfikaty Secure Boot - zapis zmiennych UEFI potrafi na części płyt zatrzymać komputer. Zadanie powtarza się, dopóki aktualizacja się nie uda; pomaga aktualizacja BIOS-u.",
            "Up to 30 s before the hitch the Windows task that updates Secure Boot certificates started - writing UEFI variables can freeze the computer on some boards. The task repeats until the update succeeds; a BIOS update helps.",
        ),
        Cause::GpuWake => tr(
            "W trakcie klatki karta graficzna zmieniała stan zasilania przez co najmniej 2 ms (budzenie albo usypianie) - głównie laptopy z dwiema kartami. Pomaga tryb tylko karty graficznej (MUX) albo plan zasilania bez usypiania karty.",
            "During the frame the graphics card changed its power state for at least 2 ms (waking or going to sleep) - mostly laptops with two GPUs. A discrete-GPU-only mode (MUX) or a power plan that does not put the card to sleep helps.",
        ),
        Cause::WifiBtCoex => tr(
            "Przerwa w sieci przy Wi-Fi w paśmie 2,4 GHz i aktywnym urządzeniu Bluetooth - na karcie Wi-Fi z Bluetooth oba dzielą ten sam czas nadawania. Pomaga Wi-Fi 5/6 GHz, kabel albo osobny odbiornik Bluetooth.",
            "A network gap with Wi-Fi on 2.4 GHz and an active Bluetooth device - on a combined Wi-Fi/Bluetooth card both share the same airtime. 5/6 GHz Wi-Fi, a cable or a separate Bluetooth dongle help.",
        ),
        Cause::CcdHop => tr(
            "Główny wątek gry co najmniej 3 razy w tej klatce przeszedł między blokiem rdzeni z największą pamięcią L3 a innym blokiem (Ryzen z dwoma CCD) - po przejściu pamięć podręczna jest zimna. Pomaga przypisanie gry do jednego bloku rdzeni (strona Power plan).",
            "The game's main thread moved at least 3 times in this frame between the core block with the largest L3 cache and another block (Ryzen with two CCDs) - after a move the cache is cold. Assigning the game to one core block (Power plan page) helps.",
        ),
        Cause::SecurityModule(_) => tr(
            "W trakcie klatki gra wczytała moduł zabezpieczeń (ochrona klawiatury albo blokada przechwytywania ekranu z bankowości internetowej). Takie moduły wstrzymują wątki gry; odinstaluj je, gdy nie są potrzebne.",
            "During the frame the game loaded a security module (keyboard protection or screen capture blocking from online banking). Such modules stall the game's threads; uninstall them when not needed.",
        ),
        Cause::Driver(_) => tr(
            "W trakcie długiej klatki procedury DPC/ISR tego sterownika zajęły procesor na co najmniej 2 ms i 20 % czasu klatki. Szczegóły pokaże pomiar na stronie Stutter.",
            "During the long frame this driver's DPC/ISR routines held a processor for at least 2 ms and 20 % of the frame time. A measurement on the Stutter page shows the details.",
        ),
        Cause::Paging => tr(
            "W trakcie długiej klatki system doczytywał z dysku co najmniej 30 stron pamięci - zwykle brakuje pamięci RAM albo gra dopiero wczytuje swoje dane.",
            "During the long frame the system read at least 30 memory pages from disk - usually RAM is short or the game is still loading its data.",
        ),
        Cause::DiskRead => tr(
            "W trakcie długiej klatki gra przeczytała z dysku co najmniej 4 MB - doczytywanie świata lub tekstur. Może pomóc Fast Load albo szybszy dysk.",
            "During the long frame the game read at least 4 MB from disk - streaming the world or textures. Fast Load or a faster drive may help.",
        ),
        Cause::DiskWrite => tr(
            "W trakcie długiej klatki gra zapisała na dysk co najmniej 256 KB - np. automatyczny zapis gry albo własna pamięć podręczna shaderów gry.",
            "During the long frame the game wrote at least 256 KB to disk - for example an autosave or the game's own shader cache.",
        ),
        Cause::Starved(name) if name.is_empty() => tr(
            "W trakcie długiej klatki wątek gry był gotowy do pracy, ale czekał co najmniej 4 ms, aż rdzeń procesora obudzi się z głębokiego stanu uśpienia (stan C). Pomaga plan zasilania bez głębokiego uśpienia rdzeni w czasie gry (TUNE > plan zasilania Tune Center).",
            "During the long frame a game thread was ready to run but waited at least 4 ms for a processor core to wake from a deep sleep state (C-state). A power plan without deep core sleep while playing helps (TUNE > Tune Center power plan).",
        ),
        Cause::Starved(_) => tr(
            "W trakcie długiej klatki wątek gry był gotowy do pracy, ale czekał co najmniej 4 ms (i 20 % klatki) na procesor, bo rdzeń zajmował ten program. Windows pokazuje to w przełączeniach wątków (metoda „ready time” z Windows Performance Toolkit). Zamknij program albo obniż jego priorytet na czas gry.",
            "During the long frame a game thread was ready to run but waited at least 4 ms (and 20 % of the frame) for the processor, because this program held the core. Windows shows this in thread switches (the \"ready time\" method of the Windows Performance Toolkit). Close the program or lower its priority while playing.",
        ),
        Cause::Unknown => tr(
            "W trakcie długiej klatki program nie zobaczył żadnego ze znanych zdarzeń. Zwykle wątek gry czekał wtedy na sprzęt albo jądro Windows (karta, sterownik, zegar), a program nie wie, na co dokładnie.",
            "During the long frame the program saw none of the known events. Usually the game thread was then waiting for hardware or the Windows kernel (card, driver, timer), and the program does not know for what exactly.",
        ),
    }
}

/// Przyczyny w jednym wierszu: "nazwa 12, nazwa 3".
fn causes_text(causes: &[CauseCount]) -> String {
    causes.iter().map(|c| format!("{} {}", cause_name(&c.cause), c.count)).collect::<Vec<_>>().join(", ")
}

/// "Dźwięk: 4 przerwy, 3 razem z zacięciem obrazu".
fn audio_text(a: &crate::fps::AudioGaps) -> String {
    crate::trf!("Przerwy w dźwięku: {}, razem z zacięciem obrazu: {}", "Sound gaps: {}, together with a picture hitch: {}", a.total, a.with_hitch)
}

fn audio_hint() -> &'static str {
    tr(
        "Liczone są tylko przerwy samego urządzenia dźwięku w Windows, nie te, gdy to gra przestała podawać dźwięk. Gdy obraz i dźwięk zacinają się razem, zaciął się cały system (sterownik, procesor, firmware), a nie sama gra. Szukaj wtedy przyczyny na stronie Stutter.",
        "Only gaps of the Windows sound device itself are counted, not those where the game stopped supplying sound. When picture and sound hitch together, the whole system stalled (a driver, the processor, firmware), not just the game. Look for the cause on the Stutter page then.",
    )
}

/// "Zacięcia powtarzają się co 60 s (5 razy)" i wspólna przyczyna, jeśli jest znana.
fn rhythm_text(r: &crate::hitch_rhythm::Rhythm) -> String {
    let period = crate::hitch_rhythm::period_text(r.period_s);
    let mut text = crate::trf!("Zacięcia powtarzają się co {} ({} razy)", "Hitches repeat every {} ({} times)", period, r.count);
    if let Some(cause) = &r.cause {
        text += " - ";
        text += &cause_name(cause);
    }
    text
}

fn rhythm_hint(r: &crate::hitch_rhythm::Rhythm) -> String {
    let mut text = tr(
        "Te zacięcia pojawiają się w równych odstępach, więc uruchamia je jakiś zegar: najczęściej program w tle, który co pewien czas coś sprawdza, zadanie systemu albo regularny zapis samej gry. Zamykaj programy w tle po jednym i mierz ponownie - zacięcia znikną po zamknięciu winnego. Jeśli zostają przy zamkniętych programach, robi to raczej gra.",
        "These hitches come at even intervals, so some timer starts them: usually a background program that checks something every so often, a system task or the game's own regular save. Close background programs one at a time and measure again - the hitches disappear once the right one is closed. If they stay with the programs closed, it is more likely the game.",
    )
    .to_owned();
    if let Some(cause) = &r.cause {
        text += "\n\n";
        text += &crate::trf!("Wspólny ślad co najmniej 3/4 tych zacięć: {}.", "Shared by at least 3/4 of these hitches: {}.", cause_name(cause));
        text += " ";
        text += cause_hint(cause);
    }
    text
}

/// Zacięcia typowe dla silnika gry - dopisek do wyjaśnienia przyczyn.
fn engine_hint(engine: &str) -> Option<String> {
    let note = if engine.starts_with("Unreal") {
        tr(
            "typowe są zacięcia przy pierwszym użyciu shaderów (tworzenie potoków graficznych) i przy doczytywaniu kolejnych części świata; zwykle słabną przy ponownym przejściu tej samej sceny.",
            "hitches are typical on the first use of shaders (pipeline creation) and while streaming in further parts of the world; they usually fade when the same scene is played again.",
        )
    } else if engine.starts_with("Unity") {
        tr(
            "krótkie zacięcia bez przyczyny w systemie to często odśmiecanie pamięci silnika (garbage collector) albo wczytywanie zasobów sceny.",
            "short hitches with no cause in the system are often the engine's garbage collector or scene assets being loaded.",
        )
    } else if engine.is_empty() {
        return None;
    } else {
        tr(
            "zacięcia bez przyczyny w systemie pochodzą zwykle z samej gry (wczytywanie zasobów, kompilacja shaderów silnika).",
            "hitches with no cause in the system usually come from the game itself (loading assets, the engine compiling shaders).",
        )
    };
    Some(crate::trf!("Silnik gry: {engine} - {note}", "Game engine: {engine} - {note}"))
}

/// Wpisy dziennika Windows w jednym wierszu: "disk 153 ×2, WHEA-Logger 17".
fn log_text(log: &[LogNote]) -> String {
    log.iter().map(|n| if n.count > 1 { format!("{} ×{}", n.label, n.count) } else { n.label.clone() }).collect::<Vec<_>>().join(", ")
}

/// Podpowiedź do wpisów dziennika: źródła ze szczegółem pierwszego wpisu.
fn log_hint(log: &[LogNote]) -> String {
    let mut text: Vec<String> =
        log.iter().map(|n| if n.detail.is_empty() { format!("{} ×{}", n.label, n.count) } else { format!("{} ×{}: {}", n.label, n.count, n.detail) }).collect();
    text.push(
        tr(
            "Ostrzeżenia i błędy zapisane przez Windows w trakcie pomiaru (dzienniki System i Aplikacja): błędy sprzętowe WHEA, sterowniki karty graficznej, dyski i system plików, brak pamięci, awarie i zawieszenia programów. Szczegóły pokaże Podgląd zdarzeń Windows.",
            "Warnings and errors logged by Windows during the measurement (System and Application logs): WHEA hardware errors, graphics drivers, drives and the file system, low memory, program crashes and hangs. Windows Event Viewer shows the details.",
        )
        .to_owned(),
    );
    text.join("\n\n")
}

/// Kompilacje shaderów w pomiarze; `before` - z poprzedniego pomiaru tej gry
/// (po rozgrzaniu pamięci shaderów kompilacji powinno być mniej).
pub(crate) fn compiles_text(c: &crate::fps::Compiles, before: Option<&crate::fps::Compiles>) -> String {
    let mut t = crate::trf!(
        "kompilacje shaderów: {} (łącznie {:.0} ms, najdłuższa {:.0} ms)",
        "shader compiles: {} ({:.0} ms total, longest {:.0} ms)",
        c.count,
        c.total_ms,
        c.longest_ms
    );
    if c.cache_misses > 0 {
        t += &crate::trf!(", spoza pamięci podręcznej: {}", ", cache misses: {}", c.cache_misses);
    }
    if let Some(b) = before {
        t += &crate::trf!(" - poprzednio {}", " - previously {}", b.count);
    }
    t
}

/// Pamięć w trakcie pomiaru: "wolny RAM min. 3,2 GB, pamięć wirtualna do 81 %".
fn memory_text(m: &MemoryPeak) -> String {
    let gb = m.min_free_mb as f32 / 1024.0;
    crate::trf!("wolny RAM min. {gb:.1} GB, pamięć wirtualna do {} %", "free RAM min. {gb:.1} GB, virtual memory up to {} %", m.max_commit_pct)
}

/// Nazwy produktów bez powtórzeń, w kolejności z listy.
fn products<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let mut out: Vec<&str> = Vec::new();
    for n in names {
        if !out.contains(&n) {
            out.push(n);
        }
    }
    out.join(", ")
}

/// Nakładki w grze: "Steam Overlay, NVIDIA Capture".
fn hooks_text(hooks: &[Hook]) -> String {
    products(hooks.iter().map(|h| h.product.as_str()))
}

fn hooks_hint(hooks: &[Hook], fossilize: bool) -> String {
    let mut text: Vec<String> = hooks.iter().map(|h| format!("{}: {}", h.product, h.file)).collect();
    if !hooks.is_empty() {
        text.push(
            tr(
                "Te biblioteki nakładek i przechwytywania obrazu wczytały się do gry - często także wtedy, gdy nakładka jest wyłączona w ustawieniach programu. Siedzą na drodze każdej klatki i mogą dodawać zacięcia i opóźnienie. Jeśli z nich nie korzystasz, zamknij program, do którego należą, albo wyłącz w nim nakładkę i nagrywanie w tle, i porównaj 1% low w kolejnym pomiarze.",
                "These overlay and capture libraries were loaded into the game - often even when the overlay is turned off in the program's settings. They sit in the path of every frame and can add hitches and latency. If you don't use them, close the program they belong to or turn off its overlay and background recording, then compare the 1% low in the next run.",
            )
            .to_owned(),
        );
    }
    if fossilize {
        text.push(
            tr(
                "Steam Fossilize: w tym uruchomieniu Steam kazał warstwie Vulkan zapisywać użycie potoków w każdej klatce (STEAM_FOSSILIZE_PIPELINE_USE_DUMP_PATH), co dodaje pracy procesora do każdej klatki i obniża 1% low. Steam decyduje o tym przy każdym uruchomieniu gry; pomaga wyłączenie w Steam „Wstępne buforowanie shaderów” (Ustawienia > Pobieranie) albo ponowne uruchomienie gry.",
                "Steam Fossilize: in this launch Steam told its Vulkan layer to record pipeline use in every frame (STEAM_FOSSILIZE_PIPELINE_USE_DUMP_PATH), which adds processor work to every frame and lowers the 1% low. Steam decides this at every game launch; turning off \"Shader Pre-Caching\" in Steam (Settings > Downloads) or restarting the game helps.",
            )
            .to_owned(),
        );
    }
    text.join("\n\n")
}

/// Programy w tle: "Corsair iCUE, HWiNFO".
fn background_text(apps: &[BackgroundApp]) -> String {
    products(apps.iter().map(|a| a.product.as_str()))
}

/// Programy w tle pogrupowane z wyjaśnieniem każdego rodzaju.
fn background_hint(apps: &[BackgroundApp]) -> String {
    let mut groups: Vec<crate::hitch_apps::Group> = apps.iter().map(|a| a.group).collect();
    groups.sort();
    groups.dedup();
    let mut text: Vec<String> = groups
        .iter()
        .map(|g| format!("{} - {}: {}", g.label(), products(apps.iter().filter(|a| a.group == *g).map(|a| a.product.as_str())), g.hint()))
        .collect();
    text.push(
        tr(
            "Programy znane z powodowania zacięć, które działały w trakcie pomiaru. Zacięcie jest przypisane takiemu programowi tylko wtedy, gdy w czasie klatki pracował (co najmniej 5 % rdzenia), a nic innego w systemie go nie tłumaczy.",
            "Programs known to cause hitches that were running during the measurement. A hitch is put down to such a program only when it was working at the time of the frame (at least 5 % of a core) and nothing else in the system explains it.",
        )
        .to_owned(),
    );
    text.join("\n\n")
}

/// Wiersz o tym, co wczytała gra i co działało w tle (pusty tekst - nic).
fn extras_text(hooks: &[Hook], hidden: bool, fossilize: bool, unsigned: &[String], background: &[BackgroundApp]) -> String {
    let mut parts = Vec::new();
    if !hooks.is_empty() {
        parts.push(crate::trf!("nakładki w grze: {}", "overlays in the game: {}", hooks_text(hooks)));
    } else if hidden {
        parts.push(tr("gra ukrywa listę bibliotek (anty-cheat)", "the game hides its library list (anti-cheat)").to_owned());
    }
    if fossilize {
        parts.push(tr("Steam Fossilize w każdej klatce", "Steam Fossilize in every frame").to_owned());
    }
    if !unsigned.is_empty() {
        let names: Vec<&str> = unsigned.iter().map(|p| p.rsplit(['\\', '/']).next().unwrap_or(p)).collect();
        parts.push(crate::trf!("obce biblioteki bez podpisu: {}", "unsigned foreign libraries: {}", names.join(", ")));
    }
    if !background.is_empty() {
        parts.push(crate::trf!("w tle: {}", "in the background: {}", background_text(background)));
    }
    parts.join("  ·  ")
}

fn extras_hint(hooks: &[Hook], hidden: bool, fossilize: bool, unsigned: &[String], background: &[BackgroundApp]) -> String {
    let mut text = Vec::new();
    if !hooks.is_empty() || fossilize {
        text.push(hooks_hint(hooks, fossilize));
    }
    if hidden && hooks.is_empty() {
        text.push(
            tr(
                "Gra nie pozwala odczytać listy wczytanych bibliotek - tak robią gry chronione przez anty-cheat (Easy Anti-Cheat, BattlEye, Vanguard). Nakładek w tej grze nie da się sprawdzić.",
                "The game doesn't allow reading the list of loaded libraries - games protected by anti-cheat (Easy Anti-Cheat, BattlEye, Vanguard) do that. Overlays in this game can't be checked.",
            )
            .to_owned(),
        );
    }
    if !unsigned.is_empty() {
        let mut lines = unsigned.to_vec();
        lines.push(
            tr(
                "Te biblioteki wczytały się do gry spoza jej folderu i spoza Windows, a nie mają ważnego podpisu cyfrowego - nie wiadomo, kto je wydał. Zwykle to mody, wtyczki nagrywania albo programy wstrzykujące się do gier; rzadziej szkodliwe oprogramowanie. Sprawdź folder każdej z nich: jeśli nie wiesz, skąd jest, zamknij program, do którego należy, albo przeskanuj ją antywirusem.",
                "These libraries were loaded into the game from outside its folder and outside Windows, and they have no valid digital signature - it is unknown who published them. Usually they are mods, recording plug-ins or programs that inject into games; less often malware. Check each one's folder: if you don't know where it comes from, close the program it belongs to or scan it with an antivirus.",
            )
            .to_owned(),
        );
        text.push(lines.join("\n"));
    }
    if !background.is_empty() {
        text.push(background_hint(background));
    }
    text.join("\n\n")
}

/// Podpowiedź z wyjaśnieniem każdej przyczyny z listy; `engine` - silnik gry.
fn causes_hint(causes: &[CauseCount], engine: &str) -> String {
    let mut text: Vec<String> = causes.iter().map(|c| format!("{} ({}): {}", cause_name(&c.cause), c.count, cause_hint(&c.cause))).collect();
    if causes.iter().any(|c| matches!(c.cause, Cause::Background(_))) {
        text.push(
            tr(
                "Program w tle: zacięcie przypisane programowi znanemu z powodowania zacięć, który pracował w czasie klatki (co najmniej 5 % rdzenia), gdy nic innego w systemie go nie tłumaczy.",
                "Background program: the hitch is put down to a program known to cause hitches that was working at the time of the frame (at least 5 % of a core), when nothing else in the system explains it.",
            )
            .to_owned(),
        );
    }
    text.extend(engine_hint(engine));
    text.push(
        tr(
            "To przyczyny prawdopodobne: program sprawdza, co działo się w systemie w chwili zacięcia, i niczego w grze nie zmienia.",
            "These are likely causes: the program checks what happened in the system at the moment of the hitch and changes nothing in the game.",
        )
        .to_owned(),
    );
    text.join("\n\n")
}

/// Kafelek z jedną liczbą.
fn tile(ui: &mut egui::Ui, title: &str, value: String, color: egui::Color32, hover: &str) {
    theme::card(8, 10)
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_min_width(120.0);
                ui.label(RichText::new(title).size(12.0).color(theme::muted()));
                ui.label(RichText::new(value).size(22.0).strong().color(color));
            });
        })
        .response
        .on_hover_text(hover);
}

/// Górna granica osi wykresu: najdłuższa klatka, ale nie mniej niż 20 ms i
/// nie więcej niż 100 ms - dłuższe zacięcia sięgają samej góry.
fn graph_top(graph: &Graph) -> f32 {
    graph.columns.iter().map(|c| c.ms).fold(0.0f32, f32::max).clamp(20.0, 100.0)
}

/// Wykres czasu klatek: jeden słupek to najdłuższa klatka w odcinku czasu,
/// zacięcia w kolorze ostrzeżenia, przerwy (ładowanie) wyszarzone.
fn graph_view(ui: &mut egui::Ui, graph: &Graph) {
    use egui::{pos2, vec2, Align2, CornerRadius, FontId, Rect, Sense, Stroke};
    let n = graph.columns.len();
    if n == 0 {
        return;
    }
    let size = vec2(ui.available_width().clamp(300.0, 1100.0), 130.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(4), theme::well());
    p.rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.0_f32, theme::card_edge().gamma_multiply(0.6)), egui::StrokeKind::Inside);
    let top = graph_top(graph);
    // Pole słupków: margines na opisy osi po lewej i na dole.
    let plot = Rect::from_min_max(pos2(rect.left() + 46.0, rect.top() + 8.0), pos2(rect.right() - 8.0, rect.bottom() - 18.0));
    let font = FontId::proportional(11.0);
    for (share, label) in [(1.0f32, format!("{top:.0} ms")), (0.5, format!("{:.0} ms", top / 2.0))] {
        let y = plot.bottom() - plot.height() * share;
        p.line_segment([pos2(plot.left(), y), pos2(plot.right(), y)], Stroke::new(1.0_f32, theme::track()));
        p.text(pos2(plot.left() - 6.0, y), Align2::RIGHT_CENTER, label, font.clone(), theme::muted());
    }
    p.text(pos2(plot.left(), rect.bottom() - 9.0), Align2::LEFT_CENTER, "0:00", font.clone(), theme::muted());
    p.text(pos2(plot.right(), rect.bottom() - 9.0), Align2::RIGHT_CENTER, duration(graph.secs), font.clone(), theme::muted());

    let step = plot.width() / n as f32;
    for (i, c) in graph.columns.iter().enumerate() {
        let x = plot.left() + step * i as f32;
        if c.gap && c.ms == 0.0 {
            p.rect_filled(Rect::from_min_max(pos2(x, plot.top()), pos2(x + step, plot.bottom())), 0, theme::track().gamma_multiply(0.5));
            continue;
        }
        if c.ms <= 0.0 {
            continue;
        }
        let height = (plot.height() * (c.ms / top).min(1.0)).max(1.0);
        // Zacięcie ma co najmniej 2 piksele szerokości, żeby nie znikało.
        let (color, width) = if c.hitch { (theme::warn(), step.max(2.0)) } else { (theme::accent(), step.max(1.0)) };
        p.rect_filled(Rect::from_min_max(pos2(x, plot.bottom() - height), pos2(x + width, plot.bottom())), 0, color);
    }

    // Podpowiedź: chwila pomiaru i najdłuższa klatka w odcinku pod kursorem.
    if let Some(pos) = response.hover_pos().filter(|pos| plot.contains(*pos)) {
        let i = (((pos.x - plot.left()) / step) as usize).min(n - 1);
        let c = graph.columns[i];
        let at = duration(graph.secs * i as f32 / n as f32);
        let text = if c.ms > 0.0 {
            let kind = if c.hitch { tr("zacięcie", "hitch") } else { tr("najdłuższa klatka", "longest frame") };
            format!("{at}  {kind}: {:.1} ms", c.ms)
        } else if c.gap {
            format!("{at}  {}", tr("przerwa (ładowanie albo inne okno)", "pause (loading or another window)"))
        } else {
            at
        };
        p.line_segment([pos2(pos.x, plot.top()), pos2(pos.x, plot.bottom())], Stroke::new(1.0_f32, theme::muted()));
        response.on_hover_text_at_pointer(text);
    }
}

/// Poprzedni pomiar tej samej gry (starszy wpis na liście).
fn previous<'a>(runs: &'a [Run], index: usize) -> Option<&'a Run> {
    runs[index + 1..].iter().find(|r| r.game == runs[index].game)
}

impl Meter {
    /// `setup` - opis włączonych opcji programu, zapisywany przy pomiarze.
    pub fn ui(&mut self, ui: &mut egui::Ui, elevated: bool, setup: &str) {
        theme::heading(ui, Icon::Bench, "FPS");
        theme::info(
            ui,
            tr(
                "Mierzy klatki gry: średni FPS, 1% low i 0,1% low (średni FPS z najwolniejszego 1 % i 0,1 % klatek - to one decydują o płynności). Kliknij Start, zagraj w tym samym miejscu przez minutę lub dłużej, wróć i kliknij Stop. Zmień jedno ustawienie i zmierz ponownie - historia pokaże różnicę. Pomiar tylko słucha zdarzeń Windows o wyświetlaniu klatek; do gry nic nie jest wstrzykiwane. Mierzona jest uruchomiona gra, a gdy program jej nie rozpozna - program wyświetlający najwięcej klatek.",
                "Measures a game's frames: average FPS, 1% low and 0.1% low (the average FPS of the slowest 1 % and 0.1 % of frames - they decide how smooth it feels). Click Start, play in the same place for a minute or longer, come back and click Stop. Change one setting and measure again - the history shows the difference. The measurement only listens to Windows events about displayed frames; nothing is injected into the game. The running game is measured, and when the program does not recognise it, the program displaying the most frames.",
            ),
        );
        if !elevated {
            ui.label(
                RichText::new(tr(
                    "Pomiar wymaga uprawnień administratora - użyj przycisku \"Uruchom jako administrator\" na dole okna.",
                    "The measurement needs administrator rights - use the \"Run as administrator\" button at the bottom of the window.",
                ))
                .color(theme::warn()),
            );
        }
        let disks = self.slow_disks();
        let slow = crate::disk_latency::line(&disks);
        if !slow.is_empty() {
            ui.label(RichText::new(crate::trf!("Dysk, ostatnia doba: {slow}", "Drive, last 24 hours: {slow}")).size(12.5).color(theme::muted()))
                .on_hover_text(crate::disk_latency::hint(&disks));
        }
        ui.add_space(6.0);
        let running = self.running();
        ui.horizontal(|ui| {
            if theme::primary_button(ui, Some(Icon::Bench), "Start", elevated && !running).clicked() {
                self.start();
            }
            if theme::primary_button(ui, None, "Stop", running).clicked() {
                self.stop(setup);
            }
            if running {
                ui.spinner();
                ui.label(RichText::new(tr("Pomiar trwa - przełącz się do gry.", "Measuring - switch to the game.")).color(theme::accent()));
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
            }
            if let Some(e) = &self.error {
                ui.label(RichText::new(e).color(theme::warn()));
            }
        });
        ui.add_space(8.0);

        if self.running() {
            let live = self.live();
            let s = live.stats;
            let name = if live.name.is_empty() { tr("czekam na klatki...", "waiting for frames...").to_owned() } else { live.name.clone() };
            ui.label(RichText::new(crate::trf!("Mierzony program: {name}", "Measured program: {name}")).strong());
            // Silnik gry i pamięć - tło do oceny przyczyn zacięć.
            let mut facts = Vec::new();
            if !live.engine.is_empty() {
                facts.push(crate::trf!("silnik: {}", "engine: {}", live.engine));
            }
            facts.extend(live.memory.as_ref().map(memory_text));
            facts.extend(live.compiles.as_ref().map(|c| compiles_text(c, None)));
            if !facts.is_empty() {
                ui.label(RichText::new(facts.join("  ·  ")).size(12.0).color(theme::muted())).on_hover_text(tr(
                    "Silnik gry rozpoznany po plikach w jej folderze. Pamięć: najmniej wolnego RAM i największe zajęcie pamięci wirtualnej (RAM + plik stronicowania) od startu pomiaru.",
                    "The game engine is recognised from the files in the game's folder. Memory: the least free RAM and the highest virtual memory use (RAM + page file) since the measurement started.",
                ));
            }
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                tile(ui, tr("FPS teraz", "FPS now"), fps(live.fps), theme::accent(), tr("Średnia z ostatniej sekundy.", "Average of the last second."));
                tile(ui, tr("Średni FPS", "Average FPS"), fps(s.avg), theme::text(), tr("Średnia z całego pomiaru.", "Average of the whole measurement."));
                tile(ui, "1% low", fps(s.low1), theme::ok(), tr("Średni FPS z najwolniejszego 1 % klatek.", "Average FPS of the slowest 1 % of frames."));
                tile(ui, "0.1% low", fps(s.low01), theme::ok(), tr("Średni FPS z najwolniejszego 0,1 % klatek.", "Average FPS of the slowest 0.1 % of frames."));
                tile(
                    ui,
                    tr("Zacięcia", "Hitches"),
                    s.hitches.to_string(),
                    if s.hitches > 0 { theme::warn() } else { theme::text() },
                    tr(
                        "Klatki co najmniej 3 razy dłuższe niż typowa klatka gry (i o co najmniej 8 ms), a zawsze te od 50 ms. Przy 280 klatkach/s to ok. 12 ms, przy 144 - ok. 21 ms. Pomiary sprzed tej zmiany liczyły tylko klatki od 50 ms.",
                        "Frames at least 3 times longer than the game's typical frame (and by at least 8 ms), and always those from 50 ms. At 280 fps that is about 12 ms, at 144 about 21 ms. Runs saved before this change counted only frames from 50 ms.",
                    ),
                );
                tile(ui, tr("Płynność", "Smoothness"), jitter_text(s.jitter_ms), theme::text(), jitter_hint());
                if let Some(l) = live.latency.as_ref() {
                    tile(ui, tr("Opóźnienie", "Latency"), latency_text(l), theme::text(), &latency_hint(l));
                }
                if let Some((l, v)) = live.latency.as_ref().and_then(|l| l.input_to_display.map(|v| (l, v))) {
                    tile(ui, tr("Mysz → ekran", "Mouse → screen"), format!("{v:.1} ms"), theme::text(), &input_hint(l));
                }
                tile(ui, tr("Czas", "Time"), duration(live.secs), theme::text(), tr("Czas od kliknięcia Start.", "Time since Start was clicked."));
            });
            if let Some(l) = live.limits.as_ref() {
                ui.add_space(4.0);
                ui.label(RichText::new(crate::trf!("Co ogranicza FPS: {}", "What limits FPS: {}", l.text())).size(12.5)).on_hover_text(crate::frame_flow::Limits::hint());
            }
            if live.indirect > 0 {
                ui.label(RichText::new(crate::trf!("Aktywny monitor pośredni ({}): DisplayLink albo ekran wirtualny", "Active indirect display ({}): DisplayLink or a virtual display", live.indirect)).size(12.5).color(theme::warn())).on_hover_text(tr(
                    "Windows ma podłączony monitor pośredni - przez USB (DisplayLink) albo wirtualny (Parsec, Sunshine, spacedesk). Jego obraz robi oprogramowanie, co wymusza składanie obrazu przez pulpit i kopie klatek; użytkownicy zgłaszają spadki FPS, które znikają po odłączeniu. Odłącz go na czas gry.",
                    "Windows has an indirect display connected - over USB (DisplayLink) or virtual (Parsec, Sunshine, spacedesk). Software produces its picture, which forces desktop composition and frame copies; users report FPS drops that go away when it is unplugged. Disconnect it while playing.",
                ));
            }
            if live.ecoqos {
                ui.label(RichText::new(tr("Windows ogranicza grę (tryb wydajności / EcoQoS)", "Windows throttles the game (efficiency mode / EcoQoS)")).size(12.5).color(theme::warn())).on_hover_text(tr(
                    "Windows włączył dla procesu gry tryb wydajności (EcoQoS): procesor i karta traktują ją jak program w tle. Zwykle robi to Menedżer zadań („Tryb wydajności”) albo program do zarządzania procesami. Wyłącz go dla gry.",
                    "Windows put the game process in efficiency mode (EcoQoS): the processor and GPU treat it like a background program. Task Manager (\"Efficiency mode\") or a process manager usually does this. Turn it off for the game.",
                ));
            }
            for issue in &live.driver_issues {
                ui.label(RichText::new(crate::trf!("Znany błąd sterownika: {issue}", "Known driver issue: {issue}")).size(12.5).color(theme::warn())).on_hover_text(tr(
                    "Ta wersja sterownika karty ma w notatkach do wydania opisany błąd powodujący zacięcia w podanych warunkach. Jeśli te warunki Cię dotyczą, zainstaluj nowszy sterownik.",
                    "This graphics driver version has a stutter bug listed in its release notes under the stated conditions. If they apply to you, install a newer driver.",
                ));
            }
            if !live.bypass.is_empty() {
                ui.label(RichText::new(crate::trf!("Filtr dysku blokuje grze szybki odczyt (BypassIO): {}", "A disk filter blocks fast reads for the game (BypassIO): {}", live.bypass.join(", "))).size(12.5).color(theme::warn())).on_hover_text(tr(
                    "Windows zgłosił, że ten sterownik filtra (zwykle antywirus, szyfrowanie albo Intel RST) nie pozwolił grze czytać z pominięciem filtrów (BypassIO). Gry z DirectStorage czytają wtedy wolniej i bardziej obciążają procesor. Sprawdź stan poleceniem fsutil bypassIo state C:\\ i rozważ wykluczenie folderu gry w antywirusie.",
                    "Windows reported that this filter driver (usually an antivirus, encryption or Intel RST) did not let the game read past the filters (BypassIO). DirectStorage games then read more slowly and use more CPU. Check with fsutil bypassIo state C:\\ and consider excluding the game folder in the antivirus.",
                ));
            }
            if live.hybrid.is_some() {
                ui.label(RichText::new(tr("Obraz gry jest kopiowany z karty graficznej do karty zintegrowanej", "The game's picture is copied from the graphics card to the integrated GPU")).size(12.5).color(theme::warn())).on_hover_text(tr(
                    "Windows zgłosił tryb hybrydowy obrazu: gra liczy na jednej karcie, a ekran jest podłączony do drugiej (laptop bez przełącznika MUX albo monitor w złączu płyty głównej). Każda klatka jest kopiowana - to kilka procent FPS mniej i dodatkowe opóźnienie. Pomaga przełącznik MUX / Advanced Optimus (tryb tylko karty graficznej) albo monitor podłączony do złącza karty. Widoczne, gdy gra uruchomiła się po starcie pomiaru.",
                    "Windows reported hybrid presentation: the game renders on one GPU while the screen is connected to the other (a laptop without a MUX switch, or a monitor in the motherboard port). Every frame is copied - a few percent fewer FPS and extra latency. A MUX switch / Advanced Optimus (discrete GPU only mode) or connecting the monitor to the graphics card helps. Shown when the game started after the measurement did.",
                ));
            }
            if let Some(l) = live.latency.as_ref() {
                let frame_ms = l.rendered_fps.filter(|r| *r > 0.0).map(|r| 1000.0 / r).unwrap_or(if s.avg > 0.0 { 1000.0 / s.avg } else { 0.0 });
                if let Some((text, hint)) = l.rendered_fps.and_then(|r| generated_text(r, s.avg, l.rendered_low1)) {
                    ui.label(RichText::new(text).size(12.5).color(theme::muted())).on_hover_text(hint);
                }
                if let Some((text, hint)) = queue_advice(l, frame_ms, live.limits.as_ref().map(|x| x.gpu)) {
                    ui.label(RichText::new(text).size(12.5).color(theme::warn())).on_hover_text(hint);
                }
                if let Some((text, warn, hint)) = l.vrr.as_ref().and_then(vrr_text) {
                    ui.label(RichText::new(text).size(12.5).color(if warn { theme::warn() } else { theme::muted() })).on_hover_text(hint);
                }
            }
            if let Some(v) = live.on_cores {
                let (text, hint) = cores_text(v);
                ui.label(RichText::new(text).size(12.5).color(if v < 0.8 { theme::warn() } else { theme::muted() })).on_hover_text(hint);
            }
            if let Some(j) = live.latency.as_ref().and_then(|l| l.judder) {
                ui.label(RichText::new(crate::trf!("Ruch na ekranie: {}", "Motion on screen: {}", j.text())).size(12.5).color(theme::muted())).on_hover_text(j.hint());
            }
            if !live.causes.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new(crate::trf!("Przyczyny zacięć: {}", "Hitch causes: {}", causes_text(&live.causes))).color(theme::warn()))
                    .on_hover_text(causes_hint(&live.causes, &live.engine));
            }
            if let Some(r) = live.rhythm.as_ref() {
                ui.label(RichText::new(rhythm_text(r)).color(theme::warn())).on_hover_text(rhythm_hint(r));
            }
            if let Some(a) = live.audio {
                ui.label(RichText::new(audio_text(&a)).size(12.5).color(if a.with_hitch > 0 { theme::warn() } else { theme::muted() })).on_hover_text(audio_hint());
            }
            if let Some(n) = live.net.as_ref().filter(|n| !n.text().is_empty()) {
                let color = if n.bad() { theme::warn() } else { theme::muted() };
                ui.label(RichText::new(crate::trf!("Sieć: {}", "Network: {}", n.text())).size(12.5).color(color)).on_hover_text(n.hint());
            }
            if let Some(d) = live.diag.as_ref() {
                let text = crate::stutter::line(d);
                if !text.is_empty() {
                    ui.label(RichText::new(crate::trf!("Diagnostyka: {text}", "Diagnostics: {text}")).size(12.5).color(theme::muted()))
                        .on_hover_text(crate::stutter::hint(d));
                }
            }
            if let Some(m) = live.display.filter(|m| m.total() > 0) {
                let color = if display_warn(&m) { theme::warn() } else { theme::muted() };
                ui.label(RichText::new(crate::trf!("Obraz: {}", "Picture: {}", display_text(&m))).size(12.5).color(color))
                    .on_hover_text(display_hint(&m));
            }
            let extras = extras_text(&live.hooks, live.hooks_hidden, live.fossilize, &live.unsigned, &live.background);
            if !extras.is_empty() {
                let color = if live.hooks.is_empty() && !live.fossilize && live.unsigned.is_empty() { theme::muted() } else { theme::warn() };
                ui.label(RichText::new(extras).size(12.5).color(color))
                    .on_hover_text(extras_hint(&live.hooks, live.hooks_hidden, live.fossilize, &live.unsigned, &live.background));
            }
            if !live.log.is_empty() {
                ui.label(RichText::new(crate::trf!("Dziennik Windows: {}", "Windows log: {}", log_text(&live.log))).color(theme::warn()))
                    .on_hover_text(log_hint(&live.log));
            }
            ui.add_space(6.0);
            graph_view(ui, &live.graph);
            ui.add_space(10.0);
        } else if !self.last_graph().columns.is_empty() {
            // Po zatrzymaniu: wykres zakończonego pomiaru, do następnego Start.
            let (name, graph) = (self.last_name().to_owned(), self.last_graph().clone());
            ui.label(RichText::new(crate::trf!("Czas klatek ostatniego pomiaru: {name}", "Frame times of the last measurement: {name}")).strong())
                .on_hover_text(tr(
                    "Jeden słupek to najdłuższa klatka w danym odcinku pomiaru. Zacięcia są wyróżnione kolorem, przerwy (ładowanie, inne okno) wyszarzone. Wykres znika po zamknięciu programu - w historii zostają liczby.",
                    "One bar is the longest frame in that part of the measurement. Hitches are highlighted, pauses (loading, another window) are greyed out. The chart is gone when the program closes - the history keeps the numbers.",
                ));
            ui.add_space(4.0);
            graph_view(ui, &graph);
            ui.add_space(10.0);
        }

        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("Historia pomiarów", "Measurement history")).strong().color(theme::accent()));
            if !self.history.runs.is_empty() && ui.small_button(tr("Wyczyść", "Clear")).clicked() {
                self.history.runs.clear();
                self.history.save();
            }
        });
        if self.history.runs.is_empty() {
            ui.label(RichText::new(tr("Brak pomiarów.", "No measurements yet.")).color(theme::muted()));
            return;
        }
        // Ostatni pomiar: karta na granicy bez Reflex - podpowiedź limitu FPS.
        if let Some(r) = self.history.runs.first() {
            let reflex = r.latency.as_ref().is_some_and(|l| l.reflex);
            if let (Some(cap), Some(load)) = (crate::fps::cap_advice(r.gpu_load, reflex, r.stats.avg), r.gpu_load) {
                ui.label(
                    RichText::new(crate::trf!(
                        "Ostatni pomiar ({}): karta pracowała średnio na {load:.0} %, a gra nie używa NVIDIA Reflex. Przy karcie obciążonej w pełni klatki czekają w kolejce i opóźnienie rośnie. Włącz Reflex w grze, jeśli go ma, albo ustaw limit ok. {cap} FPS (NVIDIA > Ustawienia 3D albo w grze) i porównaj opóźnienie w kolejnym pomiarze.",
                        "Last measurement ({}): the card ran at {load:.0} % on average and the game does not use NVIDIA Reflex. With the card fully loaded frames wait in a queue and latency rises. Turn on Reflex in the game if it has it, or set a limit of about {cap} FPS (NVIDIA > 3D settings or in the game) and compare latency in the next measurement.",
                        r.game
                    ))
                    .size(12.5)
                    .color(theme::warn()),
                );
                ui.add_space(4.0);
            }
        }
        let mut remove: Option<usize> = None;
        egui::ScrollArea::both().id_salt("fps_history").auto_shrink([false, false]).show(ui, |ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            egui::Grid::new("fps_runs").striped(true).num_columns(18).spacing([18.0, 6.0]).show(ui, |ui| {
                for title in [
                    tr("Data", "Date"),
                    tr("Gra", "Game"),
                    tr("Czas", "Time"),
                    tr("Średni", "Average"),
                    "1% low",
                    tr("Zmiana 1% low", "1% low change"),
                    "0.1% low",
                    "Min",
                    tr("Zacięcia", "Hitches"),
                    tr("Płynność", "Smoothness"),
                    tr("Opóźnienie", "Latency"),
                    tr("Co ogranicza FPS", "FPS limited by"),
                    tr("Przyczyny zacięć", "Hitch causes"),
                    tr("Dziennik Windows", "Windows log"),
                    tr("Obraz", "Picture"),
                    tr("Nakładki i programy w tle", "Overlays and background programs"),
                    tr("Ustawienia", "Setup"),
                    "",
                ] {
                    ui.label(RichText::new(title).strong().color(theme::accent()));
                }
                ui.end_row();
                let runs = &self.history.runs;
                for (i, r) in runs.iter().enumerate() {
                    ui.label(&r.when);
                    let mut about = vec![r.exe.clone()];
                    if !r.engine.is_empty() {
                        about.push(crate::trf!("silnik: {}", "engine: {}", r.engine));
                    }
                    about.extend(r.memory.as_ref().map(memory_text));
                    about.extend(r.compiles.as_ref().map(|c| compiles_text(c, previous(runs, i).and_then(|p| p.compiles.as_ref()))));
                    ui.label(RichText::new(&r.game).strong()).on_hover_text(about.join("\n"));
                    ui.label(duration(r.secs));
                    ui.label(fps(r.stats.avg));
                    ui.label(RichText::new(fps(r.stats.low1)).strong());
                    // Różnica 1% low wobec poprzedniego pomiaru tej samej gry.
                    match previous(runs, i).filter(|p| p.stats.low1 > 0.0) {
                        Some(p) => {
                            let pct = (r.stats.low1 / p.stats.low1 - 1.0) * 100.0;
                            let color = if pct >= 2.0 {
                                theme::ok()
                            } else if pct <= -2.0 {
                                theme::warn()
                            } else {
                                theme::muted()
                            };
                            ui.label(RichText::new(format!("{pct:+.1} %")).color(color)).on_hover_text(crate::trf!(
                                "Wobec pomiaru z {} ({} FPS). Różnice do około 2 % mieszczą się w rozrzucie między przebiegami.",
                                "Against the run from {} ({} FPS). Differences up to about 2 % are within run-to-run variation.",
                                p.when,
                                fps(p.stats.low1)
                            ));
                        }
                        None => {
                            ui.label(RichText::new("-").color(theme::muted()));
                        }
                    }
                    ui.label(fps(r.stats.low01));
                    ui.label(fps(r.stats.min));
                    ui.label(r.stats.hitches.to_string());
                    // Płynność i jej zmiana wobec poprzedniego pomiaru tej gry
                    // (mniej = lepiej); pomiary sprzed tej miary mają 0.
                    if r.stats.jitter_ms > 0.0 {
                        let before = previous(runs, i).map(|p| p.stats.jitter_ms).filter(|j| *j > 0.0);
                        let (text, color) = match before {
                            Some(b) => {
                                let pct = (r.stats.jitter_ms / b - 1.0) * 100.0;
                                let color = if pct <= -5.0 {
                                    theme::ok()
                                } else if pct >= 5.0 {
                                    theme::warn()
                                } else {
                                    theme::text()
                                };
                                (format!("{} ({pct:+.0} %)", jitter_text(r.stats.jitter_ms)), color)
                            }
                            None => (jitter_text(r.stats.jitter_ms), theme::text()),
                        };
                        let judder = r.latency.as_ref().and_then(|l| l.judder);
                        let hint = judder.map_or(jitter_hint().to_owned(), |j| format!("{}\n\n{}\n{}", jitter_hint(), j.text(), j.hint()));
                        ui.label(RichText::new(text).color(color)).on_hover_text(hint);
                    } else {
                        ui.label(RichText::new("-").color(theme::muted()));
                    }
                    // Opóźnienie i jego zmiana wobec poprzedniego pomiaru tej gry tą
                    // samą miarą (mniej = lepiej).
                    match r.latency.as_ref().and_then(|l| latency_value(l).map(|v| (l, v))) {
                        Some((l, (value, pc))) => {
                            let before = previous(runs, i).and_then(|p| p.latency.as_ref()).and_then(latency_value).filter(|(_, b_pc)| *b_pc == pc);
                            let (text, color) = match before {
                                Some((b, _)) if b > 0.0 => {
                                    let pct = (value / b - 1.0) * 100.0;
                                    let color = if pct <= -5.0 {
                                        theme::ok()
                                    } else if pct >= 5.0 {
                                        theme::warn()
                                    } else {
                                        theme::text()
                                    };
                                    (format!("{} ({pct:+.0} %)", latency_text(l)), color)
                                }
                                _ => (latency_text(l), theme::text()),
                            };
                            ui.label(RichText::new(text).size(12.0).color(color)).on_hover_text(latency_hint(l));
                        }
                        None => {
                            ui.label(RichText::new("-").color(theme::muted()));
                        }
                    }
                    match r.limits.as_ref() {
                        Some(l) => {
                            let cores = r.on_cores.map(|v| format!("{}\n\n", cores_text(v).0)).unwrap_or_default();
                            ui.label(RichText::new(l.text()).size(12.0)).on_hover_text(format!("{cores}{}", crate::frame_flow::Limits::hint()))
                        }
                        None => ui.label(RichText::new("-").color(theme::muted())),
                    };
                    let net = r.net.filter(|n| n.bad());
                    if r.causes.is_empty() {
                        match net {
                            Some(n) => ui.label(RichText::new(n.text()).size(12.0)).on_hover_text(n.hint()),
                            None => ui.label(RichText::new("-").color(theme::muted())),
                        };
                    } else {
                        let (mut text, mut hint) = (causes_text(&r.causes), causes_hint(&r.causes, &r.engine));
                        if let Some(rhythm) = r.rhythm.as_ref() {
                            let period = crate::hitch_rhythm::period_text(rhythm.period_s);
                            text = crate::trf!("co {period}: {}, razem: {text}", "every {period}: {}, all: {text}", rhythm.count);
                            hint = format!("{}. {}\n\n{hint}", rhythm_text(rhythm), rhythm_hint(rhythm));
                        }
                        if let Some(a) = r.audio.filter(|a| a.with_hitch > 0) {
                            text = format!("{text}; {}", audio_text(&a));
                            hint = format!("{hint}\n\n{}", audio_hint());
                        }
                        if let Some(n) = net {
                            text = format!("{text}; {}", n.text());
                            hint = format!("{hint}\n\n{}", n.hint());
                        }
                        ui.label(RichText::new(text).size(12.0)).on_hover_text(hint);
                    }
                    if r.log.is_empty() {
                        ui.label(RichText::new("-").color(theme::muted()));
                    } else {
                        ui.label(RichText::new(log_text(&r.log)).size(12.0)).on_hover_text(log_hint(&r.log));
                    }
                    match r.display.filter(|m| m.total() > 0) {
                        Some(m) => {
                            let (mode, pct) = m.shares()[0];
                            let text = RichText::new(format!("{} {pct:.0} %", mode_name(mode))).size(12.0);
                            ui.label(if display_warn(&m) { text.color(theme::warn()) } else { text }).on_hover_text(format!("{}\n\n{}", display_text(&m), display_hint(&m)));
                        }
                        None => {
                            ui.label(RichText::new("-").color(theme::muted()));
                        }
                    }
                    let extras = extras_text(&r.hooks, r.hooks_hidden, r.fossilize, &r.unsigned, &r.background);
                    if extras.is_empty() {
                        ui.label(RichText::new("-").color(theme::muted()));
                    } else {
                        ui.label(RichText::new(extras).size(12.0))
                            .on_hover_text(extras_hint(&r.hooks, r.hooks_hidden, r.fossilize, &r.unsigned, &r.background));
                    }
                    ui.label(RichText::new(&r.setup).size(12.0).color(theme::muted()));
                    if ui.small_button(tr("Usuń", "Delete")).clicked() {
                        remove = Some(i);
                    }
                    ui.end_row();
                }
            });
        });
        if let Some(i) = remove {
            self.history.runs.remove(i);
            self.history.save();
        }
    }
}

#[cfg(test)]
mod advice_tests {
    use super::*;
    use crate::latency::{Summary, Vrr};

    #[test]
    fn queue_limiter_and_reflex_advice() {
        // 100 FPS (10 ms), karta zajęta cały czas, klatka czeka 25 ms.
        let full = Summary { queue_to_display: Some(25.0), ..Default::default() };
        assert!(queue_advice(&full, 10.0, Some(0.99)).unwrap().0.contains("25"));
        assert!(queue_advice(&full, 10.0, Some(0.5)).is_none());
        // Gra z Reflex w tej samej sytuacji: Reflex wygląda na wyłączony.
        let reflex = Summary { reflex: true, present_to_display: Some(25.0), ..Default::default() };
        assert!(queue_advice(&reflex, 10.0, Some(0.99)).unwrap().0.contains("Reflex"));
        // Czekanie w Present ponad pół klatki: ogranicznik poza grą.
        let capped = Summary { in_present: Some(7.0), queue_to_display: Some(8.0), ..Default::default() };
        assert!(queue_advice(&capped, 10.0, Some(0.5)).is_some());
        assert!(queue_advice(&Summary { in_present: Some(2.0), ..Default::default() }, 10.0, Some(0.5)).is_none());
    }

    #[test]
    fn generation_and_vrr_lines() {
        assert!(generated_text(60.0, 180.0, Some(41.0)).is_some_and(|t| t.0.contains("41")));
        assert!(generated_text(100.0, 110.0, None).is_none());
        assert!(vrr_text(&Vrr { active: Some(0.9), above: 0.0, frames: 500 }).is_some_and(|v| !v.1));
        assert!(vrr_text(&Vrr { active: Some(0.1), above: 0.0, frames: 500 }).is_some_and(|v| v.1));
        assert!(vrr_text(&Vrr { active: None, above: 0.95, frames: 500 }).is_some());
        assert!(vrr_text(&Vrr { active: None, above: 0.3, frames: 500 }).is_none());
    }
}
