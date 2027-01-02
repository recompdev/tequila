/*
 * Tequila Mod Host, C ABI version 1.
 * SPDX-License-Identifier: GPL-3.0-or-later
 *
 * Conventions
 *  - x64 Windows. All strings are NUL-terminated UTF-8.
 *  - Structures that begin with `size` are size-prefixed. Later minor versions
 *    only append members, so test `size` before reading a newer one.
 *  - Text results use an in/out length: `*out_len` holds the capacity of
 *    `out_buf` on entry and the required size, NUL included, on return. A null
 *    or short buffer yields TQ_ERR_INVALID_ARG with `*out_len` set.
 *  - No call may be made from DllMain.
 *  - Callbacks and mod initializers must not let exceptions escape. The host
 *    catches panics only from code built into its own binary; it cannot
 *    contain faults or foreign exceptions raised by another module.
 *  - A mod must stay loaded while it is subscribed, and the host DLL must stay
 *    loaded while any mod holds one of its tables.
 */
#ifndef TEQUILA_MODHOST_H
#define TEQUILA_MODHOST_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define TQ_ABI_MAJOR 1
#define TQ_ABI_MINOR 0
#define TQ_CALL __cdecl

typedef int32_t tq_status;
enum {
    TQ_OK = 0,
    TQ_ERR_INVALID_ARG = 1,
    TQ_ERR_UNSUPPORTED = 2, /* also: host not running, or a mod initializer panicked */
    TQ_ERR_NOT_FOUND = 3,
    TQ_ERR_AMBIGUOUS = 4,
    TQ_ERR_OVERLAP = 5,
    TQ_ERR_VERSION = 6,
    TQ_ERR_ALREADY_INIT = 7 /* also: name, section or symbol already registered */
};

typedef uint32_t tq_event;
enum {
    TQ_TICK = 1,
    TQ_INPUT = 2,
    TQ_CAMERA = 3,
    TQ_TEXT = 4,
    TQ_VFS = 5,
    TQ_PRESENT = 6,
    TQ_SHUTDOWN = 7
};

/* tq_image.flags */
#define TQ_IMAGE_NATIVE 0x1u
#define TQ_IMAGE_CLASSIC 0x2u

typedef struct tq_image {
    uint32_t size;
    uint32_t flags;
    uint64_t base;
    uint64_t mapped_size;
    uint64_t title_size;
    uint32_t entry_rva;
    uint32_t build;
    uint8_t image_hash[32];
} tq_image;

/* log levels */
#define TQ_LOG_ERROR 0
#define TQ_LOG_WARN 1
#define TQ_LOG_INFO 2
#define TQ_LOG_DEBUG 3

/*
 * `payload` is defined by the engine for each event and is valid only for the
 * duration of the call. Higher priority runs first; equal priorities run in
 * subscription order. A call already in progress on another thread may still
 * finish after unsubscribe returns.
 */
typedef void(TQ_CALL *tq_event_cb)(tq_event event, const void *payload, size_t payload_size, void *user);

typedef struct tq_host_v1 {
    uint32_t size;
    uint16_t abi_major;
    uint16_t abi_minor;
    /* Capabilities: "hooks.v1" (tq_hooks_v1), "vfs.v1" (tq_vfs_v1). */
    tq_status(TQ_CALL *query)(const char *capability, uint32_t min_version, const void **out_iface);
    /* Set out->size to sizeof(tq_image) before the call. */
    tq_status(TQ_CALL *image)(tq_image *out);
    tq_status(TQ_CALL *symbol)(const char *name, uint64_t *out_address);
    /*
     * `pattern` is hex bytes and wildcards, e.g. "48 8B ?? 05 ? E8". Succeeds
     * only when exactly one place in the pre-patch copy of `section` matches,
     * and gives its RVA.
     */
    tq_status(TQ_CALL *scan)(const char *section, const char *pattern, uint32_t *out_rva);
    tq_status(TQ_CALL *subscribe)(tq_event event, int32_t priority, tq_event_cb callback, void *user,
                                  uint64_t *out_token);
    tq_status(TQ_CALL *unsubscribe)(uint64_t token);
    void(TQ_CALL *log)(int32_t level, const char *utf8);
} tq_host_v1;

/* Result of tq_hooks_v1.classify_prologue. */
typedef uint32_t tq_prologue;
enum {
    TQ_PROLOGUE_PLAIN = 0,
    TQ_PROLOGUE_CALL_REL32 = 1,   /* E8 rel32 */
    TQ_PROLOGUE_JMP_REL32 = 2,    /* E9 rel32 */
    TQ_PROLOGUE_JMP_INDIRECT = 3  /* FF 25 disp32 (with or without REX.W), mov rax,imm64; jmp rax, or push imm32; ret */
};

