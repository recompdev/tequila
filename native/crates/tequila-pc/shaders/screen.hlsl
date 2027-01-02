// What the window shows (src/render/screen.rs): the engine's picture, and its interface over it.
//
//   dxc -T vs_6_6 -E corner -Fo screen_corner.dxil screen.hlsl
//   dxc -T vs_6_6 -E laid_corner -Fo screen_laid_corner.dxil screen.hlsl
//   dxc -T ps_6_6 -E texel -Fo screen_texel.dxil screen.hlsl
//   dxc -T ps_6_6 -E pane -Fo screen_pane.dxil screen.hlsl
//
// The interface has a size of its own, and its colours are multiplied by how much they cover. On a screen in HDR the engine makes its picture for
// that (PQ, BT.2020), but not its interface: that is brought there, its white as bright as `white` says (nits).
cbuffer C : register(b0) {
    uint under, over, what;
    float white;
    float2 size;
    // What the light of the picture is multiplied by; 1: it stays as it is.
    float times;
    // How the interface lies on the picture (`Wanted::places` in src/render/laid.rs): how much of its width it takes, in the middle; how large the
    // radar is, 0: it stays where it is; where the radar's left end is.
    float fit, radar, edge;
    // Where the picture begins on the buffer (src/render/canvas.rs); `size` is how large it is there, and black is around it.
    float2 origin;
    // How many of the picture's texels go into a pixel, across and down.
    float by;
    // How much of the height is black, from above and from below, beside the interface.
    float beside;
    // How much lighter its dark parts get: on an ordinary screen from Darner's planes.rs (GPL-3.0-or-later), on one in HDR as `lifted` has it.
    float lift;
    // On an ordinary screen: how many nits of a picture made for one in HDR are its white.
    float ordinary;
    // UI white in nits. A negative sign selects linear coverage in IN_LIGHT (hdr.rs, UiBlend::shines).
    float shines;
    // Darner b71ed85 (GPL-3.0-or-later). Scene only, in the output's colour space.
    float3 tint;
    // The brightest the screen gets, in nits. For RENODX.
    float peak_nits;
    // Where the radar and what belongs to it are in the interface, from and to, as parts of its width (`Wanted::across`).
    float2 across;
};
SamplerState stretch : register(s0);

static const uint COVERED = 1, UNDER_IS_PLAIN = 2, OVER_IS_PLAIN = 4, UNDER_IS_BRIGHT = 8, OVER_IS_BRIGHT = 16, IN_LIGHT = 32, RENODX = 64, LUT_GRADED = 128;

float4 corner(uint i : SV_VertexID) : SV_Position {
    return float4(float2(i & 1, i >> 1) * 4.0 - 1.0, 0.0, 1.0);
}

float3 pq(float3 nits) {
    float3 p = pow(saturate(nits / 10000.0), 0.1593017578125);
    return pow((0.8359375 + 18.8515625 * p) / (1.0 + 18.6875 * p), 78.84375);
}

float3 nits_of(float3 c) {
    float3 p = pow(saturate(c), 1.0 / 78.84375);
    return 10000.0 * pow(max(p - 0.8359375, 0.0) / (18.8515625 - 18.6875 * p), 1.0 / 0.1593017578125);
}

float3 widened(float3 l) {
    return float3(
        dot(l, float3(0.6274039, 0.3292830, 0.0433131)),
        dot(l, float3(0.0690973, 0.9195404, 0.0113623)),
        dot(l, float3(0.0163914, 0.0880133, 0.8955953)));
}

float4 brought(float4 c, float white) {
    float covers = saturate(c.a);
    float3 l = pow(saturate(c.rgb / max(covers, 1e-4)), 2.2);
    return float4(pq(widened(l) * white) * covers, covers);
}

// Gamerviciado, SavageCore/EngineHook 857db75 (GPL-3.0-or-later).
// The SDR plane is premultiplied before gamma decoding. Recover its colour first,
// then apply coverage once, in BT.2020 nits, to the already graded scene.
float3 linear_ui(float3 scene, float4 ui, float ui_white) {
    float a = saturate(ui.a);
    [branch] if (a == 0.0) return scene;
    [branch] if (a == 1.0) return brought(ui, ui_white).rgb;
    float3 light = widened(pow(saturate(ui.rgb / a), 2.2)) * ui_white;
    return pq(lerp(nits_of(scene), light, a));
}

// The other way: what is made for a screen in HDR, on an ordinary one. (Windows or the screen refused HDR after the engine was told of it.) What is
// brighter than three quarters of white nears it, in its own colour.
float4 back(float4 c) {
    float covers = saturate(c.a);
    float3 l = nits_of(c.rgb / max(covers, 1e-4)) / ordinary;
    l = max(float3(
        dot(l, float3(1.6604910, -0.5876411, -0.0728499)),
        dot(l, float3(-0.1245505, 1.1328999, -0.0083494)),
        dot(l, float3(-0.0181508, -0.1005789, 1.1187297))), 0.0);
    float most = max(l.r, max(l.g, l.b));
    if (most > 0.75)
        l *= (1.0 - 0.25 * exp((0.75 - most) * 4.0)) / most;
    return float4(pow(saturate(l), 1.0 / 2.2) * covers, covers);
}

