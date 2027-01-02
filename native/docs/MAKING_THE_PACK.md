# Making `render.pack` on the player's PC

`render.pack` holds the finished PC programs, which are content of the game, so nobody is given it: each PC makes its own from the game files its owner
has. `render.pipelines` holds the engine's pipelines: the programs' hashes and the states they draw with. This is about the pack.

The format, the contract and the first maker are Darner's (`darner-pack`, GPL-3.0-or-later), and "the ready pack" and "measured" of 2026-12-23 below are
his numbers. **Tequila's maker** (`crates/larp-pack`) differs in what stands under "Tequila's pack", which comes first where the two do not agree.

## Tequila's pack

`make-pack <the game's folder> <render.pack> [--check] [--threads n] [--amd | --other]` builds it with the translator (`crates/larp-shader`) and the
programs written by hand (`shaders/replace`) of the classic version, so both draw the same picture.

* **The translator is changed as little as can be.** The digest of its sources keys the classic version's shader cache, so any edit there throws every
  player's cache away. One was worth it: `emit::translate_packed` ("Packed pairs"). Else the pack needs nothing new from it: constants, raw buffers, views and samplers in the root signature are its own
  (`emit/abi.rs`), and what it writes is what the reader reads. A program whose constants could be read past their end has all its views in the heap, as in
  the classic version (`unbounded_promoted_cbv`).
* **Joined pairs** are made by `emit::link_mesh` and `emit::link_pixel`; `larp-pack/src/handed.rs` only finds which belong together.
* **`larp_pack::identity(card)`** is a digest of the translator, its `LARP_*` switches in the environment, our programs and the maker: a pack made under
  another one is out of date.

### Packed pairs

On the console a value of 16 bits goes from the mesh to the pixel program as one half of a dword. The usual translation hands each on as a real number of
32 bits. NVIDIA's cards keep room for all a mesh program declares, for each of 128 vertices, so every column costs groups that could run at the same time
([PC_RENDER.md](PC_RENDER.md), "Outputs that nothing reads"). Asking for `half` in the signature does not help: a column takes the same room (measured on
an RTX 4080).

So a pair can have a second form, 3: the mesh program hands on whole numbers with two halves in each, constant over the triangle, and the pixel program takes
those of the three corners and weighs them itself, as the console's does. Which values go so follows from the title's own signature, the same on both sides
(`packs` in `emit/lower.rs`), so any two that the title compiled together fit. A value that shared a register with one the card weighs moves to one of its
own, for the values of a register are weighed alike.

* **Which programs have it** (`Tight`): those of pairs that hand on more than eight components, among them a value of 16 bits. For NVIDIA alone.
* **What it binds** stands with form 0. A program that would bind something else in this form has none.
* **Of ours**, a pixel program has it if its source asks for `PACKED_HALVES` (`shaders/replace/packed_halves.hlsli`); it is then compiled twice.
* **The renderer** (`Programs::code`) takes both programs of a pair in this form or neither, and only where the card then holds more groups.
  `LARP_MESH_PACK=0`: never.

### Programs written by hand

Compiled when `larp-pack` is built (DXC, as `apps/larp/build.rs` does it), those of `retired_shaders.rs` left out. The files beside them:

| file | what the maker does |
|---|---|
| `.views` | structures for rays, rows `t248..`; `positions` also their triangles (`u248..`, `u254`). `heap`: nothing, all structures are in the heap |
| `.interface` | what a program binds that does not translate |
| `.cbvs`, `.srvs` | constants and raw buffers by address (`b128..`, `t128..`, space 1) |
| `.tsrvs`, `.tuavs` | views in tables (space 2). `shift`: the word that has the raw views' shifts |

