// The byte of the lamp shadows' visibility atlas, for its seven replacements (issue #2806). From larp-more-better
// (r3d, GPL-3.0-or-later). The native version keeps the history beside the atlas instead
// (shaders/native-replace/lamp_history.hlsli).
//
// The high six bits are value = round(63 v), the low two a code of class = min(frames of history, 3). The tiled
// lighting reads the whole byte as the visibility, byte / 255, so the code is light too, up to 1.2%. A tile that is
// dark all over has no atlas block and is 0, so any code in its dark pixels is seen as an 8 x 8 block: along the edge
// of a shadow with a pixel at rest (class 3), and beside a silhouette with one just uncovered (class 1 or 2). So:
// - a value of 0 is the byte 0 whatever its class, and reads back as class 3 (but for class 0, below). The history
//   holds three frames at most, so for the classes 1 and 2 all that changes is the weight of the next ray: 1/3;
// - below one half the class is kept as (class + 1) & 3, and from there up as it is: a pixel at rest is 4 value in
//   the dark half and 255 fully lit. Each of these (value, class) has its own byte.
//
// Class 0 is no small count but a mark: this history is not to be used. The title gives it to every pixel of a tile
// where a ray met something that moves, and starts anew there in the next frame. Read as class 3, a dark pixel of
// such a tile keeps its dark where the shadow has moved on (and where it has no ray of its own, until it has one): a
// trail behind each edge of a moving shadow. So two opposite corners of a tile keep class 0 when they are dark, as
// the byte 1 (two pixels, 1/255), and a dark pixel is of class 0 where both corners of its tile are.
//
// The two screen-space writers (e6ac855a4cddb16d and eb9a057a81d18c42, crates/larp-shader/src/emit/by_hash/code.rs)
// store round(255 v), which has the same value and no class of its own.
//
// at: the pixel in the atlas. width: the pixels a tile takes there in x, 8, or 4 for a checkerboard; its rows are 8.
uint shadow_atlas_pack(uint value, uint cls, uint2 at, uint width)
{
    uint2 last = uint2(width - 1u, 7u);
    uint2 local = at & last;
    bool corner = all(local == 0u) || all(local == last);
    return (value == 0u) ? ((corner && (cls == 0u)) ? 1u : 0u)
                         : ((value << 2u) | ((value < 32u) ? ((cls + 1u) & 3u) : cls));
}

uint shadow_atlas_code(uint texel)
{
    return ((texel < 128u) ? (texel + 3u) : texel) & 3u;
}

uint shadow_atlas_class(uint texel, Texture2D<float4> atlas, uint2 at, uint width)
{
    if (texel != 0u)
    {
        return shadow_atlas_code(texel);
    }
    uint2 last = uint2(width - 1u, 7u);
    uint2 first = at & ~last;
    if (shadow_atlas_code(asuint(atlas.Load(int3(first, 0)).x)) != 0u)
    {
        return 3u;
    }
    return (shadow_atlas_code(asuint(atlas.Load(int3(first | last, 0)).x)) != 0u) ? 3u : 0u;
}
