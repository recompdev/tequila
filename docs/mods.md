# Mods

> **Warning. Mods are native code with full access to your PC.** A mod runs inside the game
> process with your user account's rights: it can read, change and delete your files and use
> the network. Only install mods from sources you trust. Tequila does not check, sandbox or
> sign mods, and it downloads nothing.

A mod is a `.dll` or `.asi` file in the `mods` folder beside `tequila.exe`. Graphics, audio and
input proxy DLLs (such as `dxgi.dll`, `xinput1_4.dll` and `winmm.dll`) load early before the
game image is mapped; native mods and plugin hosts (`ViceHook.dll`, trainers and `.asi` plugins)
load after the title image, TLS rewrites, import binding and Tequila's hooks are in place, right
before the title starts. A mod that waits for the game image to be loaded (its file names
`LdrRegisterDllNotification` and `larp-image-`, as some translation mods do) is told of the image
once, as soon as the mod has loaded. In the classic version that is the mapped
`larp-image-<hash>.dll`, after Tequila's hooks are in place. In the native version the image is the
program itself, and the compressed reads of `data.rpf` go by what the mod puts in the way of
DirectStorage. `LARP_MODS_TITLE_WATCH=0` turns this off in both. It needs the mod to look up the
registration with `GetProcAddress`. In the native version, where a mod that started earlier already hooks the game's text lookup, its hook stands aside until the waiting
mod has put its own there, and both then run; the log says so, or why they cannot. Tequila's job-system CPU hooks clash with most ASI
mods, so they are off while mods are loaded, which is a little slower.
`LARP_MODS_KEEP_JOB_HOOKS=1` keeps them on if your mods run well with them;
`LARP_MODS_DISABLE_JOB_HOOKS=<list>` (for example `LARP_TTAS_SPINFIX`) turns off only the ones
you name. The native version loads mods before its own hooks and turns these off only for a mod
that touches the same code, that cannot be looked through (packed), that loads plugins of its
own (ViceHook, a proxy DLL beside `tequila.exe`), or that waits for ViceHook; the log says
which and why. VISE's own files and everything in its `plugins` folder are looked through the same
way; if its plugins lie elsewhere, the hooks go off. A mod for the controls in `mods` usually
leaves them on. If a mod misbehaves there, try `LARP_MODS_KEEP_JOB_HOOKS=0`, which turns them off with any mod. Changes made with any
of the tools below apply at the next start.

In the native version, a mod can also find `GameInputCreate` (`GameInput.dll` ordinal 1) through
the import directory in the game image's headers, and replace methods of the interfaces it returns
in place. The game's controls then go through them. `LARP_MOD_PE_COMPAT=0` or `LARP_MOD_COMPAT=0`
leaves that directory out.

## The mods folder

```
tequila.exe
tequila-mods.exe          the command line (optional)
mods\
  example.dll             enabled
  trainer.asi             enabled
  load-order.txt          optional
  all-off.txt             present only while all mods are off
  disabled\               switched off; never loaded
  removed\                taken out; delete these yourself
```

The engine also loads mods from the folder named by `LARP_MODS_DIR`, if set, before the
`mods` folder. When two folders hold a file with the same name, only the first is loaded.

Tequila never writes into the game folder. If `tequila.exe` sits inside the game folder (the
one with `game_scarlett_master.exe`, or a folder under it), the command line and the launcher
can list the mods but refuse to change them. Move `tequila.exe` into a folder of its own.
The same refusal applies when `mods`, `mods\disabled` or `mods\removed` is a link or junction
that leads into the game folder, and Tequila never writes a file through a link. These checks run
when a change starts; a link created while it runs is not seen. Mod file names that Windows
reserves for devices (`CON`, `NUL`, `COM1`, `LPT1` and so on) or that end in a dot or a space
are refused.