// The radar and what belongs to it lie left of `across.y` and below this in the interface, unless something lies across: the game's large radar is wider,
// and the card with a vehicle's name stands on the radar, as high as the name has lines. Then the edge is where the first gap beyond it is, `CLEAR` of the
// height wide, if there is one before `WIDEST` (of the usual width) or `HIGHEST`.
static const float BELOW = 0.76, HIGHEST = 0.4, WIDEST = 1.5, CLEAR = 0.015;

// Whether a row or a column of the interface has nothing in it from one texel to another, as 48 places of it show.
bool empty(Texture2D<float4> laid, float2 from, float2 to) {
    for (uint i = 0; i < 12; i++) {
        float4 at = (float4(0, 12, 24, 36) + i + 0.5) / 48.0;
        uint4 x = lerp(from.x, to.x, at), y = lerp(from.y, to.y, at);
        float4 most = max(max(laid.Load(int3(x.x, y.x, 0)), laid.Load(int3(x.y, y.y, 0))), max(laid.Load(int3(x.z, y.z, 0)), laid.Load(int3(x.w, y.w, 0))));
        if (any(most >= 0.02))
            return false;
    }
    return true;
}

// The middle of the first gap of `least` texels from row (or column) `first` on, before `last`: what is thin or narrow may lie between the places looked at.
// 0 if the gap begins at `first` or there is none: the edge stays where it is. `from` and `to` are the ends of row 0, and `next` leads to the next one.
int gap(Texture2D<float4> laid, int first, int last, float least, float2 from, float2 to, float2 next, int apart) {
    int way = last < first ? -1 : 1, clear = 0;
    for (int n = first; (last - n) * way > 0; n += apart * way) {
        clear = empty(laid, from + next * n, to + next * n) ? clear + apart : 0;
        if (clear >= least)
            return n - (clear - apart) * way == first ? 0 : n - clear / 2 * way;
    }
    return 0;
}

// The right and the upper edge.
float2 edges() {
    float2 to = float2(across.y, BELOW);
    if (!(what & COVERED) || radar <= 0.0)
        return to;
    Texture2D<float4> laid = ResourceDescriptorHeap[over];
    uint2 of;
    laid.GetDimensions(of.x, of.y);
    // Four of 2160 rows at a time.
    int apart = max(of.y / 540, 1);
    float least = CLEAR * of.y;
    int x = gap(laid, to.x * of.x, lerp(across.x, across.y, WIDEST) * of.x, least, float2(0.0, BELOW * of.y), float2(0.0, of.y), float2(1.0, 0.0), apart);
    if (x > 0)
        to.x = x / (float)of.x;
    int y = gap(laid, BELOW * of.y, HIGHEST * of.y, least, float2(across.x * of.x, 0.0), float2(to.x * of.x, 0.0), float2(0.0, 1.0), apart);
    if (y > 0)
        to.y = y / (float)of.y;
    return to;
}

// As `corner`, for what has the interface in it.
void laid_corner(uint i : SV_VertexID, out float4 at : SV_Position, out nointerpolation float2 to : EDGES) {
    at = corner(i);
    to = edges();
}

bool in_corner(float2 p, float2 to) {
    return p.x >= across.x && p.x < to.x && p.y > to.y;
}

// The interface at a place of the picture (0 to 1). `to`: `edges`.
float4 interface_at(Texture2D<float4> laid, float2 p, float2 to) {
    float2 own = p;
    if (fit != 1.0)
        own.x = (p.x - (1.0 - fit) * 0.5) / fit;
    float4 c = own.x < 0.0 || own.x > 1.0 ? 0.0 : laid.SampleLevel(stretch, own, 0.0);
    if (radar > 0.0) {
        if (in_corner(own, to))
            c = 0.0;
        float2 by = 1.0 / float2(fit * radar, radar);
        float2 from = float2(across.x + (p.x - edge - across.x * fit) * by.x, 1.0 - (1.0 - p.y) * by.y);
        if (in_corner(from, to)) {
            // (Smaller than it was drawn: a texel for each quarter of the pixel.)
            float2 q = 0.25 * by / size;
            float4 r = laid.SampleLevel(stretch, from + q, 0.0) + laid.SampleLevel(stretch, from - q, 0.0)
                + laid.SampleLevel(stretch, from + float2(q.x, -q.y), 0.0) + laid.SampleLevel(stretch, from + float2(-q.x, q.y), 0.0);
            r *= 0.25;
            c = r + c * (1.0 - r.a);
        }
    }
    return c;
}

