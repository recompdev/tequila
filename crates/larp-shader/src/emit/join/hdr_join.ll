; dxc 1.10(5607-b6a4228f)(1.10.2611.19) | -T ps_6_0 -E main -HV 2021 -O3 -Gis
; src-fnv1a64: 9bc3c5065ba31959
; LarpHdrConfig                     cbuffer      NA          NA     CB0   cb13,space50     1
; s_lut                             sampler      NA          NA      S0             s0     1
; t_lut                             texture     f32          3d      T0             t0     1
define void @main() {
  %1 = call %dx.types.Handle @dx.op.createHandle(i32 57, i8 0, i32 0, i32 0, i1 false)
  %2 = call %dx.types.Handle @dx.op.createHandle(i32 57, i8 3, i32 0, i32 0, i1 false)
  %3 = call %dx.types.Handle @dx.op.createHandle(i32 57, i8 2, i32 0, i32 13, i1 false)
  %4 = call i32 @dx.op.loadInput.i32(i32 4, i32 5, i32 0, i8 0, i32 undef)
  %5 = call float @dx.op.loadInput.f32(i32 4, i32 4, i32 0, i8 0, i32 undef), !dx.precise !29
  %6 = call float @dx.op.loadInput.f32(i32 4, i32 4, i32 0, i8 1, i32 undef), !dx.precise !29
  %7 = call float @dx.op.loadInput.f32(i32 4, i32 3, i32 0, i8 0, i32 undef), !dx.precise !29
  %8 = call float @dx.op.loadInput.f32(i32 4, i32 3, i32 0, i8 1, i32 undef), !dx.precise !29
  %9 = call float @dx.op.loadInput.f32(i32 4, i32 3, i32 0, i8 2, i32 undef), !dx.precise !29
  %10 = call float @dx.op.loadInput.f32(i32 4, i32 2, i32 0, i8 0, i32 undef), !dx.precise !29
  %11 = call float @dx.op.loadInput.f32(i32 4, i32 2, i32 0, i8 1, i32 undef), !dx.precise !29
  %12 = call float @dx.op.loadInput.f32(i32 4, i32 2, i32 0, i8 2, i32 undef), !dx.precise !29
  %13 = call float @dx.op.loadInput.f32(i32 4, i32 1, i32 0, i8 0, i32 undef), !dx.precise !29
  %14 = call float @dx.op.loadInput.f32(i32 4, i32 1, i32 0, i8 1, i32 undef), !dx.precise !29
  %15 = call float @dx.op.loadInput.f32(i32 4, i32 1, i32 0, i8 2, i32 undef), !dx.precise !29
  %16 = call float @dx.op.loadInput.f32(i32 4, i32 0, i32 0, i8 0, i32 undef), !dx.precise !29
  %17 = call float @dx.op.loadInput.f32(i32 4, i32 0, i32 0, i8 1, i32 undef), !dx.precise !29
  %18 = icmp ne i32 %4, 0
  %19 = call %dx.types.CBufRet.f32 @dx.op.cbufferLoadLegacy.f32(i32 59, %dx.types.Handle %3, i32 3)
  %20 = extractvalue %dx.types.CBufRet.f32 %19, 3
  %21 = fcmp ugt float %20, 5.000000e-01
  %22 = and i1 %18, %21
  br i1 %22, label %23, label %261
; <label>:23
  %24 = call %dx.types.CBufRet.f32 @dx.op.cbufferLoadLegacy.f32(i32 59, %dx.types.Handle %3, i32 0)
  %25 = extractvalue %dx.types.CBufRet.f32 %24, 0
  %26 = call float @dx.op.unary.f32(i32 26, float %25), !dx.precise !29
  %27 = fptosi float %26 to i32
  %28 = icmp sgt i32 %27, 9
  br i1 %28, label %29, label %93
; <label>:29
  %30 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %10)
  br i1 %30, label %31, label %33
; <label>:31
  %32 = call float @dx.op.binary.f32(i32 35, float %10, float 0.000000e+00), !dx.precise !29
  br label %33
; <label>:33
  %34 = phi float [ %32, %31 ], [ 0.000000e+00, %29 ]
  %35 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %11)
  br i1 %35, label %36, label %38
