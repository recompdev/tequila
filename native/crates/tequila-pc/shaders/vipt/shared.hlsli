// Shared layout of the private "world" buffer of the path tracer.
//    0 tick            4 magic          8 -             16 full w,h
//   24 still frames   28 exposure      32 record view,shift,tick,-
//   48 sun dir, ok    64 sun rgb, lamp count
//   80 lamp camera (absolute), lamp tick
//   96 sky tick       104 strength     108 split       112 mode
//  120 by how much what counts in steps of the level (124) is more in those of this frame
//  128 two cameras of 96 bytes (parity of tick)
//  384 counters (32 dwords)
//  512 lamp mask (8 dwords)
//  320 cloud shadow: three rows, 368 two constants, valid; 380 at the camera
//  912 the sun pass's camera (absolute); 928 what woods far off leave of the light; 984.. how much the light changes, 996
//  for how many frames it may be remembered; 1008 the title's own constants
// 1024 sky, 32x32 octahedral, rgb half
// 24576 lamps, 512 x 96 bytes
// 98304 pixels
#define MAGIC 0x50543237u

// Lighting and the guides for it change sides at the same whole tile.
uint splitEdge(uint width, float split) { return uint(split * float(width)) & ~7u; }

// What this renderer puts right on top of VIPT 0.4.2, a bit each ("fix" in settings.rs of
// src/render/vipt, LARP_VIPT_QUALITY). Without its bit each place is as VIPT has it.
#define FIX_ROUND 0x1u // the corners' normals are unpacked once
#define FIX_VIEWS 0x2u // what names no view of the title's is not read
#define FIX_SEED 0x4u // a cell that grew begins with the mean of the smaller ones
#define FIX_CLOSE 0x8u // of many lamps in a tile the eight that the eye passes closest
#define FIX_TILES 0x10u // what a tile knew of the lamps is of the place it showed
#define FIX_CALM 0x20u // what was cut of bright rays comes back slowly
#define FIX_SAME 0x40u // the way a tile's light comes from is kept for the same surface alone
#define FIX_CLOTH 0x80u // lamps that come in flat over what people wear
#define FIX_OWN 0x100u // what holds for leaves and curtains holds for their own pixels alone
#define FIX_PLANTS 0x200u // the shade among plants by the matter, and none indoors
#define FIX_RECALL 0x400u // the last frame's way only from the same face
#define FIX_BALL 0x800u // what is close to a lamp gets its light as from a ball
#define FIX_SENDS 0x1000u // through a leaf as much of a lamp as the title sends on
#define FIX_INDOOR 0x2000u // lamps of the outdoors alone light nothing indoors
#define FIX_NEAR 0x4000u // rays to a lamp end where the title's own do
#define FIX_BACK 0x8000u // what is turned away from the sun keeps the title's shade
#define FIX_SHEER 0x10000u // and so does what is thin, whichever way it is turned
#define FIX_CRISP 0x20000u // the shade of leaves close by is the rays' own

