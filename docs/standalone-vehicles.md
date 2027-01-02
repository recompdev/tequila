# Standalone add-on vehicles

Tequila can register additional vehicles without replacing any stock model.
The runtime reads data files at launch. It never executes package scripts or
writes to the game archives.

## Setup

Use Tequila 2.0 on Windows with title data from build `1.0.2.1`. Put the
files below beside the top-level `tequila.exe`. Tequila manages the program
inside `native/` itself. For a stock start, leave the vehicle directory
empty or absent. For add-ons, install
[VISE Core and its general-purpose loose-file plugin](https://github.com/letilav0/VISE)
beside Tequila, with `plugins/vise-vfs.asi` enabled, its default `mods`
directory and streaming enabled. No separate vehicle loader is used.
VISE Menu is optional. This layout was tested with VISE 0.9.8.

Place a loose copy of the uncompressed CPU data from your own
`lights_and_vehicleinfo.zmt` at `vehicle-base/register` beside `tequila.exe`.
Packages with a handling fragment also need the equivalent payload from
`vehiclehandling.zmt` at `vehicle-base/handling`. Use the document data
without the RSC8 header. The loader checks the exact layout of each input.
Supply these files locally. Their SHA-256 hashes are listed below.

```text
717a52e0b179bbf69d17e1f9d8a330000bc6868a20069e616e0f0629a556d83b  vehicle-base/register
4d7adac9aba0ed0e68e7f182caefe062a41176b8456ab84312cb376aaef8becd  vehicle-base/handling
```

## Add a package

Copy each compatible export into its own folder in `vehicles`. A minimal
example with fictional names follows.

```text
vehicles/
  demo/
    vehicle.json
    demo.zft
    demo_mid.zft
    demo_hi.zft
    demo_vehicleinfostr.zmt
    demo.s21reg
    demo.s21models
```

```json
{
  "id": "demo",
  "name": "Test Coupe",
  "manufacturer": "Example",
  "template": "donor",
  "requires": []
}
```

Replace `donor` with the name of a compatible stock model. All three model
levels and the vehicle information sheet must be uncompressed RSC8 resources
with matching names. Use an S21REG01 registration fragment and S21PSIN1
model map exported for the same ID. Optional `demo_handlinginfo.zmt` and
`demo.s21handling` supply handling data. An independent handling key requires
a matching handling fragment. Use models with embedded textures.

- `id` is the permanent spawn name. Use 1–15 lowercase ASCII letters, digits
  and underscores. Include a letter and start with a letter or digit.
- `name` and `manufacturer` are optional display strings of up to 120 UTF-8
  bytes each. The name defaults to the ID and the manufacturer to an empty string.
- `template` is optional when the export unambiguously identifies a donor.
- `requires` is an optional array of other enabled vehicle IDs. Dependencies
  must form an acyclic graph. Unknown top-level fields are rejected.
- Compatible data-only S21 descriptors can supply `resources` in the manifest
  or a separate `s21car.json`. Use only one descriptor. It supplies `name`
  (the ID), `register`, `grafts` and `parts`. Resource paths are local
  filenames. Each graft identifies a model, drawable or sheet by its resource
  hash and path. Parts pair a kind (`models` or `handling`) with a path.
  Sheet deltas need their exact loose donor sheets in
  `vehicle-base`, named by the 16-digit resource hash with a `.zmt` suffix.

## Check and spawn

Run `tequila.exe vehicles` to validate the packages and merged definitions.
Use `tequila.exe vehicles --prepare` to populate and verify the cache without
starting the game. Use `--directory`, `--stock` and, with `--prepare`,
`--output` for other paths. At launch `TEQUILA_VEHICLES` and
`TEQUILA_VEHICLE_STOCK` override the default package and base directories.

Launch through Tequila or run `tequila.exe run <path-to-game-exe> --execute`.
The host mounts the files just before starting the Native game and keeps
them available through game restarts. Shader preparation and the `vehicles`
command leave the live files, menu index and profile identities alone.

Start the game again after changing packages. In VISE Menu, open **Vehicle
Menu → Vehicle Spawner**. Choose **Installed Add-ons** or enter the ID or
the full `0x` plus 16 hexadecimal digits printed during validation. This is
the model fragment hash. The 32-bit item and handling keys cannot be used
here. Tequila merges entries into `%LOCALAPPDATA%/VehicleForge/addons.tsv`
for the session. It preserves existing entries and the older VehicleSDKStudio
fallback. VISE accepts up to 256 entries. Long menu labels are shortened on
a UTF-8 boundary.

## Removal, saves and troubleshooting

Back up the profile before using add-ons. Close the game, then prefix a
folder with `_` or `-`, add an empty `.disabled` file inside it, or create
a sibling `demo.disabled` marker. Remove the prefix or marker to re-enable
the package.

Tequila records the vehicle identities seen by each data directory. It
cannot tell which models a particular save still references. If an identity
is missing or changes, it stops before loading the profile and names the
affected package. Restore that package or use a separate profile with the
desired set. Removing a package never edits the save.

- Check the log for the folder name, validation result and model hash.
  Resolve missing resources, conflicting IDs or duplicate keys before launch.
- `LARP_NO_MODS=1` and the mod manager's `all-off.txt` markers disable
  vehicle discovery. Tequila checks `mods/`, `native/mods/` and the folder
  selected by `LARP_MODS_DIR`. Relative mod paths start in `native/`.
  A profile that previously used add-ons still needs them enabled.
  The inspection command works with mods disabled.
- Leave the managed stream folder and handling file free of other overrides.
  If a file or the VISE index changes externally, Tequila preserves the change
  for review. After an interrupted session the next start checks its receipt.
- Archive-offset replacement packs, external paint patches and arbitrary
  replacement files are unsupported. A replacement cannot gain an independent
  identity just by renaming its folder. Export a standalone package with its
  own registration and model map. A registration containing a different
  vehicle's specification is rejected.

The resource ID and model-map code follows Joe Jungmann’s
[Vehicle Workshop](https://github.com/joe85/vehicle-workshop) (rageconv,
0BSD). The optional spawner integration uses the existing Vehicle Forge
index format supported by VISE.
