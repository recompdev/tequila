# Mod author guide

## What works today

| Area | Status |
| --- | --- |
| Loading `.dll` and `.asi` files from `mods\` | Live (v1.0) |
| `tequila.mod.json` schema 2 parsing | Live (v1.0); `tequila-modtool` checks single manifests |
| Set checks across manifests (`resolve_graph`) | Defined in `larp-modman`; **not wired into the runtime or launcher yet** |
| Enforcing a manifest (`capabilities`, `sessions`, `hook_groups`) when a mod loads | Planned: declarations have no runtime effect today |
| Mod host DLL with the v1.0 C ABI (`host`, `hooks.v1`, `vfs.v1`) | Live (v1.0) as a library |
| The native engine starting the mod host | Live (v1.0) |
| The engine calling your `tq_mod_init_v1` export | **Not wired yet** |
| The engine delivering host events (tick, input, camera and so on) | **Not wired yet** |
| The engine serving `vfs.v1` overlays to the game | **Not wired yet** |
| The v1.1 capabilities in [modhost-abi-v1.1.md](modhost-abi-v1.1.md) | Planned (v1.1) |

You can build against the v1.0 header now. Do not ship a mod that depends on
`tq_mod_init_v1` as its only way to start, because nothing calls it yet. The
classic engine has no mod host at all.

## Folder layout

Put enabled mods in `mods\` beside `tequila.exe`, never in the game folder.

- `mods\disabled\` holds mods that are not loaded.
- `mods\load-order.txt` lists one file name per line; the first loads first.
- `mods\all-off.txt`, while it exists, turns all mods off.
- `LARP_NO_MODS=1` turns mods off for one run.

## The manifest: `tequila.mod.json`

The reader is strict. An unknown or repeated field refuses the whole manifest,
JSON comments and trailing commas are not allowed, and the file may not exceed
256 KiB.

### Minimal

`schema`, `id`, `engines` and `files` are required.

```json
{
  "schema": 2,
  "id": "example-mod",
  "engines": ["native"],
  "files": [{ "path": "example-mod.asi", "role": "native-mod" }]
}
```

This passes with warnings for the missing `version`, `game.images` and `hooks`.

### Full

Replace the zero hashes with the SHA-256 of the game image you tested.

```json
{
  "schema": 2,
  "id": "example-mod",
  "name": "Example Mod",
  "version": "1.2.0",
  "engines": ["classic", "native"],
  "game": {
    "images": ["0000000000000000000000000000000000000000000000000000000000000000"]
  },
  "files": [
    { "path": "example-mod.asi", "role": "native-mod" },
    { "path": "example-mod.ini", "role": "config" }
  ],
  "requires": [{ "id": "example-library", "reason": "shared menu code" }],
  "conflicts": ["example-mod-legacy"],
  "provides": [{ "name": "example-menu", "exclusive": false }],
  "load": { "after": ["example-library"] },
  "hooks": [
    {
      "image": "0000000000000000000000000000000000000000000000000000000000000000",
      "rva": "0x1a2b",
      "length": 5,
      "kind": "detour",
      "chainable": true
    }
  ],
  "keys": ["F5"],
  "capabilities": ["desktop_copy", "external_input"],
  "sessions": ["singleplayer"],
  "hook_groups": ["cpu-jobs"]
}
```

### Field rules

- `id` and other names use ASCII letters, digits, `_`, `.` and `-`, up to 96
  characters, with no spaces and no Windows device names.
- `engines` takes `classic`, `native` or both.
- File paths are relative to the package and use `/`. `..` is refused.
- Roles: `native-mod`, `vise-plugin`, `plugin-host`, `proxy`, `script`,
  `vise-package`, `overlay`, `config`, `asset`. Code roles must be `.dll` or
  `.asi`. `proxy` accepts only known proxy DLL names.
- `requires`, `conflicts` and `load.after` accept a package id or a name that a
  package provides.
- `provides` entries are exclusive unless you set `"exclusive": false`.
- `hooks`: every entry requires `image`, `rva`, `length` and `kind`. `image` is
  the SHA-256 of the game image, `rva` is a `0x` string, `length` is a positive
  number of bytes and `kind` is a name such as `detour`. `chainable` is optional
  and defaults to `false`. Write `"hooks": []` if your mod patches nothing.
- `capabilities`: what your mod asks of the engine. Defaults to empty.
- `sessions`: `singleplayer`, `multiplayer` or both. Defaults to
  `singleplayer`. An empty array is refused.
- `hook_groups`: named sets of engine hooks your mod cares about. Defaults to
  empty.

## Moving from `DllMain` to `tq_mod_init_v1`

Windows holds the loader lock while `DllMain` runs. Loading libraries, waiting
on threads and similar work there can deadlock, and the host forbids every call
from `DllMain`.

1. Reduce `DllMain` to `DisableThreadLibraryCalls` and storing the module handle.
2. Move setup into an exported `tq_mod_init_v1`.
3. Check the table before using it.
4. Query the capabilities you need and handle failure.
5. Replace private frame or input hooks with `host->subscribe`, once events are
   delivered.

```c
#include <windows.h>
#include "tequila_modhost.h"

