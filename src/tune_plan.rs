//! Plany zasilania na czas gry instalowane razem z programem (instalator
//! wywołuje `tunecenter.exe --install-power-plan`): "Intel Power Plan" na
//! procesorach Intel i "AMD Power Plan" na procesorach AMD.
//!
//! Plan powstaje jako kopia planu "Zrównoważony" o stałym GUID, a potem
//! dostaje ustawienia z tabeli. Ustawienia, których Windows na danym
//! komputerze nie przyjmie (inny sprzęt, wartość poza zakresem), są pomijane.
//! Istniejący plan o tym GUID zostaje bez zmian - użytkownik mógł go dostroić.
//!
//! Intel: m.in. EPP 0 dla rdzeni P i E (szybsze podnoszenie taktowania -
//! w Tune Mark czas klatki równiejszy o 12 %, opóźnienie -7,5 %), minimalny
//! stan procesora 100 %, tylko płytkie stany bezczynności, bez oszczędzania
//! energii łącza PCI Express, USB i dysków.
//!
//! AMD: te same ustawienia łączy, USB, dysków i uśpienia oraz EPP 0 i
//! agresywny tryb zwiększania wydajności, ale parkowanie rdzeni, stany
//! bezczynności, minimalny stan procesora i typ planu zostają jak w planie
//! "Zrównoważony". Sterownik chipsetu AMD na Ryzenach z dwoma blokami rdzeni
//! (zwłaszcza X3D) parkuje na czas gry drugi blok - plan bez parkowania
//! (Wysoka wydajność) to psuje, a głębokie uśpienie pozostałych rdzeni jest
//! potrzebne do najwyższego taktowania pojedynczych rdzeni. Plan AMD nie był
//! sprawdzony na sprzęcie AMD.
//!
//! "Eco Power Plan" (każdy procesor) to plan na czas poza grą: "Zrównoważony"
//! z limitem 3,5 GHz dla szybkich rdzeni i EPP 50. Zmierzone na i7-13850HX
//! (A/B/A/B wobec "Zrównoważonego"): procesor przy przewijaniu strony 41,6 ->
//! 32,3 W przy tej samej płynności, przebudowa ciężkiej strony 74 -> 107 ms,
//! Speedometer 3 -22 %; w spoczynku bez zmian, a przy pełnym obciążeniu energia
//! +8 % (praca trwa dłużej). Parkowanie rdzeni nie dawało oszczędności, a
//! kierowanie pracy na rdzenie E dawało podobną przy wolniejszych krótkich
//! zadaniach - dlatego ich tu nie ma.

/// Plan do zainstalowania.
pub struct Plan {
    /// Stały identyfikator planu (ten sam na każdym komputerze).
    pub guid: &'static str,
    pub name: &'static str,
    description: (&'static str, &'static str),
    kind: Kind,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Intel,
    Amd,
    Eco,
}

/// Plan oszczędny na czas poza grą.
pub const ECO: Plan = Plan {
    guid: "b2ccb566-93d9-4846-89ff-83c7c8a27803",
    name: "Eco Power Plan",
    description: (
        "Plan Tune Center poza grą: Zrównoważony z limitem 3,5 GHz i łagodniejszym podnoszeniem zegarów.",
        "Tune Center plan outside games: Balanced with a 3.5 GHz limit and gentler clock boosting.",
    ),
    kind: Kind::Eco,
};

/// Limit zegara w planie Eco (MHz).
const ECO_MHZ: u32 = 3500;
/// EPP dla wszystkich klas rdzeni w planie Eco (sieć, bateria).
const ECO_EPP: &[(&str, &str, u32, u32)] = &[
    (SUB_PROCESSOR, "36687f9e-e3a5-4dbf-b1dc-15eb381c6863", 50, 60),
    (SUB_PROCESSOR, "36687f9e-e3a5-4dbf-b1dc-15eb381c6864", 50, 60),
    (SUB_PROCESSOR, "36687f9e-e3a5-4dbf-b1dc-15eb381c6865", 50, 60),
];
/// Maksymalna częstotliwość: klasa 0 (rdzenie E, a w procesorze z jednym
/// rodzajem rdzeni - wszystkie) oraz klasy 1 i 2 (rdzenie P).
const MAX_FREQ_ALL: &[(&str, &str, u32, u32)] = &[(SUB_PROCESSOR, "75b0ae3f-bce0-45a7-8c89-c9611c25e100", ECO_MHZ, ECO_MHZ)];
/// Procesor hybrydowy: limit tylko dla rdzeni P, bez parkowania rdzeni
/// (w pomiarze nic nie oszczędzało, a zadania na 8 wątkach zwalniały).
const HYBRID: &[(&str, &str, u32, u32)] = &[
    (SUB_PROCESSOR, "75b0ae3f-bce0-45a7-8c89-c9611c25e101", ECO_MHZ, ECO_MHZ),
    (SUB_PROCESSOR, "75b0ae3f-bce0-45a7-8c89-c9611c25e102", ECO_MHZ, ECO_MHZ),
    (SUB_PROCESSOR, "0cc5b647-c1df-4637-891a-dec35c318583", 100, 100),
    (SUB_PROCESSOR, "0cc5b647-c1df-4637-891a-dec35c318584", 100, 100),
];

fn eco_settings(hybrid: bool) -> Vec<(&'static str, &'static str, u32, u32)> {
    ECO_EPP.iter().chain(if hybrid { HYBRID } else { MAX_FREQ_ALL }).copied().collect()
}

pub const INTEL: Plan = Plan {
    guid: "b2ccb566-93d9-4846-89ff-83c7c8a27801",
    name: "Intel Power Plan",
    description: (
        "Plan Tune Center na czas gry (Intel): EPP 0, pełne taktowanie, bez oszczędzania energii łączy.",
        "Tune Center plan for gaming (Intel): EPP 0, full clock speed, no link power saving.",
    ),
    kind: Kind::Intel,
};

pub const AMD: Plan = Plan {
    guid: "b2ccb566-93d9-4846-89ff-83c7c8a27802",
    name: "AMD Power Plan",
    description: (
        "Plan Tune Center na czas gry (AMD): EPP 0, bez oszczędzania energii łączy, parkowanie rdzeni jak w planie Zrównoważony.",
        "Tune Center plan for gaming (AMD): EPP 0, no link power saving, core parking as in Balanced.",
    ),
    kind: Kind::Amd,
};

