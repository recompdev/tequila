; dxc 1.10(5607-b6a4228f)(1.10.2611.19) | -T ps_6_0 -E main -HV 2021 -O3 -Gis
; src-fnv1a64: 9bc3c5065ba31959
; LarpHdrConfig                     cbuffer      NA          NA     CB0   cb13,space50     1
define void @main() {
  %1 = call %dx.types.Handle @dx.op.createHandle(i32 57, i8 2, i32 0, i32 13, i1 false)
  %2 = call float @dx.op.loadInput.f32(i32 4, i32 0, i32 0, i8 0, i32 undef), !dx.precise !17
  %3 = call float @dx.op.loadInput.f32(i32 4, i32 0, i32 0, i8 1, i32 undef), !dx.precise !17
  %4 = call float @dx.op.loadInput.f32(i32 4, i32 0, i32 0, i8 2, i32 undef), !dx.precise !17
  %5 = call %dx.types.CBufRet.f32 @dx.op.cbufferLoadLegacy.f32(i32 59, %dx.types.Handle %1, i32 0)
  %6 = extractvalue %dx.types.CBufRet.f32 %5, 0
  %7 = call float @dx.op.unary.f32(i32 26, float %6), !dx.precise !17
  %8 = fptosi float %7 to i32
  %9 = extractvalue %dx.types.CBufRet.f32 %5, 2
  %10 = call float @dx.op.binary.f32(i32 35, float %9, float 4.000000e+01), !dx.precise !17
  %11 = call float @dx.op.binary.f32(i32 36, float %10, float 1.000000e+03), !dx.precise !17
  %12 = icmp eq i32 %8, 4
  br i1 %12, label %13, label %17
; <label>:13
  %14 = call float @dx.op.unary.f32(i32 7, float %2), !dx.precise !17
  %15 = call float @dx.op.unary.f32(i32 7, float %3), !dx.precise !17
  %16 = call float @dx.op.unary.f32(i32 7, float %4), !dx.precise !17
  br label %17
; <label>:17
  %18 = phi float [ %14, %13 ], [ %2, %0 ]
  %19 = phi float [ %15, %13 ], [ %3, %0 ]
  %20 = phi float [ %16, %13 ], [ %4, %0 ]
  %21 = call float @dx.op.unary.f32(i32 6, float %18), !dx.precise !17
  %22 = fcmp ogt float %21, 0.000000e+00
  br i1 %22, label %23, label %32
; <label>:23
  %24 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %18)
  br i1 %24, label %25, label %32
; <label>:25
  %26 = call float @dx.op.unary.f32(i32 23, float %21), !dx.precise !17
  %27 = fmul float %26, 0x4003333340000000
  %28 = call float @dx.op.unary.f32(i32 21, float %27), !dx.precise !17
  %29 = fcmp olt float %18, 0.000000e+00
  %30 = fsub float -0.000000e+00, %28
  %31 = select i1 %29, float %30, float %28
  br label %32
; <label>:32
  %33 = phi float [ %31, %25 ], [ 0.000000e+00, %23 ], [ 0.000000e+00, %17 ]
  %34 = call float @dx.op.unary.f32(i32 6, float %19), !dx.precise !17
  %35 = fcmp ogt float %34, 0.000000e+00
  br i1 %35, label %36, label %45
; <label>:36
  %37 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %19)
  br i1 %37, label %38, label %45
; <label>:38
  %39 = call float @dx.op.unary.f32(i32 23, float %34), !dx.precise !17
  %40 = fmul float %39, 0x4003333340000000
  %41 = call float @dx.op.unary.f32(i32 21, float %40), !dx.precise !17
  %42 = fcmp olt float %19, 0.000000e+00
  %43 = fsub float -0.000000e+00, %41
  %44 = select i1 %42, float %43, float %41
  br label %45
; <label>:45
  %46 = phi float [ %44, %38 ], [ 0.000000e+00, %36 ], [ 0.000000e+00, %32 ]
  %47 = call float @dx.op.unary.f32(i32 6, float %20), !dx.precise !17
  %48 = fcmp ogt float %47, 0.000000e+00
  br i1 %48, label %49, label %58
; <label>:49
  %50 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %20)
  br i1 %50, label %51, label %58
; <label>:51
  %52 = call float @dx.op.unary.f32(i32 23, float %47), !dx.precise !17
  %53 = fmul float %52, 0x4003333340000000
  %54 = call float @dx.op.unary.f32(i32 21, float %53), !dx.precise !17
  %55 = fcmp olt float %20, 0.000000e+00
  %56 = fsub float -0.000000e+00, %54
  %57 = select i1 %55, float %56, float %54
  br label %58
; <label>:58
  %59 = phi float [ %57, %51 ], [ 0.000000e+00, %49 ], [ 0.000000e+00, %45 ]
  %60 = fmul float %11, %33
  %61 = fmul float %11, %46
  %62 = fmul float %11, %59
  %63 = fmul float %60, 0x3FE39E7E60000000
  %64 = call float @dx.op.tertiary.f32(i32 46, float 0x3FD5BABF40000000, float %61, float %63), !dx.precise !17
  %65 = call float @dx.op.tertiary.f32(i32 46, float 0x3FA8421D80000000, float %62, float %64), !dx.precise !17
  %66 = fmul float %60, 0x3FB1F83740000000
  %67 = call float @dx.op.tertiary.f32(i32 46, float 0x3FED52C560000000, float %61, float %66), !dx.precise !17
  %68 = call float @dx.op.tertiary.f32(i32 46, float 0x3F8B8CF180000000, float %62, float %67), !dx.precise !17
  %69 = fmul float %60, 0x3F951C4100000000
  %70 = call float @dx.op.tertiary.f32(i32 46, float 0x3FBC0CC3E0000000, float %61, float %69), !dx.precise !17
  %71 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEBD58560000000, float %62, float %70), !dx.precise !17
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 0, float %65)
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 1, float %68)
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 2, float %71)
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 3, float 1.000000e+00)
  ret void
}
