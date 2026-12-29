; dxc 1.10(5607-b6a4228f)(1.10.2611.19) | -T ps_6_0 -E main -HV 2021 -O3 -Gis
; src-fnv1a64: 9bc3c5065ba31959
; LarpHdrConfig                     cbuffer      NA          NA     CB0   cb13,space50     1
define void @main() {
  %1 = call %dx.types.Handle @dx.op.createHandle(i32 57, i8 2, i32 0, i32 13, i1 false)
  %2 = call float @dx.op.loadInput.f32(i32 4, i32 1, i32 0, i8 0, i32 undef), !dx.precise !19
  %3 = call float @dx.op.loadInput.f32(i32 4, i32 0, i32 0, i8 0, i32 undef), !dx.precise !19
  %4 = call float @dx.op.loadInput.f32(i32 4, i32 0, i32 0, i8 1, i32 undef), !dx.precise !19
  %5 = call float @dx.op.loadInput.f32(i32 4, i32 0, i32 0, i8 2, i32 undef), !dx.precise !19
  %6 = call %dx.types.CBufRet.f32 @dx.op.cbufferLoadLegacy.f32(i32 59, %dx.types.Handle %1, i32 0)
  %7 = extractvalue %dx.types.CBufRet.f32 %6, 2
  %8 = call float @dx.op.binary.f32(i32 35, float %7, float 4.000000e+01), !dx.precise !19
  %9 = call float @dx.op.binary.f32(i32 36, float %8, float 1.000000e+03), !dx.precise !19
  %10 = fmul float %3, 0x3FFB47E380000000
  %11 = call float @dx.op.tertiary.f32(i32 46, float 0xBFE3E5B8A0000000, float %4, float %10), !dx.precise !19
  %12 = call float @dx.op.tertiary.f32(i32 46, float 0xBFB5507420000000, float %5, float %11), !dx.precise !19
  %13 = fmul float %3, 0xBFC0AC3E00000000
  %14 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF240BC80000000, float %4, float %13), !dx.precise !19
  %15 = call float @dx.op.tertiary.f32(i32 46, float 0xBF859A5B60000000, float %5, float %14), !dx.precise !19
  %16 = fmul float %3, 0xBF98945600000000
  %17 = call float @dx.op.tertiary.f32(i32 46, float 0xBFC0820E20000000, float %4, float %16), !dx.precise !19
  %18 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF2729320000000, float %5, float %17), !dx.precise !19
  %19 = fdiv float %12, %9
  %20 = fdiv float %15, %9
  %21 = fdiv float %18, %9
  %22 = call float @dx.op.unary.f32(i32 7, float %19), !dx.precise !19
  %23 = call float @dx.op.unary.f32(i32 7, float %20), !dx.precise !19
  %24 = call float @dx.op.unary.f32(i32 7, float %21), !dx.precise !19
  %25 = call float @dx.op.binary.f32(i32 35, float %2, float 0x3EB0C6F7A0000000), !dx.precise !19
  %26 = fdiv float 1.000000e+00, %25
  %27 = call float @dx.op.unary.f32(i32 23, float %22), !dx.precise !19
  %28 = call float @dx.op.unary.f32(i32 23, float %23), !dx.precise !19
  %29 = call float @dx.op.unary.f32(i32 23, float %24), !dx.precise !19
  %30 = fmul float %26, %27
  %31 = fmul float %26, %28
  %32 = fmul float %26, %29
  %33 = call float @dx.op.unary.f32(i32 21, float %30), !dx.precise !19
  %34 = call float @dx.op.unary.f32(i32 21, float %31), !dx.precise !19
  %35 = call float @dx.op.unary.f32(i32 21, float %32), !dx.precise !19
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 0, float %33)
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 1, float %34)
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 2, float %35)
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 3, float 1.000000e+00)
  ret void
}
