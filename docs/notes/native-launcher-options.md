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
| Resolution | `LARP_RESOLUTION` | yes | the same 25 sizes in both; a size the game does not list is fitted by both. Auto is the screen's own size where it is one of the 25 and has no more pixels than the console profile's, else the largest of the game's own that fits the screen (the profile's own is left unset); a `resolution` in settings.ini (F10) counts before Auto |
| Aspect ratio | none | yes | the launcher only picks a Resolution by it. Not the F1 menu's `aspect_ratio` |
| Keyboard and mouse | `LARP_MNK=0`, unset for on | yes, the same | off: no key, button or movement reaches the game and the cursor is not held. `bindings.ini` keeps its own `Enabled` |
| Skip Intro Movies | `-skipToIIS` | yes, `LARP_SKIP_INTRO=on` | left unset where native's own menu says `all` |
| OptiScaler's FG Input | `OptiScaler.ini` | yes. With `upscaler` on a GeForce also `LARP_NATIVE_STREAMLINE=0` and `LARP_FRAME_GENERATION=off` | what OptiScaler makes the frames from: `nvngx`, `streamline` or `upscaler`. With the last the game's own frames stay off, whatever its settings say |
| OptiScaler's FG Output | `OptiScaler.ini` | yes, and `LARP_OPTISCALER_FG` (`xess`, `dlss`, `fsr`) | what makes the frames behind OptiScaler. The file is the launcher's work (`optiscaler_xefg.rs`); Native only names the maker by the variable, and one from before it says Intel XeSS |
| Stream Budget | `--stream-budget` | yes, `LARP_STREAM_BUDGET_MB` | |
| Card VRAM Budget | `--card-budget` | yes, any number (`LARP_CARD_BUDGET_MB`) | |
| Graphics memory governor | `LARP_MEMORY_GOVERNOR=watch` when off (the default), unset when on | yes | Native only. Without the launcher the governor is on unless the variable says otherwise. Not `0`: that also ends the search for memory Windows keeps off the card (#463) |
| Kept mips | `LARP_KEPT_MIPS_MB` | no | not needed: native keeps textures in its own way. Row says so |
| Texture streaming policy | `LARP_TEXTURE_POLICY` | no | not needed. Row says so |
| LOD fade variants | `LARP_QUAD_PREWARM` | no | not needed: pipelines are made before play. Row says so |
| Extra smoothing when turning | `LARP_PC_TURN_SMOOTH=1`, unset when off | yes | Native only. Never `0`: that takes the 100 ms limit away |
| Fill gaps at camera cuts | `LARP_PC_FG_FILL_GAPS=1`, unset when off (the default) | yes | Native only, with DLSS Frame Generation on a GeForce RTX card. Play only |
| Rain streak barrier fix | `LARP_RAIN_BARRIERS` | no | not needed: a switch of the classic renderer. Row says so |
| AMD Foliage Fix (RX 6000) | `LARP_KILLS_GO_ON=all`, unset when off | yes, via the shared shader translator | Play and Prepare Shaders both read the switch. Off preserves the GPU default. A change can rebuild the Native pack. |
| Finer hair | `LARP_PC_RENDER_HAIR=0`, unset when on | yes | Native only, with DLSS or DLAA. For Play and Prepare Shaders: two programs more in the pack |
| Shader Preparation | `prepare-shaders` | no | not needed: native prepares itself. Row says so |
| Water in Ray Reconstruction | `LARP_RR_WATER=1`, unset when off | yes | both, GeForce RTX with Ray Reconstruction. Classic needs async compute too |
| Ultimate Edition, Vice City pack | `LARP_OWNED` | yes | |
| DLSS Render Preset | `LARP_DLSS_PRESET` | yes, letters and numbers | |
| DLSS INT8 | `LARP_DLSS_INT8`, `_DIR` | yes | the package beside `tequila.exe` or the folder named; the library says itself whether the card can |
| DLSS INT8 Frame Generation Engine | `LARP_DLSS_INT8_FG_ENGINE=xess`, unset for DLSS | yes | writes `[FrameGeneration] Engine=XeSS` into the package's `dlssg_sm86.ini`; without `dlssg_sm86\xefg\xefg_kernels.dll` both stay with DLSS and say so in the log. With DLSS that file is what it was before the option |
| Texture Mip Bias | `LARP_MIP_BIAS` | yes, `stable` too | |
| CPU Profile | the two below | yes | `LARP_CORES` works natively too, but the launcher does not set it for either |
| Subrender Workers | `LARP_SUBRENDER_WORKERS` | yes, 5 up to what the game allows, and `auto` | |
| Async Compute Queue | `LARP_ASYNC_COMPUTE` | yes | off: the engine's compute work runs on queues of the card's graphics kind. The game's own row in F10 (`async_compute_enabled`) decides whether the engine puts work there at all |
| Lazy Pipeline Compilation | `LARP_LAZY_PIPELINES` | no | not needed: a developer's switch. Row says so |
| Performance Overlay | `LARP_PERF_OVERLAY` | yes | |
| Ultrawide | `LARP_ULTRAWIDE=1`, unset for off | yes | both read `ultrawide\uw-options.ini` beside `tequila.exe`. A Resolution the game does not list (3440x1440, 16:10) is fitted without the option too; `LARP_ULTRAWIDE=0`, which the launcher does not send, turns that off for Native |
| Allow Tearing | `LARP_NO_TEARING` | yes | |
| VSync | `LARP_VSYNC` | yes | |
| Steady Indirect Light | none | yes, `LARP_STEADY_INDIRECT_LIGHT`; `steady_indirect_light` in settings.ini (F10) counts first | native alone, off by default from 0.8.1: the launcher sets it only with the native engine, because a variable Classic does not know gives its warm pipeline list another name |
| Far RT Reflections | none | yes, `LARP_RT_FAR_OBJECTS` | native alone, off by default from 0.8.1 (`1` enables 1-degree moving-object RT inclusion at every quality level) |
| Console-Level Detail | none | yes: `0` for `LARP_MODEL_DETAIL`, `LARP_PEOPLE_DETAIL`, `LARP_TEXTURE_DISTANCE`, `LARP_TEXTURES_AT_SPEED`, `LARP_RT_TREE_DISTANCE`, `LARP_TREE_CHANGE`, `LARP_TREE_FADE`, `LARP_TREE_FAR_FADE`, `LARP_LOD_GRADIENT` and `LARP_FADE_IN`; unset for off | native alone, off by default. One of them named in the Debug tab or given to the launcher keeps its value |
| Dynamic Weather Fix | `LARP_WEATHER_FIX` | yes | |
| DualSense triggers, strength, light bar, haptics, haptics gain, speaker, speaker gain, phone calls on the speaker (off by default), Better car feeling (off by default), police radio, PS5 feel, diagnostic log | `LARP_DS_TRIGGERS`, `LARP_DS_TRIGGER_STRENGTH`, `LARP_DS_LIGHTBAR`, `LARP_DS_HAPTICS`, `LARP_HAPTICS_GAIN_DB`, `LARP_DS_SPEAKER`, `LARP_DS_SPEAKER_GAIN_DB`, `LARP_DS_PHONE_CALLS`, `LARP_DS_CAR_FEEL`, `LARP_DS_POLICE_RADIO`, `LARP_DS_PS5_FEEL`, `LARP_HAPTICS_LOG` | yes | |
| none (Debug tab): controller sounds on a DualShock 4 over Bluetooth, an experiment | none | yes, `LARP_DS4_BT_AUDIO=speaker` or `headset`, `LARP_DS4_BT_VOLUME` (0 to 100) | native alone, off by default; see `native/docs/DS4_BT_AUDIO.md` |
| Other controllers' LED | `LARP_XBOX_LED` | yes | |
| DirectStorage cache | `LARP_DSTORAGE_CACHE_GB` | yes | without it 256 GB, as in classic; what was not used for longest goes first |
| MFG-Unlocker, its file | `LARP_MFG_UNLOCKER` | yes | |
| XeMFG | `LARP_XEMFG=1`, unset for off | yes | both then load the unlocker on cards that are not NVIDIA's too. The launcher copies Intel's two files from `xess` to `RTXMFG-XeSS` beside the unlocker and sets `"xemfgStandalone": 1` in `MFG-Unlocker\RTXMFG-Universal.json`, and takes back both, and only what it did itself, when the option is off. The files are not copied for everyone: 1.8.2 puts hooks into DLSS frame generation's starts as soon as it finds them |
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