`mods`, `plugins` and `scripts` themselves may be links or junctions to folders elsewhere, to
share them with another launcher for example. Links inside them are not written through. Keep
linked folders on one drive: switching a marketplace mod off moves its files into `mods\`.

An `.asi` that exports `vise_plugin_init` is installed into `plugins\`, by the marketplace as by
**Add files…**, with the `.ini`, `.json` or `.toml` named after it. Where VISE is installed, the
marketplace does the same with an `.asi` that loads `ViceHook.dll`. It also installs into `plugins\`
any `.asi` whose name is already there, so that an update does not leave two copies.

## VISE

The VISE runner appears under **Mods > Installed** in the launcher as a switch that is **off** by
default. Until you turn it on, nothing of it is downloaded, installed, or loaded, and it costs nothing.
Turning it on downloads the pinned, SHA-256-verified VISE release archive and installs its files
automatically beside `tequila.exe` and in `native`; the same switch takes its loader and plugins out
again. While it is on, the job-system CPU hooks stay on only if none of its files or plugins touches
the same code, as described above.

## Turning mods off

| How | What it does |
|---|---|
| Disable one mod | Moves it to `mods\disabled\`. Enabling moves it back. |
| `mods\all-off.txt` | While the file exists, no mod is loaded. `tequila-mods off` / `on`, `mods-all-off.cmd` / `mods-all-on.cmd` and the launcher create and delete it. |
| `LARP_NO_MODS=1` | Environment variable: no mod is loaded. The tools cannot unset it for you. |

The off file is not called `DISABLED` because Windows ignores case, so that name would clash
with the `disabled\` folder. An `all-off.txt` in the `LARP_MODS_DIR` folder also turns every
mod off.

The built-in ultrawide fix (`LARP_ULTRAWIDE=1`) is part of the engine, not a mod file, so
neither switch affects it.

## Removing a mod

Removing moves the file to `mods\removed\`. Nothing is deleted: to get it back, move it into
`mods\` again. A second file of the same name is kept as `name (2).dll`. Replacing a mod with
`add --overwrite` puts the old copy there too.

The launcher's **Remove** also moves `Name.ini`, `.json`, `.toml`, `.cfg`, `.txt` and the folder
`Name\`. The `mods remove` command moves only the mod's own file.

## Load order

Without `load-order.txt`, mods load alphabetically by path. With it, the listed files load
first, in the listed order, and the rest follow alphabetically.

```
# One file name per line. The first loads first.
hooks.dll
overlay.asi
```

- Write the file name with its extension. Case does not matter.
- Blank lines and lines starting with `#` are ignored.
- A repeated name counts the first time only.
- A name with no matching file is ignored.
- A file whose name starts with `#`, or starts or ends with a space, cannot be listed.

Changing the order with a tool rewrites the file. Comment lines move to the top, and names of
mods that are not currently installed or enabled are kept.

One exception: in a folder that holds a plugin host (`vicehook.dll`), the `.asi` files are
handled after the other mods, whatever the order says. If the host loads, they are left to it.