/// Identyfikator planu Intel (dawniej "Tune Power Plan").
pub const GUID: &str = INTEL.guid;
/// Nazwa planu Intel w wersjach 0.66.x.
const OLD_NAME: &str = "Tune Power Plan";
pub const ARG: &str = "--install-power-plan";
/// Plan "Zrównoważony" - jest w każdym Windows (także z Modern Standby).
const BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";
/// Podgrupa ustawień procesora i ustawienie "typ planu zasilania".
const SUB_PROCESSOR: &str = "54533251-82be-4824-96c1-47b60b740d00";
const PERSONALITY: &str = "245d8541-3943-4422-b025-13a784f679b7";
/// Ustawienia procesora w planie AMD: EPP 0 i agresywny tryb zwiększania
/// wydajności; reszta zostaje z planu "Zrównoważony".
const AMD_PROCESSOR: &[(&str, &str, u32, u32)] = &[
    (SUB_PROCESSOR, "36687f9e-e3a5-4dbf-b1dc-15eb381c6863", 0, 50),
    (SUB_PROCESSOR, "be337238-0d82-4146-a960-4f3749d470c7", 2, 2),
];
/// Ustawienia procesora, które w planie AMD wracają do wartości domyślnych
/// Windows (albo dostarczonych przez sterownik chipsetu): parkowanie rdzeni,
/// minimalny stan procesora i wyłączenie stanów bezczynności. Plan
/// "Zrównoważony", z którego powstaje kopia, mógł mieć je już zmienione.
const AMD_DEFAULTS: &[&str] = &[
    "0cc5b647-c1df-4637-891a-dec35c318583",
    "0cc5b647-c1df-4637-891a-dec35c318584",
    "893dee8e-2bef-41e0-89c6-b55d0929964c",
    "893dee8e-2bef-41e0-89c6-b55d0929964d",
    "5d76a2ca-e8c0-402f-a133-2158492d58ad",
];

/// Plan dla procesora tego komputera.
pub fn for_this_cpu() -> &'static Plan {
    if crate::cpu::cpu_info().amd {
        &AMD
    } else {
        &INTEL
    }
}

impl Plan {
    /// Ustawienia planu: (podgrupa, ustawienie, prąd sieciowy, bateria).
    pub fn settings(&self) -> Vec<(&'static str, &'static str, u32, u32)> {
        match self.kind {
            Kind::Eco => eco_settings(crate::irq::game_cores().is_some_and(|g| g.1 == crate::irq::GameCores::Performance)),
            Kind::Amd => SETTINGS.iter().filter(|s| s.0 != SUB_PROCESSOR && s.1 != PERSONALITY).chain(AMD_PROCESSOR).copied().collect(),
            Kind::Intel => SETTINGS.to_vec(),
        }
    }

    fn description(&self) -> &'static str {
        crate::i18n::tr(self.description.0, self.description.1)
    }
}

