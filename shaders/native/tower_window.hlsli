// The game's curve that says how much of a lit window a slat or a curtain hides, asked at four places of the pixel.
//
// It was asked once, of a picture finer than the drawn one: slats a pixel or two apart became a pattern of all or nothing that stands and
// crawls in far towers. The translated window programs have the same (`larp-shader`, `bitcode/edits.rs`, `steady_windows`), and
// LARP_TOWER_WINDOWS=0 runs them without it in the place of these. After LarpSandwich Native by MochaMishu (GPL-3.0-or-later).

struct Window {
    float light;                     // of the room behind it, with a curtain before it
    float open;                      // how much of the room is seen
    float own;                       // the part of that in whose place the pane's own light is seen
};

// `pane`: 0 is open, up to 0.157 a curtain one sees through, then what is solid. `curtain`: whether there is one, `most`: what it lets through.
Window window_at(float pane, bool curtain, float most, bool seen)
{
    Window w;
    float thin = mad(saturate(pane * 6.375f), -0.9f, 1.0f);
    float thick = mad(saturate((pane - 0.15686275f) * 1.1860465f), -0.1f, 0.1f);
    w.light = (pane > 0.05f && curtain) ? most * (pane < 0.15686275f ? thin : thick) : 1.0f;
    w.open = seen ? saturate(1.0f - pane) : 0.0f;
    float solid = saturate((pane - 0.19607f) * 1.2438895f);
    w.own = (pane > 0.09803922f && pane < 0.1764706f) ? solid + 0.4f : solid;
    return w;
}

// `clear`: `pane` is `picture`'s own value at `uv`. (A frosted pane has a blurred one, and keeps it.)
Window window_mean(Texture2D<float4> picture, SamplerState how, float2 uv, float pane, bool clear, bool curtain, float most, bool seen)
{
    const float2 places[4] = { float2(-0.125f, -0.375f), float2(0.375f, -0.125f), float2(0.125f, 0.375f), float2(-0.375f, 0.125f) };
    float2 across = ddx(uv), down = ddy(uv);
    float room = 0.0f, with_own = 0.0f, opened = 0.0f;
    [unroll] for (uint i = 0u; i < 4u; ++i) {
        float there = picture.Sample(how, uv + across * places[i].x + down * places[i].y).w;
        Window w = window_at(clear ? there : pane, curtain, most, seen);
        room += w.light * w.open;
        with_own += w.light * w.open * w.own;
        opened += w.open;
    }
    // The program multiplies the three again: taken apart so that the room's light and the pane's own come out as their means.
    Window mean = window_at(pane, curtain, most, seen);
    if (opened > 0.0f) mean.light = room / opened;
    if (room > 0.0f) mean.own = with_own / room;
    mean.open = opened * 0.25f;
    return mean;
}