Another, with the native PC renderer: Homestead (`homestead.dll` with its `Homestead\` folder)
loads first, whatever the order says, and the other mods wait until its log says that it has
found the game, 3 seconds at most. `load-order.txt` is not changed. `TEQUILA_HOMESTEAD_START=0`
turns this off. Without Homestead, or with only part of VISE installed, nothing changes.

And, also with the native PC renderer: FasterMP's `sixm_host.dll` and `sixm.dll` load before all
others, Homestead too, when both lie in the same active mods folder and no earlier folder holds
either of them. The other mods wait until the host has found the game, 12 seconds at most. While
they are loaded, F8 and F9 are FasterMP's during play. With the stock host and client of
build 198, Tequila starts the client through an adapter of its own, once the world is on screen.
The adapter lies in `native\tequila-fmp-v7\`; FasterMP's own files are not changed.
`TEQUILA_FMP_ADAPTER=0` starts without the adapter. Any other host or client, a `sixm-mods` folder
or a `larp_freemode.dll` beside the pair does the same.

## Handset refresh in Native

GameDevice edits the handset mesh and VISE supplies its screen pixels. Native can keep a
separate copy on the card even when the title reuses the same address. Two optional exports
in `tequila_native.dll` let the producer report a completed write on the script tick. Resolve
them at runtime and keep the usual display if they are absent. Both use the Windows x64 ABI.

- `int32_t tequila_handset_geometry_v1(uintptr_t object, uintptr_t cpu, size_t bytes, uint32_t upload)`
  checks a live buffer and its CPU base address. Use 0 to validate all parts before editing,
  then 1 to publish each edited or restored prefix (up to 256 KiB). Returns 1 on success, 0
  on refusal. Keep the object and its bytes stable through the call.
- `int32_t tequila_handset_texture_v1(uintptr_t key)` refreshes a CPU-backed 512 × 1024 color
  texture after filling it and before publishing the sprite. Supply the live resource first.
  Only on 0 (unknown) try the placed address of an existing view. A return of 1 means ready.
  On -1 keep the last complete frame. The wait for the upload is limited to 2 ms.

## Command line

```
tequila-mods [--dir <mods folder>] <command>

  list                       show every mod, its state and its load position
  enable <name>              move a mod back from mods\disabled
  disable <name>             move a mod to mods\disabled
  add <file> [--overwrite]   copy a .dll or .asi into the mods folder
  remove <name>              move a mod to mods\removed
  order <name> <position>    set the load position (1 = first)
  off                        turn all mods off
  on                         turn mods back on
```

`<name>` is the file name with its extension, such as `example.dll`. Without `--dir`, the
folder is `mods` beside `tequila-mods.exe`. `LARP_MODS_DIR` is not read; pass it to `--dir`
if you want to manage that folder. The exit code is 0 on success, 1 on a file error and 2 on
a wrong command line.

`add` refuses other file types, and refuses to replace an installed mod without
`--overwrite`. An added mod is enabled.

To build it:

```
cargo build --release -p larp-modman
```

The program is `target\release\tequila-mods.exe`.

## Double-click scripts

In `scripts\mods\`. Copy them beside `tequila.exe`.

| Script | Does | Needs `tequila-mods.exe` beside it |
|---|---|---|
| `mods-list.cmd` | Lists the mods | yes |
| `mods-open-folder.cmd` | Opens the `mods` folder, creating it first | no |
| `mods-all-off.cmd` | Turns all mods off | yes |
| `mods-all-on.cmd` | Turns mods back on | yes |

## Launcher

The **Mods** tab lists the mods beside the configured `tequila.exe`, with a switch for each and
any problem found in the file. To install, drop a `.zip`, a folder, or a `.dll` or `.asi` file on
the page, or use **Add files…** or **Add folder…**. If a file is already there, the launcher asks
before replacing it. **Remove** moves the mod, its settings and its own folder to `mods\removed`.

There are buttons to load a mod earlier or later, **Open folder**, **Refresh** and a switch for
all mods. The page shows a notice when `LARP_NO_MODS=1` is set, which the game would inherit from
the launcher, and is read only when `tequila.exe` is inside the game folder. It does not manage
the `LARP_MODS_DIR` folder.

## Log lines

The engine prints these at startup. `<name>` is the file name without its extension.

```
Mod <name> loaded (<path>).
Mod <name> did not load (Windows error <code>: <meaning>): running without it.
Mod <name>: left to <host file>, which loads the .asi files beside it.
Mod <name>: skipped (disabled).
mods: off (<path to all-off.txt> exists)
mods: <N> loaded, <M> failed, <K> disabled
```

With `LARP_NO_MODS=1` it writes `mods: off (LARP_NO_MODS=1)` to the log only, not to the
console. With no `mods` folder, or an empty one, it prints nothing.

| Error code | Meaning |
|---|---|
| 126 | a DLL it depends on was not found |
| 127 | a function it needs is missing from a DLL it depends on |
| 193 | not a valid 64-bit Windows DLL |

Other codes are printed without a meaning. Mods left to a plugin host are not counted in the
summary line.

## If the game crashes or will not start

Run `mods-all-off.cmd` (or `tequila-mods off`) and start again. If that fixes it, turn mods
back on and disable them one at a time to find the one responsible.
