# Leaf shadows as on the PS5 Pro

`LARP_PRO_LEAF_SHADOWS=1` (off by default) for the Classic and the native version: twenty programs of the sun's ray-traced shadows in another build.
From `Ememas07/tequila` #76 by 3DpCode, after AyyLMAO's reading of the console's programs. GPL-3.0-or-later, as the sources they are made from.

- `patches/`: what is changed in the sources of `shaders/replace` and `shaders/native-replace`, which stay as they are.
- `sun_leaf_alpha.hlsli`: stands for the header of the same name there.
- `native/`, `classic/`: the programs, built into the executable. `build.py` makes them and `build.py --check` compares them; run it after one of
  those sources has changed. It refuses a patch whose lines are no longer there.

Native: they run in the place of the pack's own (`render/renewed/leaves.rs`), so no `render.pack` is made anew. Classic: in the place of the files of
`shader-replace` (`larp-gpu` `leaf_shadows.rs`). A program that binds anything else than the one it would replace is left out.

The raw shadows of DLSS Ray Reconstruction (`LARP_RAW_SHADOWS`) are other programs, and are not changed.

`SUN_LEAF_MARK` is 16 here, as on the console, and 0 in the usual header: a block all of whose hits are leaves gets fewer rays in the next frame. That
costs less, and can show as blots where leaves move in the wind.
