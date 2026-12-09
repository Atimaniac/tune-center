//! Ustawienia 3D pokazywane tak jak w panelu sterowania Nvidia.
//!
//! Identyfikatory i wartości pochodzą z oficjalnego `NvApiDriverSettings.h`
//! (NVAPI SDK). Ustawień Smooth Motion, RTX HDR, RTX Dynamic Vibrance i
//! ogranicznika klatek w tle w tym nagłówku nie ma - ich identyfikatory są
//! znane z listy `CustomSettingNames.xml` projektu nvidiaProfileInspector
//! (github.com/Orbmu2k/nvidiaProfileInspector, MIT); nazwy i opisy w programie
//! są własne. Jedna opcja z panelu bywa kilkoma ustawieniami sterownika
//! naraz (np. V-Sync "Adaptacyjna" = tryb V-Sync + kontrola rozrywania), więc
//! każda opcja to lista par (ustawienie, wartość). Bieżąca opcja to pierwsza,
//! której wszystkie pary zgadzają się z odczytem.

// ----------------------- identyfikatory ustawień ---------------------------

pub const VSYNCMODE: u32 = 0x00A8_79CF;
pub const VSYNCTEARCONTROL: u32 = 0x005A_375C;
pub const PRERENDERLIMIT: u32 = 0x007B_A09E;
/// Tryb niskich opóźnień "Ultra": stan pokazywany w panelu (0 = wył.,
/// 1 = wł., 2 = ultra) i właściwy włącznik (spoza `NvApiDriverSettings.h`).
pub const ULL_CPL_STATE: u32 = 0x0005_F543;
pub const ULL_ENABLED: u32 = 0x1083_5000;
pub const FRL_FPS: u32 = 0x1083_5002;
/// Ogranicznik klatek dla gry, która nie jest aktywnym oknem (spoza
/// `NvApiDriverSettings.h`).
pub const FRL_FPS_BACKGROUND: u32 = 0x1083_5005;
// Ustawienia spoza `NvApiDriverSettings.h`, dostępne tylko przez nowsze
// funkcje zapisu sterownika.
pub const SMOOTH_MOTION_ENABLE: u32 = 0xB0D3_84C0;
pub const SMOOTH_MOTION_APIS: u32 = 0xB0CC_0875;
pub const RTX_HDR_ENABLE: u32 = 0x00DD_48FB;
pub const RTX_HDR_PEAK: u32 = 0x00DD_48FC;
pub const RTX_HDR_MIDDLE_GREY: u32 = 0x00DD_48FD;
pub const RTX_VIBRANCE_ENABLE: u32 = 0x0098_0880;
pub const RTX_VIBRANCE_SATURATION: u32 = 0x00AB_AB13;
pub const RTX_VIBRANCE_INTENSITY: u32 = 0x00AB_AB22;
// Dalej znów `NvApiDriverSettings.h`.
pub const VRR_APP_OVERRIDE: u32 = 0x10A8_79CF;
pub const VRR_MODE: u32 = 0x1194_F158;
pub const VRROVERLAYINDICATOR: u32 = 0x1095_F16F;
pub const REFRESH_RATE_OVERRIDE: u32 = 0x0064_B541;
pub const OGL_TRIPLE_BUFFER: u32 = 0x20FD_D1F9;
pub const OGL_CPL_PREFER_DXPRESENT: u32 = 0x20D6_90F8;
pub const OGL_CPL_GDI_COMPATIBILITY: u32 = 0x2072_C5A3;
pub const OGL_THREAD_CONTROL: u32 = 0x20C1_221E;
pub const PREFERRED_PSTATE: u32 = 0x1057_EB71;
pub const QUALITY_ENHANCEMENTS: u32 = 0x00CE_2691;
pub const PS_TEXFILTER_ANISO_OPTS2: u32 = 0x00E7_3211;
pub const PS_TEXFILTER_NO_NEG_LODBIAS: u32 = 0x0019_BB68;
pub const ANISO_MODE_SELECTOR: u32 = 0x10D2_BB16;
pub const ANISO_MODE_LEVEL: u32 = 0x101E_61A9;
pub const FXAA_ENABLE: u32 = 0x1074_C972;
pub const AA_MODE_SELECTOR: u32 = 0x107E_FC5B;
pub const AA_MODE_GAMMACORRECTION: u32 = 0x107D_639D;
pub const AO_MODE: u32 = 0x0066_7329;
pub const NGX_DLSS_SR_OVERRIDE: u32 = 0x10E4_1E01;
pub const NGX_DLSS_SR_PRESET: u32 = 0x10E4_1DF3;
pub const NGX_DLSS_RR_OVERRIDE: u32 = 0x10E4_1E02;
pub const NGX_DLSS_FG_OVERRIDE: u32 = 0x10E4_1E03;
pub const NGX_DLSSG_MULTI_FRAME_COUNT: u32 = 0x104D_6667;
pub const NGX_DLAA_OVERRIDE: u32 = 0x10E4_1DF4;
pub const VRPRERENDERLIMIT: u32 = 0x1011_1133;
/// Maksymalny rozmiar pamięci podręcznej shaderów na dysku, w MiB
/// (0 = wyłączona, 0xFFFFFFFF = bez limitu; domyślnie 0x4000).
pub const PS_SHADERDISKCACHE_MAX_SIZE: u32 = 0x00AC_8497;

// Wartości (nazwy jak w NvApiDriverSettings.h).
const VSYNC_PASSIVE: u32 = 0x6092_5292;
const VSYNC_FORCEOFF: u32 = 0x0841_6747;
const VSYNC_FORCEON: u32 = 0x4781_4940;
const VSYNC_FLIPINTERVAL2: u32 = 0x3261_0244;
const VSYNC_VIRTUAL: u32 = 0x1888_8888;
const TEAR_DISABLE: u32 = 0x9686_1077;
const TEAR_ENABLE: u32 = 0x9994_1284;
const QUALITY_HIGHQUALITY: u32 = 0xFFFF_FFF6;

/// Wartość nieustawionego ustawienia, którego sterownik nie ma na swojej
/// liście (nie podaje więc jego wartości domyślnej): wyłączone, czyli 0.
/// Dozwolone API dla Smooth Motion zależą od gry, więc ich tu nie ma.
pub fn unlisted_default(id: u32) -> Option<u32> {
    matches!(
        id,
        FRL_FPS_BACKGROUND
            | ULL_CPL_STATE
            | ULL_ENABLED
            | SMOOTH_MOTION_ENABLE
            | RTX_HDR_ENABLE
            | RTX_HDR_PEAK
            | RTX_HDR_MIDDLE_GREY
            | RTX_VIBRANCE_ENABLE
            | RTX_VIBRANCE_SATURATION
            | RTX_VIBRANCE_INTENSITY
    )
    .then_some(0)
}

/// Jedna opcja do wyboru.
pub struct Opt {
    pub pl: &'static str,
    pub en: &'static str,
    pub writes: &'static [(u32, u32)],
}

pub enum Kind {
    /// Lista opcji.
    Choice(&'static [Opt]),
    /// Liczba z zakresu; `zero` to opis wartości 0 (np. "wyłączone").
    Number {
        id: u32,
        min: u32,
        max: u32,
        zero_pl: &'static str,
        zero_en: &'static str,
        unit: &'static str,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    Sync,
    Performance,
    Quality,
    Vr,
    /// RTX HDR i RTX Dynamic Vibrance.
    Rtx,
    // Podzakładka DLSS.
    DlssSr,
    DlssRr,
    DlssFg,
    DlssOther,
    SmoothMotion,
}

impl Section {
    /// Sekcje strony "Ustawienia 3D".
    pub const ALL: [Section; 5] = [
        Section::Sync,
        Section::Performance,
        Section::Quality,
        Section::Vr,
        Section::Rtx,
    ];

    /// Sekcje podzakładki DLSS.
    pub const DLSS: [Section; 5] = [
        Section::DlssSr,
        Section::DlssRr,
        Section::DlssFg,
        Section::DlssOther,
        Section::SmoothMotion,
    ];

    pub fn title(self) -> &'static str {
        use crate::i18n::tr;
        match self {
            Section::Sync => tr("Synchronizacja i opóźnienia", "Sync and latency"),
            Section::Performance => tr("Wydajność", "Performance"),
            Section::Quality => tr("Jakość obrazu", "Image quality"),
            Section::DlssSr => "DLSS Super Resolution",
            Section::DlssRr => "DLSS Ray Reconstruction",
            Section::DlssFg => tr(
                "DLSS Frame Generation (generowanie klatek)",
                "DLSS Frame Generation",
            ),
            Section::DlssOther => tr("Pozostałe", "Other"),
            Section::Vr => tr("Rzeczywistość wirtualna", "Virtual reality"),
            Section::Rtx => tr("RTX HDR i RTX Dynamic Vibrance", "RTX HDR and RTX Dynamic Vibrance"),
            Section::SmoothMotion => tr("Smooth Motion (generowanie klatek przez sterownik)", "Smooth Motion (driver frame generation)"),
        }
    }
}

pub struct Item {
    pub section: Section,
    pub pl: &'static str,
    pub en: &'static str,
    pub help_pl: &'static str,
    pub help_en: &'static str,
    pub kind: Kind,
}

impl Item {
    pub fn name(&self) -> &'static str {
        crate::i18n::tr(self.pl, self.en)
    }

