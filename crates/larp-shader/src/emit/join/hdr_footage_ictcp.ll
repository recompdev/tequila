; dxc 1.10(5607-b6a4228f)(1.10.2611.19) | -T ps_6_0 -E main -HV 2021 -O3 -Gis
; src-fnv1a64: 9bc3c5065ba31959
define void @main() {
  %1 = call float @dx.op.loadInput.f32(i32 4, i32 0, i32 0, i8 0, i32 undef), !dx.precise !14
  %2 = call float @dx.op.loadInput.f32(i32 4, i32 0, i32 0, i8 1, i32 undef), !dx.precise !14
  %3 = call float @dx.op.loadInput.f32(i32 4, i32 0, i32 0, i8 2, i32 undef), !dx.precise !14
  %4 = fmul float %1, 0x3FFA915F00000000
  %5 = call float @dx.op.tertiary.f32(i32 46, float 0xBFE2CDF4C0000000, float %2, float %4), !dx.precise !14
  %6 = call float @dx.op.tertiary.f32(i32 46, float 0xBFB2A64B00000000, float %3, float %5), !dx.precise !14
  %7 = fmul float %1, 0xBFBFE28B00000000
  %8 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF2205BA0000000, float %2, float %7), !dx.precise !14
  %9 = call float @dx.op.tertiary.f32(i32 46, float 0xBF81198080000000, float %3, float %8), !dx.precise !14
  %10 = fmul float %1, 0xBF92961CC0000000
  %11 = call float @dx.op.tertiary.f32(i32 46, float 0xBFB9BF89C0000000, float %2, float %10), !dx.precise !14
  %12 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF1E65140000000, float %3, float %11), !dx.precise !14
  %13 = call float @dx.op.unary.f32(i32 6, float %6), !dx.precise !14
  %14 = fcmp ogt float %13, 0.000000e+00
  br i1 %14, label %15, label %24
; <label>:15
  %16 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %6)
  br i1 %16, label %17, label %24
; <label>:17
  %18 = call float @dx.op.unary.f32(i32 23, float %13), !dx.precise !14
  %19 = fmul float %18, 0x3FDAAAAAA0000000
  %20 = call float @dx.op.unary.f32(i32 21, float %19), !dx.precise !14
  %21 = fcmp olt float %6, 0.000000e+00
  %22 = fsub float -0.000000e+00, %20
  %23 = select i1 %21, float %22, float %20
  br label %24
; <label>:24
  %25 = phi float [ %23, %17 ], [ 0.000000e+00, %15 ], [ 0.000000e+00, %0 ]
  %26 = call float @dx.op.unary.f32(i32 6, float %9), !dx.precise !14
  %27 = fcmp ogt float %26, 0.000000e+00
  br i1 %27, label %28, label %37
; <label>:28
  %29 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %9)
  br i1 %29, label %30, label %37
; <label>:30
  %31 = call float @dx.op.unary.f32(i32 23, float %26), !dx.precise !14
  %32 = fmul float %31, 0x3FDAAAAAA0000000
  %33 = call float @dx.op.unary.f32(i32 21, float %32), !dx.precise !14
  %34 = fcmp olt float %9, 0.000000e+00
  %35 = fsub float -0.000000e+00, %33
  %36 = select i1 %34, float %35, float %33
  br label %37
; <label>:37
  %38 = phi float [ %36, %30 ], [ 0.000000e+00, %28 ], [ 0.000000e+00, %24 ]
  %39 = call float @dx.op.unary.f32(i32 6, float %12), !dx.precise !14
  %40 = fcmp ogt float %39, 0.000000e+00
  br i1 %40, label %41, label %50
; <label>:41
  %42 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %12)
  br i1 %42, label %43, label %50
; <label>:43
  %44 = call float @dx.op.unary.f32(i32 23, float %39), !dx.precise !14
  %45 = fmul float %44, 0x3FDAAAAAA0000000
  %46 = call float @dx.op.unary.f32(i32 21, float %45), !dx.precise !14
  %47 = fcmp olt float %12, 0.000000e+00
  %48 = fsub float -0.000000e+00, %46
  %49 = select i1 %47, float %48, float %46
  br label %50
; <label>:50
  %51 = phi float [ %49, %43 ], [ 0.000000e+00, %41 ], [ 0.000000e+00, %37 ]
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 0, float %25)
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 1, float %38)
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 2, float %51)
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 3, float 1.000000e+00)
  ret void
}
