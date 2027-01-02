# EngineHook to Tequila Native shader ABI

## Scope and decision

The pack maker owns the Native ABI. The bridge takes the usual stock compute translation as its reference, derives an explicit mapping from VSH5 and checks it against the actual program. All graphics stages stay with stock because the packer's single stage lacks the paired signature and render state. A matching shader hash, root cost or list of register numbers cannot establish compatibility.

The source comparison uses Tequila `origin/tequila/v1.1.0` at `156812b6`, SavageCore/EngineHook main `a0f91fce` and dev `d20f72b5`, and Volteone/EngineHook-Revamped `82460678`. All three EngineHook revisions have identical Git objects for `derived_root.rs`, `root_layout.rs`, `table_cbv_param.rs` and the entire `write/dxil` tree. Revamped adds a frame number to the side buffer outside that tree. This comparison follows current code, including differences from older comments about immediate samplers and CBV-only tables.

| Source | What determines the contract |
|---|---|
| EngineHook `crates/enginehook-d3d12/src/pipeline/` | `make/{derived_root,table_cbv_param,root_layout}.rs`, `variant/{mask_param,mesh_limit_param,masked}.rs`, `stage/translator.rs` |
| EngineHook `crates/enginehook-decompiler/src/` | `engine/{layout,forms,mod}.rs`, `read/lift_stage.rs`, `write/dxil/{host,emit/{entry,view,signature,stage_io,rays},format/{pipeline,signature},lower/{tables,wave,pairs/mod,quad_place}}.rs` |
| EngineHook heap | `crates/enginehook-d3d12/src/{descriptor/view_word,gpu_build}.rs` |
| Tequila `crates/larp-pack/src/` | `lib.rs` selects forms, `bindings.rs` writes VSH5 and checks PSV0, `ours.rs` adapts replacements, `handed.rs` checks stage linkage, `ballots.rs` adjusts wide pixel waves |
| Tequila `native/crates/tequila-pc/src/render/` | `pipelines.rs` selects the pair and graphics state, `bindings.rs` decodes VSH5, `rootsig.rs` builds the signature and `plan.rs` layout, `recorder.rs` supplies actual values, `views.rs` owns heaps, `engine.rs` computes the mask |
| Tequila translator | `crates/larp-shader/src/emit/{shader,lower,mod,sites}.rs` and `bitcode.rs` specify the shader-side conventions |

## Register and parameter map

Here `i` is the title root parameter, `e` the zero-based descriptor entry, `r` a register assigned by Native and `p` a D3D12 root parameter in the actual PSO. A view record occupies eight DWORDs and a sampler record four. A register is a triple of class, space and index. Registers are stage-visible. Numeric equality across columns does not imply the same contents.