    pub fn help(&self) -> &'static str {
        crate::i18n::tr(self.help_pl, self.help_en)
    }

    /// Wszystkie ustawienia sterownika, które ta pozycja zmienia.
    pub fn ids(&self) -> Vec<u32> {
        let mut ids: Vec<u32> = match &self.kind {
            Kind::Choice(opts) => opts
                .iter()
                .flat_map(|o| o.writes.iter().map(|w| w.0))
                .collect(),
            Kind::Number { id, .. } => vec![*id],
        };
        ids.sort_unstable();
        ids.dedup();
        ids
    }
}

/// Indeks bieżącej opcji: pierwsza, której wszystkie pary zgadzają się
/// z wartościami zwracanymi przez `value(id)`.
pub fn current_option(opts: &[Opt], value: impl Fn(u32) -> Option<u32>) -> Option<usize> {
    opts.iter()
        .position(|o| o.writes.iter().all(|&(id, v)| value(id) == Some(v)))
}

const fn o(pl: &'static str, en: &'static str, writes: &'static [(u32, u32)]) -> Opt {
    Opt { pl, en, writes }
}

pub static ITEMS: &[Item] = &[
    // ------------------------- synchronizacja --------------------------
    Item {
        section: Section::Sync,
        pl: "Synchronizacja pionowa (V-Sync)",
        en: "Vertical sync",
        help_pl: "Zgrywa klatki z odświeżaniem monitora. \"Szybka\" pozwala grze renderować bez limitu bez rozrywania obrazu.",
        help_en: "Syncs frames with the display refresh. \"Fast\" lets the game render uncapped without tearing.",
        kind: Kind::Choice(&[
            o("Ustawienie aplikacji", "Use the 3D application setting", &[(VSYNCMODE, VSYNC_PASSIVE)]),
            o("Wyłączona", "Off", &[(VSYNCMODE, VSYNC_FORCEOFF)]),
            o("Włączona", "On", &[(VSYNCMODE, VSYNC_FORCEON), (VSYNCTEARCONTROL, TEAR_DISABLE)]),
            o("Adaptacyjna", "Adaptive", &[(VSYNCMODE, VSYNC_FORCEON), (VSYNCTEARCONTROL, TEAR_ENABLE)]),
            o("Adaptacyjna (połowa odświeżania)", "Adaptive (half refresh rate)", &[(VSYNCMODE, VSYNC_FLIPINTERVAL2), (VSYNCTEARCONTROL, TEAR_ENABLE)]),
            o("Szybka", "Fast", &[(VSYNCMODE, VSYNC_VIRTUAL)]),
        ]),
    },
    Item {
        section: Section::Sync,
        pl: "Tryb niskich opóźnień",
        en: "Low latency mode",
        help_pl: "Jak w panelu Nvidia. \"Wł.\" ogranicza kolejkę do 1 przygotowanej klatki. \"Ultra\" dodatkowo wysyła klatkę do karty tuż przed tym, gdy jest potrzebna - najniższe opóźnienie, gdy karta jest obciążona w pełni. Działa w grach DirectX 9/11; w DirectX 12 i Vulkan kolejką steruje sama gra (tam służy do tego Reflex). \"Wył.\" nie zmienia liczby klatek przygotowanych - ustawia ją pozycja poniżej.",
        help_en: "As in the Nvidia panel. \"On\" limits the queue to 1 pre-rendered frame. \"Ultra\" also submits the frame to the card just before it is needed - lowest latency when the card is fully loaded. Works in DirectX 9/11 games; in DirectX 12 and Vulkan the game controls the queue itself (Reflex does this there). \"Off\" does not change the pre-rendered frame count - the item below sets it.",
        kind: Kind::Choice(&[
            o("Wyłączony", "Off", &[(ULL_CPL_STATE, 0), (ULL_ENABLED, 0)]),
            o("Włączony", "On", &[(ULL_CPL_STATE, 1), (ULL_ENABLED, 0), (PRERENDERLIMIT, 1)]),
            o("Ultra", "Ultra", &[(ULL_CPL_STATE, 2), (ULL_ENABLED, 1), (PRERENDERLIMIT, 1)]),
        ]),
    },
    Item {
        section: Section::Sync,
        pl: "Maks. klatek przygotowanych (niskie opóźnienia)",
        en: "Max pre-rendered frames (low latency)",
        help_pl: "Ile klatek procesor może przygotować z wyprzedzeniem. 1 = najniższe opóźnienie (jak tryb niskich opóźnień \"Wł.\").",
        help_en: "How many frames the CPU may prepare ahead. 1 = lowest latency (like low latency mode \"On\").",
        kind: Kind::Number { id: PRERENDERLIMIT, min: 0, max: 8, zero_pl: "ustawienie aplikacji", zero_en: "application setting", unit: "" },
    },
    Item {
        section: Section::Sync,
        pl: "Maks. liczba klatek na sekundę",
        en: "Max frame rate",
        help_pl: "Ogranicznik klatek w sterowniku. 0 = wyłączony.",
        help_en: "Driver frame rate limiter. 0 = off.",
        kind: Kind::Number { id: FRL_FPS, min: 0, max: 1023, zero_pl: "wyłączony", zero_en: "off", unit: "FPS" },
    },
    Item {
        section: Section::Sync,
        pl: "Maks. liczba klatek na sekundę w tle",
        en: "Background max frame rate",
        help_pl: "Osobny ogranicznik klatek, gdy gra nie jest aktywnym oknem (np. po Alt+Tab). Karta mniej się grzeje i pobiera mniej energii, a gra działa dalej. Typowo 20-60. 0 = wyłączony.",
        help_en: "A separate frame rate limiter for when the game is not the active window (e.g. after Alt+Tab). The card runs cooler and draws less power while the game keeps running. Typically 20-60. 0 = off.",
        kind: Kind::Number { id: FRL_FPS_BACKGROUND, min: 0, max: 1000, zero_pl: "wyłączony", zero_en: "off", unit: "FPS" },
    },
    Item {
        section: Section::Sync,
        pl: "Technologia monitora",
        en: "Monitor technology",
        help_pl: "G-SYNC (zmienne odświeżanie) albo stałe odświeżanie dla aplikacji.",
        help_en: "G-SYNC (variable refresh) or fixed refresh for applications.",
        kind: Kind::Choice(&[
            o("G-SYNC / G-SYNC Compatible", "G-SYNC / G-SYNC Compatible", &[(VRR_APP_OVERRIDE, 0)]),
            o("Stałe odświeżanie", "Fixed refresh", &[(VRR_APP_OVERRIDE, 4)]),
            o("Wymuszone wyłączenie VRR", "VRR forced off", &[(VRR_APP_OVERRIDE, 1)]),
            o("Niedozwolone", "Disallowed", &[(VRR_APP_OVERRIDE, 2)]),
            o("ULMB", "ULMB", &[(VRR_APP_OVERRIDE, 3)]),
        ]),
    },
    Item {
        section: Section::Sync,
        pl: "Preferowana częstotliwość odświeżania",
        en: "Preferred refresh rate",
        help_pl: "Czy gry pełnoekranowe mają dostać najwyższe dostępne odświeżanie.",
        help_en: "Whether full-screen games get the highest available refresh rate.",
        kind: Kind::Choice(&[
            o("Ustawienie aplikacji", "Application-controlled", &[(REFRESH_RATE_OVERRIDE, 0)]),
            o("Najwyższa dostępna", "Highest available", &[(REFRESH_RATE_OVERRIDE, 1)]),
        ]),
    },
    Item {
        section: Section::Sync,
        pl: "Potrójne buforowanie (OpenGL)",
        en: "Triple buffering (OpenGL)",
        help_pl: "Działa tylko w OpenGL i tylko z włączoną synchronizacją pionową.",
        help_en: "OpenGL only, and only with vertical sync on.",
        kind: Kind::Choice(&[
            o("Wyłączone", "Off", &[(OGL_TRIPLE_BUFFER, 0)]),
            o("Włączone", "On", &[(OGL_TRIPLE_BUFFER, 1)]),
        ]),
    },
    Item {
        section: Section::Sync,
        pl: "Metoda prezentacji Vulkan/OpenGL",
        en: "Vulkan/OpenGL present method",
        help_pl: "\"Warstwa na DXGI\" pozwala na Auto HDR, nakładki i płynniejsze przełączanie okien.",
        help_en: "\"Layered on DXGI\" enables Auto HDR, overlays and smoother window switching.",
        kind: Kind::Choice(&[
            o("Automatyczna", "Auto", &[(OGL_CPL_PREFER_DXPRESENT, 2)]),
            o("Natywna", "Prefer native", &[(OGL_CPL_PREFER_DXPRESENT, 0)]),
            o("Warstwa na DXGI Swapchain", "Prefer layered on DXGI Swapchain", &[(OGL_CPL_PREFER_DXPRESENT, 1)]),
        ]),
    },
    // ---------------------------- wydajność ----------------------------
    Item {
        section: Section::Performance,
        pl: "Tryb zarządzania energią",
        en: "Power management mode",
        help_pl: "\"Maksymalna wydajność\" trzyma wysokie zegary karty także przy małym obciążeniu (większy pobór mocy).",
        help_en: "\"Prefer maximum performance\" keeps the GPU clocks high even under light load (more power).",
        kind: Kind::Choice(&[
            o("Optymalne zużycie energii", "Optimal power", &[(PREFERRED_PSTATE, 5)]),
            o("Normalny (adaptacyjny)", "Normal (adaptive)", &[(PREFERRED_PSTATE, 0)]),
            o("Maksymalna wydajność", "Prefer maximum performance", &[(PREFERRED_PSTATE, 1)]),
            o("Stała wydajność", "Prefer consistent performance", &[(PREFERRED_PSTATE, 3)]),
        ]),
    },
    Item {
        section: Section::Performance,
        pl: "Optymalizacja wątkowa (OpenGL)",
        en: "Threaded optimization (OpenGL)",
        help_pl: "Przenosi część pracy sterownika OpenGL na osobny wątek procesora.",
        help_en: "Moves part of the OpenGL driver work to a separate CPU thread.",
        kind: Kind::Choice(&[
            o("Automatycznie", "Auto", &[(OGL_THREAD_CONTROL, 0)]),
            o("Włączona", "On", &[(OGL_THREAD_CONTROL, 1)]),
            o("Wyłączona", "Off", &[(OGL_THREAD_CONTROL, 2)]),
        ]),
    },
    Item {
        section: Section::Performance,
        pl: "Zgodność OpenGL z GDI",
        en: "OpenGL GDI compatibility",
        help_pl: "Dla starszych programów OpenGL, które rysują też przez GDI.",
        help_en: "For older OpenGL programs that also draw through GDI.",
        kind: Kind::Choice(&[
            o("Automatycznie", "Auto", &[(OGL_CPL_GDI_COMPATIBILITY, 2)]),
            o("Preferuj wydajność", "Prefer performance", &[(OGL_CPL_GDI_COMPATIBILITY, 0)]),
            o("Preferuj zgodność", "Prefer compatibility", &[(OGL_CPL_GDI_COMPATIBILITY, 1)]),
        ]),
    },
    // ------------------------------ jakość -----------------------------
    Item {
        section: Section::Quality,
        pl: "Filtrowanie tekstur - jakość",
        en: "Texture filtering - Quality",
        help_pl: "Kompromis między jakością tekstur a wydajnością.",
        help_en: "Trade-off between texture quality and performance.",
        kind: Kind::Choice(&[
            o("Wysoka jakość", "High quality", &[(QUALITY_ENHANCEMENTS, QUALITY_HIGHQUALITY)]),
            o("Jakość", "Quality", &[(QUALITY_ENHANCEMENTS, 0)]),
            o("Wydajność", "Performance", &[(QUALITY_ENHANCEMENTS, 0x0A)]),
            o("Wysoka wydajność", "High performance", &[(QUALITY_ENHANCEMENTS, 0x14)]),
        ]),
    },
    Item {
        section: Section::Quality,
        pl: "Filtrowanie tekstur - optymalizacja próbek anizotropowych",
        en: "Texture filtering - Anisotropic sample optimization",
        help_pl: "Mniej próbek przy filtrowaniu anizotropowym - szybciej, nieco gorzej.",
        help_en: "Fewer samples for anisotropic filtering - faster, slightly worse.",
        kind: Kind::Choice(&[
            o("Wyłączona", "Off", &[(PS_TEXFILTER_ANISO_OPTS2, 0)]),
            o("Włączona", "On", &[(PS_TEXFILTER_ANISO_OPTS2, 1)]),
        ]),
    },
    Item {
        section: Section::Quality,
        pl: "Filtrowanie tekstur - ujemne przesunięcie LOD",
        en: "Texture filtering - Negative LOD bias",
        help_pl: "\"Ogranicz\" usuwa migotanie tekstur w grach z ujemnym LOD.",
        help_en: "\"Clamp\" removes texture shimmering in games with a negative LOD bias.",
        kind: Kind::Choice(&[
            o("Zezwalaj", "Allow", &[(PS_TEXFILTER_NO_NEG_LODBIAS, 0)]),
            o("Ogranicz", "Clamp", &[(PS_TEXFILTER_NO_NEG_LODBIAS, 1)]),
        ]),
    },
    Item {
        section: Section::Quality,
        pl: "Filtrowanie anizotropowe",
        en: "Anisotropic filtering",
        help_pl: "Ostrość tekstur oglądanych pod kątem.",
        help_en: "Sharpness of textures viewed at an angle.",
        kind: Kind::Choice(&[
            o("Ustawienie aplikacji", "Application-controlled", &[(ANISO_MODE_SELECTOR, 0)]),
            o("Wyłączone", "Off", &[(ANISO_MODE_SELECTOR, 1), (ANISO_MODE_LEVEL, 1)]),
            o("2x", "2x", &[(ANISO_MODE_SELECTOR, 1), (ANISO_MODE_LEVEL, 2)]),
            o("4x", "4x", &[(ANISO_MODE_SELECTOR, 1), (ANISO_MODE_LEVEL, 4)]),
            o("8x", "8x", &[(ANISO_MODE_SELECTOR, 1), (ANISO_MODE_LEVEL, 8)]),
            o("16x", "16x", &[(ANISO_MODE_SELECTOR, 1), (ANISO_MODE_LEVEL, 16)]),
        ]),
    },
    Item {
        section: Section::Quality,
        pl: "Antyaliasing - FXAA",
        en: "Antialiasing - FXAA",
        help_pl: "Szybkie wygładzanie krawędzi w sterowniku.",
        help_en: "Fast driver-side edge smoothing.",
        kind: Kind::Choice(&[
            o("Wyłączony", "Off", &[(FXAA_ENABLE, 0)]),
            o("Włączony", "On", &[(FXAA_ENABLE, 1)]),
        ]),
    },
    Item {
        section: Section::Quality,
        pl: "Antyaliasing - tryb",
        en: "Antialiasing - Mode",
        help_pl: "Czy sterownik ma nadpisywać lub wzmacniać antyaliasing gry.",
        help_en: "Whether the driver overrides or enhances the game's antialiasing.",
        kind: Kind::Choice(&[
            o("Ustawienie aplikacji", "Application-controlled", &[(AA_MODE_SELECTOR, 0)]),
            o("Nadpisz ustawienie aplikacji", "Override any application setting", &[(AA_MODE_SELECTOR, 1)]),
            o("Wzmocnij ustawienie aplikacji", "Enhance the application setting", &[(AA_MODE_SELECTOR, 2)]),
        ]),
    },
    Item {
        section: Section::Quality,
        pl: "Antyaliasing - korekcja gamma",
        en: "Antialiasing - Gamma correction",
        help_pl: "Korekcja gamma przy wygładzaniu krawędzi.",
        help_en: "Gamma correction when smoothing edges.",
        kind: Kind::Choice(&[
            o("Wyłączona", "Off", &[(AA_MODE_GAMMACORRECTION, 0)]),
            o("Włączona", "On", &[(AA_MODE_GAMMACORRECTION, 2)]),
        ]),
    },
    Item {
        section: Section::Quality,
        pl: "Okluzja otoczenia",
        en: "Ambient occlusion",
        help_pl: "Cieniowanie zagłębień dodawane przez sterownik (tylko obsługiwane gry).",
        help_en: "Driver-added contact shadows (supported games only).",
        kind: Kind::Choice(&[
            o("Wyłączona", "Off", &[(AO_MODE, 0)]),
            o("Niska", "Low", &[(AO_MODE, 1)]),
            o("Średnia", "Medium", &[(AO_MODE, 2)]),
            o("Wysoka", "High", &[(AO_MODE, 3)]),
        ]),
    },
    // -------------------------------- VR -------------------------------
    Item {
        section: Section::Vr,
        pl: "Klatki przygotowane z wyprzedzeniem (VR)",
        en: "Virtual reality pre-rendered frames",
        help_pl: "Jak wyżej, ale dla gogli VR. Mniej = mniejsze opóźnienie.",
        help_en: "Same as above, for VR headsets. Fewer = lower latency.",
        kind: Kind::Number { id: VRPRERENDERLIMIT, min: 0, max: 8, zero_pl: "ustawienie aplikacji", zero_en: "application setting", unit: "" },
    },
    // ----------------------- RTX HDR i Dynamic Vibrance -----------------
    Item {
        section: Section::Rtx,
        pl: "RTX HDR",
        en: "RTX HDR",
        help_pl: "Sterownik zamienia obraz gry bez HDR na HDR. Wymaga karty RTX, monitora HDR i włączonego HDR w Windows. Ustaw najpierw dla jednej gry i sprawdź efekt.",
        help_en: "The driver converts a game without HDR to HDR. Needs an RTX card, an HDR display and HDR turned on in Windows. Set it for one game first and check the result.",
        kind: Kind::Choice(&[
            o("Wyłączone", "Off", &[(RTX_HDR_ENABLE, 0)]),
            o("Włączone", "On", &[(RTX_HDR_ENABLE, 1)]),
        ]),
    },
    Item {
        section: Section::Rtx,
        pl: "RTX HDR - jasność szczytowa",
        en: "RTX HDR - peak brightness",
        help_pl: "Najwyższa jasność obrazu w nitach - ustaw jasność szczytową swojego monitora. 0 = wartość sterownika.",
        help_en: "Highest image brightness in nits - set your display's peak brightness. 0 = driver value.",
        kind: Kind::Number { id: RTX_HDR_PEAK, min: 0, max: 2000, zero_pl: "wartość sterownika", zero_en: "driver value", unit: "nit" },
    },
    Item {
        section: Section::Rtx,
        pl: "RTX HDR - szarość środkowa",
        en: "RTX HDR - middle grey",
        help_pl: "Jasność średnich tonów w nitach (zwykle 30-60). Wyższa wartość rozjaśnia cały obraz. 0 = wartość sterownika.",
        help_en: "Brightness of mid tones in nits (usually 30-60). A higher value brightens the whole image. 0 = driver value.",
        kind: Kind::Number { id: RTX_HDR_MIDDLE_GREY, min: 0, max: 100, zero_pl: "wartość sterownika", zero_en: "driver value", unit: "nit" },
    },
    Item {
        section: Section::Rtx,
        pl: "RTX Dynamic Vibrance",
        en: "RTX Dynamic Vibrance",
        help_pl: "Sterownik podbija nasycenie kolorów zależnie od zawartości obrazu, bez przesycania skóry i jasnych powierzchni. Wymaga karty RTX.",
        help_en: "The driver boosts colour saturation depending on the image content, without oversaturating skin and bright surfaces. Needs an RTX card.",
        kind: Kind::Choice(&[
            o("Wyłączone", "Off", &[(RTX_VIBRANCE_ENABLE, 0)]),
            o("Włączone", "On", &[(RTX_VIBRANCE_ENABLE, 1)]),
        ]),
    },
    Item {
        section: Section::Rtx,
        pl: "RTX Dynamic Vibrance - intensywność",
        en: "RTX Dynamic Vibrance - intensity",
        help_pl: "Siła efektu w procentach (0-100).",
        help_en: "Strength of the effect in percent (0-100).",
        kind: Kind::Number { id: RTX_VIBRANCE_INTENSITY, min: 0, max: 100, zero_pl: "brak efektu", zero_en: "no effect", unit: "%" },
    },
    Item {
        section: Section::Rtx,
        pl: "RTX Dynamic Vibrance - nasycenie",
        en: "RTX Dynamic Vibrance - saturation boost",
        help_pl: "Dodatkowe nasycenie kolorów w procentach (0-100).",
        help_en: "Extra colour saturation in percent (0-100).",
        kind: Kind::Number { id: RTX_VIBRANCE_SATURATION, min: 0, max: 100, zero_pl: "bez podbicia", zero_en: "no boost", unit: "%" },
    },
];

