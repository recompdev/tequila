# Native In-Game Locales (F9 & F10)

Each `<lang>.json` file in this folder is embedded at build time and holds the
in-game overlay translations (F9 performance HUD, F10 settings menu, alerts, and
shared labels).

- **Format:** `{ "tag": "es", "name": "Español", "aliases": ["es-ES"], "messages": { "key": "value" } }`
- **Rules:** Keep keys sorted alphabetically, preserve `{0}` / `{1}` placeholders
  verbatim, and include every key from `en.json` (validated by `cargo test -p larp-core`).
- **Contributing:** Edit `native/locales/<lang>.json` and open a PR — no Rust
  changes are required.

## Live-Testing Without Rebuilding

Drop a copy of `<lang>.json` (or a partial flat `{ "key": "value" }` override
JSON, up to 2 MiB) into `<tequila>/locales/<lang>.json` (next to `tequila.exe`).
Any missing or malformed key falls back silently to the embedded catalog and
then to English.
