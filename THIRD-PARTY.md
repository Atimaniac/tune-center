# Third-party components

Tune Center is built from its own code, from code derived from other open
projects, and from a few bundled components. This file lists all of them.
Licence texts are in the `licenses` folder (in the repository and next to the
installed program); the GPL-3.0 text is in `LICENSE`.

## Bundled unchanged

### NvidiaWatch – driver bug data

- Source: https://github.com/indep-arg/NvidiaWatch (`docs/drivers.json`)
- Author: indep-arg, collected from NVIDIA driver release notes
- License: CC BY 4.0 (`licenses/NvidiaWatch-data-CC-BY-4.0.txt`,
  https://creativecommons.org/licenses/by/4.0/)
- Bundled unchanged as `assets/nvidiawatch-drivers.json` (snapshot of
  2026-12-20); the *Update the list* button replaces it with the current file
  from the same address. Used for the known-issues list of the installed
  NVIDIA driver. Not affiliated with or endorsed by NVIDIA or the author.

### PawnIO.Modules – IntelMSR.bin, RyzenSMU.bin, AMDFamily17.bin, SmbusI801.bin, SmbusPIIX4.bin, LpcIO.bin, Nvidia.bin

- Source: https://github.com/namazso/PawnIO.Modules
- Author: namazso (Nvidia.bin: CapFrameX, Blacktempel)
- License: LGPL-2.1-or-later (`licenses/LGPL-2.1.txt`)
- The files in `modules\` are the official, signed modules from the project's
  releases. Their source code (`*.p`) is available at the address above.

### PawnIO (driver and PawnIOLib.dll)

- Source: https://github.com/namazso/PawnIO, https://pawnio.eu
- License: GPL-2.0
- Not bundled; it is installed separately (the Tune Center installer can do
  it through winget).

### Inter (interface font)

- Files: `assets/Inter-Regular.ttf`, `assets/Inter-SemiBold.ttf` and
  `assets/Inter-BoldItalic.ttf` (Inter 4.1), embedded in `tunecenter.exe`.
  It is the only font in the program. The desk panel firmware also contains
  bitmaps made from Inter (`firmware/panel/src/f_text*.c`, `f_bold*.c`,
  `f_num*.c`).
- Source: https://github.com/rsms/inter
- Copyright (c) 2016 The Inter Project Authors
- License: SIL Open Font License 1.1 (`licenses/Inter-OFL-1.1.txt`)

### Audiowide (desk panel tab font)

- File: `firmware/panel/src/f_tab15.c`, bitmaps made from Audiowide. Used only
  in the desk panel firmware, not in `tunecenter.exe`.
- Source: https://fonts.google.com/specimen/Audiowide
- Copyright (c) 2012, Brian J. Bonislawsky DBA Astigmatic (AOETI), with
  Reserved Font Names "Audiowide"
- License: SIL Open Font License 1.1 (`licenses/Audiowide-OFL-1.1.txt`)

### Rust libraries

- `tunecenter.exe` contains the Rust libraries listed, with their licence
  texts, in `licenses/RUST-CRATES.txt` (generated at build time by
  cargo-about from `Cargo.lock`).
- oozextract (https://github.com/lvlvllvlvllvlvl/oozextract) is published as
  MIT, but it is a Rust port of ooz (https://github.com/powzix/ooz,
  Copyright (C) 2016, Powzix, GPL-3.0-or-later) and is treated here as
  GPL-3.0-or-later. It decompresses Oodle (Kraken / Mermaid / Selkie /
  Leviathan) data in Unreal Engine game packages when the game does not ship
  `oo2core_*.dll`.

## Own artwork

- `assets/bench-banner.rgba` ("Tune Mark" banner of the BENCH tab): made by
  the author of Tune Center with an AI image generator.

## Code derived from other projects

The files below were written for Tune Center in Rust, but they are ports or
translations of code from the projects named, or take tables and parameters
from them. Each file carries the upstream copyright notice.

### LibreHardwareMonitor

- Source: https://github.com/LibreHardwareMonitor/LibreHardwareMonitor
- Copyright (C) LibreHardwareMonitor and Contributors; partial Copyright (C)
  Michael Möller and Contributors
- License: MPL-2.0 (`licenses/MPL-2.0.txt`). The files below stay under
  MPL-2.0; the library itself is not used or bundled.
- `src/hw/boards.rs`: motherboard tables from `SuperIOHardware.cs` and
  `Identification.cs` (temperature, fan and fan control names for specific
  boards).
- `src/hw/nuvoton.rs`, `src/hw/ite.rs`, `src/hw/fintek.rs`: Super I/O chip
  detection, register tables, readings and fan control, ported from
  `Nct677X.cs`, `IT87XX.cs`, `F718XX.cs`, `LpcIO.cs` and the default sensor
  lists of `SuperIOHardware.cs`.
- `src/hw/cpu.rs`: processor temperature and power sensors, ported from
  `IntelCpu.cs`, `Amd17Cpu.cs`, `CpuId.cs` and `RyzenSMU.cs`.
- `src/hw/memory.rs` and `src/hw/battery.rs` use the same sensor names and
  identifiers, so saved fan settings keep working.

### SCSKiller

- Source: https://github.com/BlueHeisenberg/SCSKiller
- Copyright (C) 2026 The SCSKiller authors
- License: GPL-3.0-or-later
- Game engine readers used by shader pre-compilation are Rust translations,
  with changes, of SCSKiller's readers: `src/shaders/dawn.rs`, `luminous.rs`,
  `santamonica.rs`, `rage.rs`, `snowdrop.rs`, `cryengine.rs`, `nixxes.rs`,
  `northlight.rs`, `forza.rs`, `tank.rs`, `red3.rs`, and the Unreal Engine
  root signature rules in `ue_maps.rs`. `frostbite.rs` and `zouna.rs` are
  based on it in part. The Unreal Engine AES key search in an
  executable (`ue_aes.rs`, from `UnrealKeys.Scan`) is a translation too.
- Also used: facts about the driver shader caches (folders, file names,
  keying by the executable name).
- Tune Center is not an official SCSKiller build and is not affiliated with
  its authors.

### NVTR

- NVTR by Exostenza and Brian (indep-arg). Technical information by m_w_h
- Source: https://github.com/NVTR-Dev/NVTR; technical information:
  https://www.reddit.com/r/nvidia/comments/1ya4riv/game_ready_studio_driver_62147_faqdiscussion/19u49wxxko6w2/
- License: GPL-3.0-only with additional terms (attribution, marking of
  modified versions, names)
- `src/nv_telemetry.rs` (the *NVIDIA telemetry off* switch) makes the same
  changes as NVTR's default tasks 1-4, 6, 9 and 10. It is an independent Rust
  implementation, not an NVTR build, and is not made or endorsed by its
  authors.

### OpenRGB

- Source: https://gitlab.com/CalcProgrammer1/OpenRGB
- Copyright (C) OpenRGB contributors (Adam Honse and others; the authors of
  each controller are named in the file that uses it)
- License: GPL-2.0-or-later, used here under GPL-3.0-or-later
- `src/rgb/skydimo.rs`: the model table and the "Moni-A" device query of the
  Skydimo strip.
- `src/rgb/ene_ram.rs`, `corsair_ram.rs`: register names, detection and
  effect layouts of ENE and Corsair memory lighting.
- `src/rgb/fusion2.rs`, `aura.rs`, `corsair.rs`: packet layouts, effect
  parameters and device quirks of Gigabyte RGB Fusion 2, ASUS Aura USB and
  Corsair Lighting Node.
- `src/rgb/polychrome.rs`: packet layouts, command numbers and the zone table
  of ASRock Polychrome USB.
- `src/rgb/mystic.rs` (MSI Mystic Light) and `logitech.rs` (HID++) use only
  the packet layout and feature numbers.

### lian-li-linux and uni-sync

- Sources: https://github.com/sgtaziz/lian-li-linux (Copyright (c) 2026
  sgtaziz) and https://github.com/EightB1ts/uni-sync (Copyright (c) 2023
  Cameron Halter)
- License: MIT (`licenses/lian-li-linux-MIT.txt`, `licenses/uni-sync-MIT.txt`)
- `src/rgb/lianli.rs`: command numbers, report layouts and lighting mode
  numbers of the Lian Li UNI FAN hubs (fan speed reading and control, AL V2
  lighting).

### Linux kernel – asus_rog_ryujin

- Source: https://github.com/torvalds/linux,
  `drivers/hwmon/asus_rog_ryujin.c`
- Copyright 2024 Aleksa Savic
- License: GPL-2.0-or-later, used here under GPL-3.0-or-later
- `src/hw/usb.rs`: commands and report offsets of the ASUS ROG Ryujin II / III
  liquid coolers (coolant temperature, pump and fan speed, block fan duty).

### DagorEngine

- Source: https://github.com/GaijinEntertainment/DagorEngine
- Copyright (c) 2023, Gaijin Entertainment
- License: BSD-3-Clause (`licenses/DagorEngine-BSD-3-Clause.txt`)
- `src/shaders/rootsig.rs` and `src/shaders/dagor.rs` re-express the root
  signature generator and the shader dump layout of the engine's DirectX 12
  driver; `dagor_cache.rs` uses the layout of `cache\dx12.cache`.

### zlib (puff) and Zstandard

- `src/shaders/inflate.rs`: Huffman decoding follows `contrib/puff/puff.c`
  from zlib (https://github.com/madler/zlib), Copyright (C) 2002-2013 Mark
  Adler, zlib licence (`licenses/zlib-puff.txt`). Altered version, rewritten
  in Rust.
- `src/zstd.rs`: FSE table reading and building follow the reference
  implementation (https://github.com/facebook/zstd), Copyright (c) Meta
  Platforms, Inc. and affiliates, BSD licence
  (`licenses/zstd-BSD-3-Clause.txt`).

### hidapi

- Source: https://github.com/libusb/hidapi
- Copyright (c) 2010, Alan Ott, Signal 11 Software
- License: BSD-3-Clause (`licenses/hidapi-BSD-3-Clause.txt`)
- `src/rgb/hid.rs` follows the behaviour of its Windows backend
  (`windows/hid.c`).

## Identifiers and layouts taken from other projects

No code was copied from the projects in this section; function identifiers,
structure layouts and command numbers were.

- PresentMon (https://github.com/GameTechDev/PresentMon, MIT, Copyright (C)
  Intel Corporation): event numbers and the definitions of input-to-screen
  latency, animation error and the display-interrupt match on the FPS page.
- green-curve (https://github.com/aufkrawall/green-curve, MIT, Copyright (c)
  2026 aufkrawall): the identifier and layout of the NVAPI client lock table
  (`src/gpu/client_locks.rs`) and the idea of capping the core clock while a
  V/F curve is being written.
- DpcLatencyMon (https://github.com/aufkrawall/DpcLatencyMon, MIT, Copyright
  (c) 2026 aufkrawall): the ideas of a measurement without a time limit, slow
  routine counts per driver and the lost data warning on the Stutter page.
- Pavise-Game (https://github.com/dulaiduwang003/Pavise-Game, GPL-3.0): where
  Windows records programs with the Fault Tolerant Heap turned on.
- RepairBadTweaks (https://github.com/zoicware/RepairBadTweaks, MIT): part of
  the list of settings that the repair on the System page looks for.
- ccminer (https://github.com/tpruvot/ccminer, GPL-3.0) and nvapi-rs
  (https://github.com/arcnmx/nvapi-rs, MIT, Copyright (c) 2017 arcnmx,
  `licenses/nvapi-rs-MIT.txt`): identifiers and structure layouts of the
  NVAPI functions outside the public SDK used by NVIDIA > Overclock (core
  voltage, P-states, clock boost table, V/F curve) in `src/gpu/nvapi.rs`.
- nvidiaProfileInspector (https://github.com/Orbmu2k/nvidiaProfileInspector,
  MIT, Copyright (c) 2016 Orbmu2k, `licenses/nvidiaProfileInspector-MIT.txt`):
  identifiers of four newer driver profile functions (`src/nvcp/api.rs`) and
  of the Smooth Motion, RTX HDR, RTX Dynamic Vibrance and background frame
  limit settings (`src/nvcp/catalog.rs`). Names and descriptions in the
  program are its own.
- NVIDIA open-gpu-kernel-modules
  (https://github.com/NVIDIA/open-gpu-kernel-modules, MIT): the name and
  meaning of the `EnableGpuFirmware` driver option (`nv-reg.h`) used by the
  experimental GSP firmware switch in `src/gsp.rs`.
- NVIDIA NVAPI SDK (https://github.com/NVIDIA/nvapi, MIT): function IDs,
  structures and driver setting values (`nvapi.h`, `nvapi_interface.h`,
  `NvApiDriverSettings.h`) and the DisplayConfiguration and DisplayColorControl
  samples – the basis of the rest of the NVIDIA tab. The SDK code is not
  bundled; the program calls the driver through `nvapi64.dll`.
- AMD ADLX SDK (https://github.com/GPUOpen-LibrariesAndSDKs/ADLX, ADLX SDK
  License Agreement, Copyright (C) Advanced Micro Devices, Inc.): C interface
  layouts (`SDK/Include`) for the RADEON tab and the Radeon clocks, fans and
  sensors. The SDK is not open source and none of its files are bundled or
  relicensed; `src/radeon/adlx.rs` only declares the order of the interface
  methods, and the program calls the driver through `amdadlx64.dll`.
- Intel Graphics Control Library (https://github.com/intel/drivers.gpu.control-library,
  Intel Software License Agreement, Copyright (C) Intel Corporation):
  structures and functions of `include/igcl_api.h` for the INTEL tab. The
  header and the library are not bundled; the program calls the Intel driver's
  `ControlLib.dll`, on Intel platforms only.
- RAMSPDToolkit (https://github.com/Blacktempel/RAMSPDToolkit, MPL-2.0): SPD
  layout of DDR4/DDR5 thermal sensors and memory manufacturer names.
- PowerMonkey (https://github.com/psyq321/PowerMonkey, Apache-2.0): field
  layout and command numbers of the Intel OC mailbox (MSR 0x150).
- ZenStates-Core (https://github.com/irusanov/ZenStates-Core, GPL-3.0): Ryzen
  SMU command numbers, core mask encoding and core fuse addresses.
- ryzen_monitor (https://github.com/hattedsquirrel/ryzen_monitor) and rigstats
  (https://github.com/dvalfrid/rigstats): position of the PPT, TDC and EDC
  limits in the PM table of Ryzen 5000 and 9000.
- CUE4Parse (https://github.com/FabianFG/CUE4Parse, Apache-2.0): layout of
  Unreal Engine `.pak` / IoStore containers and shader code archives
  (`.ushaderbytecode`), DirectX 12 pipeline caches (`.upipelinecache`) and
  packed SM6 shaders used by shader pre-compilation.
- Valve Developer Community (https://developer.valvesoftware.com/wiki/VPK):
  VPK archive format, used to read Source 2 shader packages.
