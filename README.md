<div align="center">

<img src="assets/icon.png" width="128" alt="Tune Center logo">

# Tune Center

**One window to tune and monitor your Windows gaming PC.**<br>
GPU overclocking and V/F curve, NVIDIA driver settings and DLSS overrides, CPU power limits and undervolting, fan curves, sensors, power draw, an in-game overlay, FPS and stutter analysis and Windows latency tweaks – in a single lightweight app.

[![Latest release](https://img.shields.io/github/v/release/Atimaniac/tune-center?style=for-the-badge&color=38b6ff&label=release)](https://github.com/Atimaniac/tune-center/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/Atimaniac/tune-center/total?style=for-the-badge&color=1f6fb2)](https://github.com/Atimaniac/tune-center/releases)
![Windows 10/11](https://img.shields.io/badge/Windows-10%20%7C%2011-0a2a52?style=for-the-badge&logo=windows)
![Rust](https://img.shields.io/badge/built%20with-Rust-0a2a52?style=for-the-badge&logo=rust)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-0a2a52?style=for-the-badge)](LICENSE)

### [⬇ Download the latest installer](https://github.com/Atimaniac/tune-center/releases/latest)

<img src="docs/screenshots/nvidia-info.png" width="900" alt="Tune Center – NVIDIA sensors">

</div>

---

## Measured: Tune Center vs Windows defaults

A/B test with Tune Mark (640×360 window): 1 warm-up run, then 2 alternating runs per variant (Intel Core i7-13850HX, GeForce RTX 5070, Tune Center 0.74).

```text
+---------------------------------+-----------+-----------+--------------+
| Metric                          | A: Tune   | B: Windows| Difference   |
|                                 | Center    | defaults  | (A vs B)     |
+---------------------------------+-----------+-----------+--------------+
| Latency                         |   4.40 ms |   7.59 ms | -42% (clear) |
| Smoothness (frame-time jitter)  |   1.05 ms |   1.14 ms |  -8% (clear) |
| DPC/ISR over 0.25 ms (count)    |     4,183 |     5,359 | -22% (clear) |
| DPC/ISR total time              |  1,518 ms |  2,019 ms | -25% (clear) |
+---------------------------------+-----------+-----------+--------------+
```

A = Tune Center settings + Intel Power Plan without E-core parking. B = Windows defaults (Balanced plan, settings as before Tune Center). Lower is better in every row; "clear" = the difference is larger than both the threshold and the spread between runs.

## Measured: background GPU priority while gaming

**What it does.** While a detected game runs, Tune Center gives every program in the background the lowest graphics card priority in the Windows GPU scheduler (the documented `D3DKMTSetProcessSchedulingPriorityClass` call). The game then gets the card first whenever something else wants it: a browser with video, an animated wallpaper, a launcher, a chat window. Nothing is injected and nothing is closed; the programs keep running, they just wait for the card. When the game closes, every priority goes back to what it was.

- **Where:** TUNE > Power plan, GPU Power Plan card, "Give the game priority on the card over background programs".
- **Needs:** Hardware-accelerated GPU scheduling (HAGS) turned on; the page says so when it is off.
- **Left alone:** Windows itself, the shell, audio, recording and overlay programs (OBS, the NVIDIA overlay, Game Bar, RTSS, Steam), which would drop frames at a lower priority.

A/B test with Tune Mark 1.3 and Tune Center 0.75.9: 1 warm-up run, then 2 alternating runs per variant. Both variants ran with the same background load (8 processor threads and graphics card work in a 4 ms on, 4 ms off rhythm).

**Card-bound, 2560×1440**

```text
+---------------------------------+-----------+-----------+--------------+
| Metric                          | A: off    | B: on     | Difference   |
+---------------------------------+-----------+-----------+--------------+
| Tune Mark score                 |     2,465 |     3,575 | +45% (clear) |
| Average FPS                     |      27.1 |      39.1 | +45% (clear) |
| 1% low                          |  17.4 FPS |  25.6 FPS | +47% (clear) |
| Smoothness (frame-time jitter)  |   2.84 ms |   1.32 ms | -53% (clear) |
| Latency                         |   16.4 ms |    8.9 ms | -46% (clear) |
| Hitches                         |       197 |       111 | -44% (clear) |
+---------------------------------+-----------+-----------+--------------+
```

**640×360 window, best configuration (Tune Center settings + Intel Power Plan)**

```text
+---------------------------------+-----------+-----------+--------------+
| Metric                          | A: off    | B: on     | Difference   |
+---------------------------------+-----------+-----------+--------------+
| Tune Mark score                 |     7,166 |     9,606 | +34% (clear) |
| Average FPS                     |      78.2 |     106.2 | +36% (clear) |
| 1% low                          |  51.9 FPS |  65.7 FPS | +27% (clear) |
| Smoothness (frame-time jitter)  |   2.37 ms |   1.36 ms | -43% (clear) |
| Latency                         |   5.23 ms |   6.01 ms | +15% (clear) |
+---------------------------------+-----------+-----------+--------------+
```

The first measurement of this feature (Tune Center 0.75.0) gave +44.9% and +34.3%, so the result repeats. The gain exists only when something in the background loads the graphics card; with an idle background there is nothing to win back. In the 640×360 run latency is 0.8 ms higher with the feature on, while the benchmark draws 36% more frames.

---

## Why Tune Center?

Most PC tuning means juggling MSI Afterburner, NVIDIA App, Intel XTU or Ryzen Master, FanControl, HWiNFO and a handful of registry tweaks. Tune Center puts the everyday parts of all of them into **one native app** (Rust, ~10 MB) that starts with Windows, sits in the tray and gets out of your way.

- 🎮 **GPU** – core/memory clock offsets, a drag-and-drop **V/F curve editor** for undervolting, 5 profiles, apply on startup.
- 🟢 **NVIDIA control panel** – 3D settings (global and per game), **DLSS overrides like the NVIDIA App** (presets, mode, Frame Generation), Smooth Motion, RTX HDR and RTX Dynamic Vibrance, the DLSS indicator, **DLSS / FSR / XeSS versions in installed games** with library replacement and a backup of the original, display, color/HDR, RTX Video Super Resolution and HDR for videos, G-SYNC.
- 🔴🔵 **RADEON and INTEL** – AMD cards get 3D settings, FSR and FreeSync; Intel Xe and Arc get 3D settings, ARC SYNC and display; older Intel graphics get a basic panel with Windows display and graphics settings.
- ⚡ **Shader pre-compilation** – compile a game's shaders ahead of time, from the game files alone (Unity, Unreal Engine DX11 and DX12, Dagor, Source 2, REDengine 3, RAGE, ForzaTech, Santa Monica, Northlight, Luminous, Frostbite, CRYENGINE, Snowdrop, Nixxes, Stingray, Tank, Zouna, Dawn, DirectX 12 games whose shaders carry their root signature and other DirectX 11 games) so the first match doesn't stutter, and clean the shader cache with one click.
- 🧠 **CPU** – Intel PL1/PL2/PL4, voltage offsets, IccMax and turbo ratios with an XTU-style live monitor; AMD Ryzen Curve Optimizer per core, Curve Shaper (Ryzen 9000) and PBO limits.
- 🌀 **Fans** – motherboard and GPU fans: auto, fixed or temperature curve, with profiles that switch automatically while a game runs.
- 🌡️ **Sensors & power** – key temperatures and CPU/GPU power with 2-minute charts, session energy and its cost.
- 🛠️ **TUNE** – Windows latency and DPC settings with a backup of the original values and one-click restore, a repair for settings left behind by "optimizer" programs, a **Stutter** analyzer (DPC and ISR time per driver), **FPS measurement** with 1% low, a frame-time chart and likely hitch causes, Fast Load (games in RAM) and a per-game power plan.
- 📊 **OSD** – the program's own in-game overlay: FPS, 1% low, hitch count, GPU usage, temperature and memory, CPU temperature, the DLSS the game is using and whether it has NVIDIA Reflex (or Reflex 2 Frame Warp), as a column or a bar, switched with a keyboard shortcut. An ordinary click-through window – nothing is injected into the game.
- ⏱️ **BENCH** – "Tune Mark": a CPU-Z-style single-thread and multi-thread score with the highest temperature and power during the test, and a graphics card benchmark made in Unreal Engine 5 that is downloaded on demand and reports its score and average FPS back to the tab.
- 💡 **RGB** – one tab for all lighting: one color (with brightness), hardware effects (breathing, flashing, color cycle, rainbow wave – whatever the device supports) with speed, or off, on every device or per device, or leave it to the device. RAM with an ENE controller (G.Skill Trident Z RGB and others, Intel and AMD chipsets), Corsair RAM (Vengeance RGB PRO), Skydimo LED strips, Logitech G keyboards and mice (HID++), NVIDIA cards with lighting zones in the driver, ASUS Aura (USB), Gigabyte RGB Fusion 2 (USB), Corsair Lighting Node / Commander Pro, MSI Mystic Light, ASRock Polychrome (USB) and Lian Li UNI FAN AL V2 hubs. Nothing is written to device memory.
- 🔄 **Auto-update** – checks GitHub every 15 minutes and updates silently with one click; also notifies you about new NVIDIA Game Ready drivers and installs just the driver with one click.

## What you won't find elsewhere

Most tuning tools change settings and leave you to guess whether it helped. Tune Center **measures** – and a few of its features exist in no other free tool we know of:

- 🧪 **Setting test on a real benchmark** – pick System page settings and Tune Center runs its Tune Mark benchmark four times (unchanged, changed, unchanged, changed), measuring frames, 1% low, latency, system response, driver DPC and GPU power in the background. A change only counts as real when it beats both a threshold and the spread between runs; afterwards every setting goes back to how it was.
- 🥇 **Background GPU priority while gaming** – while a game runs, background programs get the lowest graphics card priority in the Windows GPU scheduler, so the game gets the card first. Measured: Tune Mark score +45% at full resolution and +34% in a 640×360 window with a background load on the card ([tables above](#measured-background-gpu-priority-while-gaming)).
- 🎯 **Auto Tune with a before/after verdict** – scans the PC, explains what each change gives and costs, applies the ticked ones with a backup, then compares your FPS runs from before and after.
- 📉 **Automatic GPU undervolt search** – finds the lowest voltage and the highest clock your card actually holds at it, checks stability with the benchmark and the driver's error log, and gives you the best performance per watt.
- 🧭 **Per-game Resizable BAR** – turns ReBAR on for a single game in the driver profile and shows the FPS difference measured before and after.
- ⏱️ **Latency in the FPS measurement** – PC latency (from the game's own Reflex markers when present) or frame-to-screen time, next to average FPS, 1% low, 0.1% low, smoothness and the likely cause of every hitch (power limit, disk, driver DPC, other programs).
- ⚡ **Intel Power Plan, AMD Power Plan and game-time CPU tuning** – a gaming power plan made for the processor vendor (Intel: EPP 0 and full clock speed; AMD: EPP 0 with core parking kept for the chipset driver) switched on only while a game runs, the game's processes on the P cores, efficiency mode removed, the graphics card's interrupt core kept awake, and on Intel 12th–14th gen the E cores' L2 prefetchers turned off during the game (measured: 1% low +4 %, latency −11 %).
- 🧩 **Shader pre-compilation from the game files** for about 20 engines, **Fast Load** (games in RAM), a **repair** for settings left behind by "optimizer" programs and an **in-game overlay** that injects nothing into the game.

## Programs you no longer need

With Tune Center running, these are redundant for everyday gaming use:

| Program | What replaces it in Tune Center |
|---|---|
| **CPU-Z** | CPU tab (model, per-core clocks, temperatures, voltages) and the CPU score in BENCH |
| **GPU-Z** | NVIDIA → Overclock → Info: live sensors with charts (hotspot and memory temperature also on RTX 50, read from the card through PawnIO), Resizable BAR status |
| **Cinebench** | BENCH: single- and multi-thread CPU score with peak temperature and power – for before/after comparisons on your PC |
| **NVIDIA App** | 3D settings, DLSS overrides and versions, RTX HDR and Vibrance, RTX Video, Smooth Motion, the overlay, driver updates – keep it only for recording gameplay |
| **AMD Software / Ryzen Master** | RADEON tab (3D settings, FSR, FreeSync) and CPU tab (Curve Optimizer, Curve Shaper, PBO limits) |
| **Motherboard fan utilities (Smart Fan and similar)** | FAN tab: motherboard and GPU fans, curves, profiles switched by game |
| **DPC meters (LatencyMon and similar)** | TUNE → Stutter: DPC and ISR time per driver and the interrupt cores |
| **SCSKiller** | Shader compilation – its engine readers are translated into Tune Center (see Credits) |
| **MSI Afterburner + RTSS, Intel XTU / ThrottleStop, FanControl, PresentMon, NVIDIA Profile Inspector, DLSS Swapper** | Overclock and V/F curve, overlay, CPU power limits and undervolt, fan curves, FPS measurement, driver profile settings, DLSS library swap |

## About "optimizer" programs and tweak lists

One-click optimizers, debloat scripts and registry tweak lists copied around the internet mostly repeat the same values, rarely measured. When we went through such scripts and measured their ideas on real hardware, many changes did nothing, some scripts wrote the values wrongly so they never took effect, and some did real harm: they turned off Windows Defender, disabled the GPU timeout recovery (a GPU hang then freezes the whole PC), deleted driver files or kept the CPU from ever idling. Tune Center works the other way round: every change is described with its effect and cost, the original value is backed up, every write is verified by reading it back, everything can be undone with one click – and you can **measure** each change on your own PC before keeping it. The TUNE → System page also repairs settings that such programs leave behind.

## Screenshots

<table>
<tr>
<td width="50%"><img src="docs/screenshots/autotune.png" alt="Auto Tune"><br><b>Auto Tune</b> – scan, recommended changes with effect and cost, before/after comparison</td>
<td width="50%"><img src="docs/screenshots/setting-test.png" alt="Setting test"><br><b>Setting test</b> – A/B test of Windows settings on the Tune Mark benchmark</td>
</tr>
<tr>
<td><img src="docs/screenshots/fps.png" alt="FPS"><br><b>FPS</b> – 1% low, 0.1% low, smoothness, latency and hitch causes per run</td>
<td><img src="docs/screenshots/power-plan.png" alt="Power plan"><br><b>Power plan</b> – processor and graphics card plans switched while a game runs</td>
</tr>
<tr>
<td><img src="docs/screenshots/undervolt.png" alt="Undervolt"><br><b>V/F curve</b> – curve editor and automatic undervolt search</td>
<td><img src="docs/screenshots/rebar.png" alt="ReBAR"><br><b>ReBAR</b> – Resizable BAR per game with the measured difference</td>
</tr>
<tr>
<td width="50%"><img src="docs/screenshots/nvidia-info.png" alt="NVIDIA sensors"><br><b>NVIDIA</b> – GPU-Z style sensors with full-width live charts</td>
<td width="50%"><img src="docs/screenshots/cpu.png" alt="CPU"><br><b>CPU</b> – XTU-style monitor with per-core temperature, clock and VID</td>
</tr>
<tr>
<td><img src="docs/screenshots/fan.png" alt="Fans"><br><b>FAN</b> – motherboard and GPU fans with profiles and curves</td>
<td><img src="docs/screenshots/sensors.png" alt="Sensors"><br><b>SENSORS</b> – key temperatures with status badges and charts</td>
</tr>
<tr>
<td><img src="docs/screenshots/power.png" alt="Power"><br><b>POWER</b> – CPU and GPU power draw, load against the power limit, session energy and cost</td>
<td><img src="docs/screenshots/shaders.png" alt="Shader compilation"><br><b>Shader compilation</b> – installed games, their engine and what can be compiled ahead of time</td>
</tr>
<tr>
<td><img src="docs/screenshots/tune.png" alt="Tune"><br><b>TUNE</b> – Windows latency and DPC settings with a backup of the originals</td>
<td><img src="docs/screenshots/rgb.png" alt="RGB"><br><b>RGB</b> – one tab for RAM, LED strips, peripherals and the graphics card</td>
</tr>
<tr>
<td colspan="2" align="center"><img src="docs/screenshots/bench.png" width="50%" alt="Bench"><br><b>BENCH</b> – CPU score and graphics card benchmark</td>
</tr>
</table>

## Features

### NVIDIA
- **Overclock** – core and memory offsets; **Memory page** (NVIDIA): the memory offset slider, a lock that keeps the memory offset when "Restore stock" resets the curve and the core, and a test that goes through memory offsets one by one, always including the current one, showing clock, bandwidth, gain, errors and a verdict for each in a chart and a table; it recommends the lowest error-free offset within 0.5 % of the best bandwidth, because GDDR6X and GDDR7 clocked too high repeat transfers and slow down instead of corrupting data, and the result can be set, confirmed with a 5-minute test and saved to a profile; **V/F curve editor** (drag points, *flatten to the right* for undervolting, with a gentle slope over the five points below the limit so the card can hold the set clock, same offset everywhere); profiles 1–5 with export/import; apply a profile with Windows (with a crash-loop guard). **Undervolt search** (NVIDIA): the lowest stable voltage and the highest stable clock at it – a Tune Mark baseline sets the target clock (the clock under load, on the driver's 15 MHz grid), the voltage phase flattens the curve from lower and lower voltages (25 mV steps) at that clock until instability, the driver limit or the working voltage stops dropping, the clock phase raises the clock in 30 MHz steps until instability, and the result is the highest stable clock minus a 30 MHz margin confirmed by two runs. The table shows every step with clock and voltage under load, score, power, score per watt and temperature; **Apply result** sets the curve, which profiles 1–5 keep. Memory is never touched; the state survives a freeze.
- **Info** – GPU-Z style rows: clocks, memory temperature, memory used, GPU / video engine / bus load, encoder, decoder, voltage; less important readings (PCIe TX/RX, power, % TDP) behind a *Hidden* button. Hover any chart for the exact value.
- **3D settings** and **DLSS** – the NVIDIA Control Panel / NVIDIA App options, globally or per game, with a backup before the first change. The DLSS page also has a switch for the in-game DLSS indicator and a table of the DLSS, FSR and XeSS versions shipped with installed games. A library can be replaced with another version taken from another game on the PC or from a file you choose: only a same-named file with a valid NVIDIA, AMD or Intel signature is accepted, the original is kept as a backup and can be restored, and games with anti-cheat need an extra confirmation. Nothing is downloaded.
- **Display, Color and HDR, G-SYNC** – resolution and refresh rate (with 15 s confirmation), color depth, HDR, VRR.
- **Shader compilation** – detects games from Steam, Epic, GOG, Ubisoft, EA, Xbox, Battle.net and Riot Games; pre-compiles shaders for Unity (DX11), Unreal Engine (DX11 from unencrypted `.pak` or IoStore games such as Palworld; DX12 pipelines from the game's `.upipelinecache` or, without one, from its SM6 shader maps with the root signatures of the engine version, UE 4.20–5.8), Dagor Engine (DX11; DX12 compute and graphics pipelines from the game's `cache\dx12.cache`), Source 2 (DX11, e.g. Counter-Strike 2), REDengine 3 (DX12, The Witcher 3: pipelines from the game's shader cache and techniques), RAGE gen9 (DX12, GTA V Enhanced), ForzaTech (DX12, Forza Horizon), Santa Monica (DX12 God of War Ragnarök, DX11 God of War), Northlight (DX12, Control), Luminous Studio (DX11, Final Fantasy XV), Frostbite (DX11), CRYENGINE (DX12, Hunt: Showdown), Snowdrop (DX12, Star Wars Outlaws), Nixxes (DX12, Ghost of Tsushima, Ratchet & Clank), Stingray (DX11, Helldivers 2), Tank (DX11, Overwatch), Zouna (DX12, A Plague Tale: Requiem), Dawn (DX12, Guardians of the Galaxy), DX12 games of any engine whose shaders carry an embedded root signature (carved from the game files, vertex and pixel shaders paired by their signatures) and other DX11 games with loose shader files; on AMD and Intel DX11 shaders also get the input layout from their signature; `tunecenter.exe --shader-report [game]` writes a read-only report `tunecenter-shaders.txt` of what it finds in each game; a *Status* column shows when each game was compiled and marks it again when a new NVIDIA driver (which clears the shader cache) or a game update needs a recompile; *Compile all that need it* queues the games and compiles them one after another, optionally on its own in the background after a driver update; the game's cache size is measured after compiling; *Clean shaders* removes the game's NVIDIA and Windows (D3DSCache) shader caches.
- **Video** – RTX Video Super Resolution (off, automatic with the GPU priority, or quality 1–4, with the on-video indicator) and RTX Video HDR for videos in the browser and player, without NVIDIA App. The settings before the first change are kept and can be restored; a change takes effect after a graphics driver reset (button on the page) or a Windows restart.
- **OLED fix** – one-click `vrrFrameSplitBehavior` driver tweak: with G-SYNC the driver keeps a 1× frame multiplier down to 48 FPS instead of doubling (e.g. 60 FPS → 120 Hz), which removes VRR brightness flicker on OLED monitors; re-applied automatically after a clean driver install.
- **ReBAR** – Resizable BAR for a chosen game. With ReBAR the CPU writes data for the card straight into VRAM over PCIe instead of into RAM first; the NVIDIA driver does this only in games it has enabled it for in their profile. The page shows each installed and measured game's state (on by NVIDIA, turned off on purpose by NVIDIA, old path through RAM), turns it on in the game's profile (setting 0x000F00BA) and **Undo** restores the exact previous state. A before/after FPS comparison with a verdict (better, worse, no clear difference) appears next to the game.
- **System** – Hardware-accelerated GPU scheduling (HAGS) toggle, Resizable BAR status and the state of the card's **GSP firmware** as reported by the driver. An experimental switch turns GSP firmware on (the `EnableGpuFirmware` driver value; not supported by NVIDIA on Windows): for some it shortens the driver's DPC latency, for others it lowers 1% low, so measure before and after in *Tune > Stutter* and *Tune > FPS*. A safeguard task reverts the setting by itself if you do not confirm it within 10 minutes of the first restart, so a black screen needs only one more restart. The same switch is on *Tune > Stutter* under *Experimental (NVIDIA)*, next to the DPC measurement.
- **Driver updates** – checks the NVIDIA server for the latest Game Ready driver for your card (at startup and every 6 hours) and installs just the driver (with HDMI audio and PhysX, without NVIDIA App and telemetry) silently with one click.
- AMD Radeon cards: clock limits, sensors and fans; the tab is called RADEON and has 3D settings, FSR and FreeSync (AMD ADLX).
- Intel graphics: the tab is called INTEL – 3D settings (global or per game), ARC SYNC and display from the Intel driver (IGCL, Intel Xe and Arc). Graphics older than 11th-gen processors get a basic panel instead: display mode, scaling and HDR, HAGS, windowed game optimizations, Windows VRR and the GPU chosen for a game. Without an NVIDIA or AMD card the Overclock page is hidden.

### CPU
- **Intel** (12th–14th gen): PL1, PL2, Tau and the peak power limit PL4, voltage offset per domain, Core IccMax, active-core turbo ratios (like XTU), live monitor (package/core temperatures, RAPL power, VID, clocks, throttling reasons); named profiles of these settings (save, apply, load into the fields, rename, delete), one of which can be applied at Windows startup (turned off by itself after a freeze).
- **AMD Ryzen** 5000/7000/9000: Curve Optimizer per core (optionally applied at Windows startup, turned off by itself after a freeze), PPT/TDC/EDC, temperature limit and PBO scalar; Ryzen 9000: 15-point Curve Shaper; Ryzen 3000: PBO limits.
- Every write is verified by reading it back; settings last until reboot and are never applied automatically.
- **Safety caps** – the program never writes more than: Intel PL1 / PL2 300 W, PL4 500 W (PL4 "off" is not written either), turbo ratio 62x; AMD PPT 400 W, TDC / EDC 300 A. This holds for the page, profiles and applying at startup. When the BIOS has set more (e.g. 4095 W or "Motherboard limits"), the fields show the highest allowed value and a warning says that applying lowers it.

### FAN, SENSORS, POWER
- Motherboard fans (Nuvoton, ITE and Fintek Super I/O chips, read and controlled by the program itself through PawnIO - no background process; sensors and fans named for the specific board on about 300 ASUS, Gigabyte, MSI, ASRock, Biostar and EVGA models) and GPU fans (directly through the NVIDIA/AMD driver): auto, manual or curve from any temperature sensor; GPU fans return to auto above 88 °C.
- **USB cooling** – Lian Li UNI FAN hubs (SL, AL, SL Infinity, SL V2, AL V2): speed of the four fan groups, auto (the motherboard fan header drives the group), manual or curve; ASUS ROG Ryujin II / III liquid coolers: coolant temperature and pump speed (read-only; the pump stays with the motherboard header or the vendor's program) and the block fan with manual or curve control.
- **Game profiles** – assign a fan profile to any game detected in Steam, Epic, GOG, Ubisoft, EA, Xbox, Battle.net or Riot Games (or any .exe); it switches on while the game runs and the global profile returns when it closes.
- Key temperatures (CPU, GPU, motherboard, disks, RAM) with NORMAL/HIGH/HOT badges, min/max and charts. When the motherboard's sensor chip can't be read, the board temperature comes from Windows ACPI thermal zones (only zones that actually change, not fixed BIOS values).
- CPU and GPU power with LOW/MEDIUM/HIGH load against the power limit, session energy and cost (price per kWh in OPTIONS).
- **Whole computer** – a discharging laptop battery shows the power draw of the whole PC, next to the CPU + GPU total.

### TUNE – Auto Tune, System, Stutter, FPS, Fast Load, Power plan, OSD, Hardware tests

**Auto Tune** – the first page of the TUNE tab scans the computer by itself and lists everything worth changing: System page items not at their recommended value (Windows, power plan and settings, network card, NVIDIA card, MSI interrupt mode), settings left by "optimizer" programs (restored to Windows defaults) and HAGS (recommended only on RTX 40 and 50 cards, which need it for DLSS Frame Generation). Every item says what it gives (effect, with typical values) and what it costs. Tested changes and repairs are ticked, hardware-dependent ones are not; "Apply ticked" saves the original values and "Undo Auto Tune changes" restores them. The page also lists background programs known to cause hitches that are running now and findings from your FPS runs, and once there is an FPS run of a game from before the changes and one from after, it shows the real difference: average FPS, 1% low, 0.1% low, smoothness, hitches per minute and the share of frames shown directly and latency (when both runs have the same measure). A Windows or driver update can silently bring defaults back: when Windows or the graphics or network driver has changed since the last check, the program checks a minute after start (administrator) whether the Auto Tune changes are still in place, and if not, says so in the status bar and lists them on this page with *Apply again* and *Leave as is*. It changes nothing by itself.
Windows and driver settings recommended by Microsoft, NVIDIA and hardware vendors (Memory Integrity, Virtual Machine Platform, NIC interrupt moderation, EEE and vendor power saving (Green Ethernet, Gigabit Lite, Selective Suspend and more), USB selective suspend, PCIe link power management, CPU core parking off, Ultimate Performance plan, optimizations for windowed games (Windows 11, DirectX 10 and 11), mouse acceleration off, SysMain off on SSD-only PCs, NVIDIA V-Sync + frame cap below the refresh rate for G-SYNC, Low Latency Mode, NVIDIA telemetry off) plus settings to test on your own hardware (NVIDIA maximum performance power mode, MSI interrupt mode per device, memory compression off, Fault Tolerant Heap off, fast startup off, Win32PrioritySeparation, NVMe latency tolerance 0 ms, Multi-Plane Overlay off). Every option shows its current value; the original values are backed up before the first change.

**DPC analyzer** – a simple LatencyMon-style measurement without a driver of its own: how long each driver holds a processor in DPC routines and interrupt handlers (longest, average, count, total), hard page faults, the share of CPU time in DPC/ISR and the wake-up latency of a top-priority thread. For every driver it also counts how many times its routines took at least 0.1, 0.5, 1 and 2 ms, which tells a one-off spike from a constant problem. It only observes the system (Windows ETW, administrator) for 15 s to 5 min or with no limit – start it, play, and click *Finish now*; the result so far is shown live. If Windows could not record all events, the page says the result may read too low. Wake-up latency and each driver's DPC time are also given as the 99th percentile, and the verdict is "bad" only when routines of 1 ms or more keep repeating or the 99th percentile of wake-ups reaches 2 ms, so a single spike does not spoil a measurement. *Save to file* writes the last measurement as text and JSON with the power plan and the system and driver versions; `tunecenter.exe --dpc-report result.json --secs 30` does the same without a window (administrator). It colours results (green below 0.5 ms, red above 1 ms) and keeps the previous result next to the new one, so you can check each *System* setting. The settings above are on the *System* page.

**Interrupt cores** (Stutter page) – shows which processor core serves the graphics card (measured with a 2 s trace) and which one serves each audio device, including the USB controller a DAC is plugged into, the USB controller of the mouse and keyboard and the connected network card. When audio, the USB controller or the network card shares the graphics card's core, one button moves it to another core (the documented *Affinity Policy* registry entry, device restart) and *Undo the core assignments* restores the previous state. The network connection drops for a few seconds during the move; a USB controller Windows cannot restart moves after restarting the computer. A network card using RSS is only shown, because RSS chooses its cores. Moving the network card takes its routines off the graphics card's core (measured: from about 6000 in 12 s to none), but the average ping stays the same. Measured here: a top-priority thread on the graphics card's core was delayed by more than 0.5 ms 135 times in 30 s at idle, against 0–1 times on other cores. On hybrid processors every core is labelled P (performance) or E (efficient); audio is moved to a P core, and when the graphics card itself is served by an E core the card offers to move it to a P core (this restarts the graphics card, so the screen goes black for a few seconds).

**Background GPU priority while gaming** (Power plan page, GPU Power Plan card) – while a game runs, every background program gets the lowest graphics card priority in the Windows GPU scheduler, so the game gets the card first; priorities return when the game closes. Needs HAGS; Windows, audio, recording and overlay programs are left alone. Measured in Tune Mark with a background load on the card: score +45% at full resolution and +34% in a 640×360 window (tables at the top of this page).

**Hardware and connections vs latency** (System page, read-only) – a check that runs when the page opens and reports only what it finds, each with the published measurement behind it: a DualSense or DualShock 4 on a USB cable (polled 250 times a second: 11.3 ms against 6.0 ms over Bluetooth), an Xbox controller over Bluetooth (12.2 ms against 6.5 ms by cable), a display connected to the integrated card while a dedicated card renders games (about +2.5 ms and 14–19% lower FPS), sound over Bluetooth (about 150–200 ms of audio delay) and a laptop on AC power outside the "Best performance" power mode.

**Keep the graphics card's core awake** (Power plan page, GPU Power Plan card) – while a game runs, the processor core that executes the graphics driver's DPC routines is kept from sleeping by an empty loop at the lowest priority (the core is found with a 2 s trace; administrator). A core that wakes from sleep runs the same routines several times slower: on an i7-13850HX with an RTX 5070 the driver's longest DPC under load fell from 229–280 µs to 113–144 µs. Cost: that one core shows 100 % usage and draws more power.

**Slower sensor reads while gaming** – an option on the *System* page (on by default): while a detected game runs, sensors are read every 3 s instead of every second. The measured cost of reading every second on an i7-13850HX is about 0.25 ms per second per core with gaps of up to 0.24 ms – too little for a visible hitch, but a game gets a third of it. Charts and fan curves then react every 3 s; after the game closes, reading returns to 1 s.

**Hardware errors (WHEA)** – a line on the *System* page shows errors reported by the hardware itself and recorded by Windows in the System log: processor, memory and the PCI Express bus. It gives the number of corrected and fatal errors in the last 30 days and lists the 20 latest with date, part and details. A corrected error does not crash anything, but it is an early sign of too much overclocking, undervolting or a poorly seated card. The program only reads the log; no administrator rights are needed.

**Setting test** – checks whether a System page setting really changes anything: after a warm-up run the Tune Mark benchmark runs 6 times in ABBA pairs (unchanged, changed | changed, unchanged | unchanged, changed), then the setting returns to its previous state. The result is the difference of the run means with a 95 % bootstrap confidence interval over the pairs; when the interval includes zero the page says "no proven effect", and the 95th-percentile frame time is compared next to the mean. In the background it measures frames and latency, **system response** (a high-priority thread woken every 1 ms - how late Windows wakes it, mean and 99th percentile), the longest driver DPC/ISR and GPU power, optionally with a **background load** (threads working 3 ms and pausing 3 ms on a quarter of the logical processors). Tune Mark measures the graphics card: P-cores slowed down to 3.8 GHz did not change its result, so it does not show changes in processor speed. A change is clear when it exceeds a threshold and the spread between runs. Only settings that work without a restart are tested; results are kept in `setting-tests.json`. The NVIDIA global FPS limit is removed for the test and restored afterwards.

**NVIDIA Reflex test** (Setting test, NVIDIA card, Tune Mark 1.2 or newer) – the item "NVIDIA Reflex in Tune Mark (off versus on)" runs the benchmark in turns with Reflex off and on. Both variants send the latency markers, so the time from the start of a frame to the picture on screen is compared. It is a setting of the benchmark itself; nothing changes in the system. Measured on an RTX 5070 at 2560×1440: latency 79.1 → 34.7 ms (−56%), frame-time jitter −55%, average FPS −6%.

**FPS** – measures a game's frames from *Start* to *Stop*: average FPS, 1% low and 0.1% low (the average FPS of the slowest 1 % and 0.1 % of frames), minimum and hitches (frames at least 3 times longer than the game's typical frame and by at least 8 ms, and always those from 50 ms – about 12 ms at 280 fps, 21 ms at 144 fps). Nothing is injected into the game – the program listens to Windows events about displayed frames (DXGI, Direct3D 9 and the DxgKrnl graphics kernel, so Vulkan and OpenGL count too; administrator). Every run is saved to a history with the options that were on, and the *1% low change* column compares it with the previous run of the same game, so each setting can be checked. There is no on-screen overlay. For every hitch the program also checks what happened in the system at that moment and names a likely cause: shader compilation (the game touched the driver shader cache or, in Direct3D 12, was creating pipeline states), running out of video memory, a warning or error Windows logged at that moment (WHEA hardware errors, graphics drivers, drives and the file system, low memory, program crashes and hangs), a driver (long DPC/ISR routines, with the file name), an antivirus scan (Windows antivirus or a third-party antivirus process using at least half a core), running out of RAM or virtual memory, memory paging, a slow disk read (a single read by the game taking at least 8 ms and 20 % of the frame), loading from disk, writing to disk, another program using at least 20 % of the whole processor while it is at least 80 % busy, processor thermal throttling, a processor power or current limit (Intel PL1, PL2, ICC/VR; AMD PPT, TDC, EDC), processor throttling by firmware with no known reason, a background program known to cause hitches that was working at that moment (RGB, peripheral and motherboard software such as iCUE, Armoury Crate, G HUB, Synapse, SteelSeries GG, NZXT CAM, SignalRGB; hardware monitoring such as HWiNFO, AIDA64, Afterburner/RTSS; recording and overlays; launchers; hidden WebView2 apps; Steam compiling shaders in the background), and also the game loading a DLL during the frame, a program scanning HID devices (e.g. Steam Input), the game's frames switching between independent flip and desktop composition (notifications, the volume pop-up, Game Bar, overlays), a program or a Windows scheduled task (named) that started right before the hitch, the NVIDIA card slowing itself down (power brake, temperature or hardware slowdown, read every half second), a frame limiter oversleeping on the coarse 15.6 ms Windows timer, the game waiting for the GPU, V-Sync rounding a slightly late frame up to the next refresh, a long GPU frame, the desktop compositor (DWM) running late, a 4000+ Hz mouse, the game's main thread running on E-cores, in NVIDIA Reflex games the stage of the frame (game logic, render submission or Present) that took most of the hitch, and also the game being frozen or its CPU / disk / memory priority lowered by another program, a VSS disk snapshot holding writes, an audio device change, a long ACPI firmware method (named), a driver allocating contiguous RAM, a USB reset or wake-up, Windows cutting the game's video memory budget, screen capture starting or stopping, a Wi-Fi scan during a network gap, another program starting an event trace, a program (named) switching the power plan or Windows energy saver, a firmware CPU cap or an ACPI thermal zone cooling at that moment, an interrupt moved to another core and a processor power profile change; a live kernel dump (all cores paused, with the error code), a display mode cache rebuild, an MPO plane change, the desktop changing its refresh rate or device, .NET garbage collection in the game, the graphics driver lock (the game waited, another named program held it), slow GPU preemption, waiting for data to become resident in video memory (also over budget), video memory filled by the game, a burst of video memory allocations, a DLL signature check, a registry flush wait, a PnP device detection, start or reset (named), parked cores, long Direct3D 12 command submission, driver background work for the game, a Present waiting for a buffer, the NVIDIA driver holding a frame (frame generation), a cause written by the engine itself in its log (Unity Player.log, Unreal Saved\Logs), a full Windows shader cache a named program's WMI query, the Windows UI lock (UserCrit; the game waited, a named program held it), a DNS lookup on the game thread, the game server going silent while the router answered, a TRIM, a drive close to its warning temperature or a game file inside OneDrive during a slow read, the graphics card starting the frame in a low power state, a device or drive waking from power saving, a hard disk spinning up, the storage driver pausing a drive, the laptop charger being plugged in or out, the GPU changing its power state, a named program turning on HDCP, the Secure Boot update task, 2.4 GHz Wi-Fi sharing airtime with Bluetooth, the game thread hopping between Ryzen core blocks and a known banking security module - or undetermined. The page also warns about indirect displays (DisplayLink, virtual displays), the game running in efficiency mode (EcoQoS) and known stutter bugs of the installed graphics driver. The page also warns when a disk filter blocks fast reads (BypassIO) for the game. The page also lists the overlay and capture libraries loaded into the game (Steam, Discord, EA, Epic, Ubisoft, GOG, Overwolf, OBS, RTSS, NVIDIA and AMD capture - often loaded even with the overlay turned off; read only, games with anti-cheat usually hide the list), whether Steam turned on per-frame Fossilize pipeline recording for the game, and every such background program that ran during the measurement, plus libraries loaded into the game from outside its folder and Windows that have no valid digital signature. A **Smoothness** tile gives the average difference in time between consecutive frames (uneven frame pacing that average FPS and 1% low do not show; lower is smoother), and a **Picture** line shows how the game's frames reached the screen - directly (independent flip, lowest latency, G-SYNC/FreeSync work), exclusive full screen, through desktop composition or copied - with the share of each and the frames dropped without being shown, read from Windows events about desktop frames. A **Latency** tile (and history column) shows **PC Latency** in games with NVIDIA Reflex (the PCL library - the same measure as NVIDIA FrameView: from an input signal the game's library sends every 100-300 ms to the frame being put on screen, without monitor scan-out; the tooltip splits it into input → frame start, frame start → Present and Present → screen, plus the 95th percentile), **frame → screen** in Reflex games that do not send the input signals (from the start of the frame's simulation - when Reflex games read the mouse and keyboard - to the frame being put on screen, every frame) and **Present → screen** in all other games (from the Present call to the frame being put on screen - this is what Low Latency, FPS limits, V-Sync and window mode change). In exclusive full screen the display time comes, as in PresentMon, from the game's Present packet and the VSync interrupt with the same submit sequence. Below the tiles the page also shows time spent inside Present and frames waiting between Present and the screen (an FPS cap or V-Sync outside the game, a full frame queue, or "Reflex looks off" in Reflex games), whether frames slower than the refresh rate went on screen without waiting for a full refresh (G-SYNC / FreeSync, or V-Sync off with tearing), frames computed by the game versus displayed with frame generation, and hybrid copying of the picture between GPUs. The reason for processor throttling is read from the Intel 0x64F register or the AMD PM table and Tctl temperature (PawnIO, read only; PPT, TDC and EDC only for PM table versions confirmed on hardware). The page also shows the game's engine (recognised from the files in its folder, with a note on hitches typical of Unreal Engine and Unity), the least free RAM, the highest virtual memory use and every relevant Windows log entry recorded during the measurement. Causes are shown live and in the history. A frame-time chart of the whole measurement shows when the hitches happened (the longest frame in each slice of time, hitches highlighted, loading pauses greyed out); it stays on the page until the next measurement or until the program closes.

**Input, motion and limits** (FPS page) – three more numbers from Windows events, nothing injected into the game; the formulas follow Intel PresentMon. **Mouse → screen**: from Windows reading the mouse or keyboard to the first frame that could use it being shown, in games without NVIDIA Reflex too (shown once at least 20 frames had input; excludes the mouse itself and the monitor panel). **Motion judder**: how much the game's time step differs from the step on screen, which makes motion uneven even at a high and steady FPS (from the Reflex markers, otherwise an approximation marked ≈). **What limits FPS**: the share of time the graphics card worked without a break, the share it waited for the processor or the game, and whether a steady pace points to an FPS limit or V-Sync. The moment a frame appears on screen now comes from the graphics card's own interrupt.

**Background programs and Wi-Fi during a game** (System page, off by default) – two options that apply only while a game runs and are undone when it closes. **Low disk and memory priority for background programs**, Steam downloads included: measured on an NVMe drive with a background program reading it non-stop, a typical 64 KB read took 5.3 ms, and 0.37 ms with the option, the same as with no load. **Wi-Fi does not look for other networks**: the documented Windows streaming mode on and background scanning off; not tested on a Wi-Fi card. Recording programs, the shell and system processes are left alone.

**Which cores the game really uses** (FPS page) – the share of time the game's main thread spent on the P cores or on the core block with the largest L3, measured from Windows thread switches, so you can see whether the core assignment works.

**More harmful leftovers in Repair** (System page) – per-game settings (a game forced onto the power-saving GPU, the Windows 11 windowed-games optimization turned off for one game, fullscreen optimizations disabled, OS compatibility modes; repair removes only that option, with a backup), a disabled or delayed graphics card reset (TDR), disabled GPU preemption, changed mouse and keyboard queues, changed priorities of system processes, the DPC watchdog turned off, Windows protections turned off system-wide, merged services, disabled drive maintenance (TRIM) and more boot options meant for debugging. It also finds **games that Windows slowed down for good after a few crashes** (Fault Tolerant Heap) and removes that. Nothing changes until you click, and previous values are saved.

**Load jumps in the undervolt search** (Overclock) – each confirmation run is followed by 15 s of short bursts of work with pauses from 0.5 to 20 ms, every result compared bit for bit, because some unstable settings only fail when the load starts or stops.

**Hardware tests** (TUNE page) – four measurements that change no settings. **Mouse**: the real polling rate while you move the mouse fast, missing reports and the longest gap. **Internet under load**: how much latency rises while data is downloaded and uploaded, and whether the queue forms at the router or behind it (Cloudflare servers, up to 360 MB each way, only after clicking Start). **Graphics memory**: fills the free memory with a pattern, reads it back and compares every byte, with the read speed – GDDR6X and GDDR7 hide failed reads by repeating them, so a clock set too high shows up as lower speed first. **Processor core by core**: loads one core at a time at its highest clock and compares every result with a reference, which finds a Curve Optimizer or undervolt set too low that all-core tests miss; if the computer freezes, the next start names the core it was testing.

**Hitch causes from Windows records** (FPS page) – besides shaders, drivers, memory, disk and processor limits, a hitch can now be tied to: another program working on the **same graphics card engine** as the game (named), a **graphics card reset** (TDR), Windows stopping every core to **save a memory dump**, a **display mode change** or the game rebuilding its picture, the **active window** switching to another program (named), a **device** being connected, lost or blocking the driver queue (named), and a **drive that stopped answering**. Sources: DxgKrnl, DXGI and Win32k events and the Kernel-LiveDump, WerKernel, Kernel-PnP and Storport logs. Observation only; about 0.6 % of one core on an i7-13850HX.

**Evenly spaced hitches** (FPS page) – when hitches keep coming at the same interval, the program says so, for example "Hitches repeat every 60 s (5 times)". An even interval points to a timer: usually a background program, a system task or the game's own regular save. If most of these hitches share a cause, it is named. At least four evenly spaced hitches are needed, so an interval of 60 s takes a measurement of a few minutes.

**Network, the game itself, memory, drive, shaders and sound** (FPS page) – more answers to "why did it hitch":
- **Network gap** – while measuring, the program asks your router every 250 ms whether it answers (an ordinary ping inside the home network) and counts the packets the game had to send again. An online game without data from its server can freeze even when frames are smooth, so the gaps are also shown on their own, for example "the router did not answer 3 times, 12.0 s in total".
- **The game itself** – when nothing outside the game explains a hitch, the program checks the thread that delivers frames: it was computing for at least 60 % of the frame, or waited at least half of it for another thread of the same game or for another program (named). Before, such hitches were only "undetermined".
- **Memory** – Windows or a "RAM cleaner" took at least 256 MB and a fifth of the game's RAM at once, or Windows was moving data inside video memory far more often than usual.
- **Drive** – how many operations took over 128 ms in the last 24 hours and how long the slowest one took, from the summaries Windows writes about once an hour. For a slow read in the game the program also tells whether the drive itself was slow or the request waited in the Windows queue.
- **Shaders** – when Direct3D 12 reports its cache lookups, loading shaders that were already compiled is told apart from compiling new ones.
- **The whole computer stopped** – nothing happened on any processor core for at least 30 % of the long frame. No program is blamed; look at the motherboard firmware and hardware.
- **Sound** – gaps of the Windows sound device itself, and how many of them came together with a picture hitch. Both at once mean the whole system stalled, not just the game.

**Hardware vs latency and stutter: more checks** (System page) – graphics card resets from the last 30 days, and on AMD computers: fTPM firmware from before AMD's stutter fix (PA-410), a missing or disabled 3D V-Cache service on Ryzen X3D processors with two core blocks, and a Radeon driver with stutters listed in AMD's release notes. The AMD checks rest on published data and have not been tried on AMD hardware.

**FPS cap hint** (FPS page) – every measurement also records the average graphics card load. When the card ran at 95% or more and the game does not use NVIDIA Reflex, a note above the history suggests turning Reflex on in the game or setting a limit about 5% below the average FPS: a fully loaded card queues frames and latency rises.

**P cores or one core block for the game** (Power plan page, hybrid processors and processors with several core blocks, off by default) – the running game's processes get only the performance cores through Windows CPU Sets; nothing stays after the game closes. It helps games whose threads Windows moves to E cores and can hurt others, so measure on the FPS page. On processors with several core blocks that each have their own L3 cache (a Ryzen with two CCDs, for example) the same option gives the game the first block – on X3D models the one with 3D V-Cache – because a thread moved between blocks loses its cached data. The AMD chipset driver does a similar thing by parking the second block, so you do not need both. The core-block variant has not been tested on AMD hardware yet.

**Efficiency mode removed from the game** (Power plan page, on by default) – Windows 11 or the user can put a game process into efficiency mode (the green leaf in Task Manager), which drops it to the lowest priority and steers it to the efficient cores. The program checks the running game's processes and removes this mode with a documented Windows function, restoring normal priority. Nothing is changed permanently.

**Fast Load (32GB RAM+)** – reads a game's files into free RAM before you start it, so the game gets them from memory instead of the disk. Game files are not changed and nothing is injected into the game. The list shows every detected game with its size, drive type (NVMe / SATA SSD / HDD) and **DirectStorage readiness**: whether the game ships `dstorage.dll` (and which version), whether it sits on an NVMe drive and whether Windows allows BypassIO there. *Learn* records which parts of the files the game actually reads (Windows ETW, administrator, observation only) – afterwards only that data is loaded, which also fits games larger than the free memory. *Keep in memory* holds the loaded data in Tune Center's own memory until you release it, the game closes or the system runs low on memory. Selected games can load by themselves 2 minutes after the program starts. The gain is largest on SATA drives and HDDs; games that use DirectStorage or unbuffered reads do not benefit.

**Fast Load: add a game by its .exe** – *Add game* takes the .exe of a game that is not on the list (from outside the stores, a mod with its own file, a disc version). The program finds the game folder the same way Shader compilation does and lists the game; from there the whole folder can be loaded or its reads recorded. Games added by hand have a *Remove* button, and the list is shared with Shader compilation.

**Power plan** – turns on a chosen Windows power plan while a game runs (for example Ultimate Performance, with core parking off) and returns to a second chosen plan when the game closes. A plan changed by hand between games is left alone. The installer adds a gaming power plan for the processor in the PC (created only when it is missing; the page also has a button for it). **Intel Power Plan** (called Tune Power Plan in 0.66; an existing one is renamed): a copy of Balanced with EPP 0 on the P and E cores, a 100 % minimum processor state, only shallow idle states and no link power saving for PCI Express, USB and disks. In Tune Mark, EPP 0 alone made frame times 12 % steadier and latency 7.5 % lower. **AMD Power Plan**: the same link, USB, disk and sleep settings with EPP 0 and the aggressive boost mode, but core parking, idle states and the minimum processor state stay at the Windows defaults – on Ryzens with two core blocks (especially X3D) the AMD chipset driver parks the second block while a game runs, and a plan without parking breaks that. The AMD plan has not been tested on AMD hardware yet. Without a chosen game plan the page suggests this one.

**GPU power plan** (Power plan page, off by default) – switches the graphics card's plan when a game starts and returns to the chosen plan when it closes. On **NVIDIA** it changes the global driver setting "Power management mode" (the same one as in the NVIDIA Control Panel), for example "Prefer maximum performance" in games and the default otherwise. The driver reads it when a game starts its graphics, so the program looks for a new game every 0.2 s. Measured on an RTX 5070 in Tune Mark capped at 30 FPS: about 2400 MHz without it and 2548 MHz with it; when the card was heavily loaded there was no difference. On **AMD Radeon** it switches the tuning presets from AMD Software (Power Saver, Quiet, Balanced, Turbo, Rage) and changes nothing if custom tuning is active. The AMD part has not been tested on AMD hardware. Intel Arc has no plans to switch.

**Eco plans for the time outside games** (Power plan page, chosen as "Plan after the game") – less power for browsing and video with the desktop still smooth. Measured on an i7-13850HX with an RTX 5070 (1440p 280 Hz, A/B/A/B against Balanced): scrolling a page, the processor 17.4 → 10.9 W and the card 16.3 → 8.5 W; YouTube 4K60, the processor 9.0 → 8.3 W and the card 14.1 → 9.5 W with no more dropped frames. The cost: rebuilding a heavy page takes 106 instead of 76 ms, Speedometer 3 is 19 % lower, and full-load work takes 15 % longer for about 3 % less energy. With the card plan, scrolling sometimes dropped to about 270 of 280 FPS. At idle there was no difference. The processor figures in version 0.75.14 were higher because the test board's BIOS misreported the processor's power (a wrong IMON Offset); these were measured again after fixing it.
- **Eco Power Plan** (processor): Balanced with the fast cores limited to 3.5 GHz and gentler boosting. The installer adds it; not tested on AMD.
- **Eco (low clocks)** (NVIDIA cards): core up to 900 MHz and a low memory mode. A game lifts the limit right away, and any other heavy load does so within a few seconds; a memory overclock comes back with the full clocks.

**E-core L2 prefetchers off during the game** (Power plan page, Intel 12th–14th gen Core with Gracemont E cores, off by default) – the E cores fetch data ahead into the shared L3 cache and RAM on their own, competing with the game threads on the P cores. While a game runs the program turns off the MLC Streamer and L2 AMP on every E core (MSR 0x1A4, documented by Intel) and restores the saved values when the game closes or the program exits; it re-checks every 10 s because sleep restores the factory values. On an i7-13850HX in Tune Mark: 1% low +4 %, average FPS +2 %, frame time 13 % steadier, latency −11 %. Programs that load the E cores (compiling, video encoding) run slower during the game. Needs PawnIO and administrator rights.

**OSD** – the program's own overlay with readings on the game screen. It appears by itself when a game from the installed games list runs and disappears when it closes. It is an ordinary always-on-top Windows window that lets clicks through – nothing is injected into the game. It works in windowed and borderless fullscreen games; in exclusive fullscreen (older games) it is not visible. It hides when you switch to another window and returns with the game. Readings, each of which can be turned off: FPS, 1% low (from the last few minutes of play), hitch count since the game started, GPU core usage, GPU temperature, GPU memory in use, CPU temperature and DLSS when the game uses it - shown by itself, with no shortcut, as the version of the library the game actually loaded (also a newer copy swapped in by the NVIDIA driver), plus FG (frame generation) and RR (Ray Reconstruction) when on; games with anti-cheat hide their library list, so then it is the version of the file in the game folder. FPS, 1% low and hitches come from the same measurement as the FPS page (administrator rights needed); a measurement started by the overlay is not added to the history. Layout: a column in a screen corner or a one-row bar, any of the four corners, text size 12–36 px, with a preview on the page and a button that shows a sample on screen for 5 seconds. A system-wide keyboard shortcut, working in a game and with the program window in the tray, shows or hides the overlay. The NVIDIA driver's own **DLSS indicator** (adds the preset and render resolution) is turned on with a checkbox on the page. A letter or digit needs Ctrl or Alt; F1–F12, Insert, Delete, Home, End, Page Up and Page Down also work alone. Changing the driver indicator needs administrator rights, and a game may read it only at start.

**NVIDIA Reflex in the OSD** – a REFLEX row, recognised by the markers a game sends to the system (nothing is injected): `1` for regular Reflex, `2 Frame Warp` only while Reflex 2 Frame Warp is actually working, `none` when the game sends no markers, with the Streamline library version the game really runs next to it. A game sends the markers also with Reflex turned off in its options, so `1` means the game has Reflex.

**Second screen – a tablet or phone over USB** (at the bottom of the OSD page, off by default) – the program shares its readings (FPS, 1% low, hitches, DLSS, NVIDIA Reflex, temperatures, power, clocks, fans) with an Android device connected by a cable. The server listens on this computer only (127.0.0.1); the program sets `adb reverse` on connected devices itself, so no Wi-Fi is needed. It needs `adb.exe` (Android SDK Platform Tools – the `platform-tools` folder next to the program or in PATH) and USB debugging on the tablet. On the tablet: the Tune Center Screen app (`android/` folder) or a browser at `http://localhost:47800/`. What to show is chosen on the device. Frames are measured even without the overlay, only while a device is connected.

**Desk panel – a 5" ESP32 touch screen over USB** (at the bottom of the OSD page, off by default) – a separate screen for the desk: Elecrow CrowPanel Advance 5.0 (ESP32-S3, 800×480).
- Two large readings with a chart and four small ones; the readings, custom labels and warning limits are chosen on the OSD page. The list includes the power measured by a Tuya plug paired in the POWER tab (everything connected to the plug); it updates less often than temperatures.
- Touch changes the fan profile (three buttons) and the speed of three fans. Speeds set on the screen do not change the saved profiles and are meant to last only until the profile changes, the screen is unplugged or the program closes. **Fan control from the panel has not been tested on hardware yet** – check the speeds in the FAN tab after first use.
- The whole screen turns red and names the component when the processor, graphics card, a drive, memory or the motherboard reaches 90 °C (the limit can be changed or turned off). The normal look returns 5 °C lower.
- Read-only motherboard chips (e.g. Nuvoton NCT6683D) cannot be controlled, so without another fan the profile and speed buttons do nothing. CPU and motherboard temperatures and motherboard fans need PawnIO and administrator rights.

**Ready-made firmware and a step-by-step guide: [Tune Center ESP32 OSD](https://github.com/Atimaniac/tune-center-esp32-osd)** – flashed from the browser, no tools to install.

Building and flashing the panel firmware from source (once, and again after changes in `firmware/panel`):
1. Install the CH340 USB driver (wch.cn) and [PlatformIO Core](https://docs.platformio.org/en/latest/core/installation/).
2. Connect the panel and find its COM port in Device Manager (USB-SERIAL CH340K).
3. Close Tune Center or turn the panel off in it – only one program can use the port.
4. In the repository folder run, with your own port: `pio run -d firmware/panel -t upload --upload-port COM5`. The first build downloads the ESP32 tools and takes a few minutes.
5. Start Tune Center and turn on **Use the panel** on the OSD page.

The screen can be checked without the program: `python firmware/panel/symulator.py COM5` (needs `pyserial`) sends sample data; add `--alarm` to see the red look.

**Pip-Boy 3000 Mk V over USB** (at the bottom of the OSD page, off by default) – readings on the screen of The Wand Company's Pip-Boy replica, in its own style.
- Three tabs changed with the top knob: GAME (FPS, 1% low, temperature and usage of the processor and graphics card), CARD and SYSTEM (up to six readings each, chosen on the OSD page), with two chosen readings and the time in the footer. FPS is measured as for the overlay, also when the overlay is hidden, and needs administrator rights.
- Connect the Pip-Boy with a USB cable, turn it on and tick **Use the Pip-Boy**; the port is found automatically. The program replaces whatever the Pip-Boy is showing at that moment.
- Pressing the left knob returns to the Pip-Boy menu. The readings come back after reconnecting the cable or with the **Show on the Pip-Boy** button. Closing Tune Center also brings the menu back; if the program stops unexpectedly, the screen shows NO SIGNAL after 5 seconds.
- **Control from the Pip-Boy** (a separate option, off by default) adds the CONTROL tab, which the left knob also switches to: turn it to select a fan profile or a fan and press it to confirm; on a fan the first press starts changing the speed and the second one sets it. The PLAY button gets an action chosen on the OSD page: next or previous fan profile, start or stop the FPS measurement, turn the in-game OSD on or off. Fan speeds set this way do not change the saved profile and last until the profile changes, the screen is closed or the Pip-Boy is disconnected. With this option on, the last item on the list returns to the Pip-Boy menu. While the Pip-Boy radio is on, PLAY controls the radio.
- The screen runs only in the Pip-Boy's memory: nothing is written to its SD card or firmware. Checked on firmware 1.24. Its fonts have no Polish letters, so names are shown without diacritics.

### BENCH
Single-thread and multi-thread CPU score (10 s each, own scale for before/after comparisons on the same PC) with the highest CPU temperature and power during the test. The CPU and the graphics card each have their own history of the last 10 results.

**GPU Benchmark (Tune Mark)** – the graphics card test is a separate Unreal Engine 5 program ([TuneMark](https://github.com/Atimaniac/tunemark)) and is not bundled. *Download GPU test* fetches its latest release (about 8 GB in several parts; about 16 GB of free space is needed while it installs) over HTTPS from that repository only, checks the SHA-256 of every part and of the whole archive, and unpacks it into `%LOCALAPPDATA%\TuneCenter\TuneMark`; an interrupted download resumes from the parts already fetched. The button then becomes *Run GPU test*. The test runs in its own window and returns its score, average FPS and lighting mode; Tune Center records the card's highest temperature and average power draw during the run. The mode (RT = hardware ray tracing, or software lighting) is shown next to the score, and the history marks the best result separately for each mode, because the two must not be compared. The CPU and the graphics card each keep their own history of the last 10 results.

**Comparable results** – after a change of the benchmark version, graphics driver or Windows, shaders compile anew and lower the score, so the program runs Tune Mark twice and counts only the second run. The CPU history shows the power plan of every score and marks the best one per plan; the CPU test waits up to 4 s for the in-game power plan to switch on.

**Updating Tune Mark** – with the benchmark installed, the BENCH tab checks its newest release once per start and shows *Update Tune Mark to …* when it is newer; the download replaces the installed benchmark and saved results stay. Tune Mark 1.3 adds NVIDIA Reflex and NVIDIA DLSS on request (`-TCBenchReflex`, `-TCBenchDLSS`); its default run is unchanged, so earlier scores stay comparable.

### OPTIONS and ABOUT
Both open from the buttons next to *UPDATE* in the bottom-right corner. Polish / English, start with Windows, minimize to tray (single instance – starting it again brings the window back), themes (Tune with an optional light variant, Neon Green, Neon City, Crimson), update checks, energy price, **compatibility check**. ABOUT shows the version, the author, a link to this repository and the license notice. Lighting moved to the RGB tab in 0.28.0 (settings are carried over).

## Installation

1. Download **`TuneCenter-Setup.exe`** from the [latest release](https://github.com/Atimaniac/tune-center/releases/latest).
2. Run it. The installer offers to install the **PawnIO** driver (through winget) if it is missing. No .NET or other runtime is needed.
3. Start Tune Center. Later updates install from the app with one click (*UPDATE*, bottom right).

**Portable version:** download **`TuneCenter-Portable.zip`** instead, unpack it anywhere (for example to a USB stick) and run `tunecenter.exe`. Settings and profiles are saved in the same folder, and *UPDATE* replaces the files there from the new ZIP. The optional PawnIO driver is installed separately: `winget install namazso.PawnIO`.

Running as administrator is optional – the GPU, NVIDIA settings, shader compilation, disks and GPU power work without it. CPU tuning, CPU temperature and power, motherboard fans and some TUNE items need administrator rights (a button in the status bar restarts the app elevated).

### Requirements
- Windows 10 or 11, 64-bit
- NVIDIA (GTX/RTX), AMD Radeon or Intel graphics with a current driver
- [PawnIO](https://pawnio.eu) – optional; needed for CPU tuning, CPU, motherboard and RAM sensors, motherboard fans and RAM lighting (installed by the setup)

### If something goes wrong
**Something does not work on your hardware?** Run *OPTIONS > Compatibility check* (or `tunecenter.exe --diagnose`). It only reads - CPU registers, graphics driver functions, sensors, disks, RGB devices, TUNE items, games - and writes `tunecenter-diagnostics.txt` without serial numbers or your user name. *Report on GitHub* copies the report and opens a ready [compatibility issue](https://github.com/Atimaniac/tune-center/issues/new?template=compatibility.yml) - paste it with Ctrl+V. With it, support for new hardware can be fixed without access to it.

When Tune Center crashes, a window shows what happened at the next start (error code, the module that failed). The report is saved next to the program in `tunecenter-crash.log` – please attach it to a [GitHub issue](https://github.com/Atimaniac/tune-center/issues).

## ⚠️ Disclaimer

Tune Center changes clocks, voltages, power limits, fan speeds and system settings. Overly aggressive values can make your PC unstable or reduce cooling. Change one thing at a time and test stability. You use the program at your own risk.

## Building from source

```powershell
# Rust (stable, MSVC), Inno Setup 6
.\build.ps1             # cargo build --release, licence notices, PawnIO modules -> dist\
.\build-installer.ps1   # installer -> installer-output\TuneCenter-Setup.exe (+ portable ZIP)
.\build-portable.ps1    # portable version -> portable-output\TuneCenter-Portable.zip
```

Attach both `TuneCenter-Setup.exe` and `TuneCenter-Portable.zip` to every release: the portable version updates only from an asset whose name ends in `Portable.zip`.

Run the program from `dist\tunecenter.exe`, not from `target\release`: only `dist\` has the PawnIO modules (`modules\`) and the licence texts (`licenses\`). The first build installs [cargo-about](https://github.com/EmbarkStudios/cargo-about), which writes the licence notices of the Rust libraries.

## Privacy

Tune Center has no telemetry, accounts or ads. It contacts GitHub (program updates) and NVIDIA (driver updates) only to check for and download updates; both checks can be turned off. See [PRIVACY.md](PRIVACY.md).

## License

Tune Center – PC tuning and monitoring in one window<br>
Copyright (C) 2026 Atimaniac

This program is free software: you can redistribute it and/or modify it under the terms of the GNU General Public License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version.

This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License for more details.

You should have received a copy of the GNU General Public License along with this program. If not, see <https://www.gnu.org/licenses/>.

What this means in practice:

- You may use the program for any purpose, study and change its source code, and share copies – free of charge or for a fee.
- If you distribute the program or a modified version, you must do it under the same license (GPL-3.0-or-later), keep the copyright notices and make the complete source code available.
- There is no warranty, and the author is not liable for damage caused by using the program.

The full license text is in [LICENSE](LICENSE); it is also installed next to the program and summarised in the ABOUT tab. Third-party components keep their own licenses – see [THIRD-PARTY.md](THIRD-PARTY.md).

## Credits

Built with [egui/eframe](https://github.com/emilk/egui) and [PawnIO](https://pawnio.eu).

Parts of Tune Center are based on other open projects:

- **Shader pre-compilation** – the readers for many game engines are Rust translations of the readers in [SCSKiller](https://github.com/BlueHeisenberg/SCSKiller) (GPL-3.0-or-later). Tune Center is an unofficial, independent program: it is not an SCSKiller build and is not affiliated with its authors.
- **Motherboard and processor sensors, fan control** – ported from [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) (MPL-2.0).
- **RGB lighting** – device tables, packet layouts and effect parameters from [OpenRGB](https://gitlab.com/CalcProgrammer1/OpenRGB) (GPL-2.0-or-later).

See [THIRD-PARTY.md](THIRD-PARTY.md) for the full list of components, the files concerned and the licenses.

<sub>Polish documentation: [README.pl.md](README.pl.md)</sub>