| Value | EngineHook | Tequila Native | Bridge |
|---|---|---|---|
| Title constant word `d` | `b<i> space2[d]`, parameter `i`, original count | `b0 space0[j]` from VSH5 `(j,i,0,d)`, padded to a multiple of four words | Relocate each load including row and lane. One source block, unique indices, no spill |
| Title root CBV | `b<i> space1` | Same register below 128, but the recorder logs it and sets the null buffer | Refuse |
| Title root SRV/UAV | `t<i>/u<i> space1`, title GPU address | Same registers below 128, new `p`. Recorder uses the corresponding address range, translates the VA and substitutes the null buffer on a miss | Raw shape 11 only, distinct feasible title slots |
| View or sampler table base | `b<i> space3`, one DWORD of heap byte offset in place of the table | User-data word with source 2 for a view table, indirect through `t252`. Samplers use their own heap | Refuse, units and indirection differ |
| Fixed table CBV | `b<e> space(0x100+i)` via appended descriptor table | `b<r> space1`, `r >= 128`, root address from `(r,i,e)` | Match the exact constant-read row at `8*e`, static end 1–65536 bytes, no dynamic reads |
| Fixed table SRV/UAV | `t<e>/u<e> space(0x100+i)` when selected for a register | `t<r>/u<r> space2`, with independent `(r,i,e,shape)` rows | Typed shapes 1–10. Keep bit 7 (integer), table parameter and relative descriptor offset |
| Promoted raw table SRV | Fixed or heap handle with a possible side-word adjustment | `t128..t143 space1` from address rows with byte bound and two-bit shift | Refuse |
| Raw table SRV/UAV | Raw handle, possibly adjusted by the buffer start | Shape 11 in space 2 with shift from a user word | Refuse |
| Dynamic, unpromoted and heap-only views | Direct heap indexing or an entry with auxiliary slot information | Direct handles plus Native table words, null/arena rules, half-format and slot-only lists | Refuse |
| Metadata | Root SRV `t255 space1` | Shared table `t252..t255 space1`, four descriptors | Refuse, collision at `t255` |
| Limited mesh | `t248 space1` supplies group limit | `t248` is the first acceleration structure | Refuse |
| Quad mask | `b0 space0xE000` | A word of `b0 space0` | Refuse |
| Immediate samplers | Own sampler heap slots | Static `s<n> space0` | Refuse |
| Promoted sampler runs | Direct sampler heap handles | `s<r> space2` with explicit runs | Refuse |
| Ray queries and hit reconstruction | Scene handle, side words and point buffers | `t248..251`, optional `u248..251`, `u254`, all space 1 | Refuse |
| AGS extension | Optional dummy UAV table `u0 space0x7FFF0ADE`, never set | No corresponding compiler extension binding | Refuse |
| RenoDX | No corresponding host descriptor | VSH5 bit 2, `b13 space50`, 36 DWORDs, static while set, selected compute/pixel programs | Refuse |

### Root construction and flags

* EngineHook deserializes the title signature as 1.1. Local ray-tracing signatures pass through. Global signatures retain ordering, parameter visibility and flags, drop static samplers and add both direct heap flags. Root descriptors keep the title's data promise except on NVIDIA, which uses volatile data. Table handles become byte-offset constants while retaining the one-DWORD cost.
* EngineHook appends the volatile all-stage view-words SRV when at least two DWORDs remain, then the optional AMD table, then one table per non-empty non-sampler title table in title order while reserving one DWORD for the mask. Each such table has three unbounded CBV/SRV/UAV ranges beginning at register and descriptor offset zero, with descriptors and data volatile and the title table's visibility. Old CBV-only ranges can be widened. Table parameter indices come from `TableCbvParams`. The mask and optional limited-mesh variant require their own space. Missing declarations or a full signature can therefore reject a stage even when its title slots exist.
* Fixed entries must be aligned and at most `0xffff`. EngineHook always promotes eligible fixed CBVs. Other fixed views require a whole heap, register lookup enabled, no ordered or 64-bit texel requirement and no scene or dynamic element-size lookup. RADV uses exact starts and avoids these non-CBV registers. NVIDIA and Intel builds cap view slots at one million and pass a last-view limit. A plan describes the register form only. The source DXIL must actually declare it.
* Native constructs root parameters by category across stages, in pipeline order within each category. First come word blocks, then promoted and title CBVs, then raw SRVs, structures with optional places and pool, title SRVs and UAVs, then SRV runs and the UAV run, sampler runs, the shared system table and optional calibration. Each stage's final `bundle` SRVs share one table if at least two. Earlier SRVs get individual tables. UAVs share one. The range spans first through last register, including holes served with null descriptors. Offset is `r - first`, independent of `e`.
* Both have a 64-DWORD limit. Constants cost their length, views two and tables one. Native spills the longest padded block first to an immutable, 256-byte aligned upload CBV, then the other if required. It rejects a final overflow. Root data is volatile by default. `LARP_PC_ROOTSIG_STATIC_CBV=1` changes CBV lifetime and rebinding. Table descriptors and non-sampler data are volatile. System descriptors retain bounds checks and volatile data. The bridge takes no spill or static-data optimization decisions.
* Native visibility is vertex 1, pixel/quad 5, mesh 7, compute and shared bindings ALL. EngineHook also recognizes hull 2, domain 3 and geometry 4, and ignores visibility for compute. Native denies unused graphics stages, including amplification, geometry, hull and domain, and allows input assembly when requested. Both signatures enable resource and sampler indexing (root flags `0x400/0x800`). EngineHook compares SFI0 `0x02000000/0x04000000` and PSV0 classes, ranges and visibility with actual declarations. VSH5 drives Native without per-draw reflection. The pack cannot reconstruct title parameters a shader never reads. The bridge bounds the minimum title cost using the highest referenced slot, extra address and constant DWORDs, and space for the view words, requested tables and mask when needed. The bridge never fabricates an EngineHook host parameter number for an appended table.