/// (podgrupa, ustawienie, prąd sieciowy, bateria).
#[rustfmt::skip]
const SETTINGS: &[(&str, &str, u32, u32)] = &[
    ("fea3413e-7e05-4911-9a71-700331f1c294", "245d8541-3943-4422-b025-13a784f679b7", 0x00000001, 0x00000002), // Typ planu zasilania
    ("fea3413e-7e05-4911-9a71-700331f1c294", "4faab71a-92e5-4726-b531-224559672d19", 0x00000000, 0x00000001), // Zasady bezczynności urządzeń
    ("fea3413e-7e05-4911-9a71-700331f1c294", "68afb2d9-ee95-47a8-8f50-4115088073b1", 0x00000000, 0x00000000), // Tryb wstrzymania bez zachowania połączenia
    ("fea3413e-7e05-4911-9a71-700331f1c294", "f15576e8-98b7-4186-b944-eafa664402d9", 0x00000001, 0x00000002), // Łączność sieciowa w stanie wstrzymania
    ("0012ee47-9041-4b5d-9b77-535fba8b1442", "0b2d69d7-a2a1-449c-9680-f91c70521c60", 0x00000000, 0x00000001), // AHCI Link Power Management - HIPM/DIPM
    ("0012ee47-9041-4b5d-9b77-535fba8b1442", "51dea550-bb38-4bc4-991b-eacf37be5ec8", 0x00000064, 0x00000064), // Maksymalny poziom zasilania
    ("0012ee47-9041-4b5d-9b77-535fba8b1442", "6738e2c4-e8a5-4a42-b16a-e040e769756e", 0x00000000, 0x00000000), // Wyłącz dysk twardy po
    ("0012ee47-9041-4b5d-9b77-535fba8b1442", "80e3c60e-bb94-4ad8-bbe0-0d3195efc663", 0x00000000, 0x0000001e), // Czas ignorowania serii dysku twardego
    ("0012ee47-9041-4b5d-9b77-535fba8b1442", "d3d55efd-c1ff-424e-9dc3-441be7833010", 0x000007d0, 0x000003e8), // Secondary NVMe Idle Timeout
    ("0012ee47-9041-4b5d-9b77-535fba8b1442", "d639518a-e56d-4345-8af2-b9f32fb26109", 0x000000c8, 0x00000064), // Primary NVMe Idle Timeout
    ("0012ee47-9041-4b5d-9b77-535fba8b1442", "dab60367-53fe-4fbc-825e-521d069d2456", 0x00000000, 0x00000064), // AHCI Link Power Management - Adaptive
    ("0012ee47-9041-4b5d-9b77-535fba8b1442", "dbc9e238-6de9-49e3-92cd-8c2b4946b472", 0x00000000, 0x00000064), // Secondary NVMe Power State Transition Latency Tolerance
    ("0012ee47-9041-4b5d-9b77-535fba8b1442", "fc7372b6-ab2d-43ee-8797-15e9841f2cca", 0x00000001, 0x00000000), // NVMe NOPPME
    ("0012ee47-9041-4b5d-9b77-535fba8b1442", "fc95af4d-40e7-4b6d-835a-56d131dbc80e", 0x00000000, 0x00000032), // Primary NVMe Power State Transition Latency Tolerance
    ("19cbb8fa-5279-450e-9fac-8a3d5fedd0c1", "12bbebe6-58d6-4636-95bb-3217ef867c1a", 0x00000000, 0x00000002), // Moduł oszczędzania energii
    ("238c9fa8-0aad-41ed-83f4-97be242c8f20", "1a34bdc3-7e6b-442e-a9d0-64b6ef378e84", 0x00000000, 0x00000000), // Łagodzenie starszej wersji RTC
    ("238c9fa8-0aad-41ed-83f4-97be242c8f20", "25dfa149-5dd1-4736-b5ab-e8a37b5b8187", 0x00000001, 0x00000000), // Zezwalaj na zasady trybu pozornego uśpienia
    ("238c9fa8-0aad-41ed-83f4-97be242c8f20", "29f6c1db-86da-48c5-9fdb-f2b67b1f44da", 0x00000000, 0x00000258), // Uśpij po
    ("238c9fa8-0aad-41ed-83f4-97be242c8f20", "7bc4a2f9-d8fc-4469-b07b-33eb785aaca0", 0x00000078, 0x00000078), // Limit czasu nienadzorowanego uśpienia systemu
    ("238c9fa8-0aad-41ed-83f4-97be242c8f20", "94ac6d29-73ce-41a6-809f-6363ba21b47e", 0x00000001, 0x00000001), // Zezwalaj na stan uśpienia hybrydowego
    ("238c9fa8-0aad-41ed-83f4-97be242c8f20", "9d7815a6-7ee4-497e-8888-515a05f02364", 0x00000000, 0x00000000), // Hibernacja po
    ("238c9fa8-0aad-41ed-83f4-97be242c8f20", "a4b195f5-8225-47d8-8012-9d41369786e2", 0x00000001, 0x00000001), // Zezwalaj na zasadę wymaganego systemu
    ("238c9fa8-0aad-41ed-83f4-97be242c8f20", "abfc2519-3608-4c2a-94ea-171b0ed546ab", 0x00000001, 0x00000001), // Zezwalaj na stany wstrzymania
    ("238c9fa8-0aad-41ed-83f4-97be242c8f20", "bd3b718a-0680-4d9d-8ab2-e1d2b4ac806d", 0x00000001, 0x00000000), // Zezwalaj na wznawianie pracy według czasomierza
    ("238c9fa8-0aad-41ed-83f4-97be242c8f20", "d4c1d4c8-d5cc-43d3-b83e-fc51215cb04d", 0x00000000, 0x00000001), // Zezwalaj na stan uśpienia przy otwartych zdalnie plikach
    ("2a737441-1930-4402-8d77-b2bebba308a3", "0853a681-27c8-4100-a2fd-82013e970683", 0x00000032, 0x00000032), // Hub Selective Suspend Timeout
    ("2a737441-1930-4402-8d77-b2bebba308a3", "48e6b7a6-50f5-4782-a5d4-53bb8f07e226", 0x00000000, 0x00000001), // Ustawienie wstrzymania selektywnego USB
    ("2a737441-1930-4402-8d77-b2bebba308a3", "498c044a-201b-4631-a522-5c744ed4e678", 0x00000001, 0x00000000), // Setting IOC on all TDs
    ("2a737441-1930-4402-8d77-b2bebba308a3", "d4e98f31-5ffe-4ce1-be31-1b38b384c009", 0x00000000, 0x00000002), // USB 3 Link Power Mangement
    ("2e601130-5351-4d9d-8e04-252966bad054", "3166bc41-7e98-4e03-b34e-ec0f5f2b218e", 0xffffffff, 0x0000012c), // Limit czasu żądania zasilania wymagania wykonania
    ("2e601130-5351-4d9d-8e04-252966bad054", "c36f0eb4-2988-4a70-8eee-0884fc2c2433", 0x00000000, 0x0000ea60), // Limit czasu łączenia we-wy
    ("2e601130-5351-4d9d-8e04-252966bad054", "c42b79aa-aa3a-484b-a98f-2cf32aa90a28", 0x00000000, 0x00000000), // Rozdzielczość czasomierza odporności w stanie bezczynności procesora
    ("2e601130-5351-4d9d-8e04-252966bad054", "d502f7ee-1dc7-4efd-a55d-f04b6f5c0545", 0x00000001, 0x00000001), // Głębokie uśpienie włączone/wyłączone
    ("48672f38-7a9a-4bb2-8bf8-3d85be19de4e", "2bfc24f9-5ea2-4801-8213-3dbae01aa39d", 0x00000000, 0x00000000), // Tryb sterowania przerwaniami
    ("48672f38-7a9a-4bb2-8bf8-3d85be19de4e", "73cde64d-d720-4bb2-a860-c755afe77ef2", 0x00000032, 0x00000032), // Obciążenie docelowe
    ("48672f38-7a9a-4bb2-8bf8-3d85be19de4e", "d6ba4903-386f-4c2c-8adb-5c21b3328d25", 0x00000064, 0x00000064), // Wznowiony wyzwalacz czasowy
    ("501a4d13-42af-4429-9fd1-a8218c268e20", "ee12f906-d277-404b-b6da-e5fa1a576df5", 0x00000000, 0x00000002), // Zarządzanie energią zależnie od stanu linku
    ("54533251-82be-4824-96c1-47b60b740d00", "06cadf0e-64ed-448a-8927-ce7bf90eb35d", 0x0000001e, 0x0000005a), // Próg zwiększenia wydajności procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "06cadf0e-64ed-448a-8927-ce7bf90eb35e", 0x0000003c, 0x0000005a), // Próg zwiększania wydajności procesora o wydajności zasilania klasy 1
    ("54533251-82be-4824-96c1-47b60b740d00", "0cc5b647-c1df-4637-891a-dec35c318583", 0x00000004, 0x00000004), // Minimalna liczba rdzeni wydajności procesora przy wstrzymywaniu rdzeni
    ("54533251-82be-4824-96c1-47b60b740d00", "0cc5b647-c1df-4637-891a-dec35c318584", 0x00000000, 0x00000000), // Minimalna liczba wstrzymanych rdzeni procesora o wydajności zasilania klasy 1
    ("54533251-82be-4824-96c1-47b60b740d00", "12a0ab44-fe28-4fa9-b3bd-4b64f44960a6", 0x0000000a, 0x0000001e), // Próg zmniejszenia wydajności procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "12a0ab44-fe28-4fa9-b3bd-4b64f44960a7", 0x00000014, 0x0000001e), // Próg obniżania wydajności procesora o wydajności zasilania klasy 1
    ("54533251-82be-4824-96c1-47b60b740d00", "12fd031f-53d2-4bf4-ac6d-c699fc9538c7", 0x00000000, 0x00000000), // Odsetek ważnych narzędzi w strefie przydziału hybrydowego
    ("54533251-82be-4824-96c1-47b60b740d00", "1a98ad09-af22-42ca-8e61-f0a5802c270a", 0x00000000, 0x00000000), // Liczba ograniczeń procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "1facfc65-a930-4bc5-9f38-504ec097bbc0", 0x00000064, 0x00000064), // Początkowa wydajność wznowionego procesora o wydajności zasilania klasy 1
    ("54533251-82be-4824-96c1-47b60b740d00", "2430ab6f-a520-44a2-9601-f7f23b5134b1", 0x0000005f, 0x0000005f), // Próg współbieżności wydajności procesora przy wstrzymywaniu rdzeni
    ("54533251-82be-4824-96c1-47b60b740d00", "2ddd5a84-5a71-437e-912a-db0b8c788732", 0x00000001, 0x00000001), // Czas zwiększania wydajności procesora przy wstrzymywaniu rdzeni
    ("54533251-82be-4824-96c1-47b60b740d00", "36687f9e-e3a5-4dbf-b1dc-15eb381c6863", 0x00000000, 0x00000032), // Zasady preferencji energii względem wydajności procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "36687f9e-e3a5-4dbf-b1dc-15eb381c6864", 0x00000000, 0x00000032), // Zasady preferencji energii względem wydajności dla procesora o wydajności zasilania klasy 1
    ("54533251-82be-4824-96c1-47b60b740d00", "36687f9e-e3a5-4dbf-b1dc-15eb381c6865", 0x00000000, 0x00000032), // Zasady dotyczące preferencji wydajności energetycznej procesora dla klasy 2 efektywności energetycznej procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "3b04d4fd-1cc7-4f23-ab1c-d1337819c4bb", 0x00000000, 0x00000002), // Zezwalaj na stany dławienia
    ("54533251-82be-4824-96c1-47b60b740d00", "4009efa7-e72d-4cba-9edf-91084ea8cbc3", 0x00000001, 0x00000001), // Czas zwiększenia wydajności procesora o wydajności zasilania klasy 1
    ("54533251-82be-4824-96c1-47b60b740d00", "40fbefc7-2e9d-4d25-a185-0cfd8574bac6", 0x00000001, 0x00000000), // Zasady zmniejszania wydajności procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "40fbefc7-2e9d-4d25-a185-0cfd8574bac7", 0x00000000, 0x00000000), // Zasady obniżania wydajności procesora o wydajności zasilania klasy 1
    ("54533251-82be-4824-96c1-47b60b740d00", "43f278bc-0f8a-46d0-8b31-9a23e615d713", 0x00000000, 0x00000000), // Dolny limit architektury procesora długo działających wątków
    ("54533251-82be-4824-96c1-47b60b740d00", "447235c7-6a8d-4cc0-8e24-9eaf70b96e2b", 0x00000000, 0x00000000), // Stan wydajności po wstrzymaniu wydajności procesora przy wstrzymywaniu rdzeni
    ("54533251-82be-4824-96c1-47b60b740d00", "447235c7-6a8d-4cc0-8e24-9eaf70b96e2c", 0x00000000, 0x00000000), // Stan wydajności w przypadku wstrzymania rdzeni procesora o wydajności zasilania klasy 1
    ("54533251-82be-4824-96c1-47b60b740d00", "45bcc044-d885-43e2-8605-ee0ec6e96b59", 0x00000064, 0x00000028), // Zasady zwiększania wydajności procesorów
    ("54533251-82be-4824-96c1-47b60b740d00", "465e1f50-b610-473a-ab58-00d1077dc418", 0x00000002, 0x00000000), // Zasady zwiększania wydajności procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "465e1f50-b610-473a-ab58-00d1077dc419", 0x00000003, 0x00000003), // Zasady zwiększania wydajności procesora o wydajności zasilania klasy 1
    ("54533251-82be-4824-96c1-47b60b740d00", "4b70f900-cdd9-4e66-aa26-ae8417f98173", 0x00000000, 0x00000064), // Preferencja wydajności energetycznej procesora w odpowiedzi na wskazówkę dotyczącą wrażliwości na opóźnienie
    ("54533251-82be-4824-96c1-47b60b740d00", "4b70f900-cdd9-4e66-aa26-ae8417f98174", 0x00000064, 0x00000064), // Preferencja dotycząca wydajności energetycznej procesora dla Klasy 1 efektywności energetycznej procesora w odpowiedzi na wskazówkę dotyczącą wrażliwości na opóźnienie
    ("54533251-82be-4824-96c1-47b60b740d00", "4b70f900-cdd9-4e66-aa26-ae8417f98175", 0x00000064, 0x00000064), // Preferencja dotycząca wydajności energetycznej procesora ze wskazówką wrażliwości na opóźnienia dla klasy 2 efektywności energetycznej procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "4b92d758-5a24-4851-a470-815d78aee119", 0x00000064, 0x00000028), // Próg obniżenia poziomu bezczynności procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "4bdaf4e9-d103-46d7-a5f0-6280121616ef", 0x0000005a, 0x0000005a), // Próg rozkładu wydajności procesora przy wstrzymywaniu rdzeni
    ("54533251-82be-4824-96c1-47b60b740d00", "4d2b0152-7d5c-498b-88e2-34345392a2c5", 0x00001388, 0x0000001e), // Interwał sprawdzania wydajności procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "4e4450b3-6179-4e91-b8f1-5bb9938f81a1", 0x00000000, 0x00000000), // Cykle robocze procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "53824d46-87bd-4739-aa1b-aa793fac36d6", 0x00000000, 0x00000000), // Dolny limit architektury procesora krótko działających wątków
    ("54533251-82be-4824-96c1-47b60b740d00", "5ba7419a-295c-4b02-841b-66799388d6da", 0x00000000, 0x00000000), // Minimalny wynik wydajności WPS dla małych rdzeni
    ("54533251-82be-4824-96c1-47b60b740d00", "5d76a2ca-e8c0-402f-a133-2158492d58ad", 0x00000000, 0x00000000), // Wyłączenie stanu bezczynności procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "603fe9ce-8d01-4b48-a968-1d706c28fd5c", 0x00000064, 0x00000064), // Priorytet zasobów procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "603fe9ce-8d01-4b48-a968-1d706c28fd5d", 0x00000064, 0x00000064), // Priorytet zasobu procesora o wydajności zasilania klasy 1
    ("54533251-82be-4824-96c1-47b60b740d00", "603fe9ce-8d01-4b48-a968-1d706c28fd5e", 0x00000064, 0x00000064), // Priorytet zasobu procesora o wydajności zasilania klasy 2
    ("54533251-82be-4824-96c1-47b60b740d00", "60fbe21b-efd9-49f2-b066-8674d8e9f423", 0x00000001, 0x00000001), // Heterogeniczne zasady ograniczania.
    ("54533251-82be-4824-96c1-47b60b740d00", "616cdaa5-695e-4545-97ad-97dc2d1bdd88", 0x00000032, 0x00000032), // Minimalna liczba wznowionych rdzeni/pakietów wskazówki dotyczącej wrażliwości na opóźnienie
    ("54533251-82be-4824-96c1-47b60b740d00", "616cdaa5-695e-4545-97ad-97dc2d1bdd89", 0x00000032, 0x00000032), // Minimalna liczba wznowionych rdzeni/pakietów wskazówki dotyczącej wrażliwości na opóźnienie w przypadku procesora o wydajności zasilania klasy 1
    ("54533251-82be-4824-96c1-47b60b740d00", "619b7505-003b-4e82-b7a6-4dd29c300971", 0x00000063, 0x00000063), // Wydajność procesora według wskazówki dotyczącej wrażliwości na opóźnienia
    ("54533251-82be-4824-96c1-47b60b740d00", "619b7505-003b-4e82-b7a6-4dd29c300972", 0x00000063, 0x00000063), // Wydajność procesora o wydajności zasilania klasy 1 w odpowiedzi na wskazówki wrażliwości na opóźnienie
    ("54533251-82be-4824-96c1-47b60b740d00", "619b7505-003b-4e82-b7a6-4dd29c300973", 0x00000032, 0x00000032), // Wydajność procesora ze wskazówką wrażliwości na opóźnienia dla klasy 2 efektywności energetycznej procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "64fcee6b-5b1f-45a4-a76a-19b2c36ee290", 0x00000001, 0x00000001), // Czas zwiększenia wydajności procesora dla strefy zawierania
    ("54533251-82be-4824-96c1-47b60b740d00", "6788488b-1b90-4d11-8fa7-973e470dff47", 0x00000000, 0x00000000), // Próg współbieżności hybrydowego zawierania procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "69439b22-221b-4830-bd34-f7bcece24583", 0x00000000, 0x00000000), // Próg współbieżności zawierania wydajności procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "6c2993b0-8f48-481f-bcc6-00dd2742aa06", 0x00000000, 0x00000000), // Skalowanie poziomów bezczynności procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "6ece9e1f-b6dd-42bf-b1b7-5a512b10c092", 0x00000000, 0x00000000), // Odsetek ważnych narzędzi w strefie przydziału efektywności
    ("54533251-82be-4824-96c1-47b60b740d00", "6ff13aeb-7897-4356-9999-dd9930af065f", 0x00000001, 0x00000001), // Czas zmniejszania wydajności procesora dla strefy zawierania.
    ("54533251-82be-4824-96c1-47b60b740d00", "71021b41-c749-4d21-be74-a00f335d582b", 0x00000000, 0x00000000), // Zasady zmniejszania wydajności procesora przy wstrzymywaniu rdzeni
    ("54533251-82be-4824-96c1-47b60b740d00", "75b0ae3f-bce0-45a7-8c89-c9611c25e100", 0x00000000, 0x00000000), // Maksymalna częstotliwość procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "75b0ae3f-bce0-45a7-8c89-c9611c25e101", 0x00000000, 0x00000000), // Maksymalny częstotliwość procesora o wydajności zasilania klasy 1
    ("54533251-82be-4824-96c1-47b60b740d00", "75b0ae3f-bce0-45a7-8c89-c9611c25e102", 0x00000000, 0x00000000), // Maksymalna częstotliwość procesora dla klasy efektywności energetycznej procesora 2
    ("54533251-82be-4824-96c1-47b60b740d00", "7b224883-b3cc-4d79-819f-8374152cbe7c", 0x00000064, 0x0000003c), // Próg podwyższenia poziomu bezczynności procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "7d24baa7-0b84-480f-840c-1b0743c00f5f", 0x00000001, 0x00000001), // Licznik historii wydajności procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "7d24baa7-0b84-480f-840c-1b0743c00f60", 0x00000001, 0x00000001), // Licznik historii wydajności procesora o wydajności zasilania klasy 1
    ("54533251-82be-4824-96c1-47b60b740d00", "7f2492b6-60b1-45e5-ae55-773f8cd5caec", 0x00000003, 0x00000003), // Czas obniżenia wydajności procesora o wydajności zasilania klasy 1
    ("54533251-82be-4824-96c1-47b60b740d00", "7f2f5cfa-f10c-4823-b5e1-e93ae85f46b5", 0x00000000, 0x00000000), // Używane są zasady heterogeniczne
    ("54533251-82be-4824-96c1-47b60b740d00", "828423eb-8662-4344-90f7-52bf15870f5a", 0x000000ff, 0x000000ff), // Górny limit architektury procesora krótko działających wątków
    ("54533251-82be-4824-96c1-47b60b740d00", "893dee8e-2bef-41e0-89c6-b55d0929964c", 0x00000064, 0x00000005), // Minimalny stan procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "893dee8e-2bef-41e0-89c6-b55d0929964d", 0x00000064, 0x00000005), // Minimalny stan procesora o wydajności zasilania klasy 1
    ("54533251-82be-4824-96c1-47b60b740d00", "893dee8e-2bef-41e0-89c6-b55d0929964e", 0x00000064, 0x00000005), // Minimalny stan procesora dla klasy 2 efektywności energetycznej procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "8baa4a8a-14c6-4451-8e8b-14bdbd197537", 0x00000001, 0x00000001), // Autonomiczny tryb wydajności procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "93b8b6dc-0698-4d1c-9ee4-0644e900c85d", 0x00000005, 0x00000005), // Zasady planowania wątków heterogenicznych
    ("54533251-82be-4824-96c1-47b60b740d00", "943c8cb6-6f93-4227-ad87-e9a3feec08d1", 0x0000003c, 0x00000055), // Próg nadmiernego użycia wydajności procesora przy wstrzymywaniu rdzeni
    ("54533251-82be-4824-96c1-47b60b740d00", "94d3a615-a899-4ac5-ae2b-e4d8f634367f", 0x00000001, 0x00000000), // Zasady chłodzenia systemu
    ("54533251-82be-4824-96c1-47b60b740d00", "97cfac41-2217-47eb-992d-618b1977c907", 0x000003e8, 0x0000000a), // Zasady wydajności procesora przy wstrzymywaniu rdzeni, czas oczekiwania na elastyczne wstrzymanie
    ("54533251-82be-4824-96c1-47b60b740d00", "984cf492-3bed-4488-a8f9-4286c97bf5aa", 0x00000001, 0x00000001), // Czas zwiększenia wydajności procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "984cf492-3bed-4488-a8f9-4286c97bf5ab", 0x00000001, 0x00000001), // Czas zwiększenia wydajności procesora o wydajności zasilania klasy 1
    ("54533251-82be-4824-96c1-47b60b740d00", "9943e905-9a30-4ec1-9b99-44dd3b76f7a2", 0x00000001, 0x00000000), // Maksymalny stan bezczynności procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "b000397d-9b0b-483d-98c9-692a6060cfbf", 0x000000fe, 0x000000fe), // Próg zwiększania poziomu wydajności procesora w celu zwiększenia liczby procesorów o wydajności zasilania klasy 1
    ("54533251-82be-4824-96c1-47b60b740d00", "b000397d-9b0b-483d-98c9-692a6060cfc0", 0x000000ff, 0x000000ff), // Próg zwiększania poziomu wydajności procesora w celu zwiększenia liczby procesorów o skuteczności zasilania procesora klasy 2
    ("54533251-82be-4824-96c1-47b60b740d00", "b0deaf6b-59c0-4523-8a45-ca7f40244114", 0x00000001, 0x00000001), // Zasady wznawiania modułu
    ("54533251-82be-4824-96c1-47b60b740d00", "b28a6829-c5f7-444e-8f61-10e24e85c532", 0x00000000, 0x00000000), // Zasady wznowienia wątków SMT
    ("54533251-82be-4824-96c1-47b60b740d00", "b669a5e9-7b1d-4132-baaa-49190abcfeb6", 0x00000000, 0x00000000), // Złożone zasady wznawiania
    ("54533251-82be-4824-96c1-47b60b740d00", "bae08b81-2d5e-4688-ad6a-13243356654b", 0x00000005, 0x00000005), // Zasady planowania krótko działających wątków heterogenicznych
    ("54533251-82be-4824-96c1-47b60b740d00", "bc5038f7-23e0-4960-96da-33abaf5935ec", 0x00000064, 0x00000064), // Maksymalny stan procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "bc5038f7-23e0-4960-96da-33abaf5935ed", 0x00000064, 0x00000064), // Maksymalny stan procesora o wydajności zasilania klasy 1
    ("54533251-82be-4824-96c1-47b60b740d00", "bc5038f7-23e0-4960-96da-33abaf5935ee", 0x00000064, 0x00000064), // Maksymalny stan procesora dla klasy 2 efektywności energetycznej procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "be337238-0d82-4146-a960-4f3749d470c7", 0x00000002, 0x00000002), // Tryb zwiększania wydajności procesorów
    ("54533251-82be-4824-96c1-47b60b740d00", "bf903d33-9d24-49d3-a468-e65e0325046a", 0x000000ff, 0x000000ff), // Górny limit architektury procesora długo działających wątków
    ("54533251-82be-4824-96c1-47b60b740d00", "c4581c31-89ab-4597-8e2b-9c9cab440e6b", 0x0000c350, 0x0000c350), // Czas kontroli bezczynności procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "c7be0679-2817-4d69-9d02-519a537ed0c6", 0x00000000, 0x00000000), // Zasady zwiększania wydajności procesora przy wstrzymywaniu rdzeni
    ("54533251-82be-4824-96c1-47b60b740d00", "cfeda3d0-7697-4566-a922-a9086cd49dfa", 0x00007530, 0x00007530), // Okres aktywności autonomicznej procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "d8edeb9b-95cf-4f95-a73c-b061973693c8", 0x00000001, 0x00000001), // Czas zmniejszenia wydajności procesora
    ("54533251-82be-4824-96c1-47b60b740d00", "d8edeb9b-95cf-4f95-a73c-b061973693c9", 0x00000002, 0x00000002), // Czas obniżenia wydajności procesora o wydajności zasilania klasy 1
    ("54533251-82be-4824-96c1-47b60b740d00", "d92998c2-6a48-49ca-85d4-8cceec294570", 0x00000000, 0x00000000), // Krótki a nie długi próg uruchamiania wątku
    ("54533251-82be-4824-96c1-47b60b740d00", "dfd10d17-d5eb-45dd-877a-9a34ddd15c82", 0x00000003, 0x00000003), // Czas zmniejszania wydajności procesora przy wstrzymywaniu rdzeni
    ("54533251-82be-4824-96c1-47b60b740d00", "e0007330-f589-42ed-a401-5ddb10e785d3", 0x00000000, 0x00000000), // Rozkładanie użycia wydajności procesora przy wstrzymywaniu rdzeni
    ("54533251-82be-4824-96c1-47b60b740d00", "ea062031-0e34-4ff1-9b6d-eb1059334028", 0x00000064, 0x00000064), // Maksymalna liczba rdzeni wydajności procesora przy wstrzymywaniu rdzeni
    ("54533251-82be-4824-96c1-47b60b740d00", "ea062031-0e34-4ff1-9b6d-eb1059334029", 0x00000064, 0x00000064), // Maksymalna liczba wstrzymanych rdzeni procesora o wydajności zasilania klasy 1
    ("54533251-82be-4824-96c1-47b60b740d00", "f735a673-2066-4f80-a0c5-ddee0cf1bf5d", 0x00000032, 0x00000032), // Próg swobody współbieżności wydajności procesora przy wstrzymywaniu rdzeni
    ("54533251-82be-4824-96c1-47b60b740d00", "f8861c27-95e7-475c-865b-13c0cb3f9d6b", 0x000000fe, 0x000000fe), // Próg obniżania poziomu wydajności w celu obniżenia liczby procesorów o wydajności zasilania klasy 1
    ("54533251-82be-4824-96c1-47b60b740d00", "f8861c27-95e7-475c-865b-13c0cb3f9d6c", 0x000000ff, 0x000000ff), // Próg obniżania poziomu wydajności procesora w celu zmniejszenia liczby procesorów o skuteczności zasilania procesora klasy 2
    ("54533251-82be-4824-96c1-47b60b740d00", "fddc842b-8364-4edc-94cf-c17f60de1c80", 0x00000064, 0x00000064), // Dolna wydajność procesora o wydajności zasilania klasy 0 w przypadku obecności wznowionych procesorów o wydajności zasilania klasy 1
    ("5fb4938d-1ee8-4b0f-9a3c-5036b0ab995c", "dd848b2a-8a5d-4451-9ae2-39cd41658f6c", 0x00000000, 0x00000000), // Zasady preferencji dotyczących procesora graficznego
    ("7516b95f-f776-4464-8c53-06167f40cc99", "17aaa29b-8b43-4b94-aafe-35f64daaf1ee", 0x00000000, 0x0000011d), // Przygaś ekran po
    ("7516b95f-f776-4464-8c53-06167f40cc99", "3c0bc021-c8a8-4e07-a973-6b14cbcb2b7e", 0x00000000, 0x000000b4), // Wyłącz ekran po
    ("7516b95f-f776-4464-8c53-06167f40cc99", "684c3e69-a4f7-4014-8754-d45179a56167", 0x00000001, 0x00000000), // Odchylenie koloru zaawansowanego pod kątem jakości
    ("7516b95f-f776-4464-8c53-06167f40cc99", "8ec4b3a5-6868-48c2-be75-4f3044be88a7", 0x0000003c, 0x0000003c), // Limit czasu wyłączenia ekranu blokady konsoli
    ("7516b95f-f776-4464-8c53-06167f40cc99", "90959d22-d6a1-49b9-af93-bce885ad335b", 0x00000000, 0x00000000), // Dostosowywanie ekranu
    ("7516b95f-f776-4464-8c53-06167f40cc99", "a9ceb8da-cd46-44fb-a98b-02af69de4623", 0x00000001, 0x00000001), // Zezwalaj na zasadę wymaganego ekranu
    ("7516b95f-f776-4464-8c53-06167f40cc99", "fbd9aa66-9553-4097-ba44-ed6e9d65eab8", 0x00000000, 0x00000000), // Włącz funkcję jasności adaptacyjnej
    ("9596fb26-9850-41fd-ac3e-f7c3c00afd4b", "03680956-93bc-4294-bba6-4e0f09bb717f", 0x00000001, 0x00000000), // Podczas udostępniania multimediów
    ("9596fb26-9850-41fd-ac3e-f7c3c00afd4b", "10778347-1370-4ee0-8bbd-33bdacaade49", 0x00000001, 0x00000000), // Odchylenie jakości odtwarzania wideo
    ("9596fb26-9850-41fd-ac3e-f7c3c00afd4b", "34c7b99f-9a6d-4b3c-8dc7-b6693b78cef4", 0x00000000, 0x00000001), // Podczas odtwarzania wideo
];

