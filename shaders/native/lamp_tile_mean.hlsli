// Gamerviciado, SavageCore/EngineHook 5d3fec2 (GPL-3.0-or-later).
// These five pack programs always use a full byte for a single light.
// The caller supplies the first moment already used to test variance.
uint lamp_tile_mean(float mean)
{
    return uint(mad(saturate(mean), 255.0f, 0.5f));
}
