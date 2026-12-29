# Launcher options and the native version

Every option and variable the launcher gives `tequila.exe`, and whether the native version
(`native/`) uses it. Read from the source of `native/crates` of the branch `native/features` (24
December 2026); nothing here was tried in the game. All other switches: [native-gaps.md](native-gaps.md).
"Who" names the part of the work that would add it.

`settings.ini` and `bindings.ini` are one file for both engines. Keys native does not know are left
in the file as they are.

How they arrive: the launcher starts `tequila.exe run <game> --execute ...` with these variables,
and `tequila.exe` hands its environment on to the native program. What the classic engine gets as
arguments, the launcher also sets as variables for Native (`environment` in
`launcher/src-tauri/src/native.rs`).

## Launch options

| Option | Classic | Native | Who / note |
| --- | --- | --- | --- |
| Game engine | `LARP_ENGINE` | read by `tequila.exe`, not by the game | without it `engine` in the native menu's `menu_style.ini` counts; the launcher always sets it |
| Console Profile | `--console` | yes, `LARP_CONSOLE` | |
| Resolution | `LARP_RESOLUTION` | yes | the same 25 sizes in both; a size the game does not list is fitted by both |
| Aspect ratio | none | yes | the launcher only picks a Resolution by it. Not the F1 menu's `aspect_ratio` |
| Keyboard and mouse | `LARP_MNK=0`, unset for on | yes, the same | off: no key, button or movement reaches the game and the cursor is not held. `bindings.ini` keeps its own `Enabled` |
| Skip Intro Movies | `-skipToIIS` | yes, `LARP_SKIP_INTRO=on` | left unset where native's own menu says `all` |
| Stream Budget | `--stream-budget` | yes, `LARP_STREAM_BUDGET_MB` | |
| Card VRAM Budget | `--card-budget` | yes, any number (`LARP_CARD_BUDGET_MB`) | |
| Kept mips | `LARP_KEPT_MIPS_MB` | no | not needed: native keeps textures in its own way. Row says so |
| Texture streaming policy | `LARP_TEXTURE_POLICY` | no | not needed. Row says so |
| LOD fade variants | `LARP_QUAD_PREWARM` | no | not needed: pipelines are made before play. Row says so |
| Rain streak barrier fix | `LARP_RAIN_BARRIERS` | no | not needed: a switch of the classic renderer. Row says so |
| AMD Foliage Fix (RX 6000) | `LARP_KILLS_GO_ON=all`, unset when off | no | Classic only, for Play and Prepare Shaders. Unset keeps 0.8's built-in AMD default (on except RX 6000) and never sets `LARP_NO_LIVE_QUADS`. Row says so |
| Shader Preparation | `prepare-shaders` | no | not needed: native prepares itself. Row says so |
| Ultimate Edition, Vice City pack | `LARP_OWNED` | yes | |
| DLSS Render Preset | `LARP_DLSS_PRESET` | yes, letters and numbers | |
| DLSS INT8 | `LARP_DLSS_INT8`, `_DIR` | yes | the package beside `tequila.exe` or the folder named; the library says itself whether the card can |
| Texture Mip Bias | `LARP_MIP_BIAS` | yes, `stable` too | with Ray Reconstruction, `stable` keeps the samplers the engine marked half a level softer |
| CPU Profile | the two below | yes | `LARP_CORES` works natively too, but the launcher does not set it for either |
| Subrender Workers | `LARP_SUBRENDER_WORKERS` | yes, 5 up to what the game allows, and `auto` | |
| Async Compute Queue | `LARP_ASYNC_COMPUTE` | yes | off: the engine's compute work runs on queues of the card's graphics kind. The game's own row in F10 (`async_compute_enabled`) decides whether the engine puts work there at all |
| Lazy Pipeline Compilation | `LARP_LAZY_PIPELINES` | no | not needed: a developer's switch. Row says so |
| Performance Overlay | `LARP_PERF_OVERLAY` | yes | |
| Ultrawide | `LARP_ULTRAWIDE=1`, unset for off | yes | both read `ultrawide\uw-options.ini` beside `tequila.exe`. A Resolution the game does not list (3440x1440, 16:10) is fitted without the option too; `LARP_ULTRAWIDE=0`, which the launcher does not send, turns that off for Native |
| Allow Tearing | `LARP_NO_TEARING` | yes | |
| VSync | `LARP_VSYNC` | yes | |
| Steady Indirect Light | none | yes, `LARP_STEADY_INDIRECT_LIGHT` | native alone, off by default from 0.8.1: the launcher sets it only with the native engine, because a variable Classic does not know gives its warm pipeline list another name |
| Far RT Reflections | none | yes, `LARP_RT_FAR_OBJECTS` | native alone, off by default from 0.8.1 (`1` enables 1-degree moving-object RT inclusion at every quality level) |
| Dynamic Weather Fix | `LARP_WEATHER_FIX` | yes | |
| DualSense triggers, strength, light bar, haptics, haptics gain, speaker, speaker gain, police radio, PS5 feel, diagnostic log | `LARP_DS_TRIGGERS`, `LARP_DS_TRIGGER_STRENGTH`, `LARP_DS_LIGHTBAR`, `LARP_DS_HAPTICS`, `LARP_HAPTICS_GAIN_DB`, `LARP_DS_SPEAKER`, `LARP_DS_SPEAKER_GAIN_DB`, `LARP_DS_POLICE_RADIO`, `LARP_DS_PS5_FEEL`, `LARP_HAPTICS_LOG` | yes | |
| Other controllers' LED | `LARP_XBOX_LED` | yes | |
| DirectStorage cache | `LARP_DSTORAGE_CACHE_GB` | yes | without it 256 GB, as in classic; what was not used for longest goes first |
| MFG-Unlocker, its file | `LARP_MFG_UNLOCKER` | yes | |
| Shader replacements | `LARP_SHADER_REPLACE` | the folder: no; `0`: yes | a folder of translated programs has nothing to replace here. `0` and `LARP_SHADER_REPLACE_SKIP` run the game's own programs instead of Tequila's. Row says so |