/// Wynik instalacji: czy plan utworzono, ile ustawień zapisano i ile odrzucił
/// system; `renamed` - istniejący plan dostał nową nazwę.
#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub created: bool,
    pub written: usize,
    pub refused: usize,
    pub renamed: bool,
}

#[cfg(windows)]
mod sys {
    use crate::tune::power::Guid;

    #[link(name = "powrprof")]
    extern "system" {
        fn PowerDuplicateScheme(root: isize, source: *const Guid, dest: *mut *mut Guid) -> u32;
        fn PowerWriteACValueIndex(root: isize, scheme: *const Guid, sub: *const Guid, setting: *const Guid, value: u32) -> u32;
        fn PowerWriteDCValueIndex(root: isize, scheme: *const Guid, sub: *const Guid, setting: *const Guid, value: u32) -> u32;
        fn PowerWriteFriendlyName(root: isize, scheme: *const Guid, sub: *const Guid, setting: *const Guid, buf: *const u8, size: u32) -> u32;
        fn PowerWriteDescription(root: isize, scheme: *const Guid, sub: *const Guid, setting: *const Guid, buf: *const u8, size: u32) -> u32;
    }

    /// Kopia planu pod podanym GUID.
    pub fn duplicate(source: &Guid, dest: &Guid) -> Result<(), String> {
        let mut target = *dest;
        let mut p: *mut Guid = &mut target;
        match unsafe { PowerDuplicateScheme(0, source, &mut p) } {
            0 => Ok(()),
            e => Err(format!("PowerDuplicateScheme: {e}")),
        }
    }

