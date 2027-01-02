# Tequila in RecompLauncher

[RecompLauncher](https://recomplauncher.com) installs, updates and starts Tequila from the file [`recomplauncher.json`](../recomplauncher.json), which every release has at its root. Its keys are described in [the schema of RecompLauncher](https://recomplauncher.com/schema/recomplauncher.json).

## For players

- **Your copy of the game** is chosen once, on the game's page in RecompLauncher. It stays where it is, and Tequila writes nothing into it.
- **Saves, settings, caches, logs, pictures and exported saves** are in the folder `recompdata` of the installation. RecompLauncher backs up the saves and settings.
- **Saves from before** are not copied by themselves. Tequila's own window tells you when it finds some: import them on the **PC Setup** page.
- **Tequila's own window** has every option, the runtimes and the mods. Choose *Tequila's own window* under *Play Opens*, or open `tequila-launcher.exe` in the installation.
- **Updates** come from RecompLauncher. Tequila does not look for any there.
- **NVIDIA DLSS and Streamline** are downloaded from NVIDIA when you turn that option on. FSR, XeSS and the others are on the **Runtimes** page of Tequila's window.
- **No administrator rights are asked for at a start.** The one profile that needs them (NVIDIA driver shader heap) is applied on the **PC Setup** page.

## For maintainers

The launcher side is in `launcher/src-tauri/src/recomp.rs` and `prepare.rs`.

| Command line of `tequila-launcher.exe` | |
|---|---|
| `--play` | Starts the game with the saved settings, without a window |
| `--game=<folder>` or `--game <folder>` | The game folder, in place of the saved one |
| `--window` | Shows the window, also with `--play` |
| `--prepare` | The setup step: checks the game folder, writes `launcher-config.json`, then `setup/ready.json` |
| `--with=nvidia` | With `--prepare`: downloads the DLSS, Ray Reconstruction and Streamline runtimes that are missing |

RecompLauncher is recognised by `RECOMPLAUNCHER=1` with `RECOMPLAUNCHER_DATA`, or by a folder `recompdata` beside the launcher. That way a window opened by hand finds the same saves.

`--play` ends with 0 after a normal game and with the game's own code after a crash. Under RecompLauncher there is no message box, and these codes have a text in `recomplauncher.json`:

| Code | |
|---|---|
| 20 | No game folder, or the wrong one |
| 21 | The game already runs |
| 22 | The installation cannot be written to |
| 23 | `tequila.exe` is missing or blocked |
| 24 | The game did not start for another reason, which is in `launcher.log` |

The launcher hands `TEQUILA_USER_DIR` to the game: with it pictures go to `pictures`, exported saves to `save-exports`, and small working files to `cache` in that folder. Unset, nothing changes.

**When a setting is renamed or loses a value,** change `recomplauncher.json` too. A launcher test (`its_file_fits_the_program`) fails until both agree. Never put a folder `recompdata` in a release.
