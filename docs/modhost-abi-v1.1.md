# Mod host ABI v1.1

Status: **planned**. Nothing in this document is implemented. Signatures may
change until v1.1 ships. The shipped contract is
`native/crates/tequila-modhost/include/tequila_modhost.h` (v1.0).

## Compatibility

v1.1 adds capabilities that a mod asks for through `host->query`. It does not
change any v1.0 structure, function, status or event value.

- `TQ_ABI_MAJOR` stays 1 and `TQ_ABI_MINOR` becomes 1.
- A v1.0 mod runs unchanged on a v1.1 host.
- A mod must treat every new capability as optional. A v1.0 host answers
  `TQ_ERR_NOT_FOUND`.
- `tq_host_v1` stays 64 bytes.

```c
const tq_addr_v1 *addr = NULL;
if (host->query("addr.v1", 1, (const void **)&addr) != TQ_OK ||
    addr->size < sizeof *addr) {
    /* Run without the feature. */
}
```

The name carries the major version of an interface. `min_version` is compared
with the table's `version` member. The host returns `TQ_ERR_VERSION` if its
table is older than requested and sets `*out_iface` to NULL on every failure.
The v1.0 host rejects any `min_version` above 1, so v1.1 must make this check per
capability before it can serve `hooks.v2` at version 2.

## Windows x64 layout rules

- One calling convention, `TQ_CALL`, on every function pointer.
- Natural alignment. No `#pragma pack`, no bit-fields, no `long`.
- Fixed-width integers. Booleans are `int32_t` (0 or 1). `size_t` and pointers
  are 8 bytes.
- Enums cross the boundary as `int32_t` or `uint32_t` typedefs.
- Every table starts with `uint32_t size; uint32_t version;`. Every input or
  output structure starts with `uint32_t size;`.
- Members are only appended, in whole 8-byte steps for tables. Readers check
  `size` before using a newer member. Members are never reordered or reused.
- Strings are NUL-terminated UTF-8. Text output uses the v1.0 in/out length rule.
- Memory is freed by the side that allocated it.
- No exception or panic crosses the boundary.
- No call may be made from `DllMain`.
- Each table has a static size assertion in C and a matching layout test in the
  host.

## Common rules

Functions return `tq_status`. `owner` is the mod's registered name. A failed
initializer's registrations are undone, as in v1.0. Tokens are never reused. A
callback already running on another thread may finish after its removal returns.

## `tls.v1`: per-thread storage

For threads the mod did not create. It avoids relying on static TLS in a mod
that loads after the game image has been set up.

```c
typedef struct tq_tls_v1 {
    uint32_t size, version;                                           /* 32 bytes */
    tq_status(TQ_CALL *alloc)(const char *owner, size_t bytes, size_t align, uint64_t *out_slot);
    /* The calling thread's block, zeroed on first use. */
    tq_status(TQ_CALL *get)(uint64_t slot, void **out_ptr);
    tq_status(TQ_CALL *free)(uint64_t slot);
} tq_tls_v1;
```

`align` is a power of two, at most 4096.

## `script.v1`: script-thread work

Runs mod code on the engine's script thread and calls script natives there.

```c
typedef void(TQ_CALL *tq_script_cb)(void *user);

typedef struct tq_script_v1 {
    uint32_t size, version;                                           /* 40 bytes */
    tq_status(TQ_CALL *register_script)(const char *owner, tq_script_cb entry, void *user,
                                        uint64_t *out_token);
    tq_status(TQ_CALL *unregister_script)(uint64_t token);
    /* Only inside `entry`: yields for at least `ms` milliseconds. */
    tq_status(TQ_CALL *wait)(uint32_t ms);
    /* Only inside `entry`. Arguments and result are raw 8-byte slots. */
    tq_status(TQ_CALL *call_native)(uint64_t hash, const uint64_t *args, size_t arg_count,
                                    uint64_t *out_result, size_t result_count);
} tq_script_v1;
```

Calls from any other thread return `TQ_ERR_UNSUPPORTED`.

## `input.v1`: keys and capture

```c
typedef void(TQ_CALL *tq_hotkey_cb)(uint32_t vk, uint32_t modifiers, void *user);

typedef struct tq_input_v1 {
    uint32_t size, version;                                           /* 40 bytes */
    tq_status(TQ_CALL *key_down)(uint32_t vk, int32_t *out_down);
    tq_status(TQ_CALL *register_hotkey)(const char *owner, uint32_t vk, uint32_t modifiers,
                                        tq_hotkey_cb callback, void *user, uint64_t *out_token);
    tq_status(TQ_CALL *unregister_hotkey)(uint64_t token);
    /* While any owner captures, the game receives no keyboard or mouse input. */
    tq_status(TQ_CALL *set_capture)(const char *owner, int32_t capture);
} tq_input_v1;
```