/*
 * Arbitration of patched code ranges. Claims are cooperative: the host records
 * them and writes no memory. Two ranges may overlap only if both are chainable.
 */
typedef struct tq_hooks_v1 {
    uint32_t size;
    uint32_t version;
    tq_status(TQ_CALL *claim_range)(const char *owner, uint32_t rva, uint32_t len, int32_t chainable);
    /* Releases the mod claims of `owner`; engine reservations stay. */
    tq_status(TQ_CALL *release_owner)(const char *owner);
    /* 1 if any claim overlaps the range, otherwise 0. */
    int32_t(TQ_CALL *is_claimed)(uint32_t rva, uint32_t len);
    tq_prologue(TQ_CALL *classify_prologue)(const uint8_t *code, size_t len);
} tq_hooks_v1;

/*
 * Virtual file system. The devices g:, xg:, platform: and game: share one
 * namespace; keys are lowercase with '/' separators and no device.
 */
typedef struct tq_vfs_v1 {
    uint32_t size;
    uint32_t version;
    tq_status(TQ_CALL *normalize)(const char *path, char *out_buf, size_t *out_len);
    /* The highest priority wins; among equals, the first registered. */
    tq_status(TQ_CALL *register_overlay)(const char *owner, const char *virtual_path, const char *host_path,
                                         int32_t priority);
    /*
     * `*out_is_stock` is 0 for an overlay or a replaced base file. Patch a file
     * only when it is 1, so a replacement is never patched a second time.
     * TQ_ERR_NOT_FOUND (with `*out_is_stock` = 1) means nothing replaces it.
     */
    tq_status(TQ_CALL *resolve)(const char *virtual_path, int32_t *out_is_stock, char *out_buf, size_t *out_len);
} tq_vfs_v1;

/* What the engine hands to the host. Members after `image` are optional. */
typedef struct tq_engine_services_v1 {
    uint32_t size;
    uint16_t abi_major;
    uint16_t abi_minor;
    tq_image image;
    void *ctx;
    void(TQ_CALL *log)(void *ctx, int32_t level, const char *utf8);
    /* The file behind `key` when no overlay supplies it. Same buffer rules as above. */
    tq_status(TQ_CALL *resolve_base)(void *ctx, const char *key, int32_t *out_is_stock, char *out_buf,
                                     size_t *out_len);
} tq_engine_services_v1;

/* Exported by each mod. */
typedef tq_status(TQ_CALL *tq_mod_init_v1_fn)(const tq_host_v1 *host);

/* Exported by the host DLL, for the engine. */
uint32_t TQ_CALL tq_modhost_abi_version(void); /* (major << 16) | minor */
tq_status TQ_CALL tq_modhost_init_v1(const tq_engine_services_v1 *services);
/* Delivers TQ_SHUTDOWN, then drops all state. */
tq_status TQ_CALL tq_modhost_shutdown_v1(void);
/* A failed initializer's subscriptions, claims and overlays made on its thread are undone. */
tq_status TQ_CALL tq_modhost_register_mod_v1(const char *name, tq_mod_init_v1_fn init);
/* Any event but TQ_SHUTDOWN. */
tq_status TQ_CALL tq_modhost_dispatch_v1(tq_event event, const void *payload, size_t payload_size);
/* Copies a section as it was before patching. Each name is accepted once. */
tq_status TQ_CALL tq_modhost_set_snapshot_v1(const char *section, uint32_t rva, const uint8_t *data, size_t len);
tq_status TQ_CALL tq_modhost_register_symbol_v1(const char *name, uint64_t address);
tq_status TQ_CALL tq_modhost_claim_engine_range_v1(uint32_t rva, uint32_t len, int32_t chainable);

#if defined(__STDC_VERSION__) && __STDC_VERSION__ >= 201112L
_Static_assert(sizeof(tq_image) == 72, "tq_image");
_Static_assert(sizeof(tq_host_v1) == 64, "tq_host_v1");
_Static_assert(sizeof(tq_hooks_v1) == 40, "tq_hooks_v1");
_Static_assert(sizeof(tq_vfs_v1) == 32, "tq_vfs_v1");
_Static_assert(sizeof(tq_engine_services_v1) == 104, "tq_engine_services_v1");
#endif

#ifdef __cplusplus
}
#endif

#endif /* TEQUILA_MODHOST_H */
