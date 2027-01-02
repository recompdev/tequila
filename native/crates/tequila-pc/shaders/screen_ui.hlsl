// SPDX-License-Identifier: GPL-3.0-or-later
//   dxc -T ps_6_6 -E ui_alpha -O3 -WX -Fo screen_ui_alpha.dxil screen_ui.hlsl
//   dxc -T ps_6_6 -E ui_pane -O3 -WX -Fo screen_ui_pane.dxil screen_ui.hlsl
//
// Use the original game's screen transform so the mask coincides with
// subtitles, the shifted minimap, and any pillarbox or letterbox edges.
#include "screen.hlsl"

float ui_alpha(float4 pixel : SV_Position, nointerpolation float2 to : EDGES) : SV_Target {
    float2 at = pixel.xy - origin;
    if (!(what & COVERED) || any(at < 0.0) || any(at >= size))
        return 0.0;
    if (abs(at.x / size.x - 0.5) * 2.0 > fit - 4.0 / size.x && min(at.y, size.y - at.y) < beside * size.y)
        return 1.0;
    Texture2D<float4> laid = ResourceDescriptorHeap[over];
    return saturate(interface_at(laid, at / size, to).a);
}

// Source-over blending for Tequila's own panels on top of the game UI.
float4 ui_pane(float4 pixel : SV_Position) : SV_Target {
    return pane(pixel).aaaa;
}