; <label>:36
  %37 = call float @dx.op.binary.f32(i32 35, float %11, float 0.000000e+00), !dx.precise !29
  br label %38
; <label>:38
  %39 = phi float [ %37, %36 ], [ 0.000000e+00, %33 ]
  %40 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %12)
  br i1 %40, label %41, label %43
; <label>:41
  %42 = call float @dx.op.binary.f32(i32 35, float %12, float 0.000000e+00), !dx.precise !29
  br label %43
; <label>:43
  %44 = phi float [ %42, %41 ], [ 0.000000e+00, %38 ]
  %45 = call float @dx.op.unary.f32(i32 21, float %7), !dx.precise !29
  %46 = call float @dx.op.unary.f32(i32 21, float %8), !dx.precise !29
  %47 = call float @dx.op.unary.f32(i32 21, float %9), !dx.precise !29
  %48 = fmul float %45, 0x3FC70A3D80000000
  %49 = fmul float %46, 0x3FC70A3D80000000
  %50 = fmul float %47, 0x3FC70A3D80000000
  %51 = fadd float %48, 0xBF696F8E80000000
  %52 = fadd float %49, 0xBF696F8E80000000
  %53 = fadd float %50, 0xBF696F8E80000000
  %54 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %51)
  br i1 %54, label %55, label %57
; <label>:55
  %56 = call float @dx.op.binary.f32(i32 35, float %51, float 0.000000e+00), !dx.precise !29
  br label %57
; <label>:57
  %58 = phi float [ %56, %55 ], [ 0.000000e+00, %43 ]
  %59 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %52)
  br i1 %59, label %60, label %62
; <label>:60
  %61 = call float @dx.op.binary.f32(i32 35, float %52, float 0.000000e+00), !dx.precise !29
  br label %62
; <label>:62
  %63 = phi float [ %61, %60 ], [ 0.000000e+00, %57 ]
  %64 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %53)
  br i1 %64, label %65, label %67
; <label>:65
  %66 = call float @dx.op.binary.f32(i32 35, float %53, float 0.000000e+00), !dx.precise !29
  br label %67
; <label>:67
  %68 = phi float [ %66, %65 ], [ 0.000000e+00, %62 ]
  %69 = icmp eq i32 %27, 10
  %70 = select i1 %69, float %34, float %58
  %71 = select i1 %69, float %39, float %63
  %72 = select i1 %69, float %44, float %68
  %73 = fmul float %70, 0x3FE39E7E60000000
  %74 = call float @dx.op.tertiary.f32(i32 46, float 0x3FD5BABF40000000, float %71, float %73), !dx.precise !29
  %75 = call float @dx.op.tertiary.f32(i32 46, float 0x3FA8421D80000000, float %72, float %74), !dx.precise !29
  %76 = fmul float %70, 0x3FB1F83740000000
  %77 = call float @dx.op.tertiary.f32(i32 46, float 0x3FED52C560000000, float %71, float %76), !dx.precise !29
  %78 = call float @dx.op.tertiary.f32(i32 46, float 0x3F8B8CF180000000, float %72, float %77), !dx.precise !29
  %79 = fmul float %70, 0x3F951C4100000000
  %80 = call float @dx.op.tertiary.f32(i32 46, float 0x3FBC0CC3E0000000, float %71, float %79), !dx.precise !29
  %81 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEBD58560000000, float %72, float %80), !dx.precise !29
  %82 = fmul float %75, 1.000000e+02
  %83 = fmul float %78, 1.000000e+02
  %84 = fmul float %81, 1.000000e+02
  %85 = fcmp olt float %16, 4.000000e+00
  %86 = fcmp olt float %17, 4.000000e+00
  %87 = and i1 %85, %86
  %88 = select i1 %69, float 1.000000e+03, float 0.000000e+00
  %89 = select i1 %69, float 0.000000e+00, float 1.000000e+03
  %90 = select i1 %87, float %88, float %82
  %91 = select i1 %87, float 0.000000e+00, float %83
  %92 = select i1 %87, float %89, float %84
  br label %261