A program with any of them binds those in the place of what the translation has in its root signature. One that binds a register nothing here fills is
not taken: the translation runs, and the maker says so. `577248728544d74b` is taken for NVIDIA alone, `0aa7934094794dbf` never (AMD under Wine), and one
that wants waves wider than the card's not either. `7e39ed4b99383eeb` is left out as faulty: it keeps colours
and depths in whole numbers, and its tiles come out dark. `34fb51b8a0312e82` and `2dc364df5d3278b8` do several of the game's groups in one; the classic
version then dispatches fewer. Dispatched as the game does they draw the same, only slower.

Those of `shaders/native` are another kind ("Mesh programs in the translation's terms", below). The other folder is `shaders/replace`:

Ours stand in the translation *without* views in the root signature, as in the classic version (`replacement_abi`). The usual one leaves out the word of a
table whose views are all up there, and ours read their tables themselves: put into that one, `eae3498e6553afa8` and `b8f3f7979d6bbc50` found no table and
the sun's shadow had no tiles.

### Mesh programs in the translation's terms

`shaders/native/<hash>.mesh.hlsl` are programs written for the native version alone: they read the words, registers and tables of the *usual* translation, views in
the root signature and all, and hand on the same values. So nothing but the code changes, and there are no files beside them.

* The pack has the translation as always (forms 0 and 3) and ours beside it, 83 and 84. The renderer takes ours; `LARP_NATIVE_MESHES=0`, or whatever
  asks for the title's own program, has it take the translation.
* A source says which bindings it was written for, `// BINDS: <digest>`: the first 16 digits of the BLAKE3 of the translation's binding data. The maker
  takes ours only if that is what the translation has; if what is handed on (names, kinds, columns, how each is weighed, the most vertices and triangles) is
  the same; and if ours binds no register the translation does not. If not, it says why ("ours is not taken: ..", with the digest there is now) and
  the translation runs.
* Form 84 is the source built with `PACKED_HALVES` (`HALF3`, `HALF4` and `halves` of `words.hlsli`), for a program that has form 3. If either is refused
  neither is taken, or the translation would run in the other's place without a word.
* For NVIDIA alone, where they were measured.
* `make-pack .. --only <hash>,<hash>` makes a pack of a few programs in seconds, to see whether one is taken. (The pixel program has to be with it, or
  there is no packed pair.)

### What the classic version decides at run time, or not at all

* **The sun's tiles** (`2f03a2df10503cef`, `9991e29feaa26e3e`): with views in the root signature whole tiles of 16 x 16 lit pixels come out in shadow. The
  classic version makes these pipelines from the translation with every view in the heap (`sun_tile_lean_compute_guard`); so does the maker, and ours for the
  first is not taken.
* **The sun's blocks**: the eight shadow kernels with a ray for each pixel (`1250dc0656b3c091`, `43ce3255529b200a`, `534b3645dd344ab2`, `813783478ebb80e6`,
  `881646f629ed5b13`, `b1e1f8b58b12a8bb`, `e9c39e7efe3c508d`, `fb515ca95d694c18`) trace 8 x 4 pixels in a group, but write flags and the width of the penumbra for
  8 x 8, so of two groups the last one won. For the pack they are compiled with `LARP_SUN_BLOCK`: one group traces both halves and writes once
  (`shaders/replace/sun_block.hlsli`, after LarpSandwich Native by MochaMishu). The classic version has the same fault and is built without it; its code is
  the same byte for byte.