/// Pamięć podręczna shaderów (zakładka Shader compilation).
pub static SHADER_ITEMS: &[Item] = &[Item {
    section: Section::Performance,
    pl: "Rozmiar pamięci podręcznej shaderów",
    en: "Shader cache size",
    help_pl: "Ile miejsca na dysku sterownik może zająć na skompilowane shadery. Za mały limit wyrzuca skompilowane shadery i gry kompilują je ponownie.",
    help_en: "How much disk space the driver may use for compiled shaders. Too small a limit evicts compiled shaders and games compile them again.",
    kind: Kind::Choice(&[
        o("Domyślny sterownika", "Driver default", &[(PS_SHADERDISKCACHE_MAX_SIZE, 0x4000)]),
        o("5 GB", "5 GB", &[(PS_SHADERDISKCACHE_MAX_SIZE, 5 * 1024)]),
        o("10 GB", "10 GB", &[(PS_SHADERDISKCACHE_MAX_SIZE, 10 * 1024)]),
        o("100 GB", "100 GB", &[(PS_SHADERDISKCACHE_MAX_SIZE, 100 * 1024)]),
        o("Bez limitu", "Unlimited", &[(PS_SHADERDISKCACHE_MAX_SIZE, 0xFFFF_FFFF)]),
        o("Wyłączona", "Disabled", &[(PS_SHADERDISKCACHE_MAX_SIZE, 0)]),
    ]),
}];