; <label>:93
  %94 = call %dx.types.CBufRet.f32 @dx.op.cbufferLoadLegacy.f32(i32 59, %dx.types.Handle %3, i32 2)
  %95 = extractvalue %dx.types.CBufRet.f32 %94, 3
  %96 = call float @dx.op.unary.f32(i32 7, float %95), !dx.precise !29
  %97 = icmp eq i32 %27, 0
  br i1 %97, label %98, label %102
; <label>:98
  %99 = call %dx.types.CBufRet.f32 @dx.op.cbufferLoadLegacy.f32(i32 59, %dx.types.Handle %3, i32 1)
  %100 = extractvalue %dx.types.CBufRet.f32 %99, 0
  %101 = call float @dx.op.binary.f32(i32 35, float %100, float 0.000000e+00), !dx.precise !29
  br label %102
; <label>:102
  %103 = phi float [ %101, %98 ], [ 1.000000e+00, %93 ]
  %104 = fadd float %96, -1.000000e+00
  %105 = call float @dx.op.unary.f32(i32 6, float %104), !dx.precise !29
  %106 = fcmp ogt float %105, 0x3F1A36E2E0000000
  br i1 %106, label %111, label %107
; <label>:107
  %108 = fadd float %103, -1.000000e+00
  %109 = call float @dx.op.unary.f32(i32 6, float %108), !dx.precise !29
  %110 = fcmp ogt float %109, 0x3F1A36E2E0000000
  br i1 %110, label %111, label %202
; <label>:111
  %112 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %10)
  br i1 %112, label %113, label %115
; <label>:113
  %114 = call float @dx.op.binary.f32(i32 35, float %10, float 0.000000e+00), !dx.precise !29
  br label %115
; <label>:115
  %116 = phi float [ %114, %113 ], [ 0.000000e+00, %111 ]
  %117 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %11)
  br i1 %117, label %118, label %120
; <label>:118
  %119 = call float @dx.op.binary.f32(i32 35, float %11, float 0.000000e+00), !dx.precise !29
  br label %120
; <label>:120
  %121 = phi float [ %119, %118 ], [ 0.000000e+00, %115 ]
  %122 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %12)
  br i1 %122, label %123, label %125
; <label>:123
  %124 = call float @dx.op.binary.f32(i32 35, float %12, float 0.000000e+00), !dx.precise !29
  br label %125
; <label>:125
  %126 = phi float [ %124, %123 ], [ 0.000000e+00, %120 ]
  %127 = call float @dx.op.unary.f32(i32 21, float %7), !dx.precise !29
  %128 = call float @dx.op.unary.f32(i32 21, float %8), !dx.precise !29
  %129 = call float @dx.op.unary.f32(i32 21, float %9), !dx.precise !29
  %130 = fmul float %127, 0x3FC70A3D80000000
  %131 = fmul float %128, 0x3FC70A3D80000000
  %132 = fmul float %129, 0x3FC70A3D80000000
  %133 = fadd float %130, 0xBF696F8E80000000
  %134 = fadd float %131, 0xBF696F8E80000000
  %135 = fadd float %132, 0xBF696F8E80000000
  %136 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %133)
  br i1 %136, label %137, label %139
; <label>:137
  %138 = call float @dx.op.binary.f32(i32 35, float %133, float 0.000000e+00), !dx.precise !29
  br label %139
; <label>:139
  %140 = phi float [ %138, %137 ], [ 0.000000e+00, %125 ]
  %141 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %134)
  br i1 %141, label %142, label %144
; <label>:142
  %143 = call float @dx.op.binary.f32(i32 35, float %134, float 0.000000e+00), !dx.precise !29
  br label %144
; <label>:144
  %145 = phi float [ %143, %142 ], [ 0.000000e+00, %139 ]
  %146 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %135)
  br i1 %146, label %147, label %149
; <label>:147
  %148 = call float @dx.op.binary.f32(i32 35, float %135, float 0.000000e+00), !dx.precise !29
  br label %149
; <label>:149
  %150 = phi float [ %148, %147 ], [ 0.000000e+00, %144 ]
  br i1 %106, label %151, label %164
