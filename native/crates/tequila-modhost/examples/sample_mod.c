/*
 * A minimal mod for the Tequila Mod Host, C ABI version 1.
 * SPDX-License-Identifier: GPL-3.0-or-later
 *
 * Build (x64 Native Tools prompt):
 *   cl /std:c11 /LD /I..\include sample_mod.c
 * The mod links against nothing of the host; it receives a table of functions.
 */
#include <stdio.h>

#include "tequila_modhost.h"

static const tq_host_v1 *g_host;
static uint64_t g_tick_token;
static unsigned long long g_ticks;

static void TQ_CALL on_tick(tq_event event, const void *payload, size_t payload_size, void *user)
{
    (void)event;
    (void)payload;
    (void)payload_size;
    (void)user;
    if (++g_ticks == 1)
        g_host->log(TQ_LOG_INFO, "sample mod: first tick");
}

__declspec(dllexport) tq_status TQ_CALL tq_mod_init_v1(const tq_host_v1 *host)
{
    const tq_hooks_v1 *hooks = NULL;
    const tq_vfs_v1 *vfs = NULL;
    char key[260];
    size_t key_len = sizeof key;
    char line[96];
    uint32_t rva = 0;
    tq_status status;

    if (host == NULL || host->abi_major != TQ_ABI_MAJOR || host->size < sizeof(tq_host_v1))
        return TQ_ERR_VERSION;
    g_host = host;

    status = host->query("hooks.v1", 1, (const void **)&hooks);
    if (status != TQ_OK)
        return status;
    status = host->query("vfs.v1", 1, (const void **)&vfs);
    if (status != TQ_OK)
        return status;

    if (vfs->normalize("g:\\Common\\Data\\Sample.meta", key, &key_len) == TQ_OK)
        host->log(TQ_LOG_DEBUG, key);

    /* A missing or ambiguous pattern is not fatal: the mod then leaves the code alone. */
    status = host->scan(".text", "48 89 5C 24 ?? 57 48 83 EC 20", &rva);
    if (status == TQ_OK && !hooks->is_claimed(rva, 5)) {
        snprintf(line, sizeof line, "sample mod: pattern at RVA 0x%X is free to hook", (unsigned)rva);
        host->log(TQ_LOG_INFO, line);
    }

    return host->subscribe(TQ_TICK, 0, on_tick, NULL, &g_tick_token);
}