* **Pairs of lanes** for the tiled shadow programs (`TILED_SHADOW_PAIRS`, and the sun's in `CASCADES_PAIRS`) are the translator's default. `191ecaed66eea3b1` is ours; its translation (form 82)
  is not of that list and may show its edges in blocks.

### Measured (2026-12-24, NVIDIA, 32 lanes)

25,904 containers in 579 s with 14 threads and the validator; 1.09 GB. 12,067 pixel programs and as many with the quad mask, 2,192 vertex, 8,765 mesh and
2,682 compute, 157 of them ours; 326 joined halves; 5, 11 and 150 of the second forms. The validator refuses none. 198 containers are not made: they hold
no program of a stage the renderer has. All 88,977 pipelines of a list recorded with the classic version get a root signature.

With packed pairs: 13,883 more programs, 1.59 GB, none refused; what stands under the forms there were is the same as before. At the usual spot by day (4K, DLSS
Quality, Ray Reconstruction) a frame takes 25.6 ms instead of 26.4 (three pairs of runs in turns: 25.58/26.42, 25.58/26.32, 25.62/26.50).

### Second forms (80 to 95)

A setting can want a program otherwise than the pack's usual form. Such a one stands in the pack whole, with bindings of its own, under the hash and
stage of the usual form: `Pack::second(hash, stage, form)`.

| form | programs (compute, where nothing else is said) | the switch |
|---|---|---|
| 80 `REFLECTIONS` | `fd8393c7f4e0e3da` opaque, `049459e0c78e0d50` water, `11276d0c8bbe180a` water with screen reflections, `03e3e26783a5799b` cull, `f0c91b4d2578f5bf` material | Max Ray Tracing (`beer_rr`, `LARP_RR_RAW_TITLE=beer`), while Ray Reconstruction upscales |
| 81 `RAW_SHADOWS`, the sun's | `ffd9788ba9fec033`, `693d1d787d4a22eb`, `7ec122fc9eedf367`, `c256ba4a5ae07ebe`, `58eaf4a171102e0a` | `LARP_RAW_SHADOWS=sun` or `1`, while Ray Reconstruction upscales |
| 81 `RAW_SHADOWS`, the lamps' | `96ccb14ef981fd85`, `0e64f14fae060d04`, `002e93a6cc2aa355`, `dbdbf36298727135`, `b1eb5db361c10621`, `c07823591d4c66c0` | `LARP_RAW_SHADOWS=1`, while Ray Reconstruction upscales |
| 82 `TITLES`, the title's own | all 140 compute and 10 pixel programs of `shaders/replace` that the pack takes, but for the seven named below | see below |
| 83 `NATIVE`, 84 `NATIVE_PACKED` | the mesh programs of `shaders/native`, for the place of form 0 and of form 3 | on; `LARP_NATIVE_MESHES=0` |

* **80** is made with the keep mask `0x444`, the classic version's; another one (`LARP_RR_RAW_KEEP`, diagnostics alone) needs another pack. The five go
  together, and only with the passes the classic version adds around them (`larp-gpu/src/rrraw*`): alone they are a noisier picture. The stock form of
  the material program must be form 82 while they run (the classic version leaves ours out then, `skip_for_beer`).
* **81**: a chain goes raw as a whole or not at all, the sun's and the lamps' each for itself, and some passes behind them are skipped (`raw_shadows.rs`).
  Off by default.
* **82** is for `LARP_SHADER_REPLACE_SKIP`, for `LARP_STEADY_SHADOW_EDGES=0` (`191ecaed66eea3b1`, `922e1d0ee1e19a85`, `ab5455fc6abb804f`, `be6ce5d849d51127`), and for
  `ab5455fc6abb804f` on NVIDIA's Blackwell cards with drivers 616 to 620, whose compiler makes ours wrong (`needs_shadow_od`).

  There is none for `002e93a6cc2aa355`, `07c93bfb77fecebb`, `0e64f14fae060d04`, `96ccb14ef981fd85`, `caf96a3229145fa6`, `dbdbf36298727135` and
  `e4a9f58e3acfcf7b`: their translations read the game's memory by address, which the renderer does not serve, or do not translate.

Not carried: the screen effects taken out of programs (`with_postfx_strips`: depth of field, vignette, dark edges, heat haze), so the pack has the
title's effects; and the classic version's trimming of mesh programs for each pixel program at run time (`meshtrim`).

## `render.pack`

Little endian. `HUSTLER2`, number of programs (u32), nought (u32). For each program 56 bytes, by rising (hash, stage, form):

| at | what |
|---|---|
| 0 | hash, u64 |
| 8 | stage, u8: 0 pixel with the quad mask, 1 vertex, 2 pixel, 3 compute, 4 mesh |
| 9 | form, u8 |
| 10 | nought, u16 |
| 12 | length of the code, u32 |
| 16 | place in the file, u64: binding data, then the code directly behind it |
| 24 | 24 bytes that mark what it was made from; the reader does not look at them |
| 48 | length of the binding data, u32 |
| 52 | nought, u32 |

* **Hash**: the first 8 bytes, read big endian, of the BLAKE3 of the whole console container as the engine passes it (`created::hash`). Darner's
  `created-shaders.bin` and the names in `shaders/replace` use the same one. So a container out of `shaders.rpf` must be the same bytes, header
  and all, as the one the engine hands over.
* **Form**: 0 the program as it is, 2 one half of a joined pair (below): its code alone, without binding data; what it binds stands with form 0. 3 the same of
  a packed pair (above). 80 to 95 are Tequila's second forms (above). 1, 16, 32, 48, 64 and 128 are in the ready file too (144 programs); the
  reader skips them, so they need not be made.
* **Code**: a DXIL container, shader model 6.6, with its digest set.

Measured, form 0: 1,172 vertex, 6,701 mesh, 8,546 pixel, 8,548 with the quad mask, 2,682 compute. Form 2: 66 mesh, 69 pixel, 69 with the quad mask.

## `render.pipelines`

`VICPSOS1`, then records behind their length: the format of Darner's `created-pipelines.bin` (`created.rs` has it in full). Measured: 99,168
pipelines, which name 19,104 programs; 3 of those are not in the ready pack.

## The binding data

`VSH5`, written out in `bindings.rs`. It is a later form of the entry of Darner's own shader cache (`VSH2`, `darner-gpu/src/shader_cache.rs`):
the same lists in the same order and the same numbers for the sources. The tool that made the pack descends from Darner's converter. What it has more:
constants (`b128..`, `rooted` with Darner), raw buffers (`t128..`), views and samplers in descriptor tables of space 2, the number of views that share
a table, two words behind, and a keyed digest of 32 bytes. The reader does not check the digest: we write noughts.

## The contract of a program

| register | what | Darner's converter |
|---|---|---|
| `b0, space0` | up to 64 words | the same |
| `s<n>, space0` | static samplers | the same |
| `b`, `t`, `u<root parameter>, space1` | the engine's root views | the same |
| `b128.., space1` | constants at an entry of a table | the same, by `with_rooted`; its `WHOLE_LIST` entry has no counterpart here |
| `t128.., space1` | raw buffers at an entry of a table | the same, by `with_tables` |
| `t`, `u`, `s, space2` | views and samplers in tables | the same, by `with_tables` |
| `t248..251, space1` | structures for rays | the same |
| `u248..251`, `u254, space1` | places in the pool, and the pool | the same |
| `t252`, `t253`, `t255, space1` | the tables' words, shifts, strides | the same |
| view heap | slots 0 .. 606,781 the engine's, 606,782 nothing, 606,783 the arena, raw | the same, with both limits set to fit |

A table's word is a slot, or with bit 31 a short address divided by 16: the same in both. With the flag at 1
the word also holds the view's shift, in bits 28 and 29, and nobody reads `t253` for it: Darner's programs ask for that where they read such words. Our
programs written by hand have flag 0.

## What stands in the root signature

After the planner of Hustler by CoinTosser (`darner-shader`, `emit/abi.rs`; what may be bound so is in `emit/lower/tables.rs`):

* **Who may**: a view, raw buffer, sampler or constant at a fixed place of a table, or of the sampler heap, that the program uses in one way only.
* **Who first**: the most uses for each root word. A use counts eight times as much for each loop around it, and by its kind and stage.
* **How much**: 64 root words for a compute program, 36 for a pixel program, 28 for a vertex or mesh program.
* **As what**: a raw buffer read only at offsets the code fixes is bound by its address (`t128..`); one read elsewhere is in a table, whose view bounds
  it. Views for which no table of their own is left share one. Samplers come last.
* **The rest** is looked up in the heap, as before.

Darner's own renderer does not ask for any of this.

What `bindings.rs` of `crates/darner-pack` bridges:

1. **Words with the same number and another meaning.** `0x10b` is the raw views' shifts here and the reflections' frame with Darner. How far a root view
   begins early (`0x103`) is nought here: the renderer binds the very address. `0x105..0x108` (which structure) becomes the structure's row. Darner's own
   effects (`0x10b..0x10f`: reflections, glass, screen effects) are nought, which is the game's own way.
2. **`EVERY_ENTRY`**: Darner's hand-written programs take all entries of a table as slots. The reader wants them named: they are those the game's
   program says it uses.
3. **Counters at `u252`**: only for Darner's log. The lines that count are left out when our HLSL is compiled for the pack.
4. **Memory by address (`t254`, `u253`)**: not served here. Only the translations of ray programs ask for it, and for all 52 of those there is one of
   ours, which binds what its code declares and nothing else.
5. **Which signature elements share a row**: the validator wants those of one register in the order of the elements, and one interpolation mode for all.
   95 and 6 programs of Darner's converter had it otherwise.

## Joined pairs

A mesh program of the PC hands on 32 rows and 32 KB at most. Fifty of the game's hand on more. Their form 0 hands on the position alone. For the pixel
programs behind them both halves are made with what the pixel program reads: a value nobody reads is left out, any other goes as far as its last
component that is read (`darner-shader`, `emit/handed.rs`).

* **Which belong together** needs no list of pipelines: the pixel program declares the very values its mesh program hands on. Measured: that finds
  all 85 pairs the 99,168 pipelines have, with 69 pixel programs and 116 forms where the pipelines need 66. So a first start makes the whole pack.
* **Their keys**: the ready pack's stand in a list (`joined.rs`). What they are a digest of could not be made out, so a pack made here numbers its
  forms: key `n` of a mesh program is its hash xor the first eight bytes, little endian, of the BLAKE3 of `n` as a word, from 0 on without a gap.
  The renderer looks for both.

## Programs written by hand

Measured: 68 programs of the ready pack were compiled from HLSL (they alone have no `STAT` part): 65 compute, 3 pixel. For all 65 compute programs
the source is ours, in `shaders/replace`. The 3 pixel programs (`64ea0f3428db6a24`, `43e24028d4a1faef`, `43fc2af1f70920f1`) have no source here: ours have to
come from the converter. `shaders/replace` has 28 more, which the ready pack has converted. All 93 are programs of the ready pack.
Our HLSL has no content of the game in it, so its compiled form may be handed out with the port; the player's PC needs no HLSL compiler.

## How it is made

`crates/darner-pack`, called by the first start (`apps/darner/src/native/programs.rs`) or by itself:
`make-pack <the game's folder> <render.pack> [--check] [--against <a pack>]`.

1. Every container out of the game's files (`darner-archive`).
2. Each through `darner-shader` with the renderer's heap (`set_view_heap_limit(999_999)`, `set_view_title_limit(606_782)`), constants at root views, no
   lists behind root views; a pixel program once more with the quad mask. Where `shaders/replace` has the program, our compiled code with the bindings of
   the translation.
3. Written as `VSH5`; then the joined pairs.
4. A program that fails is written down with its reason (`render.pack.missing.txt`) and left out; the rest goes on. Only a fault of the disk ends it.

What is made stays in the step's folder with a row for each program and a digest, so a stopped start goes on behind the last whole program.
The converter makes different programs for NVIDIA, AMD and others and for the most lanes of a wave, so a pack is for one kind of card
(`nvidia-32+half`: its maker, the lanes, and what else the translator asks of a card), and is made again when another is put in.

## What was measured (2026-12-23, for `nvidia-32`)

From the game's files alone: 25,985 different containers, of which 25,728 are programs the renderer can have.

* Every one of the ready pack's 27,649 usual programs is there, and as many again that no pipeline seen so far uses: 37,795 in all, with 315 halves
  of pairs. 1.28 GB. The Windows SDK's validator takes every one.
* 257 containers are not made. None of them is in the ready pack or in a pipeline of the list: most are of stages the renderer does not have or hold no
  program; some are ray programs that read the game's memory by address and of which there is no version of ours.
* The renderer's reader reads all of them, every register they declare is in their root signatures, and nothing is in those that no program declares.
  All 99,168 pipelines of the list get a signature (`TEQUILA_TEST_PACK`, `TEQUILA_TEST_LIST` and the ignored tests of `tequila-pc`).
* Windows' software device makes the pipelines of all 2,454 sets with a vertex program. It refuses 1,310 of 2,682 compute programs, and as many (1,311)
  of the ready pack: it has no waves of 32 and traces no rays.

## Longer than the ready ones (2026-12-23)

Counted in the disassembly of 60 programs of each kind, chosen at random, ready and ours (made by version 1 of the step): g-buffer pixel programs
3,292 and 4,919 instructions, other pixel programs 2,367 and 3,403, mesh 1,954 and 2,580, vertex 610 and 766, compute without our own HLSL 5,472 and
8,666. What a g-buffer program had more:

* the console's rule that 0 times anything is 0, as two compares, an `or` and a select: 198 products against 0.3. `DARNER_CLASS_CONE` takes it off
  where no test of a float's class reads the product. It was off by default. Version 2 has it on for NVIDIA (`emit::set_lean`);
* the bound of a raw read's address, four instructions for each of some 95 reads: from version 2 on the reads of one view share it, with two each
  (`share_address_bounds`: the same address as long as a view begins less than 2 GiB early, which the short addresses here see to);
* views looked up in the heap (37 handles against 19) with the reads of the tables' words before them. They stand in the root signature now, as above;
  the binding data names the same places as the ready pack's in 99.9 of 100 pixel programs, all vertex and mesh programs and 98.7 of 100 compute
  programs. For NVIDIA the slots looked up have no bound, which the ready pack has not either (none in 800 of its programs).

After that, 200 programs of each kind chosen at random; the pack of the step before had the clean-up stage and the views in the heap:

| | instructions: ready, before, now | heap handles: ready, before, now |
|---|---|---|
| g-buffer pixel | 3,490 / 3,836 / 3,517 | 18.9 / 37.9 / 17.3 |
| other pixel | 2,016 / 2,245 / 2,041 | 9.0 / 25.2 / 8.7 |
| vertex | 1,205 / 1,340 / 1,306 | 9.2 / 10.2 / 8.9 |
| mesh, now also in groups of 32 threads | 1,550 / 1,861 / 1,774 | 12.0 / 15.8 / 12.0 |
| compute | 7,591 / 8,650 / 8,095 | 23.6 / 69.5 / 20.2 |

Not measured: what each is worth on the card, and whether the first shows as bright or black dots (an infinity read from memory is not seen).

Not known without a run of the game: whether the picture is right, and what the views in the root signature are worth on the card.

## Fine hair experiment (form 85)

On by default. Launcher → Upscaling → Finer hair, or `LARP_PC_RENDER_HAIR=0`, turns it off for preparation and play. A change makes these two programs anew at the next start, or drops them. Classic has none of it.

Only the strand vertex program and the hair blur pixel program get additional forms. Native selects them for DLSS (including DLAA) once their pipelines are ready. The original programs stay available for other upscalers, quad masking, shader overrides, and packs missing either matching form. To compare, use the same camera and resolution, checking fine strands close up and shimmer in motion.

The ribbons that stand for hair in the scene of the rays (sun shadows, mirror images) are not in the pack's two forms. `engine/hair_rays.rs` makes them finer with `LARP_PC_HAIR_RAYS=1` while `LARP_PC_RENDER_HAIR` is on, with any upscaler. It is an experiment and off by default: it was not seen in the game yet, and the memory and time it takes for ray tracing are not measured.
