# Translating Tequila

Community translations and AI-assisted PRs are welcome! Tequila has **two** translation catalogs:

1. **Launcher UI** (`launcher/src/locales/` — TypeScript key-value dictionaries)
2. **In-Game Overlay — Native F9 HUD & F10 Settings Menu** (`native/locales/` — JSON catalogs)

> **Note about the game's own in-game dialogue & subtitles:** Tequila distributes no game files and cannot directly translate the game's own story text or subtitles. The catalogs in this repository translate the **Tequila Launcher** and **Tequila's in-game overlays (F9 / F10 / alerts)**.

---

## 1. Translating the In-Game Overlay (F9 & F10)

Location: `native/locales/<lang>.json`

Currently included: `en`, `cs`, `de`, `es`, `fr`, `it`, `pl`, `pt-BR`, `ru`, `tr`, `vi`, `zh-CN`, `zh-TW`.

### File format

```json
{
  "tag": "es",
  "name": "Español",
  "aliases": ["es-ES", "es-419"],
  "messages": {
    "alerts.example": "Texto traducido con {0} y {1}"
  }
}
```

### Editing an existing language or adding a new one

1. **Existing language:** edit `native/locales/<lang>.json` directly.
2. **New language:** copy `native/locales/en.json` to `native/locales/<tag>.json`, update `"tag"`, `"name"`, and `"aliases"`, and translate the values under `"messages"`.
   - **No Rust changes are required** — `native/crates/larp-core/build.rs` automatically discovers and embeds every `native/locales/*.json` file at build time.
3. **Rules:**
   - Use strict valid JSON (no trailing commas, no comments, UTF-8 without BOM preferred).
   - Keep keys **sorted alphabetically** and **never duplicate a key**.
   - Every key in `<lang>.json` must exist in `native/locales/en.json` (extra keys fail the build).
   - Preserve `{0}`, `{1}`, `%s`, `\n`, and env var / setting names (e.g. `LARP_*`, `DLSS`, `FSR`, `XeSS`, `ReBAR`) verbatim.
   - Keep labels concise so they fit cleanly in the F10 settings columns and F9 HUD.

### Live-testing F9 & F10 without rebuilding

You can test your translation directly in a release build of Tequila without compiling Rust:

1. Create a `locales` folder next to `tequila.exe` (i.e. `<tequila>\locales\<tag>.json`, or `<tequila>\native\locales\<tag>.json`).
2. Copy your edited `<tag>.json` there — or drop a **partial flat override** JSON containing only the keys you want to test (up to 2 MiB):
   ```json
   {
     "menu.tabs.display": "Pantalla",
     "menu.tabs.upscaling": "Reescalado"
   }
   ```
3. Launch Tequila in Native mode and select your language in **F10 → Interface → Language** (or set `LARP_LANGUAGE=<tag>` in Launcher → **Debug**).
4. Any missing or invalid key falls back silently to the embedded catalog and then to English.

---

## 2. Translating the Launcher UI

Location:
- Base catalog: `launcher/src/locales/<lang>.ts`
- Tequila-specific strings (wins on clashes): `launcher/src/locales/tequila/<lang>.ts`

Currently included: `ar`, `de`, `es`, `fr`, `it`, `ja`, `ko`, `pl`, `pt-BR`, `pt-PT`, `ru`, `tr`, `vi`, `zh-CN`, `zh-TW` (English is the source text in HTML/TS).

### How keys work

- The **key is the exact English UI string** (for example `'Frame Generation': 'Generación de fotogramas'`).
- Dynamic strings use `{0}`, `{1}`, etc. (for example `'Load {0} earlier'`). Keep placeholders exact.
- Put all new Tequila launcher strings in `launcher/src/locales/tequila/<lang>.ts` rather than editing `launcher/src/locales/<lang>.ts` unless fixing an existing base string.

### Adding a brand-new language to the Launcher

1. Create `launcher/src/locales/<tag>.ts` and `launcher/src/locales/tequila/<tag>.ts` using an existing language (such as `es.ts`) as a template.
2. Register the new `<tag>` in `launcher/src/i18n.ts`:
   - Add it to `export type Language`
   - Add `[tag, 'Native Language Name']` to `LAUNCHER_LANGUAGES`
   - Add the lazy loader entry to `catalogs`
   - If the language is right-to-left (e.g. Arabic, Persian, Hebrew), ensure RTL direction handling in `launcher/src/i18n.ts` includes your tag.

---

## 3. Fonts & Right-to-Left (RTL) Notes

- **Launcher (WebView2 HTML/CSS):** Supports full Unicode and RTL scripts (such as Arabic and Persian) using system fonts.
- **In-Game Overlay (F9 / F10):** Renders via Windows system fonts (Latin, Cyrillic, Vietnamese, CJK work cleanly). Right-to-left layout mirroring and Arabic/Persian shaping are **not** yet implemented in the in-game F10 overlay — for RTL languages, start with the Launcher translation first.

---

## 4. Validation Checklist Before Opening a PR

If you have Node.js and Rust installed, run:

```powershell
# 1. Validate Launcher TypeScript, bundle, and i18n tests
cd launcher
npm run build
npm test

# 2. Validate Native F9/F10 JSON catalogs (keys, placeholders, sorting, duplicates)
cd ..\native
cargo test -p larp-core
```

If you don't have a build environment (or used an AI tool to help translate), please verify with Python that your JSON has zero syntax errors or duplicate keys:

```powershell
python -c "import json; d = json.load(open('native/locales/<lang>.json', encoding='utf-8')); print(d['tag'], len(d['messages']), 'keys OK')"
```

Open a PR against `main` with a note on which language(s) you added or updated — thank you for helping make Tequila accessible!