; <label>:151
  %152 = fsub float %140, %116
  %153 = fsub float %145, %121
  %154 = fsub float %150, %126
  %155 = fmul float %96, %152
  %156 = fmul float %96, %153
  %157 = fmul float %96, %154
  %158 = fadd float %116, %155
  %159 = fadd float %121, %156
  %160 = fadd float %126, %157
  %161 = call float @dx.op.binary.f32(i32 35, float %158, float 0.000000e+00), !dx.precise !29
  %162 = call float @dx.op.binary.f32(i32 35, float %159, float 0.000000e+00), !dx.precise !29
  %163 = call float @dx.op.binary.f32(i32 35, float %160, float 0.000000e+00), !dx.precise !29
  br label %164
; <label>:164
  %165 = phi float [ %161, %151 ], [ %140, %149 ]
  %166 = phi float [ %162, %151 ], [ %145, %149 ]
  %167 = phi float [ %163, %151 ], [ %150, %149 ]
  %168 = fmul float %103, %165
  %169 = fmul float %103, %166
  %170 = fmul float %103, %167
  %171 = call float @dx.op.binary.f32(i32 35, float %168, float 0.000000e+00), !dx.precise !29
  %172 = call float @dx.op.binary.f32(i32 35, float %169, float 0.000000e+00), !dx.precise !29
  %173 = call float @dx.op.binary.f32(i32 35, float %170, float 0.000000e+00), !dx.precise !29
  %174 = fadd float %171, 0x3F696F8E80000000
  %175 = fadd float %172, 0x3F696F8E80000000
  %176 = fadd float %173, 0x3F696F8E80000000
  %177 = fadd float %174, 0x3E7AD7F2A0000000
  %178 = fadd float %175, 0x3E7AD7F2A0000000
  %179 = fadd float %176, 0x3E7AD7F2A0000000
  %180 = fdiv float %177, 0x3FC70A3D80000000
  %181 = fdiv float %178, 0x3FC70A3D80000000
  %182 = fdiv float %179, 0x3FC70A3D80000000
  %183 = call float @dx.op.unary.f32(i32 23, float %180), !dx.precise !29
  %184 = call float @dx.op.unary.f32(i32 23, float %181), !dx.precise !29
  %185 = call float @dx.op.unary.f32(i32 23, float %182), !dx.precise !29
  %186 = fdiv float %183, 1.400000e+01
  %187 = fdiv float %184, 1.400000e+01
  %188 = fdiv float %185, 1.400000e+01
  %189 = fadd float %186, 0x3FDAC6B1A0000000
  %190 = fadd float %187, 0x3FDAC6B1A0000000
  %191 = fadd float %188, 0x3FDAC6B1A0000000
  %192 = call float @dx.op.unary.f32(i32 7, float %189), !dx.precise !29
  %193 = call float @dx.op.unary.f32(i32 7, float %190), !dx.precise !29
  %194 = call float @dx.op.unary.f32(i32 7, float %191), !dx.precise !29
  %195 = call float @dx.op.tertiary.f32(i32 46, float %5, float %192, float %6), !dx.precise !29
  %196 = call float @dx.op.tertiary.f32(i32 46, float %5, float %193, float %6), !dx.precise !29
  %197 = call float @dx.op.tertiary.f32(i32 46, float %5, float %194, float %6), !dx.precise !29
  %198 = call %dx.types.ResRet.f32 @dx.op.sampleLevel.f32(i32 62, %dx.types.Handle %1, %dx.types.Handle %2, float %195, float %196, float %197, float undef, i32 0, i32 0, i32 0, float 0.000000e+00)
  %199 = extractvalue %dx.types.ResRet.f32 %198, 0
  %200 = extractvalue %dx.types.ResRet.f32 %198, 1
  %201 = extractvalue %dx.types.ResRet.f32 %198, 2
  br label %202
; <label>:202
  %203 = phi float [ %199, %164 ], [ %13, %107 ]
  %204 = phi float [ %200, %164 ], [ %14, %107 ]
  %205 = phi float [ %201, %164 ], [ %15, %107 ]
  %206 = add i32 %27, -1
  %207 = icmp ult i32 %206, 4
  br i1 %207, label %208, label %261
