*English: [THIRD-PARTY.md](THIRD-PARTY.md)*

# Składniki innych autorów

Tune Center składa się z własnego kodu, z kodu pochodzącego z innych otwartych
projektów i z kilku dołączonych składników. Ten plik wymienia je wszystkie.
Teksty licencji są w folderze `licenses` (w repozytorium i obok
zainstalowanego programu); tekst GPL-3.0 jest w pliku `LICENSE`.

## Dołączane bez zmian

### NvidiaWatch - dane o błędach sterowników

- Źródło: https://github.com/indep-arg/NvidiaWatch (`docs/drivers.json`)
- Autor: indep-arg, zebrane z informacji o wydaniu sterowników NVIDIA
- Licencja: CC BY 4.0 (`licenses/NvidiaWatch-data-CC-BY-4.0.txt`,
  https://creativecommons.org/licenses/by/4.0/)
- Dołączone bez zmian jako `assets/nvidiawatch-drivers.json` (stan z
  2026-12-20); przycisk *Aktualizuj listę* zastępuje je aktualnym plikiem spod
  tego samego adresu. Służą do listy znanych problemów zainstalowanego
  sterownika NVIDIA. Bez związku z NVIDIĄ ani autorem i bez ich poparcia.

### PawnIO.Modules - IntelMSR.bin, RyzenSMU.bin, AMDFamily17.bin, SmbusI801.bin, SmbusPIIX4.bin, LpcIO.bin, Nvidia.bin

- Źródło: https://github.com/namazso/PawnIO.Modules
- Autor: namazso (Nvidia.bin: CapFrameX, Blacktempel)
- Licencja: LGPL-2.1-or-later (`licenses/LGPL-2.1.txt`)
- Pliki w `modules\` to oficjalne, podpisane moduły pobrane z wydania
  projektu. Ich kod źródłowy (`*.p`) jest dostępny pod adresem wyżej.

### PawnIO (sterownik i PawnIOLib.dll)

- Źródło: https://github.com/namazso/PawnIO, https://pawnio.eu
- Licencja: GPL-2.0
- Nie jest dołączany; instaluje się go osobno (instalator Tune Center może
  to zrobić przez winget).

### Inter (czcionka interfejsu)

- Pliki: `assets/Inter-Regular.ttf`, `assets/Inter-SemiBold.ttf` i
  `assets/Inter-BoldItalic.ttf` (Inter 4.1), wbudowane w `tunecenter.exe`.
  To jedyna czcionka w programie. Firmware panelu na biurku też zawiera
  bitmapy utworzone z Inter (`firmware/panel/src/f_text*.c`, `f_bold*.c`,
  `f_num*.c`).
- Źródło: https://github.com/rsms/inter
- Copyright (c) 2016 The Inter Project Authors
- Licencja: SIL Open Font License 1.1 (`licenses/Inter-OFL-1.1.txt`)

### Audiowide (czcionka zakładek panelu na biurku)

- Plik: `firmware/panel/src/f_tab15.c`, bitmapy utworzone z Audiowide. Używana
  tylko w firmware panelu, nie w `tunecenter.exe`.
- Źródło: https://fonts.google.com/specimen/Audiowide
- Copyright (c) 2012, Brian J. Bonislawsky DBA Astigmatic (AOETI), with
  Reserved Font Names "Audiowide"
- Licencja: SIL Open Font License 1.1 (`licenses/Audiowide-OFL-1.1.txt`)

### Biblioteki Rust

- `tunecenter.exe` zawiera biblioteki Rust wymienione, razem z tekstami
  licencji, w `licenses/RUST-CRATES.txt` (plik tworzy cargo-about przy
  budowaniu, na podstawie `Cargo.lock`).
- oozextract (https://github.com/lvlvllvlvllvlvl/oozextract) jest opublikowany
  jako MIT, ale to port do Rust programu ooz (https://github.com/powzix/ooz,
  Copyright (C) 2016, Powzix, GPL-3.0-or-later) i tutaj jest traktowany jako
  GPL-3.0-or-later. Rozpakowuje dane Oodle (Kraken / Mermaid / Selkie /
  Leviathan) w paczkach gier Unreal Engine, gdy gra nie ma biblioteki
  `oo2core_*.dll`.

## Własne grafiki

- `assets/bench-banner.rgba` (baner "Tune Mark" zakładki BENCH): wykonany
  przez autora Tune Center generatorem obrazów AI.

## Kod pochodzący z innych projektów

Poniższe pliki zostały napisane dla Tune Center w Rust, ale są portami albo
tłumaczeniami kodu z wymienionych projektów, albo biorą z nich tabele i
parametry. Każdy plik ma notę praw autorskich projektu źródłowego.

### LibreHardwareMonitor

- Źródło: https://github.com/LibreHardwareMonitor/LibreHardwareMonitor
- Copyright (C) LibreHardwareMonitor and Contributors; częściowo Copyright (C)
  Michael Möller and Contributors
- Licencja: MPL-2.0 (`licenses/MPL-2.0.txt`). Poniższe pliki pozostają na
  licencji MPL-2.0; sama biblioteka nie jest używana ani dołączana.
- `src/hw/boards.rs`: tablice płyt z `SuperIOHardware.cs` i
  `Identification.cs` (nazwy temperatur, wentylatorów i sterowania dla
  konkretnych płyt).
- `src/hw/nuvoton.rs`, `src/hw/ite.rs`, `src/hw/fintek.rs`: wykrywanie
  układów Super I/O, tabele rejestrów, odczyty i sterowanie wentylatorami,
  przeniesione z `Nct677X.cs`, `IT87XX.cs`, `F718XX.cs`, `LpcIO.cs` i z
  domyślnych list czujników w `SuperIOHardware.cs`.
- `src/hw/cpu.rs`: czujniki temperatury i mocy procesora, przeniesione z
  `IntelCpu.cs`, `Amd17Cpu.cs`, `CpuId.cs` i `RyzenSMU.cs`.
- `src/hw/memory.rs` i `src/hw/battery.rs` używają tych samych nazw i
  identyfikatorów czujników, żeby zapisane ustawienia wentylatorów działały
  dalej.

### SCSKiller

- Źródło: https://github.com/BlueHeisenberg/SCSKiller
- Copyright (C) 2026 The SCSKiller authors
- Licencja: GPL-3.0-or-later
- Czytniki silników gier używane przy kompilacji shaderów z góry są
  tłumaczeniami do Rust, ze zmianami, czytników SCSKiller:
  `src/shaders/dawn.rs`, `luminous.rs`, `santamonica.rs`, `rage.rs`,
  `snowdrop.rs`, `cryengine.rs`, `nixxes.rs`, `northlight.rs`, `forza.rs`,
  `tank.rs`, `red3.rs` oraz reguły root signature Unreal Engine w
  `ue_maps.rs`. Pliki `frostbite.rs` i `zouna.rs` opierają się na nim
  częściowo.
- Użyte także: fakty o pamięci shaderów sterowników (foldery, nazwy plików,
  klucz z nazwy pliku wykonywalnego).
- Tune Center nie jest oficjalnym wydaniem SCSKiller i nie jest powiązany z
  jego autorami.

### NVTR

- NVTR by Exostenza and Brian (indep-arg). Technical information by m_w_h
- Źródło: https://github.com/NVTR-Dev/NVTR; informacje techniczne:
  https://www.reddit.com/r/nvidia/comments/1ya4riv/game_ready_studio_driver_62147_faqdiscussion/19u49wxxko6w2/
- Licencja: GPL-3.0-only z dodatkowymi warunkami (podanie autorów, oznaczanie
  zmienionych wersji, nazwy)
- `src/nv_telemetry.rs` (przełącznik *Telemetria NVIDIA wyłączona*) robi te
  same zmiany co domyślne zadania 1-4, 6, 9 i 10 programu NVTR. To niezależna
  implementacja w Rust, nie wydanie NVTR; nie jest dziełem jego autorów ani
  nie jest przez nich firmowana.

### OpenRGB

- Źródło: https://gitlab.com/CalcProgrammer1/OpenRGB
- Copyright (C) autorzy OpenRGB (Adam Honse i inni; autorzy każdego
  kontrolera są wymienieni w pliku, który z niego korzysta)
- Licencja: GPL-2.0-or-later, tutaj na warunkach GPL-3.0-or-later
- `src/rgb/skydimo.rs`: tabela modeli i zapytanie "Moni-A" taśmy Skydimo.
- `src/rgb/ene_ram.rs`, `corsair_ram.rs`: nazwy rejestrów, rozpoznanie i
  układ efektów podświetlenia pamięci ENE i Corsair.
- `src/rgb/fusion2.rs`, `aura.rs`, `corsair.rs`: układ pakietów, parametry
  efektów i obejścia dla Gigabyte RGB Fusion 2, ASUS Aura USB i Corsair
  Lighting Node.
- `src/rgb/polychrome.rs`: układ pakietów, numery poleceń i tabela stref
  ASRock Polychrome USB.
- `src/rgb/mystic.rs` (MSI Mystic Light) i `logitech.rs` (HID++) korzystają
  tylko z układu pakietów i numerów funkcji.

### lian-li-linux i uni-sync

- Źródła: https://github.com/sgtaziz/lian-li-linux (Copyright (c) 2026
  sgtaziz) i https://github.com/EightB1ts/uni-sync (Copyright (c) 2023
  Cameron Halter)
- Licencja: MIT (`licenses/lian-li-linux-MIT.txt`, `licenses/uni-sync-MIT.txt`)
- `src/rgb/lianli.rs`: numery poleceń, układ raportów i numery trybów
  podświetlenia hubów Lian Li UNI FAN (odczyt i sterowanie obrotami,
  podświetlenie AL V2).

### Jądro Linuksa - asus_rog_ryujin

- Źródło: https://github.com/torvalds/linux,
  `drivers/hwmon/asus_rog_ryujin.c`
- Copyright 2024 Aleksa Savic
- Licencja: GPL-2.0-or-later, tutaj na warunkach GPL-3.0-or-later
- `src/hw/usb.rs`: polecenia i położenie pól w raportach chłodzeń wodnych
  ASUS ROG Ryujin II / III (temperatura cieczy, obroty pompy i wentylatora,
  wysterowanie wentylatora bloku).

### DagorEngine

- Źródło: https://github.com/GaijinEntertainment/DagorEngine
- Copyright (c) 2023, Gaijin Entertainment
- Licencja: BSD-3-Clause (`licenses/DagorEngine-BSD-3-Clause.txt`)
- `src/shaders/rootsig.rs` i `src/shaders/dagor.rs` odwzorowują generator
  root signature i układ zrzutu shaderów sterownika DirectX 12 silnika;
  `dagor_cache.rs` korzysta z układu `cache\dx12.cache`.

### zlib (puff) i Zstandard

- `src/shaders/inflate.rs`: dekodowanie Huffmana idzie za
  `contrib/puff/puff.c` z zlib (https://github.com/madler/zlib), Copyright (C)
  2002-2013 Mark Adler, licencja zlib (`licenses/zlib-puff.txt`). Wersja
  zmieniona, przepisana w Rust.
- `src/zstd.rs`: odczyt i budowa tabel FSE idą za implementacją wzorcową
  (https://github.com/facebook/zstd), Copyright (c) Meta Platforms, Inc. and
  affiliates, licencja BSD (`licenses/zstd-BSD-3-Clause.txt`).

### hidapi

- Źródło: https://github.com/libusb/hidapi
- Copyright (c) 2010, Alan Ott, Signal 11 Software
- Licencja: BSD-3-Clause (`licenses/hidapi-BSD-3-Clause.txt`)
- `src/rgb/hid.rs` odtwarza zachowanie jego części dla Windows
  (`windows/hid.c`).

## Identyfikatory i układy wzięte z innych projektów

Z projektów w tej części nie skopiowano kodu; wzięto identyfikatory funkcji,
układy struktur i numery poleceń.

- green-curve (https://github.com/aufkrawall/green-curve, MIT, Copyright (c)
  2026 aufkrawall): identyfikator i układ tabeli blokad klientów NVAPI
  (`src/gpu/client_locks.rs`) oraz pomysł sufitu zegara rdzenia na czas
  zapisu krzywej V/F.
- ccminer (https://github.com/tpruvot/ccminer, GPL-3.0) i nvapi-rs
  (https://github.com/arcnmx/nvapi-rs, MIT, Copyright (c) 2017 arcnmx,
  `licenses/nvapi-rs-MIT.txt`): identyfikatory i układy struktur funkcji
  NVAPI spoza publicznego SDK, używanych w NVIDIA > Overclock (napięcie
  rdzenia, P-states, tabela clock boost, krzywa V/F) w `src/gpu/nvapi.rs`.
- nvidiaProfileInspector (https://github.com/Orbmu2k/nvidiaProfileInspector,
  MIT, Copyright (c) 2016 Orbmu2k, `licenses/nvidiaProfileInspector-MIT.txt`):
  identyfikatory czterech nowszych funkcji profili sterownika
  (`src/nvcp/api.rs`) oraz ustawień Smooth Motion, RTX HDR, RTX Dynamic
  Vibrance i ogranicznika klatek w tle (`src/nvcp/catalog.rs`). Nazwy i opisy
  w programie są własne.
- NVIDIA open-gpu-kernel-modules
  (https://github.com/NVIDIA/open-gpu-kernel-modules, MIT): nazwa i znaczenie
  opcji sterownika `EnableGpuFirmware` (`nv-reg.h`), używanej przez
  eksperymentalny przełącznik firmware GSP w `src/gsp.rs`.
- NVIDIA NVAPI SDK (https://github.com/NVIDIA/nvapi, MIT): identyfikatory
  funkcji, struktury i wartości ustawień sterownika (`nvapi.h`,
  `nvapi_interface.h`, `NvApiDriverSettings.h`) oraz przykłady
  DisplayConfiguration i DisplayColorControl - podstawa pozostałej części
  zakładki NVIDIA. Kod SDK nie jest dołączany; program woła sterownik przez
  `nvapi64.dll`.
- AMD ADLX SDK (https://github.com/GPUOpen-LibrariesAndSDKs/ADLX, licencja
  ADLX SDK License Agreement, Copyright (C) Advanced Micro Devices, Inc.):
  układ interfejsów C (`SDK/Include`) dla zakładki RADEON oraz zegarów,
  wentylatorów i czujników kart Radeon. SDK nie jest otwartym
  oprogramowaniem i żaden jego plik nie jest dołączany ani obejmowany inną
  licencją; `src/radeon/adlx.rs` deklaruje tylko kolejność metod
  interfejsów, a program woła sterownik przez `amdadlx64.dll`.
- Intel Graphics Control Library (https://github.com/intel/drivers.gpu.control-library,
  licencja Intel Software License Agreement, Copyright (C) Intel Corporation):
  struktury i funkcje z `include/igcl_api.h` dla zakładki INTEL. Nagłówek ani
  biblioteka nie są dołączane; program woła bibliotekę sterownika Intela
  `ControlLib.dll`, wyłącznie na platformach Intela.
- RAMSPDToolkit (https://github.com/Blacktempel/RAMSPDToolkit, MPL-2.0): układ
  SPD czujników temperatury pamięci DDR4/DDR5 i nazwy producentów pamięci.
- PowerMonkey (https://github.com/psyq321/PowerMonkey, Apache-2.0): układ pól
  i numery poleceń skrzynki OC procesorów Intel (MSR 0x150).
- ZenStates-Core (https://github.com/irusanov/ZenStates-Core, GPL-3.0): numery
  poleceń SMU procesorów Ryzen, kodowanie maski rdzenia i adresy bezpieczników
  z mapą rdzeni.
- ryzen_monitor (https://github.com/hattedsquirrel/ryzen_monitor) i rigstats
  (https://github.com/dvalfrid/rigstats): położenie limitów PPT, TDC i EDC
  w tabeli PM procesorów Ryzen 5000 i 9000.
- CUE4Parse (https://github.com/FabianFG/CUE4Parse, Apache-2.0): układ paczek
  Unreal Engine `.pak` / IoStore i archiwów shaderów (`.ushaderbytecode`)
  oraz pamięci potoków DirectX 12 (`.upipelinecache`) i spakowanych shaderów
  SM6 - używany przy kompilacji shaderów z góry.
- Valve Developer Community (https://developer.valvesoftware.com/wiki/VPK):
  format archiwów VPK, do czytania paczek shaderów Source 2.