## Variables without an option

| Variable | Native | Who / note |
| --- | --- | --- |
| `LARP_GAME_DIR`, `LARP_DATA_DIR`, `LARP_CACHE_DIR`, `LARP_LOG`, `LARP_MNK_BINDINGS` | yes | |
| `LARP_LOG_FILE` | yes | set for Native only, to `logs\tequila.log`. The native log goes beside it as `tequila-native.log`, that of the pipelines as `tequila-native-pipelines.log` |
| `LARP_DLSS_PATH`, `LARP_FSR_PATH`, `LARP_XESS_PATH` | yes | the launcher always names the folders beside `tequila.exe`, or those in the game's `bin` folder. A start without the launcher gets them from `apps/larp/src/native.rs` |
| `LARP_STREAMLINE_DIR` | yes, for `nvngx_dlssg.dll` | set by the launcher where Streamline is installed, and by `tequila.exe` for a start without the launcher (`streamline` beside it) |
| neural rendering's library, `dlss-nr-compat` beside `tequila.exe` | yes | no variable: both look there |
| `LARP_XESS_FG` | not needed | it hands the choice made in `settings.ini` to the classic engine; Native reads `frame_generator` itself |
| `LARP_RT` | not needed | the launcher always says `hardware`; off is `ray_tracing` in the menu |
| `LARP_OVERLAY_THEME` | yes | the waiting window of a first start, F9 and F10 |
| `LARP_D3D12_DRED` | yes | after a lost device: `hw` for Classic, `faults` for Native |

## settings.ini

| Key | Native | Who / note |
| --- | --- | --- |
| `beer_rr`, `perf_alerts`, `rain_fix` | yes | |
| `rr_mode` | no | not needed: no effect in the classic version either. Row says so |
| `hdr_black_level`, `hdr_brightness`, `hdr_paper_white`, `hdr_peak_brightness`, `panel_opacity` | yes | |
| `frame_generator` (`dlss`, `fsr`, `xess`) | yes | |
| all others the launcher shows | yes, or known under a new name (`draw_scale`) | |

## bindings.ini

The launcher always sets `LARP_MNK_BINDINGS` for Play, so both engines read the same file. `Walk`,
`WalkScale` and the other lines only the games' own menus write are kept when the launcher saves.
For a start without the launcher `tequila.exe` names `bindings.ini` beside it, if there is one.

## Presets

Series S, Series X and PS5 Pro write `settings.ini`, the same for both engines. Native knows all the
keys they write.

## Keeping this true

`options_noted_as_classic_only_are_not_read_by_native` (`cargo test` in `launcher/src-tauri`) fails
when native learns one of the launch options noted in `nativeNotes` (`launcher/src/controls.ts`).
`settings_noted_as_classic_only_are_missing_in_natives_table` does the same for the `settings.ini`
keys. Remove the row there and change this table. Neither covers `LARP_MFG_UNLOCKER`, whose name
native's menu has already, nor `LARP_SHADER_REPLACE`: natively only `0` counts, not a folder.
