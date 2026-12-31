# Fluxer visual reports, 20 December 2026

Reviewed release `5ec53af6` and the changes through `29c6767d`. No player
captures or logs accompanied these four reports. None is confirmed as native
game behavior. Keep the build, settings export, GPU, driver, scene and time of
day with each comparison. See [visual regression checks](../visual-regression.md).

## Black selfie preview

The confirmed defect affects **boxed texture-to-buffer readbacks**. In
`larp-gpu/src/list.rs`, `read_back` passed the source box to D3D12 but queued
the entire destination footprint for CPU delivery. For an 80×4 RGBA8
footprint and a 2×2 copy, only eight bytes in each of two rows are defined.
The old landing loop copied 320 bytes in each of four rows. Unwritten bytes
could replace valid title data. The fix limits delivery to the copied extent
while retaining full row and slice strides. Direct GPU copies bypass that
CPU loop.

Record front camera → selfie → front camera and check the saved photo.
If only the live preview fails, trace its RTV, subsequent SRV and any
`CopyResource` or texture-to-texture copy first. Check for
`render target: no recorded view` and `a copy between a stand-in target and
title-format texels skipped`. Those warnings are rate limited. Correlate
resource identities before attributing a failure. To confirm an overwrite,
identify a smaller copy, CPU delivery and a later read of the overwritten
bytes. A tiny exposure readback alone does not establish that.

### Black attachment in Jason's reply to Lucia (v0.5.1)

At `127a263`, `644d066` handled explicit boxes at destination (0, 0, 0).
Two other cases remained. A null box copies the selected source subresource,
which can be smaller than the destination. The follow-up queries its layout
before CPU delivery. A nonzero destination used to fail with
`a destination corner other than the footprint's`. Both GPU paths now
forward the coordinates and CPU delivery uses the corresponding block
column, row and slice.

Compare a newly taken photo in the gallery, the reply thumbnail and the
opened attachment. If only the thumbnail fails, trace the smaller mip or
atlas region through its last write and the message UI's SRV. Match the
diagnostic `read back of` source subresource, destination coordinates, box
and extent to the photo before attributing a black attachment to readback.
If the pixels are correct at CPU delivery, inspect the subsequent upload,
mip generation and sampled view. No attachment-specific trace was available.

The automatic discard clear requires pooled storage and a qualifying
undefined discard into shader use. Trace the actual subresource and its last
writer. The asked-view gate and ledger track depth/UAV twins. Investigate
those if a depth dependency goes stale. There is no selfie-specific shader
mapping in the hash-based replacement loader.

## Parking floor lighting

Get the garage, floor, time, a stationary shot and a slow pan. Distinguish
an 8×8 pattern on reflective surfaces from light leaking through walls,
lamp-shadow columns or a whole light switching on and off. Include the
`RT Ultra:` startup lines, GI, reflections, local RT shadow tier and overrides.
The loader repairs degenerate Q3 remaps and `rtultra` handles live roughness
and GI upscaling. Look for `SR_UPSCALE is not retail 1` or a missed reset
hook if a grid appears after changing GI. For columns, inspect the local
shadow ballots in 002e93a6, 0e64f14f, 96ccb14e and dbdbf362. Compare the
shadow mask before composition with the reflection and probe outputs.
For light that crawls across the floor, check for `Screen Probes spacing
differs from the GI tier's row` and retain the tier, row and live values.
That warning indicates a sustained mismatch. Check the same spot after
a fresh start with unchanged settings.

`1ba5369` changed streaming priority and cold pipeline retention. The later
probe, temporal GI, shadow-ray and by-hash changes are absent from the
reported release. Compare the same pass and replacement digest on both builds.

## Rear tire flicker

Keep 1440p DLSS Quality, Reflex, depth of field, bike, speed and camera fixed.
Compare FG 3× and off. Retain a high-frame-rate display recording along with
consecutive game frames, since a game capture may omit generated frames.
Include GPU model and `motion vector scale given to Streamline` (render,
vectors, game_scale, mvec_scale, picture), plus any FG pause messages.