## Values supplied at execution

### User data, records and shifts

VSH5 stores little-endian counts followed by unaligned rows or byte lists. The tag is followed by stage (VS 4, PS/quad 5, MS 6, CS 7), empty code, user rows, console and static samplers, three root byte lists, dynamic views, half views, three counters, constant reads, slot entries, CBVs, addressed SRVs/structures, table SRVs, bundle count, sampler runs, table UAVs, flags, raw UAV shift base and 32 zero bytes. This trailer is distinct from the pack entry's 24-byte BLAKE3 prefix over bindings and code.

| VSH5 user source | Native recorder value | EngineHook difference |
|---|---|---|
| 0 | Context constant at DWORD `d`, with a dispatch override for word 0. The recorder ignores the supplied constant slot | Separate constant block per title slot |
| 2 | Table location in bytes in `t252`, multiplied by eight. Only DWORD zero is defined | Direct view/sampler heap byte offset shifted right by 5/4 to obtain a heap slot |
| `6+0x101/102` | Low/high half of the named structure address, entry `d/8` | Side-buffer address pair |
| `6+0x104` | First group X for a split dispatch | No corresponding Native dispatch override in the EngineHook root layout |
| `6+0x109` | Four pixel mask bits | Dedicated mask constant |
| `6+0x10a` | Zero. Also substitutes for unused bias, memory and structure markers | Unknown zero can come from the upper mask bits shifted right four |
| `6+0x10b` | Packed promoted raw shifts | Per-slot side-buffer metadata |

Unwritten Native words start at zero. Unknown sources, including any recorder-only lamp history extension, require stock. The packer rejects game-memory `t254` and fault `u253` accesses, omits classic RT counters `u252` and expands the all-entries sentinel from native usage. The bridge accepts only source zero and rejects all flags including the engine-record decoder bit 1.

Native's million-entry heap uses title slots 0–606781, null 606782, arena 606783, system 606784–606787 and subsequent scratch space. A `t252` entry may be a descriptor index or bit 31 plus a short byte address divided by 16. Slot-only entries require a descriptor. Half views may require unsigned reinterpretation. With VSH5 bit 0, bits 28–29 carry shift in the packed copy. Otherwise `t253` supplies shifts. `t254` is unused here and `t255` supplies strides. Promoted raw starts are rounded down to 16 bytes. Two bits encode `(VA % 16)/4` at pair `r-128` for addressed SRVs, `15-r` for table SRVs or `15-uav_base-r` for table UAVs. Duplicate and out-of-range pairs fail.

EngineHook indexes `t255` by heap slot. Of each word, bits 0–25 encode stride, 26–29 the start remainder in bytes, 30 signed and 31 integer. Textures, CBVs and nulls have zero. The scene marker is `0xc0000000`. With `N = 2^21` slots the next `2N` words hold address pairs. Words `3N` and `3N+1` name deformed points and strands. Revamped's `engine/raw_light.rs` additionally reads frame word `3N+2`. Native has no matching side-buffer layout.

### Samplers and rays

EngineHook reserves sampler slots 0–1023 for the title and 1024–2047 for immediate samplers, keyed with comparison behavior. Its layout rejects misaligned table samplers. A declared immediate `s<n> space0` has no derived static sampler and fails the root check. Native has 2048 heap entries but only 0–127 are title-written. Later slots default to linear clamp (wrap with `LARP_PC_SAMPLER_CLAMP=0`). A promoted run uses slot sentinel 255, first absolute heap index and count. Static descriptors include filter, three address modes, bias, anisotropy, comparison, border and LOD bounds. Native may tune anisotropy. Equal numeric indices cannot prove sampler identity.

