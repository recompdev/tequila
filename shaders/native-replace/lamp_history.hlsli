// The lighting shaders sample the game-owned R8 as linear visibility. Keep
// metadata out of that byte, including at the two corners of a moving tile.
// The recorder supplies a separate R32_UINT texture for each backing resource.
// A zero descriptor means there is no compatible companion for this view.
struct ShadowSample
{
    float visibility;
    uint age;
};

uint shadow_byte(float visibility)
{
    return uint(mad(255.0f, saturate(visibility), 0.5f));
}

// Keep the game's square-root history and two-bit sample count. Use 14 bits
// instead of six for the root and save it BEFORE rounding to a lighting byte.
// A fresh record always has its high bit set, even on the first frame.
uint shadow_record(float visibility, uint age, uint frame)
{
    uint root = uint(mad(16383.0f, sqrt(saturate(visibility)), 0.5f));
    return ((frame | 0x8000u) << 16u) | (min(age, 3u) << 14u) | root;
}

void shadow_save(uint slot, uint2 at, uint record)
{
    [branch] if (slot != 0u)
    {
        RWTexture2D<uint> history = ResourceDescriptorHeap[slot];
        history[at] = record;
    }
}

uint shadow_store(uint slot, uint2 at, uint frame, float visibility, uint age)
{
    shadow_save(slot, at, shadow_record(visibility, age, frame));
    return shadow_byte(visibility);
}

ShadowSample shadow_read(uint slot, uint2 at, uint frame, uint visible)
{
    ShadowSample result;
    result.visibility = float(visible & 255u) * (1.0f / 255.0f);
    result.age = 0u;
    [branch] if (slot != 0u)
    {
        RWTexture2D<uint> history = ResourceDescriptorHeap[slot];
        uint record = history[at];
        float root = float(record & 0x3fffu) * (1.0f / 16383.0f);
        float v = root * root;
        // A trace reprojects the preceding frame. A denoiser reads this
        // frame. Reject skipped writes, clears and reused atlas locations.
        // Allow half an R8 step plus the maximum squared-root roundoff.
        if ((record >> 16u) == ((frame & 0x7fffu) | 0x8000u) &&
            abs(v - result.visibility) <= (0.5f / 255.0f + 1.0f / 16383.0f))
        {
            result.visibility = v;
            result.age = (record >> 14u) & 3u;
        }
    }
    return result;
}