// The respray preview sets the transmission bit on vehicle paint too.
// Stencil 0x4a is a vehicle (low three bits == 2) with bits 6 and 3 set.
// GI bits 4..5 select the primary lobe (2 = clear coat), bit 3 its second layer.
// Only this combination keeps the paint path despite the stencil.
bool transmitsLight(uint stencil, uint gi)
{
    bool previewCoat = (stencil & 0x4fu) == 0x4au && (gi & 0x38u) == 0x28u;
    return (stencil & 8u) != 0u && !previewCoat;
}
// SIZES in render/vipt/world.rs. A pixel index takes 23 bits, a ray index 24.
#if defined(UHD)
#define PIXELS 8294400u
#elif defined(LARGE)
#define PIXELS 4980736u
#elif defined(WIDE)
#define PIXELS 3145728u
#else
#define PIXELS 2097152u
#endif
#define OFF_CAM 128u
#define OFF_CNT 384u
#define OFF_MASK 512u
#define OFF_SKY 1024u
#define MAX_LAMPS 512u
#define OFF_LAMP 24576u
#define LAMP_SIZE 96u
// What each of the title's lamps was in the last frame, 248 x 32 bytes.
#define OFF_OLD 16384u
// The title's picture of all that casts a shade, as the sun sees it, trees as they stand in the
// wind (sun.hlsl): 0 where it is, 4 when that was written; from 16 on three rows that turn a
// place from the camera towards the sun; from 64 and 128 on, for each of its four parts one
// below the other, how much of it a metre takes and where the camera lies in it.
#define OFF_CASTERS 14336u
// The beam of each of our lamps, 512 x 32 bytes: the picture of it, how its
// colour turns with distance, the colour it turns from; the width of a spot's.
#define OFF_BEAM 73728u
// Each pixel's surface, 16 bytes: depth, normal; roughness as bound (8 bits)
// and the second layer's normal as the title packs it (24); the title's cone
// (8 bits each), then the second layer's roughness (7) and whether there is one
// (car paint under its varnish). Without one those 7 say how much of the light woods
// far off take ("woods").
#define OFF_FG 98304u
// 8 bytes: the light on the pixel, 1 on people; read again in the next frame.
#define OFF_LIGHT (OFF_FG + PIXELS * 16u)
// (No picture of the usual sizes gets to the end of the surfaces: 4 MB and 4 KB there for
// what a shader that measures something writes down, "notes".)
#define OFF_RECORD (OFF_LIGHT - 4198400u)
// 8 bytes: what it mirrors, how far that is.
#define OFF_GLOW (OFF_LIGHT + PIXELS * 8u)
// Light on the far side of what lets it through (leaves), 4 bytes packed,
// 0xffffffff where the title's stays; for each 8 x 8 tile when it last had some: below
// by the title's stencil, in the upper 16 bits by what its matter says ("leafStamp").
#define OFF_THRU (OFF_GLOW + PIXELS * 8u)
// The sun: how much of it gets there, what hides it (8 bits each); above, how
// far before the pixel its rays start to be outside of the simpler bodies of
// the rays' scene (13 bits, 1/16384 m), 0x2000 if that scene
// has the surface, 0x4000 on somebody, 0x8000 known.
#define OFF_SUN (OFF_THRU + PIXELS * 4u)
#define OFF_LEAF (OFF_SUN + PIXELS * 4u)
// A tick in 16 bits, never 0: that is "never". Whoever reads the tiles takes out what has
// become old, or it would be true again after 65536 frames ("leaves", path.hlsl).
uint leafStamp(uint tick) { uint t = tick & 0xffffu; return t ? t : 0xffffu; }
bool leafFresh(uint stamp, uint tick) { return stamp != 0u && ((tick - stamp) & 0xffffu) < 4u; }
// The lamps taken out of the title's own lighting this frame: place, mark.
#define OFF_GONE (OFF_LEAF + PIXELS / 16u)
// The title's cloud shadow, 256 x 256 x 8 bytes.
#define OFF_CLOUD (OFF_GONE + 8192u)
#define CLOUD_N 256u
#define OFF_FINE (OFF_CLOUD + 524288u) // sky for mirrors, 256 x 256 x 8 bytes
#define FINE_N 256u
// What a lamp is known by from one of the title's lists to the other and from
// frame to frame; its place, from the camera, moves with that.
uint lampMark(uint w12, uint w16, uint w24, uint w28, uint w44)
{
    return ((w16 & 511u) * 0x9e3779b1u ^ w12 * 0x85ebca77u ^ w28 * 0xc2b2ae3du ^ w44 * 0x27d4eb2fu ^ (w24 >> 30) * 0x165667b1u) & ~3u;
}
#define SAME_LAMP 6.0
// More of each of our lamps, 512 x 256 bytes. 0: how many planes bound it, 256
// for outside of them only, 512 for all but people, 1024 for people only, 2048
// under water, its share in bounced light (half) above; 4: what makes its
// highlight of its light; 8: how large it is for that (half), how much it
// roughens (8 bits), how far its cone starts behind it (8 bits); from 16 the
// planes, from the lamp's place.
#define LAMP_PLAIN 4096u // in the first word: the lamp throws no shadow in the title
#define LAMP_OUTDOORS 8192u // and: by the title's own mark it lights nothing indoors
#define OFF_CLIP (OFF_FINE + FINE_N * FINE_N * 8u)
// The light in the haze: a header of 64 bytes (tick, which half is the newest,
// strength), then twice FOG_X x FOG_Y x FOG_Z cells of 8 bytes, seen from the
// camera, in steps of distance that grow: light all around, its age.
#define OFF_FOG (OFF_CLIP + 131072u)
#define FOG_X 64u
#define FOG_Y 36u
#define FOG_Z 24u
#define FOG_CELLS (FOG_X * FOG_Y * FOG_Z)
#define FOG_NEAR 0.7
#define FOG_FAR 140.0
uint fogCell(uint3 c, uint side) { return OFF_FOG + 64u + (side * FOG_CELLS + (c.z * FOG_Y + c.y) * FOG_X + c.x) * 8u; }
// Which of our lamps reach each block of the air around the camera, 64 bytes a
// block: how many, then up to 31 of them. Bounced light asks only those.
#define OFF_GRID (OFF_FOG + 64u + FOG_CELLS * 16u)
#define GRID_M 4.0
static const int3 GRID_N = int3(48, 48, 12);
uint gridAt(float3 p)
{
    int3 c = int3(floor(p / GRID_M)) + GRID_N / 2;
    if (any(c < 0) || any(c >= GRID_N)) return 0u;
    return OFF_GRID + uint((c.z * GRID_N.y + c.y) * GRID_N.x + c.x) * 64u;
}
// By a lamp's number in the title's list, which of ours it is in this frame;
// from 4096 the two ticks OFF_HELD was written at, from 4104 those of OFF_PATHS,
// at 4112 that of the sun's pass.
#define OFF_SLOT (OFF_GRID + 1769472u)
// The way each pixel found light along (a ReSTIR reservoir), this frame's and
// the last's, 16 bytes each: the way; what light comes from there, exposed; how
// far that is and for how much it stands (halves); depth (half), normal (2 x 5
// bits), for how many tries it counts (6; 0: none is kept, the light itself
// lies in the first 8 bytes). Beside it, 4 bytes: which way the place it ends
// at faces (2 x 8 bits), 0x10000 if it is of this very frame.
#define OFF_PATHS (OFF_SLOT + 4160u)
uint pathAt(uint index, uint side) { return OFF_PATHS + (side * PIXELS + index) * 16u; }
// People keep no ways there but, once those of the frame are done with, the light on them as
// found in it, their normal, the same light evened with the frames before, then how many of
// those (3 bits), the frame (7) and their depth (half): no way looks like that, it would
// count for none. What they mirror lies in OFF_HELD: as found, and evened.
uint peopleMark(uint tick) { return (tick & 127u) << 16; }
#define OFF_ENDS (OFF_PATHS + PIXELS * 32u)
uint endAt(uint index, uint side) { return OFF_ENDS + (side * PIXELS + index) * 4u; }
// The lamp each pixel was lit by, this frame and the last, 8 bytes each: its
// number, the place on it (2 x 8 bits), how much of all the lamps' light gets
// there (8); depth (half), normal (2 x 5 bits), how many frames that took (6).
#define OFF_HELD (OFF_ENDS + PIXELS * 8u)
uint heldAt(uint index, uint side) { return OFF_HELD + (side * PIXELS + index) * 8u; }
// While the camera rests and the reference is asked for: sums of the light, of
// what is mirrored and of what comes through, then of how many frames, 40 bytes,
// over the two above.
#define OFF_SUMS OFF_PATHS
// The light cache: what falls on the surfaces of the world, in cells that grow
// with their distance (cache.hlsli). A header of 256 bytes, then for each cell
// its key, the tick it was last asked for, a place in it with its normal (16
// bytes), the light on it and what of it bounced (2 x 16); a list of those to
// light anew in this frame.
#define OFF_CACHE (OFF_HELD + PIXELS * 16u)
#define CELLS 524288u
#define OFF_KEY (OFF_CACHE + 256u)
#define OFF_ASKED (OFF_KEY + CELLS * 4u)
#define OFF_PLACE (OFF_ASKED + CELLS * 4u)
#define OFF_LIT (OFF_PLACE + CELLS * 16u)
#define OFF_TODO (OFF_LIT + CELLS * 32u)
#define TODO_MAX 131072u
// The rays of the picture, all in one row for the small programs that follow
// each other (stages.hlsl): a header of 64 bytes (how many; from 16 how many
// leaves ask for the sun, how many ways go on, how many rays all pixels asked
// for with every way they should have, the same of the last frame), then 8 bytes each: pixel (23
// bits), kind (2), which of its kind (3), 1 << 28 if its light is known; the
// way (2 x 16). Then as many times 8 bytes, what they found: light, exposed;
// how far (half), which way it faces (2 x 8 bits).
#define OFF_RAYS (OFF_TODO + TODO_MAX * 4u)
#define RAYS (PIXELS * 2u)
uint rayAt(uint i) { return OFF_RAYS + 64u + i * 8u; }
uint foundAt(uint i) { return OFF_RAYS + 64u + (RAYS + i) * 8u; }
// Of woven, brushed and velvety surfaces ("matter"), 4 bytes a pixel: which way
// the threads run (2 x 8 bits), how much rougher they are along than across (6,
// 32: as much), whether light glances off like velvet, the tick of the frame (3).
// Of velvet that is not woven too, the colour it glances off with, 5:6:5, instead
// of the threads' way.
#define OFF_STUFF (OFF_RAYS + 64u + RAYS * 16u)
#define STUFF_VELVET 0x400000u
#define STUFF_LEAF 15u // of the two sorts that leaves are in, 1 to 15: how sure it is one (nothing woven, no velvet: those have a way or a colour here)
uint stuffAt(uint index) { return OFF_STUFF + index * 4u; }
// From where light comes, place by place (hints.hlsli): 16 bytes each (its key,
// the tick it was last taught at, how much it knows, how open it is to the sky:
// 8 bits, below them how many rays got there since); for each of its 64 ways 8
// bytes (what is thought of it; the mean of what came, 16, and of how many, 16),
// then 8 more for what this frame finds there (sum, count); then for each pixel
// 4 bytes: the hint it took (14 bits) and what all its ways weigh there (18).
#define HINTS 16384u
#define OFF_HINT (OFF_STUFF + PIXELS * 4u)
#define OFF_HINT_WAY (OFF_HINT + HINTS * 16u)
#define OFF_HINT_NEW (OFF_HINT_WAY + HINTS * 512u)
#define OFF_HINTED (OFF_HINT_NEW + HINTS * 512u)
// What the bound on rare bright finds takes away there, given back evenly: 32
// bytes a hint, this frame's sum (3) and count, then the mean (3) and of how many.
#define OFF_HINT_CUT (OFF_HINTED + PIXELS * 4u)
// How open a hint is to the sky is worked out from no fewer than HINT_OPEN rays, 4
// bytes a hint: how many of them came so far (those that got to the sky are counted
// in the hint itself for as long), 0x80000000 once it has been worked out at all.
#define OFF_HINT_SKY (OFF_HINT_CUT + HINTS * 32u)
#define HINT_OPEN 64u
#define HINT_OPENED 0x80000000u
// And how open it is straight up, where a room has a ceiling: 8 bytes a hint, how
// many rays that went up got to the sky since it was last worked out; how many
// went up (low 16 bits), whether it is known, and how open (high 8 bits).
#define OFF_HINT_UP (OFF_HINT_SKY + HINTS * 4u)
#define HINT_UP_LEAST 16u
#define HINT_UP_KNOWN 0x10000u
// Which lamps are seen from each tile of 8 x 8, this frame's and the last's: 2 x 16
// bytes (tick, size of the picture), at 256 for each tile twice SEEN_N x 8 bytes.
// A lamp's number (10 bits), how much of it is seen (11), at least so much around
// too (11); from how many rays (8), how much light it could bring (half, above).
#define SEEN_N 16u
#define OFF_SEEN (OFF_HINT_UP + HINTS * 8u)
uint seenAt(uint2 tile, uint width, uint side) { return OFF_SEEN + 256u + ((tile.y * ((width + 7u) >> 3) + tile.x) * 2u + side) * SEEN_N * 8u; }
// The bounced light of each tile of 8 x 8 as a whole, 48 bytes: this frame's and the
// last's (light and for how many frames, halves; depth; which way it faces), then
// by how much this frame's pixels are to be evened ("even"; how sure that is).
#define OFF_EVEN (OFF_SEEN + 256u + PIXELS / 4u * SEEN_N + 16384u * SEEN_N)
uint evenAt(uint2 tile, uint width, uint part) { return OFF_EVEN + ((tile.y * ((width + 7u) >> 3) + tile.x) * 3u + part) * 16u; }
// The lamps, close together for whoever looks through them ("ready"): 64 bytes
// each, then how many, how many bounce, whether the title keeps any, and those
// that bounce.
#define OFF_READY (OFF_EVEN + PIXELS / 4u * 3u + 49152u)
// Where water lies around the camera, whatever the picture shows of it now: 128 x 128
// places a metre wide, 8 bytes each (which stretch of the world, the frame it was
// last seen in, how much sun gets there, how often seen, a byte each; how high it
// is), then 16 x 16 of 16 metres ("tide", glass.hlsl; "putWaves", instead.hlsl).
#define OFF_SHORE (OFF_READY + 35072u)
#define SHORE_N 128
#define OFF_SHORE_WIDE (OFF_SHORE + 131072u)
#define SHORE_WIDE 16.0
uint shoreAt(int2 c) { return OFF_SHORE + uint((c.y & 127) * SHORE_N + (c.x & 127)) * 8u; }
uint shoreTag(int2 c) { return uint((c.x >> 7) & 15) | uint((c.y >> 7) & 15) << 4; }
uint wideAt(int2 c) { return OFF_SHORE_WIDE + uint((c.y & 15) * 16 + (c.x & 15)) * 8u; }
uint wideTag(int2 c) { return uint((c.x >> 4) & 15) | uint((c.y >> 4) & 15) << 4; }
// Glass in front of the picture (pane.hlsl, glass.hlsl): 256 bytes about the
// title's picture of it (0 frames counted; 16 its size; 32 and 96 the camera of
// this frame and the last; 160 for its depth; 176 how many pixels; 192 how far
// the camera went, valid), a row of those pixels, then for each pixel 8 bytes of
// what the title has there, 8 of what this frame found and twice 8 that is kept.
// (Of the first 256 bytes, 20 from 232 on say how the title keeps its mirrors and how large its water is: "gleamForm".)
#define OFF_GLASS (OFF_SHORE + 133120u)
#define OFF_FORM (OFF_GLASS + 232u)
// Which lamps each 8 x 8 tile leaves to the title, 16 bytes: up to eight of ours by
// their place in our list, 65535 for none. A bulb's own glass is lit from inside, by
// the lamp in it, and only the title's shading does that ("choose", "lampsTaken").
#define OFF_FIT (OFF_GLASS + 256u + PIXELS * 36u)
uint fitAt(uint2 tile, uint width) { return OFF_FIT + (tile.y * ((width + 7u) >> 3) + tile.x) * 16u; }
// Which of ours each lamp of the title's own list is, 1024 x 4 bytes.
#define OFF_NAME (OFF_FIT + PIXELS / 4u + 16384u)
// Where our light comes from, for each tile of 8 x 8, twice 8 bytes: what the lamps
// send, then all that bounces; before them 16 bytes, the first four how bright the
// sun is, as OFF_LIGHT has it.
#define OFF_RISE (OFF_NAME + 4096u)
// Water in front of the picture (pane.hlsl, glass.hlsl with -DWATER): 256 bytes as
// for the glass (176 how many pixels get a ray, 180 how many do not in this frame),
// then twice 8 bytes a pixel that are kept.
// This frame's half holds the title's surface until "waterMix" is done with it. (208: of which
// frame and size it is, where it is kept before the water's last step: "waterFacing".)
#define OFF_WATER (OFF_RISE + 16u + PIXELS / 4u + 16384u)
// By how much trees lean in the wind ("lean", trace.hlsl): 32 x 32 squares of the
// ground around the camera, two metres wide, 256 bytes each: which stretch of the
// world it is; at 8 how far, in metres six metres off, across the way to the sun, and
// by how much more each frame; from 32 on, for three frames in turn, 64 bytes of sums
// that say how the title's shade lies beside ours.
#define OFF_SWAY (OFF_WATER + 256u + PIXELS * 16u)
#define SWAY_N 32
#define SWAY_M 2.0
uint swayAt(int2 c) { return OFF_SWAY + uint((c.y & (SWAY_N - 1)) * SWAY_N + (c.x & (SWAY_N - 1))) * 256u; }
uint swayTag(int2 c) { return 0x80000000u | (uint(c.x >> 5) & 0x7fffu) | (uint(c.y >> 5) & 0x7fffu) << 16; }
// Lamps the title lights the picture with and does not tell its rays of: those have the
// ones some sixty metres around alone, and a quay across the water, bright to look at,
// lay in the dark in it. From the title's lists of the picture ("farLamps"), kept for a
// while when one looks away. 4: how many of ours its rays know, 8: by how much it lets
// lamps bounce, 12: when the 128 bytes after this were written, which of its lamps light
// some of the picture. Then for each 32 bytes: what it is known by, when it was seen
// last, for how many frames, how much it counts now (0: not at all); where in the
// world, what else to tell it by. Then what "lampKeep" wrote of each.
#define FAR_N 512u
#define OFF_FAR (OFF_SWAY + 262144u)
#define OFF_FAR_HEAD (OFF_FAR + 144u)
#define OFF_FAR_BODY (OFF_FAR_HEAD + FAR_N * 32u)
#define FAR_SIZE 384u
// The lamps the title draws one by one on the picture ("lampsDrawn"): up to 20000, from where its lists of
// tiles end to the horizon. Two sets by the tick's lowest bit, one being written, the other read. First the
// tick that room was made at, how many there are in each; then pens, found by a cube of the world: its key,
// how many lamps reach into it, PEN_HELD of them; then the lamps: place, 1/reach^2; colour, kind; axis,
// size^2; cone, half sizes, for how many ticks it has stood there, for how many it was not drawn; plane.
#define LOTS 32768u
#define LOT_SIZE 80u
#define PENS 16384u
#define PEN_SIZE 256u
#define PEN_HELD 62u
#define PEN_TRIES 16u
#define PEN_LEVELS 4u
#define OFF_LOT (OFF_FAR_BODY + FAR_N * FAR_SIZE)
uint penAt(uint side, uint i) { return OFF_LOT + 64u + (side * PENS + i) * PEN_SIZE; }
uint lotAt(uint side, uint i) { return OFF_LOT + 64u + 2u * PENS * PEN_SIZE + (side * LOTS + i) * LOT_SIZE; }
// Cubes of 4, 16, 64 and 256 m: each lamp is in those of the first size that is not smaller than it reaches wide.
float penWide(uint level) { return float(4u << (2u * level)); }
uint penKey(uint level, int3 c)
{
    uint x = uint(c.x) * 73856093u ^ uint(c.y) * 19349663u ^ uint(c.z) * 83492791u ^ (level + 1u) * 2654435761u;
    x ^= x >> 16; x *= 0x7feb352du; x ^= x >> 15; x *= 0x846ca68bu;
    return (x ^ (x >> 16)) | 1u;
}
#define OFF_END (OFF_LOT + 64u + 2u * PENS * PEN_SIZE + 2u * LOTS * LOT_SIZE)
float fogDepth(float k) { return FOG_NEAR * pow(FOG_FAR / FOG_NEAR, k / float(FOG_Z)); }
float fogSlice(float z) { return float(FOG_Z) * log2(max(z, FOG_NEAR) / FOG_NEAR) / log2(FOG_FAR / FOG_NEAR); }
// 9216: 32 dwords, the title's lamps taken over; 9344 count and 64 marks of the
// passes run; 9608 whether this way is on; 9612 lamps matched, 9616 tick of the
// light, 9620.. checks.
#define OFF_PATH 9216u
// Shade of the simplified trees: the view and shift of the title's list of
// kinds, then of the rows that place each in its picture as the sun sees it;
// the tick they were seen at (16).
#define OFF_SILH 9792u
#define MARK(k) { uint at_; world.InterlockedAdd(OFF_PATH + 128u, 1u, at_); world.Store(OFF_PATH + 132u + (at_ & 63u) * 4u, (world.Load(0) << 8) | (k)); }
// What the lamps are like, for the log: 16 counts, 12 lamps of 32 bytes.
#define OFF_LOOK 9856u
// One bit for each number of a material met that no rule is known for (16 x 32).
#define OFF_UNKNOWN 10304u
// Tables of the title's ("materials"): what people wear, of which cloths, and
// weapons (24); the paints and the marks of vehicles that have none of their
// own (8); coats of paint (8); marks (8). Nothing else may be kept here: when
// a counter shared the place of the coats, cars came out in any colour.
#define OFF_WORN 10368u
// For the log: 8 sorts of panes that rays went through (key, instance, 28 words
// of the record, 32 of the constants, the mean of two pictures: 256 bytes each),
// then 12 vehicles met, whatever their colour (96 bytes each), and 8 materials
// no rule is known for (32 bytes each).
#define OFF_PANES 10432u
#define OFF_CARS 12480u
#define OFF_STRANGE 13632u
#define OFF_MIDDLE 13888u // 16 bytes: the lamp nearest to the middle of the picture, for the log
// How pictures move over their surfaces: the matrices (8), the things that stand in
// series (8, "series"), the seconds (4).
#define OFF_MOVES 13904u
// The table of the title's that says how dirty and worn each vehicle is ("materials", 8).
#define OFF_STATES 13928u
// The colours that lights of a kind share, so that the title can change them all at once ("materials", 8).
#define OFF_SHARED 13936u
#define SKY_N 32u
static const float PI = 3.14159265;
static const float INV_PI = 0.318309886;

