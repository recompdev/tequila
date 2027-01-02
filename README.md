# Tequila

**[💬 Join Tequila on Fluxer](https://fluxer.gg/bRXXJq3X)** · **[☕ Support on Buy Me a Coffee](https://buymeacoffee.com/recompdev)**

**Tequila v2.0.0** is a Windows D3D12 compatibility runtime with its own desktop launcher, focused on clean visuals, smooth frame pacing, and stability on NVIDIA RTX GPUs (8 GB to 16 GB+) and modern multi-core CPUs.

> **GPU support: NVIDIA RTX recommended.** AMD Radeon and Intel Arc are supported since v0.8 as **early support** (with major AMD RDNA layout, probe, and water-sparkle UX improvements in v1.0.0): it does not work on every card yet.

> **Free and open-source, GPL-3.0-or-later** ([LICENSE](LICENSE)). Tequila builds on earlier open-source projects: where the code comes from and who made what is in [ATTRIBUTION.md](ATTRIBUTION.md).  
> **No game files, copyrighted assets, or proprietary NVIDIA/AMD/Intel runtime DLLs are distributed in this repository or its releases.**

## Community & Support

- **Chat, updates & support:** [Tequila on Fluxer](https://fluxer.gg/bRXXJq3X)
- **Support development:** [Buy Me a Coffee](https://buymeacoffee.com/recompdev)

---

## What's New in v2.0.0

**This release runs Native only.** For the Classic renderer, use **2.0.0-legacy**. The full list is in [CHANGELOG.md](CHANGELOG.md).

- **Liquid Glass Launcher & Classic Toggle:** new Liquid Glass look (default) with Home page, Sunset pink-to-blue gradients, settings tree, starred Quick settings, profiles, 75–150% UI scale, golden Donate placement in both layouts, quick top-right Classic ↔ Liquid Glass toggle, Release Notes with version rollback back to v0.7.0, and **Benchmark** (VIrage) beside Play.
- **Fast-Stream Cache (LZ4 + Pre-build):** LZ4 is now the default (~90 GB full vs ~190 GB), with a **Pre-build Cache** button beside Play for every cache size and automatic download of files skipped by older updaters.
- **Engine, VIPT & VRAM Upgrades:** faster and cleaner VIPT (18 lighting fixes + native 4K on 16 GB+ GPUs), full-resolution sun shadows, 1 ms streamed-texture frame budget, lower VRAM usage (default on ≤12 GB NVIDIA cards + up to 265 MiB RT savings + dynamic hair memory + "Free VRAM now" in F10), high-FPS script/water/weather timer fixes, fifth-frame GPU hang fix, and full **Tune my PC** + **Free-camera photo mode** in F10.
- **Upscaling, Frame Gen & Mods:** DLSS Frame Generation 5×/6× on RTX 50, OptiScaler FG Input/Output routing, experimental OptiScaler-F5 & ANR support, **Tequila Mod Tool** & Mod Host, and expanded **DualSense** haptics (Trigger Style, Road Feel, Hits & Doors, Better car feeling, lower Bluetooth latency, full-press trigger calibration).
- **Shader note:** `render.pack` prepares once on first launch, and the Fast-Stream Cache rebuilds from scratch for the new LZ4 layout.

## What's New in v1.1.0-rc1

A release candidate. The full list is in [CHANGELOG.md](CHANGELOG.md).

- **v1.0.0 & RC1 regressions fixed:** `LARP_MESH_PACK` defaults off while finer hair (Darner) stays **on** by default with DLSS and DLAA (opt-out in Upscaling or `LARP_PC_RENDER_HAIR=0`), Sharper Textures defaults off with VRAM-headroom backoff and steadier held allowance (`Ememas07#116`, never latching a cap while off), adaptive texture creation pacing with full relief on slow frames, overflow distance clamping without dropping queued promotions, `fetch_back` governor guard (`Ememas07#118`), dynamic unused-texture cache cap (`#513`), and `model_detail`/`textures_at_speed` reset to game defaults.
- **VRAM, stability & DLSS hardening:** 4 GiB card tier, WDDM demotion tracking that cleanly recovers after alt-tab and ignores noise on roomy 10+ GiB cards, quantized `ResourceMinLODClamp` steps (#506), Ray Reconstruction `Auto` defaulting to Preset **D** (`Ememas07#113`/`#122`) with history-filled water preservation & `LARP_RR_RAW_GLASS`/`LARP_RR_RAW_SPECMV` switches (`#114`), off-list DLSS SR recreation with retry (#491), per-frame glass-ray sync across all upscalers, RTGI Ultra mirror atlas fix and accurate OOM/30s watchdog crash messages (`Ememas07#126`), wheel-ground crash guard (`#514`), `ClearArea` teleport crash fix (`+0x50b2645`), Wine command-list memory reset (`#515`), legacy `fg_backend=ngx` migration, and Native Photo Mode without overlay panels (`#496`).
- **HDR, shaders & stability:** RenoDX.4 defaults to Vanilla with Classic LUT/root-signature fixes, bloom negative-channel clamp (#502), Radeon lamp shadow barriers (`tequila-dev#349`), RTX 50 breaking-glass guard, OptiScaler + DLSS INT8 mutual exclusion (with cleanup error reporting and env removal when off), and 10 ported GPL-3.0 peer fixes (Rum, Suspect, Darner).
- **Mod Manager, Launcher & 15 languages:** automatic shared runtime DLL handoff on mod disable/remove, external-modification detection with **Accept changes**, RPF9 raw entry virtual overlays (`or-io`), optional-only sounds and empty `compat` fixes, opt-in dev updates off by default (`Ememas07#107`), Version Menu beside the version number, dated settings exports & import backups, **Benchmark V2 (Experimental)** with 10 scenes, AMD-only toggle display on non-AMD GPUs, 1-click Version Rollback, configurable **Screenshot** hotkey (`F12`, `Ememas07#115`), opt-in DualSense **Phone Calls on Controller** (off by default, `Ememas07#112`), last autosave on Native Quit Game (`Ememas07#108`), NR Preset `Auto/A/B` (`#517`), accurate CPU Profile async-compute status note, support report session version (`Ememas07#117`), Marketplace pagination/filtering, Ryzen X3D SMT warning, `Triangle/Y + D-Pad Down` chord, RTX 50 upscaling UX, and 100% translations across all 15 shipped locales.
- **Shader note:** Native rebuilds `render.pack` automatically once on first launch; Classic refreshes changed programs automatically.

## What's New in v1.0.1-rc1

The full list is in [CHANGELOG.md](CHANGELOG.md).

- **Less flicker at dusk and at night (Native):** plants and shop shelves with Max Ray Tracing or Steady Indirect Light.
- **Picture and world:** fewer dots in leaves, hair and shadows, street lamps that light the road from afar, and shallow water at the right speed above 30 fps.
- **New choices in the launcher:** render scale slider, third-person FOV, finer hair, and gap filling at camera cuts with DLSS Frame Generation (off by default).
- **Frame generation:** opt-in XeSS Multi-Frame Generation through OptiScaler, and steadier 3x and 4x at a frame limit.
- **Stability:** two vehicle crashes fixed, and shader preparation stops when the driver refuses every pipeline.
- **Shader note:** Native `render.pack` rebuilds automatically once on first launch.

## What's New in v1.0.0

- **LOD, anti-pop-in & 15 optimized shaders:** paired 3D tree reach/imposter handoff, 16-step rotating LOD crossfade with 15-frame streamed geometry fade-in, 250 ms smooth texture mip fade, resolution-scaled model/pedestrian detail, upscaler-aware texture streaming distance with speed retention, 47.5K visible-list overflow guard, camera-turn upload budget, and 15 zero-visual-loss optimized Native compute/pixel/volumetric shaders.
- **WDDM D3DKMT VRAM governor & deep CPU/GPU/RT perf:** proactive memory governor trimming caches before PCIe spills, DLSS reset handle retirement, batched stream-pool commits, early 8+ command-list handoff, deferred UAV/copy barriers, faster split-recording order, low-overhead recorder/views/buffers/DMA paths, cached RT prebuild sizes, AMD graphics-queue layout retention (`LARP_PC_RENDER_NEAR`) and 8-cell light probes (`Darner #1346`), Native RT BLAS/IB caches (`Darner #1364`), warm LIFO `futex` wakes (`#392`), `fast-bcpack 0.2.1` BC7 decode, DLSS 2× halved-FPS pacing fallback & RTX 40 3×/4× tick-hold (`#389`), NVIDIA Dev Mode cache-probe fix (`Ememas07#47`), RTX 50 616–620 shadow skip (`Ememas07#46`), and DualSense Bluetooth haptics CPU drop (~7% → ~1%).
- **RenoDX.4 HDR & Full Ultrawide (#191, #314):** 21 live F10 HDR calibration/grading controls, fixed Native `b13 space50` LUT bindings, Ray Reconstruction 32+ jitter positions with no auto exposure (`Darner #1229`), RT sun & local shadows above Low with foliage/fence alpha shadows, Steady Indirect Light far ceilings + opt-in `LARP_STEADY_LEAVES=1`, Classic dusk flicker fix (`Ememas07#26`), crisp power cables (`#359`), full 16:9 Ultrawide UI/cutscenes/mini-games with `hud_placement`, `3840x1200` (32:10) preset, and arbitrary even custom `WxH` resolutions (`640..=7680 × 360..=4320`).
- **Map, Input, Mods & Launcher:** aircraft key prompts (`Ememas07#53`), F9 non-turbo CPU % (`Ememas07#54`), F10 vibration & trigger strength (`Ememas07#55`), Native-aware FasterMP/SixM hosts (`Ememas07#56`), in-place `GameInput` mod shim (`Ememas07#57`), fast Mod Manager scanning/compact Undo/safe GC (`Ememas07#58`), pause map `Space` stars & cursor markers (`Ememas07#43`), vehicle radio stick-key prompts (`Ememas07#52`), TrueKeys pressure bar (`Ememas07#45`), post-hook `title_watch` mods (`Ememas07#41`), VISE conflict naming (`Ememas07#51`), **VISE v1.2.1**, **PS5 Pro RT** preset, Playtime toggles (UI + opt-in Discord RPC), Multi-monitor selector (`LARP_DISPLAY`), hardened Version Rollback, Copy Launch Command preview, Direct `--play` Shortcut, and complete translations across all 15 launcher languages.
- **Shader note:** Native `render.pack` rebuilds automatically once on first launch (a few minutes; no reinstall needed).

## What's New in v0.8.2

- **Mod Manager V2 & one-click VISE 1.2.0:** package-based installs, updates, undo/rollback, collections, paginated mod sources, Liquid Glass UI alignment, and an off-by-default SHA-256-verified VISE 1.2.0 switch under **Mods → Installed**.
- **Debug tab & launcher upgrades:** searchable list of ~1,689 `LARP_*`/`TEQUILA_*` variables, Ray Tracing toggle, Total FPS Cap, configurable performance overlay hotkey, Clear Shader Cache, VIrage v1.0.0 headless benchmark runtime, and complete Simplified Chinese and Vietnamese translations.
- **XeSS / XeMFG & DLSS 5 Force On:** opt-in XeSS frame generation (XeMFG and DLSS INT8), `Off / On / Force on` for DLSS 5 neural rendering, and improved 3x/4x frame generation pacing on RTX 20 and 30 cards.
- **Visual & GPU fixes:** RTX 50 dark sky/cloud/fog blocks fixed, AMD RDNA 2 daytime and nighttime shadow fixes, Path Tracing accuracy and stability updates, Full-detail reflections, water Ray Reconstruction guides, 16× anisotropic filtering, milder night lens-flare floor, smoother 10 m tree LOD crossfade, and car-bumper shadow trail fix.
- **Faster Startup, CPU & VRAM stability:** Faster Startup in Native (by Zlizz3R, MIT), hybrid Intel E-core fixes, stale driver-cache self-healing, preserved `D3DSCache` when truncated, severe-fragmentation file-texture heap compaction, opt-in idle 4K interface target release, and broad GPU/RT/PT/CPU/streaming optimizations.
- **New controller prompts & haptics:** redrawn PlayStation and keyboard/mouse button prompts (Kole & AeroWeak), opt-in DualSense USB haptics/touchpad map/background pads, and Xbox impulse trigger controls.

## What's New in v0.8

- **Smoother native version:** more is compiled before play, textures arrive sooner, and frame times are steadier.
- **Marketplace:** add your own mod sources, then browse, install and update mods in the launcher. It comes without any source.
- **Search settings** over all tabs with Ctrl+K, and a **Sound** page for the native version.
- **Sharp Sun & Night Shadows** by Peacerabbit, off by default.
- **RenoDX HDR** next to HDR10, a **Yellow filter** for the game's warm tint, and four levels for DLSS 5 neural rendering.
- **Steadier indirect light** and **ray-traced reflections that reach farther** in the native version.
- **Ray Reconstruction: Off, On or Force on,** in the launcher and in the game.
- **More mods in the native version,** such as Homestead, TrueKeys and GameInput mods.
- **Report a problem:** one click makes an anonymized .zip for a bug report. Nothing is sent on its own.
- **A start that fails says why,** and a new folder plays without a visit to Runtimes.
- **Coming from v0.7?** Your prepared shaders are used again.

## What's New in v0.7

No shader rebuild: your shader cache is kept.

- **v0.7.2:** trophies with a page of their own in the launcher, black shadows fixed in Series S mode, sharp roads and walls at flat angles, a new Mods page, and Prepare Shaders for the native version.
- **Native PC version (experimental, off by default):** made on your PC from your own copy of the game. See [The Native Version](#the-native-version-optional).
- **Textures arrive faster,** with a limit per frame so that they do not cause hitches.
- **FPS caps above 60 without Frame Generation:** 80, 100, 120, 144 and 240.
- **New launcher:** redesigned in its four themes, with a 3D chrome intro and nothing running behind the game.
- **Smoother Frame Generation 3× and 4×** on RTX 40.
- **Mods load once the game is ready,** and the icons on the ultrawide pause map are no longer stretched.
- **Shader progress** shows its speed and the time left.

## What's New in v0.6.0

Shaders are rebuilt once. If you use a preset, press it again once.

- **Max Ray Tracing:** sharper ray traced reflections with DLSS Ray Reconstruction (Beer RR by larp-more-better). The **PS5 Pro** preset turns it on for cards with 12 GB or more.
- **Smoother:** fewer stutters, none after the pause menu and black screens, less input lag with Frame Generation 2x, less work for the graphics card, less video memory, faster loading.
- **Intel P+E processors:** better performance in busy scenes with the "Intel P+E cores" profile.
- **Picture:** draw distance now moves objects too, steadier shadows from the sun and from lamps, and a cleaner interface with Frame Generation.
- **DualSense:** PS5 haptics and the controller's speaker over USB and Bluetooth; lights of GameSir and other RGB controllers.
- **Photo Mode pictures** saved to your Pictures folder, and **Discord Rich Presence** (can be turned off).
- **F9 alerts** only when something is really wrong, and F11 dismisses them.

## What's New in v0.5.2

Hotfix, no shader rebuild: your shader cache is kept.

- **Less grain on shadows** on and around characters (street lamps, car lights and other local lights).
- **Less lighting, car and texture flicker** with Frame Generation or when VRAM is full (notably on 8 GB cards).
- **Phone selfie preview** no longer stays black.
- **Fewer streaming freezes** and less RAM growth in long sessions.
- **No more missing ground** when VRAM runs out.
- **Correct VRAM figures** in the F9 overlay.

## What's New in v0.5.0

- **Smoother:** fewer frame hitches (deferred list translation off by default), distant building lights and road textures stream in on time, and the driver shader cache is trimmed while RAM is tight.
- **Cleaner launcher:** new launcher and in-game overlay design, Unbounded display type, no outlines, new F9 frame-time graph, new background art. F10 now works with the mouse.
- **Launcher in 15 languages:** pick one in Appearance → Language, or leave it on Auto.
- **Share settings:** export your graphics and launch options to a file and import a friend's; PS5 Pro and PS5 Pro RT presets beside Series S / X.
- **Visual fixes:** black squares in the sky and with DLSS below Native, flickering textures on RTX 50, moving light on foliage at night, weather stuck on one cycle.
- **Stability & frame generation:** gym crash/hang fixed, scope/binocular FPS drop fixed, XeSS Frame Generation with proper pacing, DLSS 5 no longer paused by the phone, overlay windows no longer taken for the game window.
- **Lighter on the CPU:** Intel CPUs no longer take thousands of exceptions a second on a console instruction, per-block global table lock, Reflex pacing that follows CPU load, faster audio, V-Cache CCD pinning on dual-CCD Ryzen.
- **Memory:** less VRAM used on 8 and 12 GB cards, smaller RT slabs under 10 GB, idle DLSS/RR/FG buffers released, about thirty shaders tuned.

Full release history: [CHANGELOG.md](CHANGELOG.md).

---

## Recommended Hardware

| Component | Entry (8–10 GB VRAM) | Recommended (12 GB VRAM) | High-End (16 GB+ VRAM) |
|---|---|---|---|
| **GPU** (NVIDIA RTX only) | RTX 20/30/40/50 with 8–10 GB | RTX 4070 / 4070 SUPER / 5070 | RTX 4080 / 4090 / 5070 Ti+ |
| **CPU** | 6C/12T with AVX2 (`x86-64-v3`) | 8C/16T (Ryzen X3D or Intel Hybrid) | 8C–16C X3D / Intel 13th–14th Gen |
| **RAM** | 16 GB *(disable pipeline RAM retention if tight)* | 32 GB | 32 GB+ |
| **Storage** | SSD / NVMe SSD | NVMe SSD | PCIe 4.0 NVMe SSD |
| **OS** | Windows 10/11 64-bit | Windows 11 64-bit, HAGS + VRR | Windows 11 64-bit, HAGS + VRR |

---

## Quick Start & Updating

- **Updating from an earlier Tequila release:** open **`tequila-launcher.exe`** and click the version button at the top right for a 1-click update, or extract **`tequila-win64.zip`** into a fresh folder. Your saves and `settings.ini` are preserved.
- **Fresh install:** download **`tequila-win64.zip`** from **Releases**, extract it, run **`tequila-launcher.exe`**, select your game folder, and install the official runtimes from the **Runtimes** tab.
- **With [RecompLauncher](https://recomplauncher.com):** it installs, updates and starts Tequila and keeps your saves in the installation. See [docs/recomplauncher.md](docs/recomplauncher.md).
- **First launch:** shaders are compiled once on a fresh install; later launches are fast. Updating from 0.6.0 keeps them.
- **Mods & advanced tuning:** see [docs/mods.md](docs/mods.md), [docs/frame-warp.md](docs/frame-warp.md), and [docs/RECOMMENDED_CONFIG.md](docs/RECOMMENDED_CONFIG.md).
- **Translations & localization:** see [TRANSLATING.md](TRANSLATING.md) for editing Launcher and in-game F9/F10 locale files (including live-testing without rebuilding).

---

## Starting the game

Tequila 2.0 runs Native only. It builds a Windows program on your PC from your own copy of the game. If your PC cannot run Native, see the [releases page](https://github.com/recompdev/tequila/releases) for **2.0.0-legacy**, the last version with the Classic renderer.

- Choose **Play** in either launcher layout. Existing saves, `settings.ini`, key bindings and mods are kept. The Classic launcher look is still available under Settings.
- **The first start prepares the game once.** The **Play** tab shows both steps and the time left:
  1. *Converting the game's shaders*, about 10 minutes on a fast processor.
  2. *Building pipelines*, a few minutes up to half an hour. **Play now** starts the game and leaves the rest for after you close it.
- **You can stop at any time** with **Cancel**. What is made is kept, and the next start goes on from there. Later starts have nothing to prepare.
- **After an update** the shaders are converted again only if the new Tequila makes them differently. **Play now** uses the old ones for that session.
- **Space:** 7.5 GB free on the drive with Tequila for the first start, of which about 1.5 GB stay in use, and up to 3 GB for pipelines in the cache folder.
- **Where it is:** everything lies in the `native` folder beside `tequila.exe`. Nothing is written to the game's folder. `native\render.pack` and `native\tequila.exe` are made from your game: do not share them.
- **If it does not start,** the reason is in the launcher's **Console**; its log is `tequila-native.log` behind **Open Logs Folder** there.

The native version comes from Hustler, Darner and LarpSandwich Native; see [ATTRIBUTION.md](ATTRIBUTION.md).

---

### Running VIrage

On the Play page, choose **Benchmark** to start a VIrage session. If the launcher shows **Install VIrage**, select it first. The default route is a 60-second city flight. VIrage closes the game after the run. Open **Console → Performance tools → Results** for the files. In the Classic launcher layout, **Results** is directly on Console. Normal Play leaves VIrage off.

## Building from Source (Windows x64)

Requirements: Rust toolchain (`x86_64-pc-windows-msvc`), Visual Studio C++ Build Tools, LLVM/Clang, Windows SDK (`dxc.exe`), WebView2 Runtime, and Node.js 22+ (with `npm` or `pnpm`).

### Launcher (`tequila-launcher.exe`)

```powershell
cd launcher
npm ci
npm run build
cargo build --release --locked --manifest-path src-tauri\Cargo.toml
```

The built launcher is output to `launcher\src-tauri\target\release\tequila-launcher.exe`.

For live UI development (hot-reloading the frontend inside the Tauri window) or running tests:

```powershell
cd launcher
npm run tauri dev                                  # live dev window
npm test                                           # frontend unit tests
cargo test --manifest-path src-tauri\Cargo.toml    # Rust backend tests
```

A test fails that your change has nothing to do with? See [docs/testing.md](docs/testing.md).

### Native PC Renderer (`native/`)

```powershell
cd native
cargo build --release --locked -p tequila-game --lib
cargo build --release --locked -p tequila-game --bin tequila-native
```

Outputs `native\target\release\tequila_native.dll` and `native\target\release\tequila-native.exe`.

### Native host (`tequila.exe`)

From the repository root, run

```powershell
cargo build --release --locked -p larp --features native-pack --bin tequila
```

Outputs `target\release\tequila.exe`. To package the host with the native runtime, use `scripts/build-release.ps1`.

### Full Portable Package

`scripts\build-release.ps1` builds `tequila.exe`, `tequila-launcher.exe`, and the `native/` workspace together and packages `dist\tequila-win64.zip`:

```powershell
.\scripts\build-release.ps1 -Lto thin -SkipInstaller -AllowDirty   # fast local test build
.\scripts\build-release.ps1 -Lto fat                               # full release build (clean tree)
```

Test packages built with `-TestPasswordFile` include VIrage. Use `-IncludeVIrage` to bundle it in a build without a password.
