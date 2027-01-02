//! Built-in native 16-bit (`float16_t`, SM 6.2 `-enable-16bit-types`)
//! replacement for `f8425d3c03df62a0`, compiled by `build.rs` and embedded in
//! the executable so `shader-replace/` stays untouched for launcher manifests.

const DXIL: &[u8] = include_bytes!(concat!(env!("TEQUILA_HALF_PRODUCT_DIR"), "/f8425d3c03df62a0.compute.dxil"));
const CBVS: &str = include_str!("../../../shaders/half_product/f8425d3c03df62a0.compute.cbvs");

/// Registers the built-in replacement before `shader_replace::open()`.
pub fn register() {
    larp_gpu::shader_replace::set_half_product(DXIL, CBVS);
}