    pub fn write(scheme: &Guid, sub: &Guid, setting: &Guid, ac: u32, dc: u32) -> bool {
        unsafe { PowerWriteACValueIndex(0, scheme, sub, setting, ac) == 0 && PowerWriteDCValueIndex(0, scheme, sub, setting, dc) == 0 }
    }

    fn wide(text: &str) -> Vec<u8> {
        text.encode_utf16().chain([0]).flat_map(|c| c.to_le_bytes()).collect()
    }

    pub fn name(scheme: &Guid, name: &str, description: &str) {
        let (n, d) = (wide(name), wide(description));
        unsafe {
            PowerWriteFriendlyName(0, scheme, std::ptr::null(), std::ptr::null(), n.as_ptr(), n.len() as u32);
            PowerWriteDescription(0, scheme, std::ptr::null(), std::ptr::null(), d.as_ptr(), d.len() as u32);
        }
    }
}

/// Tworzy plan na czas gry dla procesora tego komputera i plan Eco, jeśli ich
/// nie ma; istniejących nie zmienia. Plan Intel o dawnej nazwie "Tune Power Plan" dostaje nową.
#[cfg(windows)]
pub fn install() -> Result<Report, String> {
    let renamed = rename_old();
    let mut report = install_as(for_this_cpu(), for_this_cpu().guid)?;
    report.renamed = renamed;
    let eco = install_as(&ECO, ECO.guid)?;
    report.created |= eco.created;
    report.written += eco.written;
    report.refused += eco.refused;
    Ok(report)
}