`vk` is a Windows virtual-key code. Modifiers: 1 Shift, 2 Control, 4 Alt. A
duplicate hotkey returns `TQ_ERR_OVERLAP`. The host releases capture when the
window loses focus.

## `render.v1`: drawing over a frame

```c
typedef struct tq_frame_v1 {
    uint32_t size;
    uint32_t dxgi_format;
    uint32_t width, height;
    void *device;        /* ID3D12Device* */
    void *command_list;  /* ID3D12GraphicsCommandList* */
    void *target;        /* ID3D12Resource*, in RENDER_TARGET state */
    uint64_t rtv;        /* D3D12_CPU_DESCRIPTOR_HANDLE */
} tq_frame_v1;           /* 48 bytes */

typedef void(TQ_CALL *tq_frame_cb)(const tq_frame_v1 *frame, void *user);
typedef void(TQ_CALL *tq_device_cb)(int32_t lost, void *user);

typedef struct tq_render_v1 {
    uint32_t size, version;                                           /* 32 bytes */
    tq_status(TQ_CALL *register_overlay)(const char *owner, int32_t priority, tq_frame_cb draw,
                                         void *user, uint64_t *out_token);
    tq_status(TQ_CALL *watch_device)(const char *owner, tq_device_cb callback, void *user,
                                     uint64_t *out_token);
    tq_status(TQ_CALL *unregister)(uint64_t token);
} tq_render_v1;
```

Higher priority draws first, so lower priority ends up on top. Frame pointers
are valid only during the call. A callback releases its device-dependent objects
when `lost` is 1. Generated frames do not call it.

## `assets.v1`: folder overlays and reading

Builds on `vfs.v1`, which overlays one file at a time.

```c
typedef struct tq_assets_v1 {
    uint32_t size, version;                                           /* 32 bytes */
    tq_status(TQ_CALL *register_folder)(const char *owner, const char *virtual_prefix,
                                        const char *host_folder, int32_t priority);
    tq_status(TQ_CALL *release_owner)(const char *owner);
    /* Reads what the game would read. Uses the in/out length rule. */
    tq_status(TQ_CALL *read)(const char *virtual_path, void *out_buf, size_t *out_len);
} tq_assets_v1;
```

Keys are normalized as in `vfs.v1`. Files may not resolve outside `host_folder`,
including through links. A single-file overlay beats a folder overlay of equal
priority.

## `addr.v1`: named addresses

```c
typedef struct tq_addr_v1 {
    uint32_t size, version;                                           /* 32 bytes */
    /* A name the engine or the address table knows for the running image. */
    tq_status(TQ_CALL *resolve)(const char *name, uint64_t *out_address);
    tq_status(TQ_CALL *from_rva)(uint32_t rva, uint64_t *out_address);
    tq_status(TQ_CALL *to_rva)(uint64_t address, uint32_t *out_rva);
} tq_addr_v1;
```

An unknown image or name returns `TQ_ERR_NOT_FOUND`. The host never guesses an
address. Addresses outside the image return `TQ_ERR_INVALID_ARG`.

## `hooks.v2`: host-managed hooks

`hooks.v1` only records claims. In `hooks.v2` the host installs the patch and
orders the chain.

```c
typedef struct tq_hooks_v2 {
    uint32_t size, version;                  /* version = 2; 32 bytes */
    tq_status(TQ_CALL *attach)(const char *owner, uint32_t rva, void *detour, int32_t priority,
                               void **out_original, uint64_t *out_token);
    tq_status(TQ_CALL *detach)(uint64_t token);
    /* Comma-separated owners of the range. Uses the in/out length rule. */
    tq_status(TQ_CALL *owners)(uint32_t rva, uint32_t len, char *out_buf, size_t *out_len);
} tq_hooks_v2;
```

- Higher priority runs first. Each detour calls `*out_original` to continue.
- A range with a non-chainable engine or `hooks.v1` claim returns
  `TQ_ERR_OVERLAP`.
- A prologue the host cannot relocate safely returns `TQ_ERR_UNSUPPORTED`.
- `detach` keeps the chain valid for the remaining hooks. The detached module
  must stay loaded, because a thread may still be inside it.

## Rollout order

Each phase ships with its header additions, size assertions, host tests and a
sample. A capability is queryable only when it works end to end.

| Phase | Content | Depends on |
| --- | --- | --- |
| 0 | Finish v1.0: register loaded mods, dispatch events, define event payloads, serve VFS overlays | |
| 1 | `addr.v1`, `tls.v1`, per-capability version check | Phase 0 |
| 2 | `hooks.v2` | `addr.v1` |
| 3 | `input.v1`, `render.v1` | Phase 0, `hooks.v2` |
| 4 | `assets.v1`, `script.v1` | Phase 0 VFS, `tls.v1` |

`TQ_ABI_MINOR` becomes 1 with the first v1.1 capability. Mods must detect each
capability with `query` and not infer it from the minor version.