/// Ustawienia G-SYNC profilu globalnego (zakładka G-SYNC).
pub static GSYNC_ITEMS: &[Item] = &[
    Item {
        section: Section::Sync,
        pl: "G-SYNC",
        en: "G-SYNC",
        help_pl: "Dla jakich okien sterownik włącza zmienne odświeżanie.",
        help_en: "Which windows the driver enables variable refresh for.",
        kind: Kind::Choice(&[
            o("Wyłączony", "Off", &[(VRR_MODE, 0)]),
            o("Tylko pełny ekran", "Full screen only", &[(VRR_MODE, 1)]),
            o(
                "Pełny ekran i okno",
                "Full screen and windowed",
                &[(VRR_MODE, 2)],
            ),
        ]),
    },
    Item {
        section: Section::Sync,
        pl: "Wskaźnik G-SYNC na ekranie",
        en: "G-SYNC indicator overlay",
        help_pl: "Napis w rogu ekranu, gdy gra działa ze zmiennym odświeżaniem.",
        help_en: "On-screen label when a game runs with variable refresh.",
        kind: Kind::Choice(&[
            o("Wyłączony", "Off", &[(VRROVERLAYINDICATOR, 0)]),
            o("Włączony", "On", &[(VRROVERLAYINDICATOR, 1)]),
        ]),
    },
];

// ------------------------------ DLSS --------------------------------------
//
// Nadpisania DLSS takie jak w NVIDIA App. Identyfikatory i wartości z
// oficjalnego NvApiDriverSettings.h (NVAPI SDK R620, MIT).

pub const NGX_DLSS_SR_MODE: u32 = 0x10AF_B768;
pub const NGX_DLSS_SR_SCALING_RATIO: u32 = 0x10E4_1DF5;
pub const NGX_DLSS_RR_PRESET: u32 = 0x10E4_1DF7;
pub const NGX_DLSS_RR_MODE: u32 = 0x10BD_9423;
pub const NGX_DLSS_RR_SCALING_RATIO: u32 = 0x10C7_D4A2;
pub const NGX_DLSS_FG_PRESET: u32 = 0x10E4_1DF1;
pub const NGX_DLSSG_MODE: u32 = 0x1030_8298;
pub const NGX_DLSSG_DYNAMIC_TARGET_FPS: u32 = 0x10CF_4125;
pub const NGX_DLSSG_DYNAMIC_MULTI_FRAME_COUNT_MAX: u32 = 0x1056_2D0F;
pub const NGX_DLSS_OPTIMAL_SETTINGS: u32 = 0x10AF_B76C;
pub const SL_DLSS_OVERRIDE: u32 = 0x10E4_1E06;

