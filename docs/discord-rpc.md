# Discord Rich Presence Setup (Maintainers)

Tequila Launcher includes a built-in, zero-dependency Discord Rich Presence (RPC) client (`launcher/src-tauri/src/discord_rpc.rs`) and a read-only game state inspector (`launcher/src-tauri/src/game_state.rs`).

> **Note on "server-side" Application ID:** Discord's local IPC pipe (`\\.\pipe\discord-ipc-0..9`) requires a public numeric **Application ID** (`client_id`) during handshake. It is **not** a secret — never commit a Discord **Client Secret** or **Bot Token** anywhere in the repository or config JSON.

---

## How the Launcher Resolves the Application ID

In priority order:

1. **User local override** — `discord.clientId` in `launcher-config.json` (editable in **Settings → Game & Paths → Discord Rich Presence**).
2. **Build-time default** — `TEQUILA_DISCORD_APP_ID` environment variable compiled into `tequila-launcher.exe`.
3. **Server-side remote config (HTTPS JSON)** — fetched from:
   - `discord.configUrl` in `launcher-config.json`, or
   - `TEQUILA_DISCORD_CONFIG_URL` (compile-time override), or
   - `https://raw.githubusercontent.com/<TEQUILA_UPDATE_REPO>/main/discord-rpc.json` (defaults to `recompdev/tequila`).

The fetched JSON is cached locally at `<launcher-data>/discord-rpc-cache.json` so offline launches keep working. The launcher checks at most once every 30 minutes, enforces `https://` (including across redirects), times out after 5 seconds, and caps the response at 64 KiB.

---

## Maintainer Setup

### 1. Create the Discord Application
1. Go to <https://discord.com/developers/applications> and click **New Application**.
2. Name it what you want displayed after *"Playing"* on Discord (for example: **Grand Theft Auto VI**).
3. Copy the numeric **Application ID** from **General Information**.
   - Do **not** copy or publish the Client Secret or Bot Token.
4. *(Optional)* Under **Rich Presence → Art Assets**, upload a cover image named `gta6` (or pick a different asset key and set `largeImage` in `discord-rpc.json`).

### 2. Publish the Application ID (choose Option A, Option B, or both)

#### Option A — Remote JSON (`discord-rpc.json`, recommended)
Edit `discord-rpc.json` at the repository root and commit it to `main`:

```json
{
  "clientId": "123456789012345678",
  "largeImage": "gta6",
  "largeText": "Grand Theft Auto VI"
}
```

Existing installs automatically pick it up on the next refresh cycle — no launcher rebuild required to set or rotate the ID or artwork key.

To host the JSON on a custom HTTPS endpoint instead of GitHub Raw, pass `TEQUILA_DISCORD_CONFIG_URL` when building:

```powershell
$env:TEQUILA_DISCORD_CONFIG_URL = "https://your-host.example/discord-rpc.json"
.\scripts\build-release.ps1
```

#### Option B — Bake it in at build time
Pass `TEQUILA_DISCORD_APP_ID` when running `scripts/build-release.ps1` (works offline on first launch without any network request):

```powershell
$env:TEQUILA_DISCORD_APP_ID = "123456789012345678"
.\scripts\build-release.ps1
```

*(If both Option A and Option B are set, the build-time ID takes precedence over the remote JSON.)*

---

## Map Sub-Areas (`discord-regions.json`)

The launcher reads live world coordinates from `g_frame_viewports_q` (`0x0A94_BBB0`) on build `b99f876b`, plus the mission flag (`0x09E4_0E38`), pause/menu/cutscene flags, and player vehicle/seat state. No guessed coordinate bounds or fabricated mission names are hardcoded.

To display specific cities or neighborhoods (e.g. `Exploring Port Gellhorn`, `In a mission · Vice Beach` / `Driving · Vice City`), users or maintainers can place a `discord-regions.json` file next to `launcher-config.json` (or click **Edit Zones** in Settings). It auto-reloads whenever modified:

```json
[
  {
    "name": "Vice City",
    "rect": [0.0, 0.0, 2000.0, 2000.0]
  },
  {
    "name": "Vice Beach",
    "parent": "Vice City",
    "polygon": [
      [1200.0, 0.0],
      [1900.0, 0.0],
      [1900.0, 900.0],
      [1200.0, 900.0]
    ]
  }
]
```

- Supported shapes: `rect: [minX, minY, maxX, maxY]` or `polygon: [[x, y], ...]` (with optional `minZ` / `maxZ`).
- When multiple zones contain the player's position, the **smallest enclosing zone** wins so neighborhoods override parent regions.

---

## Safety & Privacy Notes

- Game inspection is **strictly read-only** (`PROCESS_QUERY_INFORMATION | PROCESS_VM_READ`); nothing is ever written to game memory.
- Offsets are guarded by checking that the target process maps `larp-image-b99f876b*.dll`. Other builds gracefully fall back to `Playing GTA 6 — In game`.
- No gameplay telemetry is sent to any external server; the only outbound request is the optional `GET` for `discord-rpc.json` when no local or build-time Application ID is set.
