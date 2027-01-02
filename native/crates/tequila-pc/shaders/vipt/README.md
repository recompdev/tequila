# The programs of VIPT

Version 0.4.2 of <https://github.com/noasden/VIPT> by noasden.

Licence: GPL-3.0-or-later (the text is the repository's `LICENSE`). VIPT's own repository says GPL-3.0-only; its authors allow version 3 or any later one for
what this repository has of it, here and in `src/render/vipt`.

`build_vipt.rs` compiles them for four picture sizes up to native 4K. `src/render/vipt` runs them.

They are VIPT's files as they are, but for:

- `shared.hlsli` and `stages.hlsl` support a fourth buffer layout for native 4K with the same ray budget rules as the other large pictures.
- `trace.hlsl`: an instance without triangles is one whose place is `0xfffffffe` or `0xffffffff`. This renderer writes both, VIPT's host only the second.
- `trace.hlsl`: `forget` invalidates lighting history when the renderer restarts the tick in a retained buffer.
- `stages.hlsl`: cell data sits beyond the ray lists during shading. The diffuse cache bounds guided estimates by the brightest incident sample per channel.
- `FIX_ROUND` and on in `shared.hlsli`: what is put right on top of version 0.4.2, each where `FIX(...)` asks for its bit, some of it after Cobalt 1.0.5
  (`ATTRIBUTION.md`). `second` of `trace.hlsl` has these bits above its lowest. `LARP_VIPT_QUALITY=0` leaves all of them out, `LARP_VIPT_QUALITY=0x...` all but
  the bits named (`src/render/vipt/settings.rs`). What such a place reads is always written: the title's stencil in the surfaces (`gather.hlsl`), leaves told in
  two halves of a word (`OFF_LEAF`), two words of each lamp (`lamp.hlsli`).
- `guides.hlsl`: it reads the memory of the paths at `t7` in space 0, as this renderer's passes put buffers behind their textures (VIPT: `u8`), and its includes are beside it.
  On people it keeps the engine's material guides, since the tracer skips the second layer and filters their light separately. Hit distance and mirror
  spread still follow the traced rays. Set `LARP_VIPT_CHARACTER_GUIDES=0` before launch to restore the previous guides.

VIPT's programs `noPanes`, `paths` and `notes`, and its forms of others for other hosts, are still in these sources but are not compiled here: none of
its four profiles needs them in this renderer. Nor are `gleamForm` and `waterFacing`, which it needs beside raw mirrors: this renderer has what they give (`src/render/vipt/record.rs`).