/// Podzakładka DLSS.
pub const DLSS_ITEMS: &[Item] = &[
    Item {
        section: Section::DlssSr,
        pl: "Nadpisanie przez sterownik",
        en: "Driver override",
        help_pl: "Włącza nadpisywanie ustawień DLSS Super Resolution poniżej (jak nadpisanie DLSS w NVIDIA App). Wyłączone = gra decyduje sama.",
        help_en: "Turns on the DLSS Super Resolution overrides below (like the DLSS override in NVIDIA App). Off = the game decides.",
        kind: Kind::Choice(&[
            o("Wyłączone", "Off", &[(NGX_DLSS_SR_OVERRIDE, 0)]),
            o("Włączone", "On", &[(NGX_DLSS_SR_OVERRIDE, 1)]),
        ]),
    },
    Item {
        section: Section::DlssSr,
        pl: "Model (preset)",
        en: "Model (preset)",
        help_pl: "Model sieci DLSS. Najnowszy = zawsze najnowszy model ze sterownika (np. transformer). Działa przy włączonym nadpisaniu.",
        help_en: "DLSS network model. Latest = always the newest model in the driver (e.g. transformer). Works with the override on.",
        kind: Kind::Choice(&[
            o("Ustawienie gry", "Game setting", &[(NGX_DLSS_SR_PRESET, 0)]),
            o("Najnowszy", "Latest", &[(NGX_DLSS_SR_PRESET, 0x00FF_FFFF)]),
            o("Preset A", "Preset A", &[(NGX_DLSS_SR_PRESET, 1)]),
            o("Preset B", "Preset B", &[(NGX_DLSS_SR_PRESET, 2)]),
            o("Preset C", "Preset C", &[(NGX_DLSS_SR_PRESET, 3)]),
            o("Preset D", "Preset D", &[(NGX_DLSS_SR_PRESET, 4)]),
            o("Preset E", "Preset E", &[(NGX_DLSS_SR_PRESET, 5)]),
            o("Preset F", "Preset F", &[(NGX_DLSS_SR_PRESET, 6)]),
            o("Preset G", "Preset G", &[(NGX_DLSS_SR_PRESET, 7)]),
            o("Preset H", "Preset H", &[(NGX_DLSS_SR_PRESET, 8)]),
            o("Preset I", "Preset I", &[(NGX_DLSS_SR_PRESET, 9)]),
            o("Preset J", "Preset J", &[(NGX_DLSS_SR_PRESET, 10)]),
            o("Preset K", "Preset K", &[(NGX_DLSS_SR_PRESET, 11)]),
            o("Preset L", "Preset L", &[(NGX_DLSS_SR_PRESET, 12)]),
            o("Preset M", "Preset M", &[(NGX_DLSS_SR_PRESET, 13)]),
            o("Preset N", "Preset N", &[(NGX_DLSS_SR_PRESET, 14)]),
            o("Preset O", "Preset O", &[(NGX_DLSS_SR_PRESET, 15)]),
        ]),
    },
    Item {
        section: Section::DlssSr,
        pl: "Tryb (jakość / wydajność)",
        en: "Mode (quality / performance)",
        help_pl: "Rozdzielczość renderowania wymuszona przez sterownik. DLAA = pełna rozdzielczość. Własna skala używa ustawienia poniżej.",
        help_en: "Render resolution forced by the driver. DLAA = full resolution. Custom scale uses the setting below.",
        kind: Kind::Choice(&[
            o("Ustawienie gry", "Game setting", &[(NGX_DLSS_SR_MODE, 3)]),
            o("DLAA", "DLAA", &[(NGX_DLSS_SR_MODE, 4)]),
            o("Jakość", "Quality", &[(NGX_DLSS_SR_MODE, 2)]),
            o("Zrównoważony", "Balanced", &[(NGX_DLSS_SR_MODE, 1)]),
            o("Wydajność", "Performance", &[(NGX_DLSS_SR_MODE, 0)]),
            o("Ultra wydajność", "Ultra Performance", &[(NGX_DLSS_SR_MODE, 5)]),
            o("Własna skala", "Custom scale", &[(NGX_DLSS_SR_MODE, 6)]),
        ]),
    },
    Item {
        section: Section::DlssSr,
        pl: "Własna skala renderowania",
        en: "Custom render scale",
        help_pl: "Procent rozdzielczości wyjściowej (33-100) dla trybu Własna skala.",
        help_en: "Percent of output resolution (33-100) for the Custom scale mode.",
        kind: Kind::Number { id: NGX_DLSS_SR_SCALING_RATIO, min: 0, max: 100, zero_pl: "domyślna", zero_en: "default", unit: "%" },
    },
    Item {
        section: Section::DlssRr,
        pl: "Nadpisanie przez sterownik",
        en: "Driver override",
        help_pl: "Włącza nadpisywanie ustawień Ray Reconstruction poniżej.",
        help_en: "Turns on the Ray Reconstruction overrides below.",
        kind: Kind::Choice(&[
            o("Wyłączone", "Off", &[(NGX_DLSS_RR_OVERRIDE, 0)]),
            o("Włączone", "On", &[(NGX_DLSS_RR_OVERRIDE, 1)]),
        ]),
    },
    Item {
        section: Section::DlssRr,
        pl: "Model (preset)",
        en: "Model (preset)",
        help_pl: "Model sieci Ray Reconstruction. Działa przy włączonym nadpisaniu.",
        help_en: "Ray Reconstruction network model. Works with the override on.",
        kind: Kind::Choice(&[
            o("Ustawienie gry", "Game setting", &[(NGX_DLSS_RR_PRESET, 0)]),
            o("Najnowszy", "Latest", &[(NGX_DLSS_RR_PRESET, 0x00FF_FFFF)]),
            o("Preset A", "Preset A", &[(NGX_DLSS_RR_PRESET, 1)]),
            o("Preset B", "Preset B", &[(NGX_DLSS_RR_PRESET, 2)]),
            o("Preset C", "Preset C", &[(NGX_DLSS_RR_PRESET, 3)]),
            o("Preset D", "Preset D", &[(NGX_DLSS_RR_PRESET, 4)]),
            o("Preset E", "Preset E", &[(NGX_DLSS_RR_PRESET, 5)]),
            o("Preset F", "Preset F", &[(NGX_DLSS_RR_PRESET, 6)]),
            o("Preset G", "Preset G", &[(NGX_DLSS_RR_PRESET, 7)]),
            o("Preset H", "Preset H", &[(NGX_DLSS_RR_PRESET, 8)]),
            o("Preset I", "Preset I", &[(NGX_DLSS_RR_PRESET, 9)]),
            o("Preset J", "Preset J", &[(NGX_DLSS_RR_PRESET, 10)]),
            o("Preset K", "Preset K", &[(NGX_DLSS_RR_PRESET, 11)]),
            o("Preset L", "Preset L", &[(NGX_DLSS_RR_PRESET, 12)]),
            o("Preset M", "Preset M", &[(NGX_DLSS_RR_PRESET, 13)]),
            o("Preset N", "Preset N", &[(NGX_DLSS_RR_PRESET, 14)]),
            o("Preset O", "Preset O", &[(NGX_DLSS_RR_PRESET, 15)]),
        ]),
    },
    Item {
        section: Section::DlssRr,
        pl: "Tryb (jakość / wydajność)",
        en: "Mode (quality / performance)",
        help_pl: "Rozdzielczość renderowania dla Ray Reconstruction.",
        help_en: "Render resolution for Ray Reconstruction.",
        kind: Kind::Choice(&[
            o("Ustawienie gry", "Game setting", &[(NGX_DLSS_RR_MODE, 3)]),
            o("DLAA", "DLAA", &[(NGX_DLSS_RR_MODE, 4)]),
            o("Jakość", "Quality", &[(NGX_DLSS_RR_MODE, 2)]),
            o("Zrównoważony", "Balanced", &[(NGX_DLSS_RR_MODE, 1)]),
            o("Wydajność", "Performance", &[(NGX_DLSS_RR_MODE, 0)]),
            o("Ultra wydajność", "Ultra Performance", &[(NGX_DLSS_RR_MODE, 5)]),
            o("Własna skala", "Custom scale", &[(NGX_DLSS_RR_MODE, 6)]),
        ]),
    },
    Item {
        section: Section::DlssRr,
        pl: "Własna skala renderowania",
        en: "Custom render scale",
        help_pl: "Procent rozdzielczości wyjściowej (33-100) dla trybu Własna skala.",
        help_en: "Percent of output resolution (33-100) for the Custom scale mode.",
        kind: Kind::Number { id: NGX_DLSS_RR_SCALING_RATIO, min: 0, max: 100, zero_pl: "domyślna", zero_en: "default", unit: "%" },
    },
    Item {
        section: Section::DlssFg,
        pl: "Nadpisanie przez sterownik",
        en: "Driver override",
        help_pl: "Włącza nadpisywanie generowania klatek poniżej (np. wiele generowanych klatek na kartach RTX 50).",
        help_en: "Turns on the frame generation overrides below (e.g. multi frame generation on RTX 50 cards).",
        kind: Kind::Choice(&[
            o("Wyłączone", "Off", &[(NGX_DLSS_FG_OVERRIDE, 0)]),
            o("Włączone", "On", &[(NGX_DLSS_FG_OVERRIDE, 1)]),
        ]),
    },
    Item {
        section: Section::DlssFg,
        pl: "Model (preset)",
        en: "Model (preset)",
        help_pl: "Model generowania klatek.",
        help_en: "Frame generation model.",
        kind: Kind::Choice(&[
            o("Ustawienie gry", "Game setting", &[(NGX_DLSS_FG_PRESET, 0)]),
            o("Domyślny sterownika", "Driver default", &[(NGX_DLSS_FG_PRESET, 0x00FF_FFFE)]),
            o("Najnowszy", "Latest", &[(NGX_DLSS_FG_PRESET, 0x00FF_FFFF)]),
            o("Preset A", "Preset A", &[(NGX_DLSS_FG_PRESET, 1)]),
            o("Preset B", "Preset B", &[(NGX_DLSS_FG_PRESET, 2)]),
            o("Preset C", "Preset C", &[(NGX_DLSS_FG_PRESET, 3)]),
            o("Preset D", "Preset D", &[(NGX_DLSS_FG_PRESET, 4)]),
            o("Preset E", "Preset E", &[(NGX_DLSS_FG_PRESET, 5)]),
            o("Preset F", "Preset F", &[(NGX_DLSS_FG_PRESET, 6)]),
        ]),
    },
    Item {
        section: Section::DlssFg,
        pl: "Tryb generowania klatek",
        en: "Frame generation mode",
        help_pl: "Wymusza tryb generowania klatek. Dynamiczne dobiera liczbę klatek do docelowego FPS.",
        help_en: "Forces the frame generation mode. Dynamic picks the frame count for the target FPS.",
        kind: Kind::Choice(&[
            o("Ustawienie gry", "Game setting", &[(NGX_DLSSG_MODE, 0)]),
            o("Wyłączone", "Off", &[(NGX_DLSSG_MODE, 1)]),
            o("Włączone", "On", &[(NGX_DLSSG_MODE, 2)]),
            o("Automatyczne", "Auto", &[(NGX_DLSSG_MODE, 3)]),
            o("Dynamiczne", "Dynamic", &[(NGX_DLSSG_MODE, 4)]),
        ]),
    },
    Item {
        section: Section::DlssFg,
        pl: "Generowane klatki (mnożnik)",
        en: "Generated frames (multiplier)",
        help_pl: "Ile klatek generować na każdą wyrenderowaną: 1 = 2x, 2 = 3x, 3 = 4x (więcej niż 1 tylko karty RTX 50). 0 = ustawienie gry.",
        help_en: "Generated frames per rendered frame: 1 = 2x, 2 = 3x, 3 = 4x (more than 1 only on RTX 50 cards). 0 = game setting.",
        kind: Kind::Number { id: NGX_DLSSG_MULTI_FRAME_COUNT, min: 0, max: 15, zero_pl: "ustawienie gry", zero_en: "game setting", unit: "" },
    },
    Item {
        section: Section::DlssFg,
        pl: "Docelowy FPS (tryb dynamiczny)",
        en: "Target FPS (dynamic mode)",
        help_pl: "Liczba klatek na sekundę, do której tryb dynamiczny dobiera generowanie. 0 = wyłączone.",
        help_en: "Frame rate the dynamic mode aims for. 0 = off.",
        kind: Kind::Number { id: NGX_DLSSG_DYNAMIC_TARGET_FPS, min: 0, max: 1000, zero_pl: "wyłączony", zero_en: "off", unit: "FPS" },
    },
    Item {
        section: Section::DlssFg,
        pl: "Maks. generowanych klatek (tryb dynamiczny)",
        en: "Max generated frames (dynamic mode)",
        help_pl: "Górna granica mnożnika w trybie dynamicznym. 0 = bez nadpisania.",
        help_en: "Upper limit of the multiplier in dynamic mode. 0 = no override.",
        kind: Kind::Number { id: NGX_DLSSG_DYNAMIC_MULTI_FRAME_COUNT_MAX, min: 0, max: 15, zero_pl: "bez nadpisania", zero_en: "no override", unit: "" },
    },
    Item {
        section: Section::DlssOther,
        pl: "DLAA zamiast DLSS",
        en: "DLAA instead of DLSS",
        help_pl: "Starsze nadpisanie: renderowanie w pełnej rozdzielczości z antyaliasingiem DLSS.",
        help_en: "Older override: full-resolution rendering with DLSS antialiasing.",
        kind: Kind::Choice(&[
            o("Domyślne", "Default", &[(NGX_DLAA_OVERRIDE, 0)]),
            o("Włączone", "On", &[(NGX_DLAA_OVERRIDE, 1)]),
        ]),
    },
    Item {
        section: Section::DlssOther,
        pl: "Tryb Wydajność = Ultra wydajność",
        en: "Performance mode = Ultra Performance",
        help_pl: "Gdy gra wybiera tryb Wydajność, sterownik używa Ultra wydajność.",
        help_en: "When the game picks Performance, the driver uses Ultra Performance.",
        kind: Kind::Choice(&[
            o("Wyłączone", "Off", &[(NGX_DLSS_OPTIMAL_SETTINGS, 0)]),
            o("Włączone", "On", &[(NGX_DLSS_OPTIMAL_SETTINGS, 1)]),
        ]),
    },
    Item {
        section: Section::DlssOther,
        pl: "Nadpisanie w grach ze Streamline",
        en: "Override in Streamline games",
        help_pl: "Pozwala nadpisaniom działać w grach używających NVIDIA Streamline.",
        help_en: "Lets the overrides work in games that use NVIDIA Streamline.",
        kind: Kind::Choice(&[
            o("Wyłączone", "Off", &[(SL_DLSS_OVERRIDE, 0)]),
            o("Włączone", "On", &[(SL_DLSS_OVERRIDE, 1)]),
        ]),
    },
    // --------------------------- Smooth Motion --------------------------
    Item {
        section: Section::SmoothMotion,
        pl: "Smooth Motion",
        en: "Smooth Motion",
        help_pl: "Sterownik dokłada jedną wygenerowaną klatkę między klatkami gry - także w grach bez DLSS Frame Generation. Wymaga karty RTX 40 lub 50. Zwiększa płynność obrazu, ale nie skraca opóźnienia sterowania; najlepiej działa, gdy gra ma stabilne 50-60 klatek/s lub więcej. Nie łącz z generowaniem klatek w samej grze.",
        help_en: "The driver adds one generated frame between the game's frames - also in games without DLSS Frame Generation. Needs an RTX 40 or 50 card. It makes motion smoother but does not shorten input latency; it works best when the game holds a steady 50-60 fps or more. Do not combine it with frame generation inside the game.",
        kind: Kind::Choice(&[
            o("Wyłączone", "Off", &[(SMOOTH_MOTION_ENABLE, 0)]),
            o("Włączone", "On", &[(SMOOTH_MOTION_ENABLE, 1)]),
        ]),
    },
    Item {
        section: Section::SmoothMotion,
        pl: "Smooth Motion - dozwolone API",
        en: "Smooth Motion - allowed APIs",
        help_pl: "W których rodzajach gier Smooth Motion może działać. Dla wielu gier Nvidia ma tu własną wartość; zmień ją tylko wtedy, gdy Smooth Motion nie włącza się mimo ustawienia powyżej.",
        help_en: "Which kinds of games Smooth Motion may run in. Nvidia ships its own value for many games; change it only when Smooth Motion does not turn on despite the setting above.",
        kind: Kind::Choice(&[
            o("Żadne", "None", &[(SMOOTH_MOTION_APIS, 0)]),
            o("DirectX 12", "DirectX 12", &[(SMOOTH_MOTION_APIS, 1)]),
            o("DirectX 11", "DirectX 11", &[(SMOOTH_MOTION_APIS, 2)]),
            o("DirectX 12 i 11", "DirectX 12 and 11", &[(SMOOTH_MOTION_APIS, 3)]),
            o("Vulkan", "Vulkan", &[(SMOOTH_MOTION_APIS, 4)]),
            o("DirectX 12 i Vulkan", "DirectX 12 and Vulkan", &[(SMOOTH_MOTION_APIS, 5)]),
            o("DirectX 11 i Vulkan", "DirectX 11 and Vulkan", &[(SMOOTH_MOTION_APIS, 6)]),
            o("Wszystkie", "All", &[(SMOOTH_MOTION_APIS, 7)]),
        ]),
    },
];