/// Zmienia nazwę planu z wersji 0.66.x; `true`, gdy zmieniono.
#[cfg(windows)]
fn rename_old() -> bool {
    let old = crate::power_plan::plans().into_iter().any(|p| p.id.eq_ignore_ascii_case(INTEL.guid) && p.name == OLD_NAME);
    if old {
        sys::name(&crate::tune::power::Guid::parse(INTEL.guid), INTEL.name, INTEL.description());
    }
    old
}

#[cfg(windows)]
fn install_as(plan: &Plan, id: &str) -> Result<Report, String> {
    use crate::tune::power::Guid;
    let exists = || crate::power_plan::plans().iter().any(|p| p.id.eq_ignore_ascii_case(id));
    if exists() {
        return Ok(Report::default());
    }
    let scheme = Guid::parse(id);
    sys::duplicate(&Guid::parse(BALANCED), &scheme)?;
    if !exists() {
        return Err(crate::i18n::tr("Windows nie utworzył planu zasilania.", "Windows did not create the power plan.").to_string());
    }
    let mut report = Report { created: true, ..Default::default() };
    if plan.kind != Kind::Intel {
        // Wartości domyślne planu "Zrównoważony" z rejestru: najpierw te
        // dostarczone przez sterownik (Prov...), potem systemowe.
        use crate::tune::reg;
        for setting in AMD_DEFAULTS {
            let path = format!(r"SYSTEM\CurrentControlSet\Control\Power\PowerSettings\{SUB_PROCESSOR}\{setting}\DefaultPowerSchemeValues\{BALANCED}");
            let read = |prov: &str, plain: &str| reg::get_dword(reg::HKLM, &path, prov).or_else(|| reg::get_dword(reg::HKLM, &path, plain));
            if let (Some(ac), Some(dc)) = (read("ProvAcSettingIndex", "ACSettingIndex"), read("ProvDcSettingIndex", "DCSettingIndex")) {
                if sys::write(&scheme, &Guid::parse(SUB_PROCESSOR), &Guid::parse(setting), ac, dc) {
                    report.written += 1;
                }
            }
        }
    }
    for (sub, setting, ac, dc) in plan.settings() {
        if sys::write(&scheme, &Guid::parse(sub), &Guid::parse(setting), ac, dc) {
            report.written += 1;
        } else {
            report.refused += 1;
        }
    }
    sys::name(&scheme, plan.name, plan.description());
    Ok(report)
}