EngineHook reads inline ray scenes by heap handle. Dynamically indexed scenes use the scene marker, and address pairs identify structures. Native identifies up to four structures by `(248+k, slot, entry, places)` in the addressed list, resolves a root SRV by VA, and optionally binds the corresponding UAV with instance offsets and a shared triangle pool. Structure identity words and actual structure bindings have different purposes. SFI0 ray queries (`0x100000`), no-rays substitutes, raw shadow, reflection and special hit-data paths all stay with stock.

## Execution and stage interfaces

| Contract | EngineHook | Tequila Native |
|---|---|---|
| Compute wave width | `lower/wave.rs` requests a width for cross-lane operations, one-wave group memory, ordered store/read dependence and selected quad or driver cases. It records the width in metadata and PSV limits. Unsupported requirements can fail translation | Host lane limits, vendor and per-program policy drive lowering. The same group dimensions alone do not imply equivalent barriers or lane numbering |
| Wave64 on Wave32 | `lower/pairs` can use a plain wave for small or independent groups. Otherwise one physical lane represents logical lanes `n` and `n+32`, with paired control flow, exchanges and ordering | Native inherits the classic translator's selection of lane pairs, LDS cross-half exchanges, barriers, wave-local paths and mesh folding. Native also patches low-word pixel ballots for AMD with more than 32 lanes when the original was Wave32, including Quad. It leaves native Wave64 alone |
| Graphics wave and helpers | Pixel, vertex and mesh cannot name a width here. Number-sensitive operations can be refused, low two lane bits may be reconstructed as quad position. Helper counting uses SM 6.7 | Native uses its own subgroup policy and ballot patch. Matching SFI0 wave bit `0x4000` cannot certify helper, active mask, derivative or divergent-lane behavior |
| Stage linkage | VS/PS/CS/MS stage IDs in DXIL and PSV are 1/0/5/13. EngineHook also has a geometry form. Its linked mesh/pixel variants trim according to actual consumers | Pack IDs Quad/VS/PS/CS/MS are 0/1/2/3/4. Quad is a pixel program. Joined and packed halves can borrow usual bindings. Packed halves may share a DWORD. Mesh trimming, per-primitive PSG1, vertex input layout and rectangle expansion are pipeline decisions |
| Position and discard | Masked form uses the existing `SV_Position` or adds float4 at the producer's row or a free trailing row. A collision fails. It kills before other operations | Native's Quad translation inserts a missing position after the last input row, disables early depth and uses the supplied mask word. With no pixel shader it uses the depth/stencil mask program with position row 0, mask word 0 and zero word 1. Position, depth, clip and cull require the translator's precision rules |
| Depth and stencil | `SV_Depth`, `SV_DepthLessEqual`, `SV_DepthGreaterEqual`, `SV_StencilRef` use DXIL semantic IDs 17, 18, 19, 20 and signature system values 65, 68, 67, 69. Stencil sets SFI0 `0x200`. Lifting can remove a matching conservative min/max against position Z and refuses a combined depth export with extra channels. `clean/check/stage.rs` rejects center position with bounded depth | Depth export channels 0, 1 and 2 feed depth (17, 18 or 19), stencil reference (20) and coverage (14) respectively. Native insists on centroid or per-sample position for conservative depth. Coverage, depth and stencil exports preclude its early-depth recovery |
| Early tests | Forced early order conflicts with depth, stencil or coverage outputs. Masked PS can keep early tests only when the pipeline cannot write depth or stencil | Native tests DB_SHADER_CONTROL bit 12 and excludes export bits 0–2 and 8 and relevant outputs. Optional recovery excludes quad, discard, UAV writes, ROVs and those outputs. PSO depth writes, stencil operations, bounds and shadow bias still matter |
| Targets and dual source | `read/lift_stage.rs::export` numbers target semantics sorted by index, refuses unlisted or compressed exports | The stock router compacts enabled CB_SHADER_MASK rows only if each exists and the observed MRT slots exactly fill `0..count`. Otherwise it uses direct rows. Dual source needs both `SV_Target0` and `SV_Target1` for one attachment using SRC1 blend factors. Never infer two attachments or discard target 1 from the write mask. Check formats, blend state, write masks and integer-target handling together |