/// Czy karta o tej nazwie to RTX serii 20 lub 30 (albo ich odpowiednik do
/// pracy: Quadro RTX, RTX A2000-A6000). Sterownik nie wykonuje na nich DLSS
/// Frame Generation - wymaga ono serii 40 lub nowszej.
pub fn no_frame_generation(gpu: &str) -> bool {
    let n = gpu.to_ascii_lowercase();
    // "RTX 2000 Ada" itp. to seria 40 mimo numeru.
    if n.contains(" ada") {
        return false;
    }
    if n.contains("quadro rtx") {
        return true;
    }
    let Some(at) = n.find("rtx ") else { return false };
    let model = n[at + 4..].split_whitespace().next().unwrap_or("");
    if let Some(rest) = model.strip_prefix('a') {
        return rest.len() == 4 && rest.chars().all(|c| c.is_ascii_digit());
    }
    let digits: String = model.chars().take_while(|c| c.is_ascii_digit()).collect();
    matches!(digits.parse::<u32>(), Ok(2000..=3999))
}

#[cfg(test)]
mod frame_generation_tests {
    use super::no_frame_generation;

    #[test]
    fn rtx_20_and_30_have_no_frame_generation() {
        for name in [
            "NVIDIA GeForce RTX 2060",
            "NVIDIA GeForce RTX 2080 SUPER",
            "NVIDIA GeForce RTX 3070 Ti Laptop GPU",
            "NVIDIA GeForce RTX 3090",
            "NVIDIA GeForce RTX 3050",
            "NVIDIA Quadro RTX 5000",
            "NVIDIA RTX A4000",
        ] {
            assert!(no_frame_generation(name), "{name}");
        }
        for name in [
            "NVIDIA GeForce RTX 4060",
            "NVIDIA GeForce RTX 4090 Laptop GPU",
            "NVIDIA GeForce RTX 5070",
            "NVIDIA GeForce RTX 5070 Ti Laptop GPU",
            "NVIDIA RTX 2000 Ada Generation",
            "NVIDIA RTX 4000 Ada Generation",
            "NVIDIA GeForce GTX 1660 Ti",
            "AMD Radeon RX 7800 XT",
            "",
        ] {
            assert!(!no_frame_generation(name), "{name}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// Czy sterownik przyjmuje nowe ustawienia: zapis do tymczasowego profilu
    /// dla nieistniejącego programu, odczyt i usunięcie profilu.
    /// `cargo test catalog_write_probe -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn catalog_write_probe() {
        use crate::nvcp::drs::{Drs, Target};
        let api = std::sync::Arc::new(crate::nvcp::api::Api::load().expect("NVAPI"));
        let mut drs = Drs::open(api).expect("DRS");
        let name = drs.add_program("tunecenter-probe-9f3a.exe").expect("profile");
        let target = Target::Profile(name.clone());
        for (id, value) in [
            (0x1083_5016u32, 20u32), (0x1083_5017, 60), (0x000F_00BA, 1), (0x0005_F543, 1), (0x1083_5000, 1), (0x1035_DB89, 0), (0x002E_D8CD, 1), (0xB0CA_D70F, 1),
            (0xB0D3_84C0, 1), (0xB0CC_0875, 7), (0x1083_5005, 20), (0x00DD_48FB, 1), (0x0043_2F84, 6), (0x00DD_48FC, 800),
            (0x00DD_48FD, 50), (0x00DD_48FE, 0), (0x00DD_48FF, 0), (0x0098_0880, 1), (0x00AB_AB13, 50), (0x00AB_AB22, 50),
        ] {
            let wrote = drs.set_many(&target, &[(id, value)]);
            let read = drs.read_any(&target, id).map(|r| r.map(|r| (r.name, r.kind, r.value)));
            eprintln!("{id:#010X} write {wrote:?} read {read:?}");
            // Przywrócenie musi usunąć wartość z profilu.
            let restored = drs.restore(&target, &[id]);
            let after = drs.read_any(&target, id).map(|r| r.map(|r| (r.value, r.location)));
            eprintln!("           restore {restored:?} -> {after:?}");
        }
        eprintln!("delete: {:?}", drs.delete_profile(&name));
    }

    /// Które ustawienia z interesujących rodzin występują w profilach
    /// sterownika (tylko odczyt): `cargo test catalog_scan_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn catalog_scan_live() {
        use crate::nvcp::drs::{Drs, Target};
        let api = std::sync::Arc::new(crate::nvcp::api::Api::load().expect("NVAPI"));
        let drs = Drs::open(api).expect("DRS");
        let wanted = |id: u32| {
            (id >> 24) == 0xB0 || (id & 0xFFFF_FF00) == 0x1083_5000 || (id & 0xFFFF_FF00) == 0x00DD_4800 || (id & 0xFFFF_0000) == 0x00AB_0000
                || (id & 0xFFFF_0000) == 0x0098_0000 || (id & 0xFFFF_0000) == 0x0043_0000
        };
        let mut seen: HashMap<u32, (usize, Vec<u32>, String)> = HashMap::new();
        let mut targets = vec![Target::Global];
        targets.extend(drs.program_profiles().expect("profiles").into_iter().map(|p| Target::Profile(p.name)));
        eprintln!("{} profiles", targets.len());
        for t in &targets {
            for r in drs.profile_settings(t).unwrap_or_default() {
                if wanted(r.id) {
                    let e = seen.entry(r.id).or_insert((0, Vec::new(), r.name.clone()));
                    e.0 += 1;
                    if let Some(v) = r.value {
                        if !e.1.contains(&v) && e.1.len() < 8 {
                            e.1.push(v);
                        }
                    }
                }
            }
        }
        let mut ids: Vec<_> = seen.into_iter().collect();
        ids.sort();
        for (id, (n, values, name)) in ids {
            eprintln!("{id:#010X} in {n} profiles, values {values:X?}, name {name:?}");
        }
        // Znane sterownikowi z nazwy.
        for id in drs.all_ids() {
            let name = drs.name_of(id).unwrap_or_default().to_lowercase();
            if ["smooth", "background", "idle", "hdr", "vibrance", "rtx", "limit", "latency", "frame gen", "motion"].iter().any(|k| name.contains(k)) {
                eprintln!("named {id:#010X} {name:?} defaults {:X?}", drs.defaults(id));
            }
            if wanted(id) {
                eprintln!("known {id:#010X} {:?}", drs.name_of(id));
            }
        }
    }

    /// Co sterownik tego komputera wie o nowych ustawieniach (tylko odczyt):
    /// `cargo test catalog_ids_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn catalog_ids_live() {
        let api = std::sync::Arc::new(crate::nvcp::api::Api::load().expect("NVAPI"));
        let drs = crate::nvcp::drs::Drs::open(api).expect("DRS");
        for id in [
            0x0005_F543u32, 0x1083_5000, 0x007B_A09E, 0xB0D3_84C0, 0xB0CC_0875, 0xB03A_4546, 0xB03A_4547, 0x1083_5005, 0x00DD_48FB, 0x0043_2F84, 0x00DD_48FC, 0x00DD_48FD,
            0x00DD_48FE, 0x00DD_48FF, 0x0098_0880, 0x00AB_AB13, 0x00AB_AB22,
        ] {
            let read = drs.read_any(&crate::nvcp::drs::Target::Global, id);
            eprintln!(
                "{id:#010X} name {:?} defaults {:X?} global {:?}",
                drs.name_of(id),
                drs.defaults(id),
                read.map(|r| r.map(|r| (r.kind, r.value, r.predefined)))
            );
        }
    }

