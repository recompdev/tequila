// AMD Anti-Lag 2 SDK, GPUOpen-LibrariesAndSDKs/AntiLag2-SDK
// ffx_antilag2_dx12.h blob 446b5fcbd635b33601a68f4859e3a194b8aef72e, MIT.
#include <windows.h>
#include <d3d12.h>
#include <new>
#include "ffx_antilag2_dx12.h"
using namespace AMD::AntiLag2DX12;

extern "C" HRESULT tequila_al_create(ID3D12Device* device, Context** out) noexcept {
    Context* ctx = new (std::nothrow) Context{};
    if (!ctx) return E_OUTOFMEMORY;
    HRESULT result = Initialize(ctx, device);
    if (result != S_OK) {
        delete ctx;
        return result;
    }
    *out = ctx;
    return S_OK;
}
extern "C" HRESULT tequila_al_input(Context* ctx, int enabled) noexcept { return Update(ctx, enabled != 0, 0); }
extern "C" HRESULT tequila_al_rendered(Context* ctx) noexcept { return MarkEndOfFrameRendering(ctx); }
extern "C" HRESULT tequila_al_present(Context* ctx, int generated) noexcept { return SetFrameGenFrameType(ctx, generated != 0); }
extern "C" void tequila_al_destroy(Context* ctx) noexcept {
    Update(ctx, false, 0);
    DeInitialize(ctx);
    delete ctx;
}