#[cfg(not(windows))]
pub fn install() -> Result<Report, String> {
    Err("Windows".into())
}

/// Wywołanie z instalatora: kod wyjścia 0 - plan jest (utworzony albo był).
pub fn run_install() -> i32 {
    match install() {
        Ok(r) => {
            println!("{}: {r:?}", for_this_cpu().name);
            0
        }
        Err(e) => {
            eprintln!("{}: {e}", for_this_cpu().name);
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_valid() {
        let guid = |s: &str| s.len() == 36 && s.chars().filter(|c| *c == '-').count() == 4;
        assert!(guid(INTEL.guid) && guid(AMD.guid) && guid(BALANCED) && INTEL.guid != AMD.guid);
        assert!(SETTINGS.len() > 100);
        for (sub, setting, _, _) in SETTINGS {
            assert!(guid(sub) && guid(setting), "{sub} {setting}");
        }
        // EPP 0 dla rdzeni P i E na prąd sieciowy.
        let intel = INTEL.settings();
        let ac = |s: &str| intel.iter().find(|x| x.1 == s).map(|x| x.2);
        assert_eq!(ac("36687f9e-e3a5-4dbf-b1dc-15eb381c6863"), Some(0));
        assert_eq!(ac("36687f9e-e3a5-4dbf-b1dc-15eb381c6864"), Some(0));
        assert_eq!(intel.len(), SETTINGS.len());
    }

    #[test]
    fn amd_plan_keeps_balanced_processor_settings() {
        let amd = AMD.settings();
        let has = |s: &str| amd.iter().find(|x| x.1 == s).map(|x| x.2);
        // Z ustawień procesora tylko EPP 0 i tryb zwiększania wydajności.
        let processor: Vec<_> = amd.iter().filter(|x| x.0 == SUB_PROCESSOR).collect();
        assert_eq!(processor.len(), 2);
        assert_eq!(has("36687f9e-e3a5-4dbf-b1dc-15eb381c6863"), Some(0));
        assert_eq!(has("be337238-0d82-4146-a960-4f3749d470c7"), Some(2));
        // Parkowanie rdzeni, minimalny stan, stany bezczynności i typ planu
        // zostają z planu "Zrównoważony".
        for untouched in ["0cc5b647-c1df-4637-891a-dec35c318583", "893dee8e-2bef-41e0-89c6-b55d0929964c", "9943e905-9a30-4ec1-9b99-44dd3b76f7a2", PERSONALITY] {
            assert_eq!(has(untouched), None, "{untouched}");
        }
        // Łącze PCI Express bez oszczędzania energii - jak w planie Intel.
        assert_eq!(has("ee12f906-d277-404b-b6da-e5fa1a576df5"), Some(0));
        assert!(amd.len() > 40 && amd.len() < INTEL.settings().len());
    }

    #[test]
    fn eco_plan_limits_fast_cores_only() {
        let freq = |hybrid| eco_settings(hybrid).into_iter().filter(|s| s.1.starts_with("75b0ae3f")).map(|s| s.1.chars().last().unwrap()).collect::<String>();
        // Rdzenie E bez limitu; procesor z jednym rodzajem rdzeni ma tylko klasę 0.
        assert_eq!(freq(true), "12");
        assert_eq!(freq(false), "0");
        assert!(eco_settings(true).iter().all(|s| s.0 == SUB_PROCESSOR));
        assert!(ECO.guid != INTEL.guid && ECO.guid != AMD.guid);
    }

    /// Utworzenie planów pod testowymi GUID, odczyt i usunięcie:
    /// `cargo test tune_plan_install_live -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn tune_plan_install_live() {
        for (plan, test) in [(&INTEL, "7e57c0de-0000-4000-8000-000000000001"), (&AMD, "7e57c0de-0000-4000-8000-000000000002"), (&ECO, "7e57c0de-0000-4000-8000-000000000003")] {
            let _ = std::process::Command::new("powercfg").args(["/delete", test]).output();
            let r = install_as(plan, test).expect("install");
            eprintln!("{}: {r:?}", plan.name);
            let query = |setting: &str| {
                let q = std::process::Command::new("powercfg").args(["/qh", test, SUB_PROCESSOR, setting]).output().unwrap();
                let text = String::from_utf8_lossy(&q.stdout).to_string();
                text.lines().find(|l| l.contains("Current AC")).map(|l| l.trim().to_owned())
            };
            let epp = query("36687f9e-e3a5-4dbf-b1dc-15eb381c6863");
            let parking = query("0cc5b647-c1df-4637-891a-dec35c318583");
            assert!(plan.kind != Kind::Eco || parking.as_deref().is_some_and(|l| l.ends_with("0x00000064")) || crate::irq::game_cores().is_none_or(|g| g.1 != crate::irq::GameCores::Performance));
            let limit = query("75b0ae3f-bce0-45a7-8c89-c9611c25e101");
            eprintln!("  EPP {epp:?}, parkowanie {parking:?}, limit P {limit:?}");
            let listed = crate::power_plan::plans().into_iter().find(|p| p.id == test).map(|p| p.name);
            // Drugie wywołanie nic nie zmienia.
            assert_eq!(install_as(plan, test).unwrap(), Report::default());
            std::process::Command::new("powercfg").args(["/delete", test]).status().unwrap();
            let eco = plan.kind == Kind::Eco;
            assert!(r.created && r.written > if eco { 5 } else { 40 } && r.refused == 0);
            assert!(epp.is_some_and(|l| l.ends_with(if eco { "0x00000032" } else { "0x00000000" })));
            assert_eq!(listed.as_deref(), Some(plan.name));
        }
    }
}