; <label>:208
  %209 = extractvalue %dx.types.CBufRet.f32 %24, 2
  %210 = call float @dx.op.binary.f32(i32 35, float %209, float 4.000000e+01), !dx.precise !29
  %211 = call float @dx.op.binary.f32(i32 36, float %210, float 1.000000e+03), !dx.precise !29
  %212 = fmul float %203, 0x3FFB47E380000000
  %213 = call float @dx.op.tertiary.f32(i32 46, float 0xBFE3E5B8A0000000, float %204, float %212), !dx.precise !29
  %214 = call float @dx.op.tertiary.f32(i32 46, float 0xBFB5507420000000, float %205, float %213), !dx.precise !29
  %215 = fmul float %203, 0xBFC0AC3E00000000
  %216 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF240BC80000000, float %204, float %215), !dx.precise !29
  %217 = call float @dx.op.tertiary.f32(i32 46, float 0xBF859A5B60000000, float %205, float %216), !dx.precise !29
  %218 = fmul float %203, 0xBF98945600000000
  %219 = call float @dx.op.tertiary.f32(i32 46, float 0xBFC0820E20000000, float %204, float %218), !dx.precise !29
  %220 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF2729320000000, float %205, float %219), !dx.precise !29
  %221 = fdiv float %214, %211
  %222 = fdiv float %217, %211
  %223 = fdiv float %220, %211
  %224 = call float @dx.op.unary.f32(i32 6, float %221), !dx.precise !29
  %225 = fcmp ogt float %224, 0.000000e+00
  br i1 %225, label %226, label %235
; <label>:226
  %227 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %221)
  br i1 %227, label %228, label %235
; <label>:228
  %229 = call float @dx.op.unary.f32(i32 23, float %224), !dx.precise !29
  %230 = fmul float %229, 0x3FDAAAAAA0000000
  %231 = call float @dx.op.unary.f32(i32 21, float %230), !dx.precise !29
  %232 = fcmp olt float %221, 0.000000e+00
  %233 = fsub float -0.000000e+00, %231
  %234 = select i1 %232, float %233, float %231
  br label %235
; <label>:235
  %236 = phi float [ %234, %228 ], [ 0.000000e+00, %226 ], [ 0.000000e+00, %208 ]
  %237 = call float @dx.op.unary.f32(i32 6, float %222), !dx.precise !29
  %238 = fcmp ogt float %237, 0.000000e+00
  br i1 %238, label %239, label %248
; <label>:239
  %240 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %222)
  br i1 %240, label %241, label %248
; <label>:241
  %242 = call float @dx.op.unary.f32(i32 23, float %237), !dx.precise !29
  %243 = fmul float %242, 0x3FDAAAAAA0000000
  %244 = call float @dx.op.unary.f32(i32 21, float %243), !dx.precise !29
  %245 = fcmp olt float %222, 0.000000e+00
  %246 = fsub float -0.000000e+00, %244
  %247 = select i1 %245, float %246, float %244
  br label %248
; <label>:248
  %249 = phi float [ %247, %241 ], [ 0.000000e+00, %239 ], [ 0.000000e+00, %235 ]
  %250 = call float @dx.op.unary.f32(i32 6, float %223), !dx.precise !29
  %251 = fcmp ogt float %250, 0.000000e+00
  br i1 %251, label %252, label %261
; <label>:252
  %253 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %223)
  br i1 %253, label %254, label %261
; <label>:254
  %255 = call float @dx.op.unary.f32(i32 23, float %250), !dx.precise !29
  %256 = fmul float %255, 0x3FDAAAAAA0000000
  %257 = call float @dx.op.unary.f32(i32 21, float %256), !dx.precise !29
  %258 = fcmp olt float %223, 0.000000e+00
  %259 = fsub float -0.000000e+00, %257
  %260 = select i1 %258, float %259, float %257
  br label %261
; <label>:261
  %262 = phi float [ %13, %0 ], [ %90, %67 ], [ %203, %202 ], [ %236, %248 ], [ %236, %252 ], [ %236, %254 ]
  %263 = phi float [ %14, %0 ], [ %91, %67 ], [ %204, %202 ], [ %249, %248 ], [ %249, %252 ], [ %249, %254 ]
  %264 = phi float [ %15, %0 ], [ %92, %67 ], [ %205, %202 ], [ 0.000000e+00, %248 ], [ 0.000000e+00, %252 ], [ %260, %254 ]
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 0, float %262)
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 1, float %263)
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 2, float %264)
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 3, float 1.000000e+00)
  ret void
}