FG copies depth and vectors at upscale and normalizes by the active vector
extent. If only interpolated frames fail, inspect tire vectors and occlusion
at the rim. If real frames fail, compare pre-upscale color, depth and vectors.
Missing geometry there warrants checking changing vertex/index ranges,
write-watch refresh and heap bindings. A stable silhouette with a jumping
shadow or reflection warrants checking instance transforms and BLAS updates.
Incompatible update flags or geometry signatures fall back to rebuild.
The later heap-pass lookup and copy memo default cannot explain release
footage. Keep promoted CBV bounds enabled.

The second report describes the road cutting into the tire. Record a
stationary side view on flat pavement, then coast forward with the same
camera and brake to a stop. A persistent intersection in pre-upscale depth
calls for checking wheel deformation, transforms and the road surface against
a matched console frame. Alternating depth winners as the camera moves
suggest a depth precision or coplanar geometry issue. Road color over
intact tire depth calls for inspecting decal and material passes. A clean
base frame with a doubled edge only during motion points to reconstruction
or interpolation. A shadow-only error cannot account for missing tire depth.

The graphics pipeline carries the rasterizer state including slope and
constant bias into both conventional and mesh pipelines. Input assembly
checks list refresh, descriptor buffer sequence and frame, then resolves
dirty slots. Mesh lowering culls indices outside the written vertex range.
No wheel-specific displacement override was found. Check the depth twin
only if the capture shows an intervening UAV transition and the depth
changes across the copy.

### Confirmed binding defect, attribution pending

The release checks computed offsets and the 64 KiB root CBV limit. A
fixed read ending at byte 260 still passes that check for a 16-byte view.
A cached 256-byte copy is too short, and an aligned direct view can expose
the next object's constants. The draw now checks the shader's fixed read
end against the actual descriptor before cache lookup. Such short views
get a zero-padded snapshot, using a GPU copy for GPU-written data.
Confirm a connection to any reported artifact by matching shader hash,
table slot and entry to the affected draw, checking the bound size against
the fixed read end, and comparing the same frame with the corrected binding.
The check uses translated shader read metadata. Handwritten replacements
without that metadata cannot be diagnosed this way.

## Character shadow grain

Get full-resolution stills and a stationary burst in direct sun and under a
single lamp. Include internal render size, directional and local shadow
settings, RR status and any `raw shadows:`, `sun shadows:` or `lamp shadows:`
messages. The raw path is opt-in and requires active RR. Verify the selected
chain before blaming it for grain that persists with RR disabled.

Compare the trace mask, filtered mask and final composite. Fine temporal
noise in the trace alone can be sampling noise. Persistent columns or
tile boundaries after filtering point to coverage or atlas addressing.
Grain confined to fading hair or clothing calls for checking the dithered
material and quad-mask variant. The translator already applies rounded
point sampling to listed atlas programs and retains fast-scan group
barriers. VRAM capacity alone does not identify the selected shadow pass.
Requested tiers can differ from those actually used: check the settings log
for options that are held. Keep the same effective tiers for RR comparisons.

## Indoor curtain and night vehicle flicker on RTX 5060 Ti 8 GB

A confirmed fallback descriptor issue affects any adapter. When a mip
handle changes backing texture, the registry increments its version and
publishes the change. A fallback SRV made outside the staged table has no
staged entry to move. The old per-list cache retried placeholders on
publication but kept successfully made SRVs under the unchanged record key.
The next bind could therefore keep sampling the prior texture. The fix
checks the handle's version before reusing that slot. Earlier commands
retain their descriptors. Streaming pressure may increase the number of
exchanges, but the report does not establish that either draw used this path.

For each scene, compare consecutive real frames at a fixed camera position.
Check whether the texture changes on a stable silhouette or whether a light,
reflection or shadow changes across several surfaces. To confirm the cache
issue, identify a fallback SRV whose registry handle changes backing texture
between two binds on the same command list. Check that the second bind gets
a new descriptor and the first still references the original resource.

Include the adapter selection line, driver version, and any
`Blackwell 616-620:` messages. The NVIDIA workaround selects a variant of
the tiled cascade shadow shader on affected Windows drivers. The known
structured build can bypass it. A missing log line alone does not show a
failure. Check the selected replacement and shadow mask before attributing
curtain or vehicle flicker to that shader.