EngineHook's `console/list/quad_mask.rs::fold` takes bit zero of each 16-bit lane for 1× targets. It can refuse a nontrivial multisample mask. Both quad programs test bit `(uint(x)&1) | ((uint(y)&1)<<1)`. Native reduces four 16-bit sample fields to four nonzero bits after masking by sample count. A matching ordinary sample mask or all-ones sentinel uses the ordinary pipeline. The masked PSO uses an all-ones hardware sample mask. EngineHook appends one mask DWORD, pixel-visible or ALL on NVIDIA for the unknown-zero workaround. Native can hide promoted constant row indices with an explicit zero word. The same four low bits cannot stand in for either workaround or the producer's signature.

## Bridge API and rollback

1. The stock packer chooses the program, including unbounded-CBV retries, special sun tiles and ballot fixes. `eh_abi_bridge::translation` requires an ordinary, non-replacement compute program. It validates the bounded VSH5 subset against the Native DXBC. The table exposes both registers, Native root parameter, descriptor offset, shape including integer bit, CBV bound and individual word routes.
2. An integrator can register a writer with `eh_abi_bridge::install` before starting workers. Only `LARP_PACK_EH_ABI=1` permits calling it. No writer ships in this module. Unset or `0` keeps stock. The writer receives the title container, stock result and immutable mapping. It returns the original EngineHook container and its own Native emission, or declines. No shader, PSO or heap is installed by the bridge.
3. `check_enginehook` checks source registers against the mapping. `check_native` checks the destination. Both require the exact six-part SM 6.6 compute envelope, valid container digest, empty stage signatures, no feature flags, unconstrained wave interval, equal valid thread dimensions and exact singleton PSV0 sets with 24-byte rows and known shapes. Missing, duplicate, additional, unbounded and flagged resources fail. Source reflection cannot prove the budget or visibility of a title root signature absent from the pack.
4. `compatible` also requires identical title hash, stage, form, VSH5 bytes and DXIL executable. PSV0 omits component type, coherence, actual constant offsets and instruction semantics. No distinct executable is authorized by the current proof. This is a mapping and selection boundary, without a decompiler or bitcode rewriter. A declined, panicking (unwinding), malformed or incompatible writer leaves the original result intact. No partial table is published. The stock recipe, normal replacement priority and pack format remain intact.

## Verification

The ordinary module tests carry five extracted binding and reflection records. They use synthetic containers to exercise metadata parsing. The ignored reference test reopens the supplied 0.7.1 pack, verifies every entry digest, matches both fixture sections byte for byte, checks stage IDs and rechecks successful mappings against the existing packer PSV reader. No game executable, driver or benchmark is required.

| Usual compute hash | Check |
|---|---|
| `01e00844d8ae6819` | Table 0 entry 2 maps to b128 with an eight-byte read bound. Entries 0 and 1 map to t0 and u0. Three parameters cost four DWORDs |
| `17f11dd08620363c` | SRV entries 2, 0 and 1 share parameter 1 at offsets 0, 1 and 2. The last has shape 130 |
| `407e2119439e40e1` | Root slot 1 words 0 and 1 relocate to words 5 and 6, reserving eight DWORDs |
| `1284e5cc4106687f` | Synthetic source t0/u1 in space 256 maps to Native t0/u0 in space 2 |
| `00e6aef268b1ef81` | Refuse a table word, raw shift word and raw UAV |

Set `EH_RENDER_PACK` to the reference file and use the configured Cargo build environment.

```powershell
cargo test --locked -p larp-pack --lib eh_abi_bridge:: -- --test-threads=1 --include-ignored
cargo test --locked -p larp-pack --lib the_maker_makes_what_it_made -- --test-threads=1
```

A separate read of the reference VSH5 and PSV0 records identified 71 ordinary compute layouts with 48 promoted CBVs, 62 SRVs and 83 UAVs. Five of these layouts have no bindings. The reference test pins those counts. The pack contains 38,269 entries, including 326 joined halves without separate binding data. The 37,773 usual entries comprise 12,067 Quad, 2,192 vertex, 12,067 pixel, 2,682 compute and 8,765 mesh. The index does not record the packer's `ours` flag. Structural matches are a coverage measurement only. No real EngineHook shader substitution, runtime performance or image equivalence is claimed.