// What is on the picture under a pixel that takes several of its texels: their mean, each as much as is under the pixel, as light.
float3 mean(Texture2D<float4> picture, float2 p, bool bright) {
    float2 first = (p - 0.5) * by, last = first + by;
    float2 most = size * by - 1.0;
    float3 sum = 0.0;
    float parts = 0.0;
    for (float y = floor(first.y); y < last.y; y++) {
        for (float x = floor(first.x); x < last.x; x++) {
            float2 t = float2(x, y);
            float2 there = min(last, t + 1.0) - max(first, t);
            float part = max(there.x, 0.0) * max(there.y, 0.0);
            float3 c = picture.Load(int3(clamp(t, 0.0, most), 0)).rgb;
            sum += part * (bright ? nits_of(c) : pow(max(c, 0.0), 2.2));
            parts += part;
        }
    }
    sum /= max(parts, 1e-6);
    return bright ? pq(sum) : pow(sum, 1.0 / 2.2);
}

// Apply the shared PhotopicDRT adapter before the game interface is composited.
#include "../../../../shaders/reno4/shared.hlsli"

// The dark parts of a picture for a screen in HDR, lighter: its light is multiplied, by up to four times below half a nit and by less and less up to
// `LIT` nits, from where on it stays to the bit. So black stays black, colours keep their hue, and neither white nor the highlights move.
static const float LIT = 40.0;

float3 lifted(float3 c) {
    float3 nits = nits_of(c);
    float y = dot(nits, float3(0.2627, 0.6780, 0.0593));
    return y > 0.0 && y < LIT ? pq(nits * (1.0 + 10.0 * lift * (1.0 - smoothstep(-1.0, log2(LIT), log2(y))))) : c;
}

float4 texel(float4 pixel : SV_Position, nointerpolation float2 to : EDGES) : SV_Target {
    float2 at = pixel.xy - origin;
    if (any(at < 0.0) || any(at >= size))
        return float4(0.0, 0.0, 0.0, 1.0);
    Texture2D<float4> picture = ResourceDescriptorHeap[under];
    float4 c = float4(by == 1.0 ? picture.Load(int3(at, 0)).rgb : mean(picture, at, white > 0.0 ? !(what & UNDER_IS_PLAIN) : (what & UNDER_IS_BRIGHT) != 0), 1.0);
    if (what & UNDER_IS_PLAIN)
        c = brought(c, white);
    if (what & UNDER_IS_BRIGHT)
        c = back(c);
    float3 more = times * tint;
    if (any(more != 1.0))
        c.rgb = white > 0.0 ? pq(nits_of(c.rgb) * more) : pow(saturate(pow(max(c.rgb, 0.0), 2.2) * more), 1.0 / 2.2);
    if (lift > 0.0 && white > 0.0) {
        c.rgb = lifted(c.rgb);
    } else if (lift > 0.0) {
        float dark = saturate(1.0 - 2.0 * max(c.r, max(c.g, c.b)));
        c.rgb += lift * dark * dark;
    }
    if ((what & (RENODX | LUT_GRADED)) == RENODX && white > 0.0)
        c.rgb = pq(tq_reno4(nits_of(c.rgb), float3(0.2627, 0.6780, 0.0593), white, peak_nits));
    if (what & COVERED) {
        Texture2D<float4> laid = ResourceDescriptorHeap[over];
        // (Two pixels of the black are under the interface's edge.)
        if (abs(at.x / size.x - 0.5) * 2.0 > fit - 4.0 / size.x && min(at.y, size.y - at.y) < beside * size.y)
            c.rgb = 0.0;
        float4 i = interface_at(laid, at / size, to);
        if (what & IN_LIGHT) {
            if (shines < 0.0)
                return float4(linear_ui(c.rgb, i, -shines), 1.0);
            // (As the engine lays it over a picture itself: from Tequila's planes.rs. Where there is nothing of it the picture stays to the bit.)
            if (any(i != 0.0))
                c.rgb = pq(widened(pow(saturate(i.rgb), 2.2)) * shines + (1.0 - pow(saturate(i.a), 0.65)) * nits_of(c.rgb));
            return float4(c.rgb, 1.0);
        }
        if (what & OVER_IS_PLAIN)
            i = brought(i, (what & RENODX) ? shines : white);
        if (what & OVER_IS_BRIGHT)
            i = back(i);
        c.rgb = c.rgb * (1.0 - i.a) + i.rgb;
    }
    return float4(c.rgb, 1.0);
}

// A panel of ours over it, texel for texel: from where it begins on, row by row, blue in the lowest byte.
//
// This runs for pixels beside the panel as well: they are drawn four at a time, and at its edge some of the four lie outside. Nobody sees what
// comes of them, but they read too, and the card does not know how long the buffer is.
cbuffer P : register(b0) {
    uint2 begins, extent;
    float nits;
};
ByteAddressBuffer sheet : register(t0);

float4 pane(float4 at : SV_Position) : SV_Target {
    uint2 p = min(uint2(at.xy) - begins, extent - 1);
    uint c = sheet.Load(4 * (p.y * extent.x + p.x));
    float4 t = float4(c >> 16 & 255, c >> 8 & 255, c & 255, c >> 24) / 255.0;
    return nits > 0.0 ? brought(t, nits) : t;
}