    #[test]
    fn every_item_has_options_and_texts() {
        for item in ITEMS.iter().chain(GSYNC_ITEMS).chain(SHADER_ITEMS) {
            assert!(!item.pl.is_empty() && !item.en.is_empty());
            assert!(!item.ids().is_empty(), "{}", item.pl);
            if let Kind::Choice(opts) = &item.kind {
                assert!(opts.len() >= 2, "{}", item.pl);
                for opt in opts.iter() {
                    assert!(!opt.writes.is_empty(), "{} / {}", item.pl, opt.pl);
                }
            }
            if let Kind::Number { min, max, .. } = &item.kind {
                assert!(min < max);
            }
        }
    }

    #[test]
    fn composite_vsync_options_are_distinguished() {
        let Kind::Choice(opts) = &ITEMS[0].kind else {
            panic!()
        };
        let read = |pairs: &[(u32, u32)]| {
            let map: HashMap<u32, u32> = pairs.iter().copied().collect();
            current_option(opts, |id| map.get(&id).copied())
        };
        assert_eq!(
            read(&[(VSYNCMODE, VSYNC_PASSIVE), (VSYNCTEARCONTROL, TEAR_DISABLE)]),
            Some(0)
        );
        assert_eq!(
            read(&[(VSYNCMODE, VSYNC_FORCEON), (VSYNCTEARCONTROL, TEAR_DISABLE)]),
            Some(2)
        );
        assert_eq!(
            read(&[(VSYNCMODE, VSYNC_FORCEON), (VSYNCTEARCONTROL, TEAR_ENABLE)]),
            Some(3)
        );
        assert_eq!(read(&[(VSYNCMODE, VSYNC_VIRTUAL)]), Some(5));
        // Nieznane połączenie nie udaje żadnej opcji.
        assert_eq!(read(&[(VSYNCMODE, 0x1234)]), None);
    }

    #[test]
    fn anisotropic_app_wins_over_level() {
        let aniso = ITEMS
            .iter()
            .find(|i| i.en == "Anisotropic filtering")
            .unwrap();
        let Kind::Choice(opts) = &aniso.kind else {
            panic!()
        };
        let map: HashMap<u32, u32> = [(ANISO_MODE_SELECTOR, 0), (ANISO_MODE_LEVEL, 16)].into();
        assert_eq!(current_option(opts, |id| map.get(&id).copied()), Some(0));
        let map: HashMap<u32, u32> = [(ANISO_MODE_SELECTOR, 1), (ANISO_MODE_LEVEL, 16)].into();
        assert_eq!(current_option(opts, |id| map.get(&id).copied()), Some(5));
    }

    #[test]
    fn ids_cover_all_written_settings() {
        let vsync = &ITEMS[0];
        assert_eq!(vsync.ids(), {
            let mut v = vec![VSYNCMODE, VSYNCTEARCONTROL];
            v.sort_unstable();
            v
        });
    }
}

// ------------------ uwagi o opóźnieniu (ukryte limity, sprzeczności) --------
//
// Identyfikatory limitów z `NvApiDriverSettings.h` (limit przy bezczynności,
// limit programu na baterii, tryb cichy producenta) i z listy projektu
// nvidiaProfileInspector (Whisper Mode, Battery Boost). Sprzeczności według
// dokumentacji NVIDIA Streamline (dynamiczne generowanie klatek nie działa z
// innymi ogranicznikami ani V-Sync) i pomiarów (sam V-Sync bez limitu: ok.
// +30 ms przy 120 Hz; Ultra razem z limitem przy nieobciążonej karcie: +5 ms).

/// Battery Boost: limit FPS na baterii (bit 28 = włączony, niżej FPS).
pub const BATTERY_BOOST: u32 = 0x1011_5C89;
/// Whisper Mode: limit FPS przy zasilaniu z sieci, dla cichszej pracy.
pub const WHISPER_MODE: u32 = 0x1011_5C8A;
pub const WHISPER_MODE_APP_FPS: u32 = 0x1011_5C8B;
pub const BATTERY_BOOST_APP_FPS: u32 = 0x1011_5C8C;
/// Tryb cichy producenta laptopa (XQM).
pub const EXTERNAL_QUIET_MODE: u32 = 0x1011_5C8D;
/// Limit FPS, gdy sterownik uzna grę za bezczynną, i czas (s) do jego włączenia.
pub const APPIDLE_DYNAMIC_FRL_FPS: u32 = 0x1083_5016;
pub const APPIDLE_DYNAMIC_FRL_THRESHOLD_TIME: u32 = 0x1083_5017;

/// Ustawienia czytane przez `latency_notes`.
pub const NOTE_IDS: &[u32] = &[
    BATTERY_BOOST,
    WHISPER_MODE,
    WHISPER_MODE_APP_FPS,
    BATTERY_BOOST_APP_FPS,
    EXTERNAL_QUIET_MODE,
    APPIDLE_DYNAMIC_FRL_FPS,
    APPIDLE_DYNAMIC_FRL_THRESHOLD_TIME,
    VSYNCMODE,
    FRL_FPS,
    ULL_ENABLED,
    NGX_DLSSG_MODE,
    SMOOTH_MOTION_ENABLE,
];

/// Uwaga o ustawieniu, które ogranicza FPS albo podnosi opóźnienie.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    WhisperMode(u32),
    BatteryBoost(u32),
    QuietMode,
    IdleLimit { fps: u32, secs: u32 },
    /// V-Sync wymuszony w sterowniku bez limitu FPS i bez trybu Ultra.
    VsyncNoCap,
    /// Limit nie jest poniżej odświeżania ekranu.
    CapNotBelowRefresh { cap: u32, hz: u32 },
    UltraWithCap,
    DynamicFgWithCap,
    DynamicFgWithVsync,
    SmoothMotionOnFg,
}

/// FPS z ustawień limitu (dolne 10 bitów; bit 28 to tylko „włączony”).
fn cap_fps(v: u32) -> u32 {
    v & 0x3FF
}

/// Uwagi dla profilu: `value` zwraca obowiązującą wartość ustawienia (0, gdy
/// nieustawione), `refresh_hz` - najwyższe odświeżanie ekranu, jeśli znane.
pub fn latency_notes(value: &dyn Fn(u32) -> u32, refresh_hz: Option<u32>) -> Vec<Note> {
    let mut out = Vec::new();
    let whisper = [WHISPER_MODE_APP_FPS, WHISPER_MODE].iter().map(|id| cap_fps(value(*id))).find(|f| *f != 0);
    if let Some(fps) = whisper {
        out.push(Note::WhisperMode(fps));
    }
    let battery = [BATTERY_BOOST_APP_FPS, BATTERY_BOOST].iter().map(|id| cap_fps(value(*id))).find(|f| *f != 0);
    if let Some(fps) = battery {
        out.push(Note::BatteryBoost(fps));
    }
    if value(EXTERNAL_QUIET_MODE) == 1 {
        out.push(Note::QuietMode);
    }
    let idle = cap_fps(value(APPIDLE_DYNAMIC_FRL_FPS));
    if idle != 0 {
        out.push(Note::IdleLimit { fps: idle, secs: value(APPIDLE_DYNAMIC_FRL_THRESHOLD_TIME) });
    }
    let vsync = value(VSYNCMODE);
    let vsync_on = matches!(vsync, VSYNC_FORCEON | VSYNC_FLIPINTERVAL2 | 0x7127_1021 | 0x1324_5256);
    let cap = cap_fps(value(FRL_FPS));
    let ultra = value(ULL_ENABLED) == 1;
    let dynamic_fg = value(NGX_DLSSG_MODE) == 4;
    if dynamic_fg {
        // Tryb dynamiczny ma własny ogranicznik - inne z nim kolidują.
        if cap != 0 {
            out.push(Note::DynamicFgWithCap);
        }
        if vsync_on {
            out.push(Note::DynamicFgWithVsync);
        }
    } else {
        // Ultra samo ogranicza FPS tuż pod odświeżaniem przy G-SYNC + V-Sync.
        if vsync_on && cap == 0 && !ultra {
            out.push(Note::VsyncNoCap);
        }
        if let (true, Some(hz)) = (vsync_on && cap != 0, refresh_hz) {
            if cap >= hz {
                out.push(Note::CapNotBelowRefresh { cap, hz });
            }
        }
        if ultra && cap != 0 {
            out.push(Note::UltraWithCap);
        }
    }
    if value(SMOOTH_MOTION_ENABLE) == 1 && matches!(value(NGX_DLSSG_MODE), 2 | 4) {
        out.push(Note::SmoothMotionOnFg);
    }
    out
}