static const tq_host_v1 *g_host;

BOOL WINAPI DllMain(HINSTANCE instance, DWORD reason, LPVOID reserved)
{
    (void)reserved;
    if (reason == DLL_PROCESS_ATTACH)
        DisableThreadLibraryCalls(instance);
    return TRUE;
}

__declspec(dllexport) tq_status TQ_CALL tq_mod_init_v1(const tq_host_v1 *host)
{
    const tq_hooks_v1 *hooks = NULL;

    if (!host || host->abi_major != TQ_ABI_MAJOR || host->size < sizeof(tq_host_v1))
        return TQ_ERR_VERSION;
    g_host = host;

    tq_status status = host->query("hooks.v1", 1, (const void **)&hooks);
    if (status != TQ_OK)
        return status;

    host->log(TQ_LOG_INFO, "example-mod: started");
    return TQ_OK;
}
```

Until the engine calls this export, keep the startup path your mod already uses
and make sure both paths cannot run setup twice.

A complete sample is in `native/crates/tequila-modhost/examples/sample_mod.c`,
and the header is `native/crates/tequila-modhost/include/tequila_modhost.h`.

### What the v1.0 host gives you

- `scan` matches a byte pattern against a copy of `.text` or `.rdata` taken
  before mods load. It succeeds only on exactly one match.
- `hooks.v1` records which byte ranges are taken. It writes no memory, so you
  still patch with your own code. Some engine ranges are already reserved.
- `symbol` returns `TQ_ERR_NOT_FOUND` for every name, because the engine
  registers no symbols yet.
- `image` reports the base and sizes. The engine currently leaves `build` and
  `image_hash` as zero.

Set `TEQUILA_MODHOST=0` to run without the host.

## Testing with `tequila-modtool`

Release packages ship it as `tools\tequila-modtool.exe`. It reads your files and
never runs them.

```powershell
# One file: architecture, imports, exports, hashes, warnings and hints.
tequila-modtool verify .\example-mod.asi

# The manifest. Exit code 1 means invalid.
tequila-modtool manifest-check .\tequila.mod.json

# Every mod file in a Tequila folder. --game-dir adds a place to find DLLs.
tequila-modtool scan C:\Tools\Tequila

# Preview where a folder, .zip or .7z would be installed. Writes nothing.
tequila-modtool install .\example-mod.zip --root C:\Tools\Tequila --dry-run

# Health report to attach to a bug report. --out never overwrites a file.
tequila-modtool report C:\Tools\Tequila --out .\report.json
```

`verify`, `scan` and `install` also accept `--json`. `install` unpacks `.zip`
and `.7z` archives itself. It blocks `.exe` and `.rar` sources, so extract a
`.rar` first. Read a report before you share it. It is anonymized, but file
names are yours.

After the static checks, start the game with only your mod enabled, then with
the other mods you expect players to use.

## Top 10 pitfalls

1. **Work in `DllMain`.** It causes deadlocks and Windows error 1114. Do setup
   outside the loader lock.
2. **Relying on `tq_mod_init_v1` or host events today.** Neither is wired yet.
3. **A 32-bit build.** Only x64 loads (error 193).
4. **Missing dependencies.** Errors 126, 127 and 14001 usually mean a DLL or a
   Visual C++ runtime is missing or too old. Check with `verify`.
5. **Relative paths.** The working directory is not your mod's folder. Build
   paths from your module handle.
6. **Weak patterns or fixed addresses.** Treat `TQ_ERR_NOT_FOUND` and
   `TQ_ERR_AMBIGUOUS` as "do not patch". List the images you support.
7. **Patching without claiming.** Call `claim_range` first, declare the range in
   `hooks`, and chain only where the existing prologue allows it.
8. **Skipping version checks.** Check `abi_major`, `size` and every `query`
   result before use.
9. **Exceptions or unloading in callbacks.** Never let an exception cross the
   ABI, and stay loaded while subscribed.
10. **Packed or unsigned-looking binaries.** Packers trigger antivirus blocks
    (error 225) and `verify` warnings. Ship unpacked builds.