float lum(float3 c) { return dot(c, float3(0.2126, 0.7152, 0.0722)); }
// How much a coloured light counts when some are chosen: the eye sees the noise of
// a blue or a red one well, however dark it is.
float felt(float3 c) { return sqrt(dot(c * c, float3(0.3, 0.5, 0.2))); }
uint2 packHalf4(float3 rgb, float a)
{
    rgb = clamp(rgb, 0.0, 65000.0);
    a = clamp(a, 0.0, 65000.0);
    return uint2(f32tof16(rgb.x) | (f32tof16(rgb.y) << 16), f32tof16(rgb.z) | (f32tof16(a) << 16));
}
float4 unpackHalf4(uint2 v)
{
    return float4(f16tof32(v.x), f16tof32(v.x >> 16), f16tof32(v.y), f16tof32(v.y >> 16));
}
uint packNormal(float3 n)
{
    n /= abs(n.x) + abs(n.y) + abs(n.z);
    float2 e = n.xy;
    if (n.z < 0.0) e = (1.0 - abs(n.yx)) * float2(n.x >= 0.0 ? 1.0 : -1.0, n.y >= 0.0 ? 1.0 : -1.0);
    uint2 q = (uint2)round(saturate(e * 0.5 + 0.5) * 65535.0);
    return q.x | (q.y << 16);
}
float3 unpackNormal(uint v)
{
    float2 e = float2(v & 65535u, v >> 16) / 32767.5 - 1.0;
    float3 n = float3(e, 1.0 - abs(e.x) - abs(e.y));
    float t = saturate(-n.z);
    n.xy += float2(n.x >= 0.0 ? -t : t, n.y >= 0.0 ? -t : t);
    return normalize(n);
}
// A normal as the title keeps it: 12 bits each way.
float3 oct24(uint v)
{
    float2 e = 0.000488400517 * float2(v & 4095u, (v >> 12) & 4095u) - 1.0;
    float z = 1.0 - abs(e.x) - abs(e.y), f = saturate(-z);
    return normalize(float3(e + float2(e.x >= 0.0 ? -f : f, e.y >= 0.0 ? -f : f), z));
}
// Full-sphere octahedral map used for the private sky copy.
float2 octEncode(float3 d)
{
    d /= abs(d.x) + abs(d.y) + abs(d.z);
    float2 e = d.xy;
    if (d.z < 0.0) e = (1.0 - abs(d.yx)) * float2(d.x >= 0.0 ? 1.0 : -1.0, d.y >= 0.0 ? 1.0 : -1.0);
    return e * 0.5 + 0.5;
}
float3 octDecode(float2 uv)
{
    float2 e = uv * 2.0 - 1.0;
    float3 n = float3(e, 1.0 - abs(e.x) - abs(e.y));
    float t = saturate(-n.z);
    n.xy += float2(n.x >= 0.0 ? -t : t, n.y >= 0.0 ? -t : t);
    return normalize(n);
}
struct Camera
{
    float3 x, y, z;   // view ray = x*ndc.x + y*ndc.y + z, times linear depth
    float3 position;  // absolute
    float exposure;
};

// Match both lists against the lamps removed from the previous frame.
uint lampHandoff(RWByteAddressBuffer world, float3 p, uint v, uint previous, out bool plain)
{
    uint count = min(previous, MAX_LAMPS);
    bool gone = false, same = false;
    plain = false;
    // (Four at a time, as in "lampsKnown".)
    [loop] for (uint k = 0; k < count && !same; k += 4u)
    {
        uint4 four[4];
        uint i;
        [unroll] for (i = 0u; i < 4u; i++) four[i] = world.Load4(OFF_GONE + (k + i) * 16u);
        [unroll] for (i = 0u; i < 4u; i++)
        {
            uint4 g = four[i];
            if (same || k + i >= count) continue;
            float away = distance(asfloat(g.xyz), p);
            same = (g.w & ~3u) == (v & ~3u) && away < SAME_LAMP;
            if (same || (away < 0.1 && !gone)) plain = (g.w & 1u) != 0u;
            gone = gone || same || away < 0.1;
        }
    }
    return gone ? v & ~2u : v | 2u;
}
