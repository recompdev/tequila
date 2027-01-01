# Contributing to Tequila

## Reports and changes

Search [open issues](https://github.com/recompdev/tequila/issues) and [pull requests](https://github.com/recompdev/tequila/pulls) before starting. Use the report form for a reproducible problem and the [support chat](https://fluxer.gg/KWtkSeP9) for setup questions.

For a bug, include the Tequila version, renderer (Classic or Native PC), hardware, driver, operating system, and steps to reproduce it. The launcher's **Console → Report a problem** creates a local ZIP. Review it before attaching it to a report. Keep game files, captures containing game content, and generated game-derived artifacts such as `native/render.pack` or `native/tequila.exe` private.

Keep each pull request focused on one problem. Explain the behavior before and after the change, reference the relevant issue, and list the checks you ran. Say which GPU, driver, renderer, or platform you used when reporting a runtime result. For localized changes, see [TRANSLATING.md](TRANSLATING.md) for catalog locations, key rules, placeholders, and live testing.

## Build and test

Follow the [Windows build instructions](README.md#building-from-source-windows-x64) to install the toolchain for the component you are changing.

- Launcher frontend from `launcher/` — `npm ci`, `npm test`, `npm run build`.
- Launcher backend from `launcher/` — `cargo test --locked --manifest-path src-tauri/Cargo.toml` after building the frontend.
- Classic runtime from the repository root — `./scripts/check.ps1 -Scope Runtime` in PowerShell, or a focused `cargo test --locked -p <crate>`.
- Native runtime from `native/` — use the Native workspace for focused `cargo test --locked -p <crate>` checks. Renderer or performance changes should include the relevant [visual regression checks](docs/visual-regression.md).

The repository is licensed under [GPL-3.0-or-later](LICENSE). Record the source, license, and credits for borrowed code as described in [ATTRIBUTION.md](ATTRIBUTION.md).
