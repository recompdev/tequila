# Launcher Locales

Launcher translations live in two folders under `launcher/src/locales/`:

- **`locales/<lang>.ts`** — Base catalog kept from upstream.
- **`locales/tequila/<lang>.ts`** — Tequila-specific launcher strings (overrides the base catalog on key collisions).
- **`locales/tequila/en.template.json`** — Master JSON template of all Tequila launcher keys (`"English source": ""`).

The launcher uses the **exact English UI text as the lookup key** (`launcher/src/i18n.ts`).

## Rules for Translators

- Keep keys **verbatim** (do not edit the left-hand English string).
- Preserve placeholders like `{0}`, `{1}`, and units/hotkeys like `F9`, `F10`, `DLSS`, `VRAM`.
- Leave any string empty (`""`) if you want to skip it — empty entries fall back to English and are ignored on import.
- Keep `locales/tequila/<lang>.ts` sorted alphabetically when editing directly.

## Translating via JSON (Easiest)

1. Export only the strings missing for your language (e.g. `pt-BR`):
   ```bash
   cd launcher
   npm run locales:missing -- pt-BR pt-BR-missing.json
   ```
   Or copy `src/locales/tequila/en.template.json` to translate a brand-new language from scratch.
2. Fill in the empty `""` values in the JSON file with your translations.
3. Import the filled JSON back into `src/locales/tequila/<lang>.ts` (or send the filled JSON to a maintainer):
   ```bash
   npm run locales:import -- pt-BR pt-BR-missing.json
   ```
4. Verify the launcher builds and passes tests:
   ```bash
   npm run build && npm test
   ```

## Refreshing the Master Template

After adding or changing English UI strings in `launcher/src/`:

```bash
cd launcher
npm run locales:template
```

## Adding a New Language

1. Create `src/locales/<lang>.ts` (or copy from `en.template.json`) and `src/locales/tequila/<lang>.ts`.
2. Register the language code and display name in `src/i18n.ts` (`Language`, `LAUNCHER_LANGUAGES`, and `catalogs`).
3. Note: in-game overlay strings (F9 HUD & F10 menu) are translated separately in `native/locales/`.