impl Note {
    pub fn text(&self) -> String {
        use crate::i18n::tr;
        match self {
            Note::WhisperMode(fps) => crate::trf!(
                "Whisper Mode ogranicza gry do {fps} FPS, żeby laptop był cichszy. Wyłącz go w aplikacji NVIDIA, jeśli chcesz pełnej wydajności.",
                "Whisper Mode caps games at {fps} FPS to keep the laptop quieter. Turn it off in the NVIDIA app for full performance."
            ),
            Note::BatteryBoost(fps) => crate::trf!(
                "Battery Boost ogranicza gry do {fps} FPS na baterii.",
                "Battery Boost caps games at {fps} FPS on battery."
            ),
            Note::QuietMode => tr(
                "Włączony jest tryb cichy producenta laptopa - karta pracuje z obniżoną wydajnością.",
                "The laptop maker's quiet mode is on - the card runs at reduced performance.",
            )
            .to_owned(),
            Note::IdleLimit { fps, secs } => crate::trf!(
                "Sterownik ogranicza grę do {fps} FPS po {secs} s bez ruchu myszy i klawiatury; pierwsza klatka po powrocie może się zaciąć.",
                "The driver caps the game at {fps} FPS after {secs} s without mouse or keyboard input; the first frame after you return may hitch."
            ),
            Note::VsyncNoCap => tr(
                "V-Sync jest wymuszony w sterowniku bez limitu FPS. Sam V-Sync dodaje opóźnienie (w pomiarach ok. 30 ms przy 120 Hz). Ustaw maksymalną liczbę klatek o 3 lub więcej poniżej odświeżania ekranu.",
                "V-Sync is forced in the driver with no FPS limit. V-Sync alone adds latency (about 30 ms at 120 Hz in measurements). Set the max frame rate 3 or more below the display's refresh rate.",
            )
            .to_owned(),
            Note::CapNotBelowRefresh { cap, hz } => crate::trf!(
                "Limit {cap} FPS nie jest poniżej odświeżania ekranu ({hz} Hz), więc gra dochodzi do V-Sync i opóźnienie rośnie. Ustaw limit o 3 lub więcej niżej.",
                "The {cap} FPS limit is not below the display's refresh rate ({hz} Hz), so the game reaches V-Sync and latency rises. Set the limit 3 or more lower."
            ),
            Note::UltraWithCap => tr(
                "Tryb małego opóźnienia Ultra razem z limitem FPS: przy nieobciążonej karcie Ultra nie pomaga, a w jednym pomiarze dodał ok. 5 ms. Przy limicie wystarczy „Włączony”.",
                "Low Latency Mode Ultra together with an FPS limit: with the card not fully loaded Ultra does not help, and in one measurement it added about 5 ms. With a limit, \"On\" is enough.",
            )
            .to_owned(),
            Note::DynamicFgWithCap => tr(
                "Dynamiczne generowanie klatek razem z limitem FPS sterownika: NVIDIA podaje, że tryb dynamiczny działa tylko z własnym ogranicznikiem, a inne mogą dawać nieprzewidziane wyniki. Wyłącz limit albo tryb dynamiczny.",
                "Dynamic frame generation together with the driver FPS limit: NVIDIA states that Dynamic mode works only with its own limiter and others may give unexpected results. Turn off the limit or Dynamic mode.",
            )
            .to_owned(),
            Note::DynamicFgWithVsync => tr(
                "Dynamiczne generowanie klatek razem z V-Sync wymuszonym w sterowniku: NVIDIA podaje, że te ustawienia ze sobą nie współpracują.",
                "Dynamic frame generation together with V-Sync forced in the driver: NVIDIA states these do not work together.",
            )
            .to_owned(),
            Note::SmoothMotionOnFg => tr(
                "Smooth Motion i generowanie klatek DLSS są włączone naraz. Każde dodaje opóźnienie (Smooth Motion ok. 10 ms), a razem w jednym pomiarze podniosły je z 40 do 100 ms. Zostaw jedno.",
                "Smooth Motion and DLSS frame generation are both on. Each adds latency (Smooth Motion about 10 ms), and together they raised it from 40 to 100 ms in one measurement. Keep one.",
            )
            .to_owned(),
        }
    }
}

/// Powody, dla których karta obniża teraz wydajność
/// (`NvAPI_GPU_GetPerfDecreaseInfo`, maska bitów).
pub fn perf_decrease_text(mask: u32) -> Vec<&'static str> {
    use crate::i18n::tr;
    [
        (0x1, tr("ochrona przed przegrzaniem", "thermal protection")),
        (0x2, tr("ograniczenie mocy", "power control")),
        (0x4, tr("praca na baterii", "running on battery")),
        (0x8, tr("ograniczenie zlecone przez program", "limit requested by software")),
        (0x10, tr("za słabe zasilanie", "insufficient power")),
    ]
    .into_iter()
    .filter(|(bit, _)| mask & bit != 0)
    .map(|(_, text)| text)
    .collect()
}

#[cfg(test)]
mod note_tests {
    use super::*;
    use std::collections::HashMap;

    fn notes(pairs: &[(u32, u32)], hz: Option<u32>) -> Vec<Note> {
        let map: HashMap<u32, u32> = pairs.iter().copied().collect();
        latency_notes(&|id| map.get(&id).copied().unwrap_or(0), hz)
    }

    #[test]
    fn clean_setups_have_no_notes() {
        assert!(notes(&[], Some(280)).is_empty());
        // G-SYNC + V-Sync + limit pod odświeżaniem: zalecany układ.
        assert!(notes(&[(VSYNCMODE, VSYNC_FORCEON), (FRL_FPS, 270)], Some(280)).is_empty());
        // V-Sync + Ultra: Ultra samo ogranicza FPS pod odświeżaniem.
        assert!(notes(&[(VSYNCMODE, VSYNC_FORCEON), (ULL_ENABLED, 1)], Some(280)).is_empty());
        // V-Sync wyłączony, limit dowolny.
        assert!(notes(&[(VSYNCMODE, VSYNC_FORCEOFF), (FRL_FPS, 300)], Some(280)).is_empty());
    }

    #[test]
    fn hidden_caps() {
        assert_eq!(notes(&[(WHISPER_MODE, 0x1000_0000 | 60)], None), vec![Note::WhisperMode(60)]);
        // Limit programu ma pierwszeństwo przed globalnym.
        assert_eq!(notes(&[(WHISPER_MODE, 60), (WHISPER_MODE_APP_FPS, 40)], None), vec![Note::WhisperMode(40)]);
        assert_eq!(notes(&[(BATTERY_BOOST, 0x1000_001E)], None), vec![Note::BatteryBoost(30)]);
        assert_eq!(notes(&[(EXTERNAL_QUIET_MODE, 1)], None), vec![Note::QuietMode]);
        assert_eq!(
            notes(&[(APPIDLE_DYNAMIC_FRL_FPS, 20), (APPIDLE_DYNAMIC_FRL_THRESHOLD_TIME, 300)], None),
            vec![Note::IdleLimit { fps: 20, secs: 300 }]
        );
    }

    #[test]
    fn conflicts() {
        assert_eq!(notes(&[(VSYNCMODE, VSYNC_FORCEON)], Some(144)), vec![Note::VsyncNoCap]);
        assert_eq!(notes(&[(VSYNCMODE, VSYNC_FORCEON), (FRL_FPS, 144)], Some(144)), vec![Note::CapNotBelowRefresh { cap: 144, hz: 144 }]);
        // Bez znanego odświeżania nie oceniamy limitu.
        assert!(notes(&[(VSYNCMODE, VSYNC_FORCEON), (FRL_FPS, 144)], None).is_empty());
        assert_eq!(notes(&[(ULL_ENABLED, 1), (FRL_FPS, 120)], Some(144)), vec![Note::UltraWithCap]);
        assert_eq!(
            notes(&[(NGX_DLSSG_MODE, 4), (FRL_FPS, 120), (VSYNCMODE, VSYNC_FORCEON)], Some(144)),
            vec![Note::DynamicFgWithCap, Note::DynamicFgWithVsync]
        );
        assert_eq!(notes(&[(SMOOTH_MOTION_ENABLE, 1), (NGX_DLSSG_MODE, 2)], None), vec![Note::SmoothMotionOnFg]);
        assert!(notes(&[(SMOOTH_MOTION_ENABLE, 1)], None).is_empty());
        // Każda uwaga ma tekst w obu językach.
        for n in [Note::WhisperMode(60), Note::QuietMode, Note::VsyncNoCap, Note::UltraWithCap, Note::SmoothMotionOnFg] {
            assert!(n.text().len() > 20);
        }
        assert_eq!(perf_decrease_text(0x5).len(), 2);
        assert!(perf_decrease_text(0).is_empty());
    }
}
