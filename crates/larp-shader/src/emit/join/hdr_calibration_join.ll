; dxc 1.10(5607-b6a4228f)(1.10.2611.19) | -T ps_6_0 -E main -HV 2021 -O3 -Gis
; src-fnv1a64: 9bc3c5065ba31959
; LarpHdrConfig                     cbuffer      NA          NA     CB0   cb13,space50     1
; b_params                          texture    byte         r/o      T0             t0     1
define void @main() {
  %1 = call %dx.types.Handle @dx.op.createHandle(i32 57, i8 0, i32 0, i32 0, i1 false)
  %2 = call %dx.types.Handle @dx.op.createHandle(i32 57, i8 2, i32 0, i32 13, i1 false)
  %3 = call float @dx.op.loadInput.f32(i32 4, i32 0, i32 0, i8 0, i32 undef), !dx.precise !20
  %4 = call float @dx.op.loadInput.f32(i32 4, i32 0, i32 0, i8 1, i32 undef), !dx.precise !20
  %5 = call float @dx.op.loadInput.f32(i32 4, i32 0, i32 0, i8 2, i32 undef), !dx.precise !20
  %6 = fmul float %3, 0x3FDA649C60000000
  %7 = call float @dx.op.tertiary.f32(i32 46, float 0x3FD6E2A960000000, float %4, float %6), !dx.precise !20
  %8 = call float @dx.op.tertiary.f32(i32 46, float 0x3FC719FEA0000000, float %5, float %7), !dx.precise !20
  %9 = fmul float %3, 0x3FCB37C140000000
  %10 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE6E2A960000000, float %4, float %9), !dx.precise !20
  %11 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB27B3220000000, float %5, float %10), !dx.precise !20
  %12 = fmul float %3, 0x3F93CB7540000000
  %13 = call float @dx.op.tertiary.f32(i32 46, float 0x3FBE838CA0000000, float %4, float %12), !dx.precise !20
  %14 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEE6AC260000000, float %5, float %13), !dx.precise !20
  %15 = fmul float %8, 0x3FF0355F00000000
  %16 = call float @dx.op.tertiary.f32(i32 46, float 0x3F7901E1A0000000, float %11, float %15), !dx.precise !20
  %17 = call float @dx.op.tertiary.f32(i32 46, float 0xBF8EA91DA0000000, float %14, float %16), !dx.precise !20
  %18 = fmul float %8, 0x3F7F882DE0000000
  %19 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEFF0F7C0000000, float %11, float %18), !dx.precise !20
  %20 = call float @dx.op.tertiary.f32(i32 46, float 0xBF749C7740000000, float %14, float %19), !dx.precise !20
  %21 = fmul float %8, 0xBF6746A8C0000000
  %22 = call float @dx.op.tertiary.f32(i32 46, float 0x3F7330BF00000000, float %11, float %21), !dx.precise !20
  %23 = call float @dx.op.tertiary.f32(i32 46, float 0x3FED958FC0000000, float %14, float %22), !dx.precise !20
  %24 = fmul float %17, 0x3FF0CC06A0000000
  %25 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %20, float %24), !dx.precise !20
  %26 = call float @dx.op.tertiary.f32(i32 46, float 0xBF198E1300000000, float %23, float %25), !dx.precise !20
  %27 = fmul float %17, 0xBFDFBCE000000000
  %28 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF5F91720000000, float %20, float %27), !dx.precise !20
  %29 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB9264240000000, float %23, float %28), !dx.precise !20
  %30 = fmul float %17, 0.000000e+00
  %31 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %20, float %30), !dx.precise !20
  %32 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEFB85620000000, float %23, float %31), !dx.precise !20
  %33 = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %1, i32 288, i32 undef)
  %34 = extractvalue %dx.types.ResRet.i32 %33, 0
  %35 = bitcast i32 %34 to float
  %36 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %35)
  %37 = fcmp ogt float %35, 0.000000e+00
  %38 = and i1 %36, %37
  %39 = select i1 %38, float %35, float 0x3FEF652BE0000000
  %40 = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %1, i32 308, i32 undef)
  %41 = extractvalue %dx.types.ResRet.i32 %40, 0
  %42 = bitcast i32 %41 to float
  %43 = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %1, i32 316, i32 undef)
  %44 = extractvalue %dx.types.ResRet.i32 %43, 0
  %45 = icmp ne i32 %44, 0
  %46 = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %1, i32 284, i32 undef)
  %47 = extractvalue %dx.types.ResRet.i32 %46, 0
  %48 = bitcast i32 %47 to float
  %49 = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %1, i32 320, i32 undef)
  %50 = extractvalue %dx.types.ResRet.i32 %49, 0
  %51 = bitcast i32 %50 to float
  %52 = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %1, i32 324, i32 undef)
  %53 = extractvalue %dx.types.ResRet.i32 %52, 0
  %54 = bitcast i32 %53 to float
  %55 = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %1, i32 332, i32 undef)
  %56 = extractvalue %dx.types.ResRet.i32 %55, 0
  %57 = bitcast i32 %56 to float
  %58 = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %1, i32 336, i32 undef)
  %59 = extractvalue %dx.types.ResRet.i32 %58, 0
  %60 = extractvalue %dx.types.ResRet.i32 %58, 1
  %61 = bitcast i32 %59 to float
  %62 = bitcast i32 %60 to float
  %63 = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %1, i32 344, i32 undef)
  %64 = extractvalue %dx.types.ResRet.i32 %63, 0
  %65 = extractvalue %dx.types.ResRet.i32 %63, 1
  %66 = bitcast i32 %64 to float
  %67 = bitcast i32 %65 to float
  %68 = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %1, i32 352, i32 undef)
  %69 = extractvalue %dx.types.ResRet.i32 %68, 0
  %70 = extractvalue %dx.types.ResRet.i32 %68, 1
  %71 = bitcast i32 %69 to float
  %72 = bitcast i32 %70 to float
  %73 = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %1, i32 364, i32 undef)
  %74 = extractvalue %dx.types.ResRet.i32 %73, 0
  %75 = bitcast i32 %74 to float
  %76 = call %dx.types.CBufRet.f32 @dx.op.cbufferLoadLegacy.f32(i32 59, %dx.types.Handle %2, i32 0)
  %77 = extractvalue %dx.types.CBufRet.f32 %76, 0
  %78 = call float @dx.op.unary.f32(i32 26, float %77), !dx.precise !20
  %79 = fptosi float %78 to i32
  %80 = extractvalue %dx.types.CBufRet.f32 %76, 2
  %81 = call float @dx.op.binary.f32(i32 35, float %80, float 4.000000e+01), !dx.precise !20
  %82 = call float @dx.op.binary.f32(i32 36, float %81, float 1.000000e+03), !dx.precise !20
  %83 = fadd float %82, 1.000000e+00
  %84 = extractvalue %dx.types.CBufRet.f32 %76, 1
  %85 = call float @dx.op.binary.f32(i32 35, float %84, float %83), !dx.precise !20
  %86 = call %dx.types.CBufRet.f32 @dx.op.cbufferLoadLegacy.f32(i32 59, %dx.types.Handle %2, i32 1)
  %87 = extractvalue %dx.types.CBufRet.f32 %86, 0
  %88 = call float @dx.op.binary.f32(i32 35, float %87, float 0.000000e+00), !dx.precise !20
  %89 = icmp eq i32 %79, 2
  br i1 %89, label %90, label %1903
; <label>:90
  %91 = fmul float %39, 0xC00A9E6A00000000
  %92 = call float @dx.op.unary.f32(i32 21, float %91), !dx.precise !20
  %93 = fadd float %92, 0x3EB0C6F7A0000000
  %94 = fdiv float %85, %82
  %95 = call float @dx.op.binary.f32(i32 35, float %94, float %93), !dx.precise !20
  %96 = fmul float %39, 0x3FF8E76C80000000
  %97 = extractvalue %dx.types.CBufRet.f32 %86, 3
  %98 = call float @dx.op.binary.f32(i32 35, float %97, float 0x3F1A36E2E0000000), !dx.precise !20
  %99 = fmul float %96, %98
  %100 = extractvalue %dx.types.CBufRet.f32 %86, 1
  %101 = call float @dx.op.binary.f32(i32 35, float %100, float 0x3F1A36E2E0000000), !dx.precise !20
  %102 = extractvalue %dx.types.CBufRet.f32 %86, 2
  %103 = call float @dx.op.binary.f32(i32 35, float %102, float 0.000000e+00), !dx.precise !20
  %104 = call float @dx.op.binary.f32(i32 36, float %103, float 2.000000e+00), !dx.precise !20
  %105 = fmul float %104, 0x3FED70A3E0000000
  %106 = call %dx.types.CBufRet.f32 @dx.op.cbufferLoadLegacy.f32(i32 59, %dx.types.Handle %2, i32 2)
  %107 = extractvalue %dx.types.CBufRet.f32 %106, 2
  %108 = call float @dx.op.binary.f32(i32 35, float %107, float 0.000000e+00), !dx.precise !20
  %109 = call float @dx.op.binary.f32(i32 36, float %108, float 1.500000e+00), !dx.precise !20
  %110 = fdiv float %42, 0x3FEDC28F60000000
  %111 = fmul float %110, 0x3FEBD70A40000000
  %112 = extractvalue %dx.types.CBufRet.f32 %106, 0
  %113 = call float @dx.op.binary.f32(i32 35, float %112, float 0.000000e+00), !dx.precise !20
  %114 = fmul float %111, %113
  %115 = extractvalue %dx.types.CBufRet.f32 %106, 1
  %116 = call float @dx.op.binary.f32(i32 35, float %115, float 0.000000e+00), !dx.precise !20
  %117 = call float @dx.op.binary.f32(i32 36, float %116, float 1.000000e+00), !dx.precise !20
  %118 = call %dx.types.CBufRet.f32 @dx.op.cbufferLoadLegacy.f32(i32 59, %dx.types.Handle %2, i32 5)
  %119 = extractvalue %dx.types.CBufRet.f32 %118, 0
  %120 = fcmp ogt float %119, 0.000000e+00
  br i1 %120, label %121, label %132
; <label>:121
  %122 = call %dx.types.CBufRet.f32 @dx.op.cbufferLoadLegacy.f32(i32 59, %dx.types.Handle %2, i32 4)
  %123 = extractvalue %dx.types.CBufRet.f32 %122, 0
  %124 = extractvalue %dx.types.CBufRet.f32 %122, 1
  %125 = extractvalue %dx.types.CBufRet.f32 %122, 2
  %126 = extractvalue %dx.types.CBufRet.f32 %122, 3
  %127 = extractvalue %dx.types.CBufRet.f32 %118, 1
  %128 = extractvalue %dx.types.CBufRet.f32 %118, 2
  %129 = extractvalue %dx.types.CBufRet.f32 %118, 3
  %130 = call %dx.types.CBufRet.f32 @dx.op.cbufferLoadLegacy.f32(i32 59, %dx.types.Handle %2, i32 6)
  %131 = extractvalue %dx.types.CBufRet.f32 %130, 2
  br label %132
; <label>:132
  %133 = phi float [ %123, %121 ], [ 0x3FE461F5E0000000, %90 ]
  %134 = phi float [ %126, %121 ], [ 0x3FD0D01480000000, %90 ]
  %135 = phi float [ %128, %121 ], [ 0.000000e+00, %90 ]
  %136 = phi float [ %124, %121 ], [ 0x3FC282CE80000000, %90 ]
  %137 = phi float [ %119, %121 ], [ 0x3FE5B22900000000, %90 ]
  %138 = phi float [ %129, %121 ], [ 0x3F9CBF1680000000, %90 ]
  %139 = phi float [ %125, %121 ], [ 0x3FC59DE440000000, %90 ]
  %140 = phi float [ %127, %121 ], [ 0x3FAE5CCB60000000, %90 ]
  %141 = phi float [ %131, %121 ], [ 0x3FF0F9CB80000000, %90 ]
  %142 = fmul float %26, 0x3FF7391880000000
  %143 = call float @dx.op.tertiary.f32(i32 46, float 0xBFCE45FC00000000, float %29, float %142), !dx.precise !20
  %144 = call float @dx.op.tertiary.f32(i32 46, float 0xBFCB82C780000000, float %32, float %143), !dx.precise !20
  %145 = fmul float %26, 0xBFB3990600000000
  %146 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF2D1D640000000, float %29, float %145), !dx.precise !20
  %147 = call float @dx.op.tertiary.f32(i32 46, float 0xBFB9845C60000000, float %32, float %146), !dx.precise !20
  %148 = fmul float %26, 0x3F81080E80000000
  %149 = call float @dx.op.tertiary.f32(i32 46, float 0xBF78B57B80000000, float %29, float %148), !dx.precise !20
  %150 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEFED4AC0000000, float %32, float %149), !dx.precise !20
  %151 = fdiv float %88, 0x3FC70A3D80000000
  %152 = fdiv float %92, %95
  %153 = fsub float %101, %99
  %154 = fadd float %105, -1.000000e+00
  %155 = fmul float %99, %154
  %156 = fcmp ogt float %109, 0.000000e+00
  br i1 %156, label %157, label %162
; <label>:157
  %158 = call float @dx.op.unary.f32(i32 23, float %109), !dx.precise !20
  %159 = fmul float %158, 2.000000e+00
  %160 = fsub float 3.000000e+00, %159
  %161 = fmul float %160, 0x3FF3C37740000000
  br label %162
; <label>:162
  %163 = phi float [ %161, %157 ], [ 1.000000e+00, %132 ]
  %164 = fdiv float 1.000000e+00, %163
  %165 = fdiv float %95, %92
  %166 = fmul float %99, 0x40204906E0000000
  %167 = fcmp une float %153, 0.000000e+00
  %168 = fmul float %153, 0x40193271A0000000
  %169 = fadd float %166, %168
  %170 = select i1 %167, float %169, float %166
  %171 = fadd float %165, -1.000000e+00
  %172 = call float @dx.op.unary.f32(i32 21, float %170), !dx.precise !20
  %173 = fadd float %172, -1.000000e+00
  %174 = call float @dx.op.binary.f32(i32 36, float %173, float %171), !dx.precise !20
  %175 = fdiv float 1.000000e+00, %174
  %176 = fmul float %173, %175
  %177 = call float @dx.op.unary.f32(i32 23, float %176), !dx.precise !20
  %178 = fmul float %177, 0x3FD73C5A00000000
  %179 = fadd float %178, 0x3FDE8C0900000000
  %180 = call float @dx.op.binary.f32(i32 35, float %179, float -8.500000e+00), !dx.precise !20
  %181 = call float @dx.op.binary.f32(i32 36, float %180, float 8.500000e+00), !dx.precise !20
  %182 = fmul float %181, %181
  %183 = fmul float %182, 0x3FA2B0B100000000
  %184 = fadd float %183, 0x3FD97C9BC0000000
  %185 = fmul float %182, %184
  %186 = fadd float %185, 0x3FF20DE0A0000000
  %187 = fmul float %181, %186
  %188 = fmul float %182, 0x3F8158C5A0000000
  %189 = fadd float %188, 0x3FD0C36120000000
  %190 = fmul float %182, %189
  %191 = fadd float %190, 1.000000e+00
  %192 = fdiv float %187, %191
  %193 = fmul float %192, -2.000000e+00
  %194 = fmul float %193, 0x3FF7154760000000
  %195 = call float @dx.op.unary.f32(i32 21, float %194), !dx.precise !20
  %196 = fadd float %195, 1.000000e+00
  %197 = fdiv float 1.000000e+00, %196
  %198 = fadd float %178, 0xBFDE8C0900000000
  %199 = call float @dx.op.binary.f32(i32 35, float %198, float -8.500000e+00), !dx.precise !20
  %200 = call float @dx.op.binary.f32(i32 36, float %199, float 8.500000e+00), !dx.precise !20
  %201 = fmul float %200, %200
  %202 = fmul float %201, 0x3FA2B0B100000000
  %203 = fadd float %202, 0x3FD97C9BC0000000
  %204 = fmul float %201, %203
  %205 = fadd float %204, 0x3FF20DE0A0000000
  %206 = fmul float %200, %205
  %207 = fmul float %201, 0x3F8158C5A0000000
  %208 = fadd float %207, 0x3FD0C36120000000
  %209 = fmul float %201, %208
  %210 = fadd float %209, 1.000000e+00
  %211 = fdiv float %206, %210
  %212 = fmul float %211, -2.000000e+00
  %213 = fmul float %212, 0x3FF7154760000000
  %214 = call float @dx.op.unary.f32(i32 21, float %213), !dx.precise !20
  %215 = fadd float %214, 1.000000e+00
  %216 = fdiv float 1.000000e+00, %215
  %217 = fsub float -0.000000e+00, %179
  %218 = call float @dx.op.binary.f32(i32 35, float %217, float -8.500000e+00), !dx.precise !20
  %219 = call float @dx.op.binary.f32(i32 36, float %218, float 8.500000e+00), !dx.precise !20
  %220 = fmul float %219, %219
  %221 = fmul float %220, 0x3FA2B0B100000000
  %222 = fadd float %221, 0x3FD97C9BC0000000
  %223 = fmul float %220, %222
  %224 = fadd float %223, 0x3FF20DE0A0000000
  %225 = fmul float %219, %224
  %226 = fmul float %220, 0x3F8158C5A0000000
  %227 = fadd float %226, 0x3FD0C36120000000
  %228 = fmul float %220, %227
  %229 = fadd float %228, 1.000000e+00
  %230 = fdiv float %225, %229
  %231 = fmul float %230, -2.000000e+00
  %232 = fmul float %231, 0x3FF7154760000000
  %233 = call float @dx.op.unary.f32(i32 21, float %232), !dx.precise !20
  %234 = fadd float %233, 1.000000e+00
  %235 = fdiv float 1.000000e+00, %234
  %236 = fsub float -0.000000e+00, %198
  %237 = call float @dx.op.binary.f32(i32 35, float %236, float -8.500000e+00), !dx.precise !20
  %238 = call float @dx.op.binary.f32(i32 36, float %237, float 8.500000e+00), !dx.precise !20
  %239 = fmul float %238, %238
  %240 = fmul float %239, 0x3FA2B0B100000000
  %241 = fadd float %240, 0x3FD97C9BC0000000
  %242 = fmul float %239, %241
  %243 = fadd float %242, 0x3FF20DE0A0000000
  %244 = fmul float %238, %243
  %245 = fmul float %239, 0x3F8158C5A0000000
  %246 = fadd float %245, 0x3FD0C36120000000
  %247 = fmul float %239, %246
  %248 = fadd float %247, 1.000000e+00
  %249 = fdiv float %244, %248
  %250 = fmul float %249, -2.000000e+00
  %251 = fmul float %250, 0x3FF7154760000000
  %252 = call float @dx.op.unary.f32(i32 21, float %251), !dx.precise !20
  %253 = fadd float %252, 1.000000e+00
  %254 = fdiv float 1.000000e+00, %253
  %255 = fmul float %173, %197
  %256 = fmul float %174, %216
  %257 = fsub float %255, %256
  %258 = fdiv float 1.000000e+00, %257
  %259 = fsub float %173, %171
  %260 = fmul float %259, %258
  %261 = fcmp oge float %173, %171
  %262 = fmul float %171, %254
  %263 = fsub float %171, %256
  %264 = select i1 %261, float %262, float %263
  %265 = fmul float %173, %235
  %266 = fsub float %264, %265
  %267 = fmul float %258, %266
  %268 = fmul float %137, %141
  %269 = fmul float %138, %140
  %270 = fsub float %268, %269
  %271 = fmul float %134, %141
  %272 = fmul float %135, %140
  %273 = fsub float %271, %272
  %274 = fsub float -0.000000e+00, %273
  %275 = fmul float %134, %138
  %276 = fmul float %135, %137
  %277 = fsub float %275, %276
  %278 = fmul float %136, %141
  %279 = fmul float %138, %139
  %280 = fsub float %278, %279
  %281 = fmul float %133, %141
  %282 = fmul float %135, %139
  %283 = fsub float %281, %282
  %284 = fmul float %133, %138
  %285 = fmul float %135, %136
  %286 = fsub float %284, %285
  %287 = fmul float %136, %140
  %288 = fmul float %137, %139
  %289 = fsub float %287, %288
  %290 = fmul float %133, %140
  %291 = fmul float %134, %139
  %292 = fsub float %290, %291
  %293 = fmul float %133, %137
  %294 = fmul float %134, %136
  %295 = fsub float %293, %294
  %296 = fmul float %133, %270
  %297 = fmul float %136, %274
  %298 = fadd float %296, %297
  %299 = fmul float %139, %277
  %300 = fadd float %299, %298
  %301 = fcmp une float %300, 0.000000e+00
  %302 = fdiv float 1.000000e+00, %300
  %303 = select i1 %301, float %302, float 0.000000e+00
  %304 = fmul float %270, %303
  %305 = fmul float %280, %303
  %306 = fsub float -0.000000e+00, %305
  %307 = fmul float %289, %303
  %308 = fmul float %303, %274
  %309 = fmul float %283, %303
  %310 = fmul float %292, %303
  %311 = fsub float -0.000000e+00, %310
  %312 = fmul float %277, %303
  %313 = fmul float %286, %303
  %314 = fsub float -0.000000e+00, %313
  %315 = fmul float %295, %303
  %316 = fmul float %304, 0x3FFD107080000000
  %317 = call float @dx.op.tertiary.f32(i32 46, float %306, float 0x3FD831E7A0000000, float %316), !dx.precise !20
  %318 = call float @dx.op.tertiary.f32(i32 46, float %307, float 0xBF8FA651A0000000, float %317), !dx.precise !20
  %319 = fmul float %304, 0xBFF0725F80000000
  %320 = call float @dx.op.tertiary.f32(i32 46, float %306, float 0x3FE436CF80000000, float %319), !dx.precise !20
  %321 = call float @dx.op.tertiary.f32(i32 46, float %307, float 0xBFA1C24860000000, float %320), !dx.precise !20
  %322 = fmul float %304, 0x3FC4B80320000000
  %323 = call float @dx.op.tertiary.f32(i32 46, float %306, float 0xBF83F0CF20000000, float %322), !dx.precise !20
  %324 = call float @dx.op.tertiary.f32(i32 46, float %307, float 0x3FF23A26A0000000, float %323), !dx.precise !20
  %325 = fmul float %308, 0x3FFD107080000000
  %326 = call float @dx.op.tertiary.f32(i32 46, float %309, float 0x3FD831E7A0000000, float %325), !dx.precise !20
  %327 = call float @dx.op.tertiary.f32(i32 46, float %311, float 0xBF8FA651A0000000, float %326), !dx.precise !20
  %328 = fmul float %308, 0xBFF0725F80000000
  %329 = call float @dx.op.tertiary.f32(i32 46, float %309, float 0x3FE436CF80000000, float %328), !dx.precise !20
  %330 = call float @dx.op.tertiary.f32(i32 46, float %311, float 0xBFA1C24860000000, float %329), !dx.precise !20
  %331 = fmul float %308, 0x3FC4B80320000000
  %332 = call float @dx.op.tertiary.f32(i32 46, float %309, float 0xBF83F0CF20000000, float %331), !dx.precise !20
  %333 = call float @dx.op.tertiary.f32(i32 46, float %311, float 0x3FF23A26A0000000, float %332), !dx.precise !20
  %334 = fmul float %312, 0x3FFD107080000000
  %335 = call float @dx.op.tertiary.f32(i32 46, float %314, float 0x3FD831E7A0000000, float %334), !dx.precise !20
  %336 = call float @dx.op.tertiary.f32(i32 46, float %315, float 0xBF8FA651A0000000, float %335), !dx.precise !20
  %337 = fmul float %312, 0xBFF0725F80000000
  %338 = call float @dx.op.tertiary.f32(i32 46, float %314, float 0x3FE436CF80000000, float %337), !dx.precise !20
  %339 = call float @dx.op.tertiary.f32(i32 46, float %315, float 0xBFA1C24860000000, float %338), !dx.precise !20
  %340 = fmul float %312, 0x3FC4B80320000000
  %341 = call float @dx.op.tertiary.f32(i32 46, float %314, float 0xBF83F0CF20000000, float %340), !dx.precise !20
  %342 = call float @dx.op.tertiary.f32(i32 46, float %315, float 0x3FF23A26A0000000, float %341), !dx.precise !20
  %343 = fmul float %144, %151
  %344 = fmul float %147, %151
  %345 = fmul float %150, %151
  %346 = fmul float %343, 0x3FDC9B5380000000
  %347 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE0114A40000000, float %344, float %346), !dx.precise !20
  %348 = call float @dx.op.tertiary.f32(i32 46, float 0x3FAA10BB40000000, float %345, float %347), !dx.precise !20
  %349 = fmul float %343, 0x3FC402A1C0000000
  %350 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE88F62A0000000, float %344, float %349), !dx.precise !20
  %351 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB37FA500000000, float %345, float %350), !dx.precise !20
  %352 = fmul float %343, 0x3F78FB7540000000
  %353 = call float @dx.op.tertiary.f32(i32 46, float 0x3FA0113EC0000000, float %344, float %352), !dx.precise !20
  %354 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEECCF580000000, float %345, float %353), !dx.precise !20
  %355 = call float @dx.op.binary.f32(i32 36, float %351, float %354), !dx.precise !20
  %356 = call float @dx.op.binary.f32(i32 36, float %348, float %355), !dx.precise !20
  %357 = fcmp olt float %356, 0.000000e+00
  br i1 %357, label %358, label %371, !dx.controlflow.hints !21
; <label>:358
  %359 = call float @dx.op.dot3.f32(i32 55, float 0x3FDC457920000000, float 0x3FE17FFCE0000000, float 0x3F875198A0000000, float %348, float %351, float %354), !dx.precise !20
  %360 = fcmp ogt float %359, 0.000000e+00
  br i1 %360, label %361, label %371
; <label>:361
  %362 = fsub float %348, %356
  %363 = fsub float %351, %356
  %364 = fsub float %354, %356
  %365 = fsub float %359, %356
  %366 = call float @dx.op.binary.f32(i32 35, float %365, float 0x3810000000000000), !dx.precise !20
  %367 = fdiv float %359, %366
  %368 = fmul float %362, %367
  %369 = fmul float %363, %367
  %370 = fmul float %364, %367
  br label %371
; <label>:371
  %372 = phi float [ %348, %162 ], [ %368, %361 ], [ 0.000000e+00, %358 ]
  %373 = phi float [ %351, %162 ], [ %369, %361 ], [ 0.000000e+00, %358 ]
  %374 = phi float [ %354, %162 ], [ %370, %361 ], [ 0.000000e+00, %358 ]
  %375 = fcmp oeq float %372, 0.000000e+00
  %376 = fcmp oeq float %373, 0.000000e+00
  %377 = fcmp oeq float %374, 0.000000e+00
  %378 = and i1 %375, %376
  %379 = and i1 %378, %377
  br i1 %379, label %1696, label %380
; <label>:380
  %381 = fcmp ogt float %372, 0.000000e+00
  %382 = fcmp ogt float %373, 0.000000e+00
  %383 = fcmp ogt float %374, 0.000000e+00
  %384 = select i1 %381, float %372, float 1.000000e+00
  %385 = select i1 %382, float %373, float 1.000000e+00
  %386 = select i1 %383, float %374, float 1.000000e+00
  %387 = call float @dx.op.unary.f32(i32 23, float %384), !dx.precise !20
  %388 = call float @dx.op.unary.f32(i32 23, float %385), !dx.precise !20
  %389 = call float @dx.op.unary.f32(i32 23, float %386), !dx.precise !20
  %390 = fmul float %99, %387
  %391 = fmul float %99, %388
  %392 = fmul float %99, %389
  br i1 %167, label %393, label %399
; <label>:393
  %394 = fcmp ogt float %387, 0.000000e+00
  %395 = fcmp ogt float %388, 0.000000e+00
  %396 = fcmp ogt float %389, 0.000000e+00
  %397 = or i1 %394, %395
  %398 = or i1 %397, %396
  br i1 %398, label %407, label %399
; <label>:399
  %400 = fcmp une float %155, 0.000000e+00
  br i1 %400, label %401, label %564
; <label>:401
  %402 = fcmp olt float %387, 0.000000e+00
  %403 = fcmp olt float %388, 0.000000e+00
  %404 = fcmp olt float %389, 0.000000e+00
  %405 = or i1 %402, %403
  %406 = or i1 %405, %404
  br i1 %406, label %407, label %564, !dx.controlflow.hints !22
; <label>:407
  %408 = call float @dx.op.unary.f32(i32 6, float %387), !dx.precise !20
  %409 = call float @dx.op.unary.f32(i32 6, float %388), !dx.precise !20
  %410 = call float @dx.op.unary.f32(i32 6, float %389), !dx.precise !20
  %411 = fcmp ogt float %408, 0.000000e+00
  %412 = fcmp ogt float %409, 0.000000e+00
  %413 = fcmp ogt float %410, 0.000000e+00
  %414 = select i1 %411, float %408, float 1.000000e+00
  %415 = select i1 %412, float %409, float 1.000000e+00
  %416 = select i1 %413, float %410, float 1.000000e+00
  %417 = fmul float %414, 0x3FE1455720000000
  %418 = fmul float %415, 0x3FE1455720000000
  %419 = fmul float %416, 0x3FE1455720000000
  %420 = call float @dx.op.unary.f32(i32 23, float %417), !dx.precise !20
  %421 = call float @dx.op.unary.f32(i32 23, float %418), !dx.precise !20
  %422 = call float @dx.op.unary.f32(i32 23, float %419), !dx.precise !20
  %423 = fmul float %420, 0x3FE8212280000000
  %424 = fmul float %421, 0x3FE8212280000000
  %425 = fmul float %422, 0x3FE8212280000000
  %426 = fadd float %423, 0x3FCD6A6760000000
  %427 = fadd float %424, 0x3FCD6A6760000000
  %428 = fadd float %425, 0x3FCD6A6760000000
  %429 = call float @dx.op.binary.f32(i32 35, float %426, float -8.500000e+00), !dx.precise !20
  %430 = call float @dx.op.binary.f32(i32 35, float %427, float -8.500000e+00), !dx.precise !20
  %431 = call float @dx.op.binary.f32(i32 35, float %428, float -8.500000e+00), !dx.precise !20
  %432 = call float @dx.op.binary.f32(i32 36, float %429, float 8.500000e+00), !dx.precise !20
  %433 = call float @dx.op.binary.f32(i32 36, float %430, float 8.500000e+00), !dx.precise !20
  %434 = call float @dx.op.binary.f32(i32 36, float %431, float 8.500000e+00), !dx.precise !20
  %435 = fmul float %432, %432
  %436 = fmul float %433, %433
  %437 = fmul float %434, %434
  %438 = fmul float %435, 0x3FA2B0B100000000
  %439 = fmul float %436, 0x3FA2B0B100000000
  %440 = fmul float %437, 0x3FA2B0B100000000
  %441 = fadd float %438, 0x3FD97C9BC0000000
  %442 = fadd float %439, 0x3FD97C9BC0000000
  %443 = fadd float %440, 0x3FD97C9BC0000000
  %444 = fmul float %435, %441
  %445 = fmul float %436, %442
  %446 = fmul float %437, %443
  %447 = fadd float %444, 0x3FF20DE0A0000000
  %448 = fadd float %445, 0x3FF20DE0A0000000
  %449 = fadd float %446, 0x3FF20DE0A0000000
  %450 = fmul float %432, %447
  %451 = fmul float %433, %448
  %452 = fmul float %434, %449
  %453 = fmul float %435, 0x3F8158C5A0000000
  %454 = fmul float %436, 0x3F8158C5A0000000
  %455 = fmul float %437, 0x3F8158C5A0000000
  %456 = fadd float %453, 0x3FD0C36120000000
  %457 = fadd float %454, 0x3FD0C36120000000
  %458 = fadd float %455, 0x3FD0C36120000000
  %459 = fmul float %435, %456
  %460 = fmul float %436, %457
  %461 = fmul float %437, %458
  %462 = fadd float %459, 1.000000e+00
  %463 = fadd float %460, 1.000000e+00
  %464 = fadd float %461, 1.000000e+00
  %465 = fdiv float %450, %462
  %466 = fdiv float %451, %463
  %467 = fdiv float %452, %464
  %468 = fmul float %465, -2.000000e+00
  %469 = fmul float %466, -2.000000e+00
  %470 = fmul float %467, -2.000000e+00
  %471 = fmul float %468, 0x3FF7154760000000
  %472 = fmul float %469, 0x3FF7154760000000
  %473 = fmul float %470, 0x3FF7154760000000
  %474 = call float @dx.op.unary.f32(i32 21, float %471), !dx.precise !20
  %475 = call float @dx.op.unary.f32(i32 21, float %472), !dx.precise !20
  %476 = call float @dx.op.unary.f32(i32 21, float %473), !dx.precise !20
  %477 = fadd float %474, 1.000000e+00
  %478 = fadd float %475, 1.000000e+00
  %479 = fadd float %476, 1.000000e+00
  %480 = fdiv float 1.000000e+00, %477
  %481 = fdiv float 1.000000e+00, %478
  %482 = fdiv float 1.000000e+00, %479
  %483 = fmul float %414, %480
  %484 = fmul float %415, %481
  %485 = fmul float %416, %482
  %486 = fadd float %423, 0xBFCD6A6760000000
  %487 = fadd float %424, 0xBFCD6A6760000000
  %488 = fadd float %425, 0xBFCD6A6760000000
  %489 = call float @dx.op.binary.f32(i32 35, float %486, float -8.500000e+00), !dx.precise !20
  %490 = call float @dx.op.binary.f32(i32 35, float %487, float -8.500000e+00), !dx.precise !20
  %491 = call float @dx.op.binary.f32(i32 35, float %488, float -8.500000e+00), !dx.precise !20
  %492 = call float @dx.op.binary.f32(i32 36, float %489, float 8.500000e+00), !dx.precise !20
  %493 = call float @dx.op.binary.f32(i32 36, float %490, float 8.500000e+00), !dx.precise !20
  %494 = call float @dx.op.binary.f32(i32 36, float %491, float 8.500000e+00), !dx.precise !20
  %495 = fmul float %492, %492
  %496 = fmul float %493, %493
  %497 = fmul float %494, %494
  %498 = fmul float %495, 0x3FA2B0B100000000
  %499 = fmul float %496, 0x3FA2B0B100000000
  %500 = fmul float %497, 0x3FA2B0B100000000
  %501 = fadd float %498, 0x3FD97C9BC0000000
  %502 = fadd float %499, 0x3FD97C9BC0000000
  %503 = fadd float %500, 0x3FD97C9BC0000000
  %504 = fmul float %495, %501
  %505 = fmul float %496, %502
  %506 = fmul float %497, %503
  %507 = fadd float %504, 0x3FF20DE0A0000000
  %508 = fadd float %505, 0x3FF20DE0A0000000
  %509 = fadd float %506, 0x3FF20DE0A0000000
  %510 = fmul float %492, %507
  %511 = fmul float %493, %508
  %512 = fmul float %494, %509
  %513 = fmul float %495, 0x3F8158C5A0000000
  %514 = fmul float %496, 0x3F8158C5A0000000
  %515 = fmul float %497, 0x3F8158C5A0000000
  %516 = fadd float %513, 0x3FD0C36120000000
  %517 = fadd float %514, 0x3FD0C36120000000
  %518 = fadd float %515, 0x3FD0C36120000000
  %519 = fmul float %495, %516
  %520 = fmul float %496, %517
  %521 = fmul float %497, %518
  %522 = fadd float %519, 1.000000e+00
  %523 = fadd float %520, 1.000000e+00
  %524 = fadd float %521, 1.000000e+00
  %525 = fdiv float %510, %522
  %526 = fdiv float %511, %523
  %527 = fdiv float %512, %524
  %528 = fmul float %525, -2.000000e+00
  %529 = fmul float %526, -2.000000e+00
  %530 = fmul float %527, -2.000000e+00
  %531 = fmul float %528, 0x3FF7154760000000
  %532 = fmul float %529, 0x3FF7154760000000
  %533 = fmul float %530, 0x3FF7154760000000
  %534 = call float @dx.op.unary.f32(i32 21, float %531), !dx.precise !20
  %535 = call float @dx.op.unary.f32(i32 21, float %532), !dx.precise !20
  %536 = call float @dx.op.unary.f32(i32 21, float %533), !dx.precise !20
  %537 = fadd float %534, 1.000000e+00
  %538 = fadd float %535, 1.000000e+00
  %539 = fadd float %536, 1.000000e+00
  %540 = fdiv float 1.000000e+00, %537
  %541 = fdiv float 1.000000e+00, %538
  %542 = fdiv float 1.000000e+00, %539
  %543 = fmul float %540, 0x3FFDA532E0000000
  %544 = fmul float %541, 0x3FFDA532E0000000
  %545 = fmul float %542, 0x3FFDA532E0000000
  %546 = fsub float %483, %543
  %547 = fsub float %484, %544
  %548 = fsub float %485, %545
  %549 = select i1 %411, float %546, float 0.000000e+00
  %550 = select i1 %412, float %547, float 0.000000e+00
  %551 = select i1 %413, float %548, float 0.000000e+00
  %552 = fcmp oge float %387, 0.000000e+00
  %553 = fcmp oge float %388, 0.000000e+00
  %554 = fcmp oge float %389, 0.000000e+00
  %555 = select i1 %552, float %153, float %155
  %556 = select i1 %553, float %153, float %155
  %557 = select i1 %554, float %153, float %155
  %558 = fmul float %555, %549
  %559 = fmul float %556, %550
  %560 = fmul float %557, %551
  %561 = fadd float %390, %558
  %562 = fadd float %391, %559
  %563 = fadd float %392, %560
  br label %564
; <label>:564
  %565 = phi float [ %561, %407 ], [ %390, %401 ], [ %390, %399 ]
  %566 = phi float [ %562, %407 ], [ %391, %401 ], [ %391, %399 ]
  %567 = phi float [ %563, %407 ], [ %392, %401 ], [ %392, %399 ]
  br i1 %156, label %568, label %722
; <label>:568
  %569 = fcmp olt float %387, 0.000000e+00
  %570 = fcmp olt float %388, 0.000000e+00
  %571 = fcmp olt float %389, 0.000000e+00
  %572 = or i1 %569, %570
  %573 = or i1 %572, %571
  br i1 %573, label %574, label %722, !dx.controlflow.hints !23
; <label>:574
  %575 = fsub float -0.000000e+00, %387
  %576 = fsub float -0.000000e+00, %388
  %577 = fsub float -0.000000e+00, %389
  %578 = fcmp olt float %387, -0.000000e+00
  %579 = fcmp olt float %388, -0.000000e+00
  %580 = fcmp olt float %389, -0.000000e+00
  %581 = select i1 %578, float %575, float 1.000000e+00
  %582 = select i1 %579, float %576, float 1.000000e+00
  %583 = select i1 %580, float %577, float 1.000000e+00
  %584 = fmul float %164, %581
  %585 = fmul float %164, %582
  %586 = fmul float %164, %583
  %587 = call float @dx.op.unary.f32(i32 23, float %584), !dx.precise !20
  %588 = call float @dx.op.unary.f32(i32 23, float %585), !dx.precise !20
  %589 = call float @dx.op.unary.f32(i32 23, float %586), !dx.precise !20
  %590 = fmul float %587, 0x3FE8212280000000
  %591 = fmul float %588, 0x3FE8212280000000
  %592 = fmul float %589, 0x3FE8212280000000
  %593 = fadd float %590, 0x3FCD6A6760000000
  %594 = fadd float %591, 0x3FCD6A6760000000
  %595 = fadd float %592, 0x3FCD6A6760000000
  %596 = call float @dx.op.binary.f32(i32 35, float %593, float -8.500000e+00), !dx.precise !20
  %597 = call float @dx.op.binary.f32(i32 35, float %594, float -8.500000e+00), !dx.precise !20
  %598 = call float @dx.op.binary.f32(i32 35, float %595, float -8.500000e+00), !dx.precise !20
  %599 = call float @dx.op.binary.f32(i32 36, float %596, float 8.500000e+00), !dx.precise !20
  %600 = call float @dx.op.binary.f32(i32 36, float %597, float 8.500000e+00), !dx.precise !20
  %601 = call float @dx.op.binary.f32(i32 36, float %598, float 8.500000e+00), !dx.precise !20
  %602 = fmul float %599, %599
  %603 = fmul float %600, %600
  %604 = fmul float %601, %601
  %605 = fmul float %602, 0x3FA2B0B100000000
  %606 = fmul float %603, 0x3FA2B0B100000000
  %607 = fmul float %604, 0x3FA2B0B100000000
  %608 = fadd float %605, 0x3FD97C9BC0000000
  %609 = fadd float %606, 0x3FD97C9BC0000000
  %610 = fadd float %607, 0x3FD97C9BC0000000
  %611 = fmul float %602, %608
  %612 = fmul float %603, %609
  %613 = fmul float %604, %610
  %614 = fadd float %611, 0x3FF20DE0A0000000
  %615 = fadd float %612, 0x3FF20DE0A0000000
  %616 = fadd float %613, 0x3FF20DE0A0000000
  %617 = fmul float %599, %614
  %618 = fmul float %600, %615
  %619 = fmul float %601, %616
  %620 = fmul float %602, 0x3F8158C5A0000000
  %621 = fmul float %603, 0x3F8158C5A0000000
  %622 = fmul float %604, 0x3F8158C5A0000000
  %623 = fadd float %620, 0x3FD0C36120000000
  %624 = fadd float %621, 0x3FD0C36120000000
  %625 = fadd float %622, 0x3FD0C36120000000
  %626 = fmul float %602, %623
  %627 = fmul float %603, %624
  %628 = fmul float %604, %625
  %629 = fadd float %626, 1.000000e+00
  %630 = fadd float %627, 1.000000e+00
  %631 = fadd float %628, 1.000000e+00
  %632 = fdiv float %617, %629
  %633 = fdiv float %618, %630
  %634 = fdiv float %619, %631
  %635 = fmul float %632, -2.000000e+00
  %636 = fmul float %633, -2.000000e+00
  %637 = fmul float %634, -2.000000e+00
  %638 = fmul float %635, 0x3FF7154760000000
  %639 = fmul float %636, 0x3FF7154760000000
  %640 = fmul float %637, 0x3FF7154760000000
  %641 = call float @dx.op.unary.f32(i32 21, float %638), !dx.precise !20
  %642 = call float @dx.op.unary.f32(i32 21, float %639), !dx.precise !20
  %643 = call float @dx.op.unary.f32(i32 21, float %640), !dx.precise !20
  %644 = fadd float %641, 1.000000e+00
  %645 = fadd float %642, 1.000000e+00
  %646 = fadd float %643, 1.000000e+00
  %647 = fdiv float 1.000000e+00, %644
  %648 = fdiv float 1.000000e+00, %645
  %649 = fdiv float 1.000000e+00, %646
  %650 = fmul float %581, %647
  %651 = fmul float %582, %648
  %652 = fmul float %583, %649
  %653 = fadd float %590, 0xBFCD6A6760000000
  %654 = fadd float %591, 0xBFCD6A6760000000
  %655 = fadd float %592, 0xBFCD6A6760000000
  %656 = call float @dx.op.binary.f32(i32 35, float %653, float -8.500000e+00), !dx.precise !20
  %657 = call float @dx.op.binary.f32(i32 35, float %654, float -8.500000e+00), !dx.precise !20
  %658 = call float @dx.op.binary.f32(i32 35, float %655, float -8.500000e+00), !dx.precise !20
  %659 = call float @dx.op.binary.f32(i32 36, float %656, float 8.500000e+00), !dx.precise !20
  %660 = call float @dx.op.binary.f32(i32 36, float %657, float 8.500000e+00), !dx.precise !20
  %661 = call float @dx.op.binary.f32(i32 36, float %658, float 8.500000e+00), !dx.precise !20
  %662 = fmul float %659, %659
  %663 = fmul float %660, %660
  %664 = fmul float %661, %661
  %665 = fmul float %662, 0x3FA2B0B100000000
  %666 = fmul float %663, 0x3FA2B0B100000000
  %667 = fmul float %664, 0x3FA2B0B100000000
  %668 = fadd float %665, 0x3FD97C9BC0000000
  %669 = fadd float %666, 0x3FD97C9BC0000000
  %670 = fadd float %667, 0x3FD97C9BC0000000
  %671 = fmul float %662, %668
  %672 = fmul float %663, %669
  %673 = fmul float %664, %670
  %674 = fadd float %671, 0x3FF20DE0A0000000
  %675 = fadd float %672, 0x3FF20DE0A0000000
  %676 = fadd float %673, 0x3FF20DE0A0000000
  %677 = fmul float %659, %674
  %678 = fmul float %660, %675
  %679 = fmul float %661, %676
  %680 = fmul float %662, 0x3F8158C5A0000000
  %681 = fmul float %663, 0x3F8158C5A0000000
  %682 = fmul float %664, 0x3F8158C5A0000000
  %683 = fadd float %680, 0x3FD0C36120000000
  %684 = fadd float %681, 0x3FD0C36120000000
  %685 = fadd float %682, 0x3FD0C36120000000
  %686 = fmul float %662, %683
  %687 = fmul float %663, %684
  %688 = fmul float %664, %685
  %689 = fadd float %686, 1.000000e+00
  %690 = fadd float %687, 1.000000e+00
  %691 = fadd float %688, 1.000000e+00
  %692 = fdiv float %677, %689
  %693 = fdiv float %678, %690
  %694 = fdiv float %679, %691
  %695 = fmul float %692, -2.000000e+00
  %696 = fmul float %693, -2.000000e+00
  %697 = fmul float %694, -2.000000e+00
  %698 = fmul float %695, 0x3FF7154760000000
  %699 = fmul float %696, 0x3FF7154760000000
  %700 = fmul float %697, 0x3FF7154760000000
  %701 = call float @dx.op.unary.f32(i32 21, float %698), !dx.precise !20
  %702 = call float @dx.op.unary.f32(i32 21, float %699), !dx.precise !20
  %703 = call float @dx.op.unary.f32(i32 21, float %700), !dx.precise !20
  %704 = fadd float %701, 1.000000e+00
  %705 = fadd float %702, 1.000000e+00
  %706 = fadd float %703, 1.000000e+00
  %707 = fdiv float 1.000000e+00, %704
  %708 = fdiv float 1.000000e+00, %705
  %709 = fdiv float 1.000000e+00, %706
  %710 = fmul float %163, %707
  %711 = fmul float %163, %708
  %712 = fmul float %163, %709
  %713 = fsub float %650, %710
  %714 = fsub float %651, %711
  %715 = fsub float %652, %712
  %716 = select i1 %578, float %713, float 0.000000e+00
  %717 = select i1 %579, float %714, float 0.000000e+00
  %718 = select i1 %580, float %715, float 0.000000e+00
  %719 = fsub float %565, %716
  %720 = fsub float %566, %717
  %721 = fsub float %567, %718
  br label %722
; <label>:722
  %723 = phi float [ %719, %574 ], [ %565, %568 ], [ %565, %564 ]
  %724 = phi float [ %720, %574 ], [ %566, %568 ], [ %566, %564 ]
  %725 = phi float [ %721, %574 ], [ %567, %568 ], [ %567, %564 ]
  %726 = and i1 %381, %382
  %727 = and i1 %726, %383
  br i1 %727, label %728, label %737
; <label>:728
  %729 = fcmp oge float %723, %170
  %730 = fcmp oge float %724, %170
  %731 = fcmp oge float %725, %170
  %732 = and i1 %729, %730
  %733 = and i1 %732, %731
  br i1 %733, label %734, label %737
; <label>:734
  %735 = fmul float %95, 0x3FEE6A22A0000000
  %736 = fmul float %95, 0x3FF16CC7C0000000
  br label %1696
; <label>:737
  %738 = call float @dx.op.binary.f32(i32 36, float %723, float %170), !dx.precise !20
  %739 = call float @dx.op.binary.f32(i32 36, float %724, float %170), !dx.precise !20
  %740 = call float @dx.op.binary.f32(i32 36, float %725, float %170), !dx.precise !20
  %741 = call float @dx.op.unary.f32(i32 21, float %738), !dx.precise !20
  %742 = call float @dx.op.unary.f32(i32 21, float %739), !dx.precise !20
  %743 = call float @dx.op.unary.f32(i32 21, float %740), !dx.precise !20
  %744 = fcmp ogt float %723, 0.000000e+00
  %745 = fcmp ogt float %724, 0.000000e+00
  %746 = fcmp ogt float %725, 0.000000e+00
  %747 = or i1 %744, %745
  %748 = or i1 %747, %746
  br i1 %748, label %749, label %936, !dx.controlflow.hints !24
; <label>:749
  %750 = fadd float %741, -1.000000e+00
  %751 = fadd float %742, -1.000000e+00
  %752 = fadd float %743, -1.000000e+00
  %753 = call float @dx.op.binary.f32(i32 35, float %750, float 0.000000e+00), !dx.precise !20
  %754 = call float @dx.op.binary.f32(i32 35, float %751, float 0.000000e+00), !dx.precise !20
  %755 = call float @dx.op.binary.f32(i32 35, float %752, float 0.000000e+00), !dx.precise !20
  %756 = fcmp ogt float %753, 0.000000e+00
  %757 = fcmp ogt float %754, 0.000000e+00
  %758 = fcmp ogt float %755, 0.000000e+00
  %759 = select i1 %756, float %753, float 1.000000e+00
  %760 = select i1 %757, float %754, float 1.000000e+00
  %761 = select i1 %758, float %755, float 1.000000e+00
  %762 = fmul float %175, %759
  %763 = fmul float %175, %760
  %764 = fmul float %175, %761
  %765 = call float @dx.op.unary.f32(i32 23, float %762), !dx.precise !20
  %766 = call float @dx.op.unary.f32(i32 23, float %763), !dx.precise !20
  %767 = call float @dx.op.unary.f32(i32 23, float %764), !dx.precise !20
  %768 = fmul float %765, 0x3FD73C5A00000000
  %769 = fmul float %766, 0x3FD73C5A00000000
  %770 = fmul float %767, 0x3FD73C5A00000000
  %771 = fadd float %768, 0x3FDE8C0900000000
  %772 = fadd float %769, 0x3FDE8C0900000000
  %773 = fadd float %770, 0x3FDE8C0900000000
  %774 = fsub float -0.000000e+00, %771
  %775 = fsub float -0.000000e+00, %772
  %776 = fsub float -0.000000e+00, %773
  %777 = call float @dx.op.binary.f32(i32 35, float %774, float -8.500000e+00), !dx.precise !20
  %778 = call float @dx.op.binary.f32(i32 35, float %775, float -8.500000e+00), !dx.precise !20
  %779 = call float @dx.op.binary.f32(i32 35, float %776, float -8.500000e+00), !dx.precise !20
  %780 = call float @dx.op.binary.f32(i32 36, float %777, float 8.500000e+00), !dx.precise !20
  %781 = call float @dx.op.binary.f32(i32 36, float %778, float 8.500000e+00), !dx.precise !20
  %782 = call float @dx.op.binary.f32(i32 36, float %779, float 8.500000e+00), !dx.precise !20
  %783 = fmul float %780, %780
  %784 = fmul float %781, %781
  %785 = fmul float %782, %782
  %786 = fmul float %783, 0x3FA2B0B100000000
  %787 = fmul float %784, 0x3FA2B0B100000000
  %788 = fmul float %785, 0x3FA2B0B100000000
  %789 = fadd float %786, 0x3FD97C9BC0000000
  %790 = fadd float %787, 0x3FD97C9BC0000000
  %791 = fadd float %788, 0x3FD97C9BC0000000
  %792 = fmul float %783, %789
  %793 = fmul float %784, %790
  %794 = fmul float %785, %791
  %795 = fadd float %792, 0x3FF20DE0A0000000
  %796 = fadd float %793, 0x3FF20DE0A0000000
  %797 = fadd float %794, 0x3FF20DE0A0000000
  %798 = fmul float %780, %795
  %799 = fmul float %781, %796
  %800 = fmul float %782, %797
  %801 = fmul float %783, 0x3F8158C5A0000000
  %802 = fmul float %784, 0x3F8158C5A0000000
  %803 = fmul float %785, 0x3F8158C5A0000000
  %804 = fadd float %801, 0x3FD0C36120000000
  %805 = fadd float %802, 0x3FD0C36120000000
  %806 = fadd float %803, 0x3FD0C36120000000
  %807 = fmul float %783, %804
  %808 = fmul float %784, %805
  %809 = fmul float %785, %806
  %810 = fadd float %807, 1.000000e+00
  %811 = fadd float %808, 1.000000e+00
  %812 = fadd float %809, 1.000000e+00
  %813 = fdiv float %798, %810
  %814 = fdiv float %799, %811
  %815 = fdiv float %800, %812
  %816 = fmul float %813, -2.000000e+00
  %817 = fmul float %814, -2.000000e+00
  %818 = fmul float %815, -2.000000e+00
  %819 = fmul float %816, 0x3FF7154760000000
  %820 = fmul float %817, 0x3FF7154760000000
  %821 = fmul float %818, 0x3FF7154760000000
  %822 = call float @dx.op.unary.f32(i32 21, float %819), !dx.precise !20
  %823 = call float @dx.op.unary.f32(i32 21, float %820), !dx.precise !20
  %824 = call float @dx.op.unary.f32(i32 21, float %821), !dx.precise !20
  %825 = fadd float %822, 1.000000e+00
  %826 = fadd float %823, 1.000000e+00
  %827 = fadd float %824, 1.000000e+00
  %828 = fdiv float 1.000000e+00, %825
  %829 = fdiv float 1.000000e+00, %826
  %830 = fdiv float 1.000000e+00, %827
  %831 = select i1 %756, float %828, float 1.000000e+00
  %832 = select i1 %757, float %829, float 1.000000e+00
  %833 = select i1 %758, float %830, float 1.000000e+00
  %834 = fadd float %768, 0xBFDE8C0900000000
  %835 = fadd float %769, 0xBFDE8C0900000000
  %836 = fadd float %770, 0xBFDE8C0900000000
  %837 = call float @dx.op.binary.f32(i32 35, float %834, float -8.500000e+00), !dx.precise !20
  %838 = call float @dx.op.binary.f32(i32 35, float %835, float -8.500000e+00), !dx.precise !20
  %839 = call float @dx.op.binary.f32(i32 35, float %836, float -8.500000e+00), !dx.precise !20
  %840 = call float @dx.op.binary.f32(i32 36, float %837, float 8.500000e+00), !dx.precise !20
  %841 = call float @dx.op.binary.f32(i32 36, float %838, float 8.500000e+00), !dx.precise !20
  %842 = call float @dx.op.binary.f32(i32 36, float %839, float 8.500000e+00), !dx.precise !20
  %843 = fmul float %840, %840
  %844 = fmul float %841, %841
  %845 = fmul float %842, %842
  %846 = fmul float %843, 0x3FA2B0B100000000
  %847 = fmul float %844, 0x3FA2B0B100000000
  %848 = fmul float %845, 0x3FA2B0B100000000
  %849 = fadd float %846, 0x3FD97C9BC0000000
  %850 = fadd float %847, 0x3FD97C9BC0000000
  %851 = fadd float %848, 0x3FD97C9BC0000000
  %852 = fmul float %843, %849
  %853 = fmul float %844, %850
  %854 = fmul float %845, %851
  %855 = fadd float %852, 0x3FF20DE0A0000000
  %856 = fadd float %853, 0x3FF20DE0A0000000
  %857 = fadd float %854, 0x3FF20DE0A0000000
  %858 = fmul float %840, %855
  %859 = fmul float %841, %856
  %860 = fmul float %842, %857
  %861 = fmul float %843, 0x3F8158C5A0000000
  %862 = fmul float %844, 0x3F8158C5A0000000
  %863 = fmul float %845, 0x3F8158C5A0000000
  %864 = fadd float %861, 0x3FD0C36120000000
  %865 = fadd float %862, 0x3FD0C36120000000
  %866 = fadd float %863, 0x3FD0C36120000000
  %867 = fmul float %843, %864
  %868 = fmul float %844, %865
  %869 = fmul float %845, %866
  %870 = fadd float %867, 1.000000e+00
  %871 = fadd float %868, 1.000000e+00
  %872 = fadd float %869, 1.000000e+00
  %873 = fdiv float %858, %870
  %874 = fdiv float %859, %871
  %875 = fdiv float %860, %872
  %876 = fmul float %873, -2.000000e+00
  %877 = fmul float %874, -2.000000e+00
  %878 = fmul float %875, -2.000000e+00
  %879 = fmul float %876, 0x3FF7154760000000
  %880 = fmul float %877, 0x3FF7154760000000
  %881 = fmul float %878, 0x3FF7154760000000
  %882 = call float @dx.op.unary.f32(i32 21, float %879), !dx.precise !20
  %883 = call float @dx.op.unary.f32(i32 21, float %880), !dx.precise !20
  %884 = call float @dx.op.unary.f32(i32 21, float %881), !dx.precise !20
  %885 = fadd float %882, 1.000000e+00
  %886 = fadd float %883, 1.000000e+00
  %887 = fadd float %884, 1.000000e+00
  %888 = fdiv float 1.000000e+00, %885
  %889 = fdiv float 1.000000e+00, %886
  %890 = fdiv float 1.000000e+00, %887
  %891 = select i1 %756, float %888, float 0.000000e+00
  %892 = select i1 %757, float %889, float 0.000000e+00
  %893 = select i1 %758, float %890, float 0.000000e+00
  %894 = fmul float %267, %753
  %895 = fmul float %267, %754
  %896 = fmul float %267, %755
  %897 = fadd float %894, 1.000000e+00
  %898 = fadd float %895, 1.000000e+00
  %899 = fadd float %896, 1.000000e+00
  %900 = fmul float %753, %831
  %901 = fmul float %754, %832
  %902 = fmul float %755, %833
  %903 = fmul float %174, %891
  %904 = fmul float %174, %892
  %905 = fmul float %174, %893
  %906 = fadd float %900, %903
  %907 = fadd float %901, %904
  %908 = fadd float %902, %905
  %909 = fmul float %260, %906
  %910 = fmul float %260, %907
  %911 = fmul float %260, %908
  %912 = fadd float %897, %909
  %913 = fadd float %898, %910
  %914 = fadd float %899, %911
  %915 = fcmp oge float %723, %170
  %916 = fcmp oge float %724, %170
  %917 = fcmp oge float %725, %170
  %918 = select i1 %915, float %165, float %912
  %919 = select i1 %916, float %165, float %913
  %920 = select i1 %917, float %165, float %914
  %921 = select i1 %744, float %918, float %741
  %922 = select i1 %745, float %919, float %742
  %923 = select i1 %746, float %920, float %743
  %924 = fsub float 1.000000e+00, %831
  %925 = fsub float 1.000000e+00, %832
  %926 = fsub float 1.000000e+00, %833
  %927 = fmul float %260, %924
  %928 = fmul float %260, %925
  %929 = fmul float %260, %926
  %930 = call float @dx.op.unary.f32(i32 7, float %927), !dx.precise !20
  %931 = call float @dx.op.unary.f32(i32 7, float %928), !dx.precise !20
  %932 = call float @dx.op.unary.f32(i32 7, float %929), !dx.precise !20
  %933 = select i1 %744, float %930, float 0.000000e+00
  %934 = select i1 %745, float %931, float 0.000000e+00
  %935 = select i1 %746, float %932, float 0.000000e+00
  br label %936
; <label>:936
  %937 = phi float [ %921, %749 ], [ %741, %737 ]
  %938 = phi float [ %922, %749 ], [ %742, %737 ]
  %939 = phi float [ %923, %749 ], [ %743, %737 ]
  %940 = phi float [ %933, %749 ], [ 0.000000e+00, %737 ]
  %941 = phi float [ %934, %749 ], [ 0.000000e+00, %737 ]
  %942 = phi float [ %935, %749 ], [ 0.000000e+00, %737 ]
  %943 = select i1 %381, float %937, float 0.000000e+00
  %944 = select i1 %382, float %938, float 0.000000e+00
  %945 = select i1 %383, float %939, float 0.000000e+00
  %946 = call float @dx.op.dot3.f32(i32 55, float 0x3FDC457920000000, float 0x3FE17FFCE0000000, float 0x3F875198A0000000, float %943, float %944, float %945), !dx.precise !20
  %947 = fcmp ugt float %946, 0.000000e+00
  br i1 %947, label %948, label %1696
; <label>:948
  %949 = fmul float %152, %946
  %950 = fcmp ult float %949, 1.000000e+00
  br i1 %950, label %954, label %951
; <label>:951
  %952 = fmul float %95, 0x3FEE6A22A0000000
  %953 = fmul float %95, 0x3FF16CC7C0000000
  br label %1696
; <label>:954
  %955 = call float @dx.op.binary.f32(i32 35, float %946, float 0x3810000000000000), !dx.precise !20
  %956 = fdiv float 1.000000e+00, %955
  %957 = fmul float %943, %956
  %958 = fmul float %944, %956
  %959 = fmul float %945, %956
  %960 = call float @dx.op.binary.f32(i32 35, float %957, float 0.000000e+00), !dx.precise !20
  %961 = call float @dx.op.binary.f32(i32 35, float %958, float 0.000000e+00), !dx.precise !20
  %962 = call float @dx.op.binary.f32(i32 35, float %959, float 0.000000e+00), !dx.precise !20
  %963 = call float @dx.op.unary.f32(i32 23, float %960), !dx.precise !20
  %964 = call float @dx.op.unary.f32(i32 23, float %961), !dx.precise !20
  %965 = call float @dx.op.unary.f32(i32 23, float %962), !dx.precise !20
  %966 = fmul float %963, 0x3FD5555560000000
  %967 = fmul float %964, 0x3FD5555560000000
  %968 = fmul float %965, 0x3FD5555560000000
  %969 = call float @dx.op.unary.f32(i32 21, float %966), !dx.precise !20
  %970 = call float @dx.op.unary.f32(i32 21, float %967), !dx.precise !20
  %971 = call float @dx.op.unary.f32(i32 21, float %968), !dx.precise !20
  %972 = fcmp ogt float %943, 0.000000e+00
  %973 = fcmp ogt float %944, 0.000000e+00
  %974 = fcmp ogt float %945, 0.000000e+00
  %975 = call float @dx.op.dot3.f32(i32 55, float 0x3FDC457920000000, float 0x3FE17FFCE0000000, float 0x3F875198A0000000, float %940, float %941, float %942), !dx.precise !20
  %976 = fmul float %117, %975
  %977 = fsub float 1.000000e+00, %976
  %978 = fmul float %114, %977
  %979 = fadd float %969, -1.000000e+00
  %980 = select i1 %972, float %979, float -1.000000e+00
  %981 = fadd float %970, -1.000000e+00
  %982 = select i1 %973, float %981, float -1.000000e+00
  %983 = fadd float %971, -1.000000e+00
  %984 = select i1 %974, float %983, float -1.000000e+00
  %985 = fmul float %980, %978
  %986 = fmul float %982, %978
  %987 = fmul float %984, %978
  %988 = call float @dx.op.unary.f32(i32 6, float %985), !dx.precise !20
  %989 = call float @dx.op.unary.f32(i32 6, float %986), !dx.precise !20
  %990 = call float @dx.op.unary.f32(i32 6, float %987), !dx.precise !20
  %991 = call float @dx.op.binary.f32(i32 35, float %989, float %990), !dx.precise !20
  %992 = call float @dx.op.binary.f32(i32 35, float %988, float %991), !dx.precise !20
  %993 = fcmp ugt float %992, 0x3E7AD7F2A0000000
  br i1 %993, label %998, label %994
; <label>:994
  %995 = fmul float %95, %949
  %996 = fmul float %995, 0x3FEE6A22A0000000
  %997 = fmul float %995, 0x3FF16CC7C0000000
  br label %1696
; <label>:998
  %999 = fsub float 1.000000e+00, %949
  %1000 = fdiv float %949, %999
  %1001 = call float @dx.op.binary.f32(i32 36, float %986, float %987), !dx.precise !20
  %1002 = call float @dx.op.binary.f32(i32 36, float %985, float %1001), !dx.precise !20
  %1003 = fcmp olt float %1002, 0xBEB0C6F7A0000000
  br i1 %1003, label %1004, label %1007
; <label>:1004
  %1005 = fdiv float -1.000000e+00, %1002
  %1006 = call float @dx.op.binary.f32(i32 36, float 1.600000e+01, float %1005), !dx.precise !20
  br label %1007
; <label>:1007
  %1008 = phi float [ %1006, %1004 ], [ 1.600000e+01, %998 ]
  %1009 = fmul float %985, %985
  %1010 = fmul float %986, %986
  %1011 = fmul float %987, %987
  %1012 = call float @dx.op.dot3.f32(i32 55, float 0x3FDC457920000000, float 0x3FE17FFCE0000000, float 0x3F875198A0000000, float %985, float %986, float %987), !dx.precise !20
  %1013 = fmul float %1012, 3.000000e+00
  %1014 = call float @dx.op.dot3.f32(i32 55, float 0x3FDC457920000000, float 0x3FE17FFCE0000000, float 0x3F875198A0000000, float %1009, float %1010, float %1011), !dx.precise !20
  %1015 = fmul float %1014, 3.000000e+00
  %1016 = fmul float %318, %985
  %1017 = call float @dx.op.tertiary.f32(i32 46, float %321, float %986, float %1016), !dx.precise !20
  %1018 = call float @dx.op.tertiary.f32(i32 46, float %324, float %987, float %1017), !dx.precise !20
  %1019 = fmul float %327, %985
  %1020 = call float @dx.op.tertiary.f32(i32 46, float %330, float %986, float %1019), !dx.precise !20
  %1021 = call float @dx.op.tertiary.f32(i32 46, float %333, float %987, float %1020), !dx.precise !20
  %1022 = fmul float %336, %985
  %1023 = call float @dx.op.tertiary.f32(i32 46, float %339, float %986, float %1022), !dx.precise !20
  %1024 = call float @dx.op.tertiary.f32(i32 46, float %342, float %987, float %1023), !dx.precise !20
  %1025 = fmul float %1018, 3.000000e+00
  %1026 = fmul float %1021, 3.000000e+00
  %1027 = fmul float %1024, 3.000000e+00
  %1028 = fsub float %1025, %1013
  %1029 = fsub float %1026, %1013
  %1030 = fsub float %1027, %1013
  %1031 = fmul float %318, %1009
  %1032 = call float @dx.op.tertiary.f32(i32 46, float %321, float %1010, float %1031), !dx.precise !20
  %1033 = call float @dx.op.tertiary.f32(i32 46, float %324, float %1011, float %1032), !dx.precise !20
  %1034 = fmul float %327, %1009
  %1035 = call float @dx.op.tertiary.f32(i32 46, float %330, float %1010, float %1034), !dx.precise !20
  %1036 = call float @dx.op.tertiary.f32(i32 46, float %333, float %1011, float %1035), !dx.precise !20
  %1037 = fmul float %336, %1009
  %1038 = call float @dx.op.tertiary.f32(i32 46, float %339, float %1010, float %1037), !dx.precise !20
  %1039 = call float @dx.op.tertiary.f32(i32 46, float %342, float %1011, float %1038), !dx.precise !20
  %1040 = fmul float %1033, 3.000000e+00
  %1041 = fmul float %1036, 3.000000e+00
  %1042 = fmul float %1039, 3.000000e+00
  %1043 = fsub float %1040, %1015
  %1044 = fsub float %1041, %1015
  %1045 = fsub float %1042, %1015
  %1046 = fcmp oge float %1028, 0.000000e+00
  %1047 = fcmp oge float %1029, 0.000000e+00
  %1048 = fcmp oge float %1030, 0.000000e+00
  %1049 = select i1 %1046, float %1000, float -1.000000e+00
  %1050 = select i1 %1047, float %1000, float -1.000000e+00
  %1051 = select i1 %1048, float %1000, float -1.000000e+00
  %1052 = fmul float %1049, %1043
  %1053 = fmul float %1050, %1044
  %1054 = fmul float %1051, %1045
  %1055 = fsub float %1052, %1015
  %1056 = fsub float %1053, %1015
  %1057 = fsub float %1054, %1015
  %1058 = fmul float %1028, %1049
  %1059 = fmul float %1029, %1050
  %1060 = fmul float %1030, %1051
  %1061 = fsub float %1058, %1013
  %1062 = fsub float %1059, %1013
  %1063 = fsub float %1060, %1013
  %1064 = fmul float %1061, %1061
  %1065 = fmul float %1062, %1062
  %1066 = fmul float %1063, %1063
  %1067 = fmul float %1055, 4.000000e+00
  %1068 = fmul float %1056, 4.000000e+00
  %1069 = fmul float %1057, 4.000000e+00
  %1070 = fadd float %1064, %1067
  %1071 = fadd float %1065, %1068
  %1072 = fadd float %1066, %1069
  %1073 = call float @dx.op.binary.f32(i32 35, float %1070, float 0.000000e+00), !dx.precise !20
  %1074 = call float @dx.op.binary.f32(i32 35, float %1071, float 0.000000e+00), !dx.precise !20
  %1075 = call float @dx.op.binary.f32(i32 35, float %1072, float 0.000000e+00), !dx.precise !20
  %1076 = call float @dx.op.unary.f32(i32 24, float %1073), !dx.precise !20
  %1077 = call float @dx.op.unary.f32(i32 24, float %1074), !dx.precise !20
  %1078 = call float @dx.op.unary.f32(i32 24, float %1075), !dx.precise !20
  %1079 = fadd float %1061, %1076
  %1080 = fadd float %1062, %1077
  %1081 = fadd float %1063, %1078
  %1082 = fdiv float 2.000000e+00, %1079
  %1083 = fdiv float 2.000000e+00, %1080
  %1084 = fdiv float 2.000000e+00, %1081
  %1085 = fcmp ogt float %1079, 0x3D71979980000000
  %1086 = fcmp ogt float %1080, 0x3D71979980000000
  %1087 = fcmp ogt float %1081, 0x3D71979980000000
  %1088 = select i1 %1085, float %1082, float %1008
  %1089 = select i1 %1086, float %1083, float %1008
  %1090 = select i1 %1087, float %1084, float %1008
  %1091 = call float @dx.op.binary.f32(i32 36, float %1089, float %1090), !dx.precise !20
  %1092 = call float @dx.op.binary.f32(i32 36, float %1088, float %1091), !dx.precise !20
  %1093 = call float @dx.op.binary.f32(i32 35, float %1092, float 0x3EB0C6F7A0000000), !dx.precise !20
  %1094 = call float @dx.op.binary.f32(i32 36, float %1093, float %1008), !dx.precise !20
  %1095 = fcmp olt float %1094, 3.000000e+00
  br i1 %1095, label %1096, label %1342, !dx.controlflow.hints !25
; <label>:1096
  %1097 = fmul float %985, %1009
  %1098 = fmul float %986, %1010
  %1099 = fmul float %987, %1011
  %1100 = call float @dx.op.dot3.f32(i32 55, float 0x3FDC457920000000, float 0x3FE17FFCE0000000, float 0x3F875198A0000000, float %1097, float %1098, float %1099), !dx.precise !20
  %1101 = fmul float %318, %1097
  %1102 = call float @dx.op.tertiary.f32(i32 46, float %321, float %1098, float %1101), !dx.precise !20
  %1103 = call float @dx.op.tertiary.f32(i32 46, float %324, float %1099, float %1102), !dx.precise !20
  %1104 = fmul float %327, %1097
  %1105 = call float @dx.op.tertiary.f32(i32 46, float %330, float %1098, float %1104), !dx.precise !20
  %1106 = call float @dx.op.tertiary.f32(i32 46, float %333, float %1099, float %1105), !dx.precise !20
  %1107 = fmul float %336, %1097
  %1108 = call float @dx.op.tertiary.f32(i32 46, float %339, float %1098, float %1107), !dx.precise !20
  %1109 = call float @dx.op.tertiary.f32(i32 46, float %342, float %1099, float %1108), !dx.precise !20
  %1110 = fsub float %1103, %1100
  %1111 = fsub float %1106, %1100
  %1112 = fsub float %1109, %1100
  br label %1113
; <label>:1113
  %1114 = phi float [ %1094, %1096 ], [ %1280, %1274 ]
  %1115 = phi float [ 0.000000e+00, %1096 ], [ %1276, %1274 ]
  %1116 = phi float [ %1008, %1096 ], [ %1277, %1274 ]
  %1117 = phi i32 [ 0, %1096 ], [ %1278, %1274 ]
  %1118 = phi i32 [ 0, %1096 ], [ %1281, %1274 ]
  %1119 = fmul float %1110, %1114
  %1120 = fmul float %1111, %1114
  %1121 = fmul float %1112, %1114
  %1122 = fadd float %1043, %1119
  %1123 = fadd float %1044, %1120
  %1124 = fadd float %1045, %1121
  %1125 = fmul float %1114, %1122
  %1126 = fmul float %1114, %1123
  %1127 = fmul float %1114, %1124
  %1128 = fadd float %1028, %1125
  %1129 = fadd float %1029, %1126
  %1130 = fadd float %1030, %1127
  %1131 = fmul float %1114, %1128
  %1132 = fmul float %1114, %1129
  %1133 = fmul float %1114, %1130
  %1134 = fmul float %1110, 3.000000e+00
  %1135 = fmul float %1111, 3.000000e+00
  %1136 = fmul float %1112, 3.000000e+00
  %1137 = fmul float %1134, %1114
  %1138 = fmul float %1135, %1114
  %1139 = fmul float %1136, %1114
  %1140 = fmul float %1043, 2.000000e+00
  %1141 = fmul float %1044, 2.000000e+00
  %1142 = fmul float %1045, 2.000000e+00
  %1143 = fadd float %1140, %1137
  %1144 = fadd float %1141, %1138
  %1145 = fadd float %1142, %1139
  %1146 = fmul float %1114, %1143
  %1147 = fmul float %1114, %1144
  %1148 = fmul float %1114, %1145
  %1149 = fadd float %1028, %1146
  %1150 = fadd float %1029, %1147
  %1151 = fadd float %1030, %1148
  %1152 = fmul float %1100, %1114
  %1153 = fadd float %1015, %1152
  %1154 = fmul float %1114, %1153
  %1155 = fadd float %1013, %1154
  %1156 = fmul float %1114, %1155
  %1157 = fadd float %1156, 1.000000e+00
  %1158 = fmul float %1100, 3.000000e+00
  %1159 = fmul float %1158, %1114
  %1160 = fmul float %1015, 2.000000e+00
  %1161 = fadd float %1160, %1159
  %1162 = fmul float %1114, %1161
  %1163 = fadd float %1013, %1162
  %1164 = fdiv float 1.000000e+00, %1157
  %1165 = fcmp oge float %1131, 0.000000e+00
  %1166 = fcmp oge float %1132, 0.000000e+00
  %1167 = fcmp oge float %1133, 0.000000e+00
  %1168 = select i1 %1165, float %1000, float -1.000000e+00
  %1169 = select i1 %1166, float %1000, float -1.000000e+00
  %1170 = select i1 %1167, float %1000, float -1.000000e+00
  %1171 = fmul float %1131, %1168
  %1172 = fmul float %1132, %1169
  %1173 = fmul float %1133, %1170
  %1174 = call float @dx.op.binary.f32(i32 35, float %1171, float 0.000000e+00), !dx.precise !20
  %1175 = call float @dx.op.binary.f32(i32 35, float %1172, float 0.000000e+00), !dx.precise !20
  %1176 = call float @dx.op.binary.f32(i32 35, float %1173, float 0.000000e+00), !dx.precise !20
  %1177 = call float @dx.op.binary.f32(i32 35, float %1175, float %1176), !dx.precise !20
  %1178 = call float @dx.op.binary.f32(i32 35, float %1174, float %1177), !dx.precise !20
  %1179 = call float @dx.op.binary.f32(i32 35, float %1178, float 0x3D71979980000000), !dx.precise !20
  %1180 = fdiv float %1174, %1179
  %1181 = fdiv float %1175, %1179
  %1182 = fdiv float %1176, %1179
  %1183 = fmul float %1180, %1180
  %1184 = fmul float %1181, %1181
  %1185 = fmul float %1182, %1182
  %1186 = fmul float %1183, %1183
  %1187 = fmul float %1184, %1184
  %1188 = fmul float %1185, %1185
  %1189 = fmul float %1186, %1186
  %1190 = fmul float %1187, %1187
  %1191 = fmul float %1188, %1188
  %1192 = fmul float %1189, %1189
  %1193 = fmul float %1190, %1190
  %1194 = fmul float %1191, %1191
  %1195 = call float @dx.op.dot3.f32(i32 55, float %1192, float %1193, float %1194, float %1192, float %1193, float %1194), !dx.precise !20
  %1196 = call float @dx.op.binary.f32(i32 35, float %1195, float 0x3810000000000000), !dx.precise !20
  %1197 = call float @dx.op.unary.f32(i32 23, float %1196), !dx.precise !20
  %1198 = fmul float %1197, 3.125000e-02
  %1199 = call float @dx.op.unary.f32(i32 21, float %1198), !dx.precise !20
  %1200 = fmul float %1164, %1179
  %1201 = fmul float %1200, %1199
  %1202 = fmul float %1163, %1164
  %1203 = fmul float %1131, %1202
  %1204 = fmul float %1132, %1202
  %1205 = fmul float %1133, %1202
  %1206 = fsub float %1149, %1203
  %1207 = fsub float %1150, %1204
  %1208 = fsub float %1151, %1205
  %1209 = fmul float %1168, %1206
  %1210 = fmul float %1169, %1207
  %1211 = fmul float %1170, %1208
  %1212 = fmul float %1189, %1192
  %1213 = fmul float %1190, %1193
  %1214 = fmul float %1191, %1194
  %1215 = fmul float %1183, %1186
  %1216 = fmul float %1184, %1187
  %1217 = fmul float %1185, %1188
  %1218 = fmul float %1180, %1215
  %1219 = fmul float %1181, %1216
  %1220 = fmul float %1182, %1217
  %1221 = fmul float %1218, %1212
  %1222 = fmul float %1219, %1213
  %1223 = fmul float %1220, %1214
  %1224 = call float @dx.op.dot3.f32(i32 55, float %1221, float %1222, float %1223, float %1209, float %1210, float %1211), !dx.precise !20
  %1225 = fmul float %1164, %1199
  %1226 = fdiv float %1225, %1196
  %1227 = fmul float %1224, %1226
  %1228 = fadd float %1201, -1.000000e+00
  %1229 = call float @dx.op.unary.f32(i32 6, float %1228), !dx.precise !20
  %1230 = fcmp ugt float %1229, 0x3EE4F8B580000000
  br i1 %1230, label %1231, label %1283
; <label>:1231
  %1232 = fcmp oge float %1114, %1008
  %1233 = fcmp olt float %1201, 1.000000e+00
  %1234 = and i1 %1232, %1233
  br i1 %1234, label %1283, label %1235
; <label>:1235
  %1236 = call float @dx.op.unary.f32(i32 24, float %1201), !dx.precise !20
  %1237 = fsub float %1201, %1236
  %1238 = fmul float %1237, 2.000000e+00
  %1239 = call float @dx.op.binary.f32(i32 35, float %1227, float 0x3D71979980000000), !dx.precise !20
  %1240 = fdiv float %1238, %1239
  %1241 = fsub float %1114, %1240
  %1242 = fcmp ogt float %1227, 0x3EB0C6F7A0000000
  br i1 %1233, label %1243, label %1265
; <label>:1243
  %1244 = call float @dx.op.binary.f32(i32 35, float %1115, float %1114), !dx.precise !20
  %1245 = icmp eq i32 %1117, 0
  br i1 %1242, label %1246, label %1258
; <label>:1246
  br i1 %1245, label %1254, label %1247
; <label>:1247
  %1248 = fcmp oge float %1241, %1244
  %1249 = fcmp ole float %1241, %1116
  %1250 = and i1 %1249, %1248
  br i1 %1250, label %1274, label %1251
; <label>:1251
  %1252 = fadd float %1116, %1244
  %1253 = fmul float %1252, 5.000000e-01
  br label %1274
; <label>:1254
  %1255 = fmul float %1114, 2.000000e+00
  %1256 = call float @dx.op.binary.f32(i32 36, float %1255, float %1008), !dx.precise !20
  %1257 = call float @dx.op.binary.f32(i32 36, float %1241, float %1256), !dx.precise !20
  br label %1274
; <label>:1258
  br i1 %1245, label %1262, label %1259
; <label>:1259
  %1260 = fadd float %1116, %1244
  %1261 = fmul float %1260, 5.000000e-01
  br label %1274
; <label>:1262
  %1263 = fmul float %1114, 1.500000e+00
  %1264 = call float @dx.op.binary.f32(i32 36, float %1263, float %1008), !dx.precise !20
  br label %1274
; <label>:1265
  %1266 = call float @dx.op.binary.f32(i32 36, float %1116, float %1114), !dx.precise !20
  %1267 = fcmp oge float %1241, %1115
  %1268 = and i1 %1242, %1267
  %1269 = fcmp ole float %1241, %1266
  %1270 = and i1 %1268, %1269
  %1271 = fadd float %1115, %1266
  %1272 = fmul float %1271, 5.000000e-01
  %1273 = select i1 %1270, float %1241, float %1272
  br label %1274
; <label>:1274
  %1275 = phi float [ %1257, %1254 ], [ %1253, %1251 ], [ %1241, %1247 ], [ %1261, %1259 ], [ %1264, %1262 ], [ %1273, %1265 ]
  %1276 = phi float [ %1244, %1254 ], [ %1244, %1251 ], [ %1244, %1247 ], [ %1244, %1259 ], [ %1244, %1262 ], [ %1115, %1265 ]
  %1277 = phi float [ %1116, %1254 ], [ %1116, %1251 ], [ %1116, %1247 ], [ %1116, %1259 ], [ %1116, %1262 ], [ %1266, %1265 ]
  %1278 = phi i32 [ 0, %1254 ], [ %1117, %1251 ], [ %1117, %1247 ], [ %1117, %1259 ], [ 0, %1262 ], [ 1, %1265 ]
  %1279 = call float @dx.op.binary.f32(i32 35, float %1275, float 0x3EB0C6F7A0000000), !dx.precise !20
  %1280 = call float @dx.op.binary.f32(i32 36, float %1279, float %1008), !dx.precise !20
  %1281 = add nuw nsw i32 %1118, 1
  %1282 = icmp slt i32 %1281, 3
  br i1 %1282, label %1113, label %1283, !llvm.loop !26
; <label>:1283
  %1284 = phi float [ %1114, %1231 ], [ %1114, %1113 ], [ %1280, %1274 ]
  %1285 = fcmp ult float %1284, 0x3F947AE140000000
  br i1 %1285, label %1306, label %1286
; <label>:1286
  %1287 = call float @dx.op.binary.f32(i32 35, float %1284, float 1.000000e+00), !dx.precise !20
  %1288 = fdiv float 1.000000e+00, %1287
  %1289 = fmul float %1284, %1288
  %1290 = fmul float %1288, %1288
  %1291 = fmul float %1289, %1289
  %1292 = fmul float %1290, %1290
  %1293 = fmul float %1291, %1291
  %1294 = fmul float %1292, %1292
  %1295 = fmul float %1293, %1293
  %1296 = fmul float %1295, 5.000000e-01
  %1297 = fmul float %1295, %1296
  %1298 = fmul float %1294, %1295
  %1299 = fadd float %1298, %1297
  %1300 = fmul float %1294, %1294
  %1301 = fadd float %1300, %1299
  %1302 = fdiv float %1299, %1301
  %1303 = call float @dx.op.unary.f32(i32 24, float %1302), !dx.precise !20
  %1304 = call float @dx.op.unary.f32(i32 24, float %1303), !dx.precise !20
  %1305 = call float @dx.op.unary.f32(i32 24, float %1304), !dx.precise !20
  br label %1306
; <label>:1306
  %1307 = phi float [ %1305, %1286 ], [ %1284, %1283 ]
  %1308 = fadd float %1307, -1.000000e+00
  %1309 = fadd float %1308, 1.000000e+00
  %1310 = fmul float %1100, %1309
  %1311 = fadd float %1015, %1310
  %1312 = fmul float %1309, %1311
  %1313 = fadd float %1013, %1312
  %1314 = fmul float %1309, %1313
  %1315 = fadd float %1314, 1.000000e+00
  %1316 = fdiv float 1.000000e+00, %1315
  %1317 = fmul float %1110, %1309
  %1318 = fmul float %1111, %1309
  %1319 = fmul float %1112, %1309
  %1320 = fadd float %1043, %1317
  %1321 = fadd float %1044, %1318
  %1322 = fadd float %1045, %1319
  %1323 = fmul float %1309, %1320
  %1324 = fmul float %1309, %1321
  %1325 = fmul float %1309, %1322
  %1326 = fadd float %1028, %1323
  %1327 = fadd float %1029, %1324
  %1328 = fadd float %1030, %1325
  %1329 = fmul float %1309, %1326
  %1330 = fmul float %1309, %1327
  %1331 = fmul float %1309, %1328
  %1332 = fmul float %95, %949
  %1333 = fmul float %1316, %1329
  %1334 = fmul float %1316, %1330
  %1335 = fmul float %1316, %1331
  %1336 = fadd float %1333, 1.000000e+00
  %1337 = fadd float %1334, 1.000000e+00
  %1338 = fadd float %1335, 1.000000e+00
  %1339 = fmul float %1332, %1336
  %1340 = fmul float %1332, %1337
  %1341 = fmul float %1332, %1338
  br label %1342
; <label>:1342
  %1343 = phi float [ %1339, %1306 ], [ 0.000000e+00, %1007 ]
  %1344 = phi float [ %1340, %1306 ], [ 0.000000e+00, %1007 ]
  %1345 = phi float [ %1341, %1306 ], [ 0.000000e+00, %1007 ]
  %1346 = phi float [ %1309, %1306 ], [ 1.000000e+00, %1007 ]
  %1347 = phi float [ %1316, %1306 ], [ 1.000000e+00, %1007 ]
  %1348 = phi i1 [ true, %1306 ], [ false, %1007 ]
  br i1 %1348, label %1381, label %1349
; <label>:1349
  %1350 = fmul float %985, %1346
  %1351 = fmul float %986, %1346
  %1352 = fmul float %987, %1346
  %1353 = fadd float %1350, 1.000000e+00
  %1354 = fadd float %1351, 1.000000e+00
  %1355 = fadd float %1352, 1.000000e+00
  %1356 = call float @dx.op.binary.f32(i32 35, float %1353, float 0.000000e+00), !dx.precise !20
  %1357 = call float @dx.op.binary.f32(i32 35, float %1354, float 0.000000e+00), !dx.precise !20
  %1358 = call float @dx.op.binary.f32(i32 35, float %1355, float 0.000000e+00), !dx.precise !20
  %1359 = fmul float %1356, %1356
  %1360 = fmul float %1357, %1357
  %1361 = fmul float %1358, %1358
  %1362 = fmul float %1356, %1359
  %1363 = fmul float %1357, %1360
  %1364 = fmul float %1358, %1361
  %1365 = call float @dx.op.dot3.f32(i32 55, float 0x3FDC457920000000, float 0x3FE17FFCE0000000, float 0x3F875198A0000000, float %1362, float %1363, float %1364), !dx.precise !20
  %1366 = fdiv float 1.000000e+00, %1365
  %1367 = fmul float %95, %949
  %1368 = fmul float %1367, %1366
  %1369 = fmul float %318, %1362
  %1370 = call float @dx.op.tertiary.f32(i32 46, float %321, float %1363, float %1369), !dx.precise !20
  %1371 = call float @dx.op.tertiary.f32(i32 46, float %324, float %1364, float %1370), !dx.precise !20
  %1372 = fmul float %327, %1362
  %1373 = call float @dx.op.tertiary.f32(i32 46, float %330, float %1363, float %1372), !dx.precise !20
  %1374 = call float @dx.op.tertiary.f32(i32 46, float %333, float %1364, float %1373), !dx.precise !20
  %1375 = fmul float %336, %1362
  %1376 = call float @dx.op.tertiary.f32(i32 46, float %339, float %1363, float %1375), !dx.precise !20
  %1377 = call float @dx.op.tertiary.f32(i32 46, float %342, float %1364, float %1376), !dx.precise !20
  %1378 = fmul float %1368, %1371
  %1379 = fmul float %1368, %1374
  %1380 = fmul float %1368, %1377
  br label %1381
; <label>:1381
  %1382 = phi float [ %1343, %1342 ], [ %1378, %1349 ]
  %1383 = phi float [ %1344, %1342 ], [ %1379, %1349 ]
  %1384 = phi float [ %1345, %1342 ], [ %1380, %1349 ]
  %1385 = phi float [ %1347, %1342 ], [ %1366, %1349 ]
  %1386 = fcmp olt float %1346, 0x3FEFFBE760000000
  br i1 %1386, label %1387, label %1677
; <label>:1387
  %1388 = call float @dx.op.binary.f32(i32 35, float %1383, float %1384), !dx.precise !20
  %1389 = call float @dx.op.binary.f32(i32 35, float %1382, float %1388), !dx.precise !20
  %1390 = fmul float %95, 0x3FEFFF2E40000000
  %1391 = fcmp olt float %1389, %1390
  br i1 %1391, label %1392, label %1677, !dx.controlflow.hints !28
; <label>:1392
  %1393 = fmul float %92, %946
  %1394 = call float @dx.op.binary.f32(i32 35, float %1393, float 0x3F1A36E2E0000000), !dx.precise !20
  %1395 = fmul float %985, %1346
  %1396 = fmul float %986, %1346
  %1397 = fmul float %987, %1346
  %1398 = fadd float %1395, 1.000000e+00
  %1399 = fadd float %1396, 1.000000e+00
  %1400 = fadd float %1397, 1.000000e+00
  %1401 = call float @dx.op.binary.f32(i32 35, float %1398, float 0.000000e+00), !dx.precise !20
  %1402 = call float @dx.op.binary.f32(i32 35, float %1399, float 0.000000e+00), !dx.precise !20
  %1403 = call float @dx.op.binary.f32(i32 35, float %1400, float 0.000000e+00), !dx.precise !20
  %1404 = fadd float %985, 1.000000e+00
  %1405 = fadd float %986, 1.000000e+00
  %1406 = fadd float %987, 1.000000e+00
  %1407 = call float @dx.op.binary.f32(i32 35, float %1404, float 0.000000e+00), !dx.precise !20
  %1408 = call float @dx.op.binary.f32(i32 35, float %1405, float 0.000000e+00), !dx.precise !20
  %1409 = call float @dx.op.binary.f32(i32 35, float %1406, float 0.000000e+00), !dx.precise !20
  %1410 = fmul float %1407, %1407
  %1411 = fmul float %1408, %1408
  %1412 = fmul float %1409, %1409
  %1413 = fmul float %1407, %1410
  %1414 = fmul float %1408, %1411
  %1415 = fmul float %1409, %1412
  %1416 = call float @dx.op.dot3.f32(i32 55, float 0x3FDC457920000000, float 0x3FE17FFCE0000000, float 0x3F875198A0000000, float %1413, float %1414, float %1415), !dx.precise !20
  %1417 = call float @dx.op.binary.f32(i32 35, float %1416, float 0x3D71979980000000), !dx.precise !20
  %1418 = fdiv float %1413, %1417
  %1419 = fdiv float %1414, %1417
  %1420 = fdiv float %1415, %1417
  %1421 = fmul float %1401, %1401
  %1422 = fmul float %1402, %1402
  %1423 = fmul float %1403, %1403
  %1424 = fmul float %1401, %1421
  %1425 = fmul float %1402, %1422
  %1426 = fmul float %1403, %1423
  %1427 = fmul float %1385, %1424
  %1428 = fmul float %1385, %1425
  %1429 = fmul float %1385, %1426
  %1430 = fmul float %1394, 0x3FDDB4C860000000
  %1431 = fmul float %1430, %1418
  %1432 = fmul float %1430, %1419
  %1433 = fmul float %1430, %1420
  %1434 = call float @dx.op.binary.f32(i32 35, float %1431, float 0.000000e+00), !dx.precise !20
  %1435 = call float @dx.op.binary.f32(i32 35, float %1432, float 0.000000e+00), !dx.precise !20
  %1436 = call float @dx.op.binary.f32(i32 35, float %1433, float 0.000000e+00), !dx.precise !20
  %1437 = call float @dx.op.unary.f32(i32 23, float %1434), !dx.precise !20
  %1438 = call float @dx.op.unary.f32(i32 23, float %1435), !dx.precise !20
  %1439 = call float @dx.op.unary.f32(i32 23, float %1436), !dx.precise !20
  %1440 = fmul float %1437, 0x3FDAE147A0000000
  %1441 = fmul float %1438, 0x3FDAE147A0000000
  %1442 = fmul float %1439, 0x3FDAE147A0000000
  %1443 = call float @dx.op.unary.f32(i32 21, float %1440), !dx.precise !20
  %1444 = call float @dx.op.unary.f32(i32 21, float %1441), !dx.precise !20
  %1445 = call float @dx.op.unary.f32(i32 21, float %1442), !dx.precise !20
  %1446 = fmul float %1443, 4.000000e+02
  %1447 = fmul float %1444, 4.000000e+02
  %1448 = fmul float %1445, 4.000000e+02
  %1449 = fadd float %1443, 0x403B2147A0000000
  %1450 = fadd float %1444, 0x403B2147A0000000
  %1451 = fadd float %1445, 0x403B2147A0000000
  %1452 = fdiv float %1446, %1449
  %1453 = fdiv float %1447, %1450
  %1454 = fdiv float %1448, %1451
  %1455 = fadd float %1452, 0x3FB99999A0000000
  %1456 = fadd float %1453, 0x3FB99999A0000000
  %1457 = fadd float %1454, 0x3FB99999A0000000
  %1458 = fmul float %1456, 0x3FF1745D20000000
  %1459 = fsub float %1455, %1458
  %1460 = fmul float %1457, 0x3FB745D180000000
  %1461 = fadd float %1459, %1460
  %1462 = fadd float %1455, %1456
  %1463 = fmul float %1457, 2.000000e+00
  %1464 = fsub float %1462, %1463
  %1465 = fmul float %1464, 0x3FBC71C720000000
  %1466 = fmul float %1461, %1461
  %1467 = fmul float %1465, %1465
  %1468 = fadd float %1466, %1467
  %1469 = fmul float %1455, 2.000000e+00
  %1470 = fadd float %1469, %1456
  %1471 = fmul float %1457, 0x3FA99999A0000000
  %1472 = fadd float %1470, %1471
  %1473 = fadd float %1472, 0xBFD3851EC0000000
  %1474 = fmul float %1473, 0x3FF0013EC0000000
  %1475 = call float @dx.op.binary.f32(i32 35, float %1474, float 0x3EB0C6F7A0000000), !dx.precise !20
  %1476 = fmul float %1475, 0x3FA021A440000000
  %1477 = call float @dx.op.unary.f32(i32 23, float %1476), !dx.precise !20
  %1478 = fmul float %1477, 0x3FF23161A0000000
  %1479 = call float @dx.op.unary.f32(i32 21, float %1478), !dx.precise !20
  %1480 = fmul float %1479, 1.000000e+02
  %1481 = fcmp ogt float %1468, 0x3AF357C2A0000000
  br i1 %1481, label %1482, label %1532
; <label>:1482
  %1483 = call float @dx.op.unary.f32(i32 25, float %1468), !dx.precise !20
  %1484 = fmul float %1468, %1483
  %1485 = fmul float %1461, %1483
  %1486 = fmul float %1465, %1483
  %1487 = fmul float %1485, 2.000000e+00
  %1488 = fmul float %1485, %1487
  %1489 = fadd float %1488, -1.000000e+00
  %1490 = fmul float %1486, 2.000000e+00
  %1491 = fmul float %1485, %1490
  %1492 = fmul float %1489, 2.000000e+00
  %1493 = fadd float %1492, -1.000000e+00
  %1494 = fmul float %1485, %1493
  %1495 = fadd float %1492, 1.000000e+00
  %1496 = fmul float %1486, %1495
  %1497 = fmul float %1489, %1492
  %1498 = fadd float %1497, -1.000000e+00
  %1499 = fmul float %1491, 2.000000e+00
  %1500 = fmul float %1499, %1489
  %1501 = fmul float %1485, 0x3FC47AE140000000
  %1502 = fsub float 0x3FE9581060000000, %1501
  %1503 = fmul float %1489, 0x3FC0E56040000000
  %1504 = fadd float %1502, %1503
  %1505 = fmul float %1486, 0x3FD9EB8520000000
  %1506 = fsub float %1504, %1505
  %1507 = fmul float %1491, 0x3FB47AE140000000
  %1508 = fadd float %1507, %1506
  %1509 = fmul float %1485, 0x3FADCC6400000000
  %1510 = fsub float 1.000000e+00, %1509
  %1511 = fmul float %1489, 0x3F9A6B50C0000000
  %1512 = fsub float %1510, %1511
  %1513 = fmul float %1494, 0x3FC13DD980000000
  %1514 = fsub float %1512, %1513
  %1515 = fmul float %1498, 0x3F9D97F620000000
  %1516 = fadd float %1515, %1514
  %1517 = fmul float %1486, 0x3FC2E147A0000000
  %1518 = fsub float %1516, %1517
  %1519 = fmul float %1491, 0x3F9F8A0900000000
  %1520 = fsub float %1518, %1519
  %1521 = fmul float %1496, 0x3FA3B645A0000000
  %1522 = fadd float %1521, %1520
  %1523 = fmul float %1500, 0x3F83A92A40000000
  %1524 = fadd float %1523, %1522
  %1525 = fmul float %1524, 0x4045567FE0000000
  %1526 = fmul float %1484, %1525
  %1527 = call float @dx.op.binary.f32(i32 35, float %1526, float 0.000000e+00), !dx.precise !20
  %1528 = call float @dx.op.unary.f32(i32 23, float %1527), !dx.precise !20
  %1529 = fmul float %1528, 0x3FE2C8B440000000
  %1530 = call float @dx.op.unary.f32(i32 21, float %1529), !dx.precise !20
  %1531 = fmul float %1530, %1508
  br label %1532
; <label>:1532
  %1533 = phi float [ %1531, %1482 ], [ 0.000000e+00, %1392 ]
  %1534 = fadd float %1480, %1533
  %1535 = fmul float %1430, %1427
  %1536 = fmul float %1430, %1428
  %1537 = fmul float %1430, %1429
  %1538 = call float @dx.op.binary.f32(i32 35, float %1535, float 0.000000e+00), !dx.precise !20
  %1539 = call float @dx.op.binary.f32(i32 35, float %1536, float 0.000000e+00), !dx.precise !20
  %1540 = call float @dx.op.binary.f32(i32 35, float %1537, float 0.000000e+00), !dx.precise !20
  %1541 = call float @dx.op.unary.f32(i32 23, float %1538), !dx.precise !20
  %1542 = call float @dx.op.unary.f32(i32 23, float %1539), !dx.precise !20
  %1543 = call float @dx.op.unary.f32(i32 23, float %1540), !dx.precise !20
  %1544 = fmul float %1541, 0x3FDAE147A0000000
  %1545 = fmul float %1542, 0x3FDAE147A0000000
  %1546 = fmul float %1543, 0x3FDAE147A0000000
  %1547 = call float @dx.op.unary.f32(i32 21, float %1544), !dx.precise !20
  %1548 = call float @dx.op.unary.f32(i32 21, float %1545), !dx.precise !20
  %1549 = call float @dx.op.unary.f32(i32 21, float %1546), !dx.precise !20
  %1550 = fmul float %1547, 4.000000e+02
  %1551 = fmul float %1548, 4.000000e+02
  %1552 = fmul float %1549, 4.000000e+02
  %1553 = fadd float %1547, 0x403B2147A0000000
  %1554 = fadd float %1548, 0x403B2147A0000000
  %1555 = fadd float %1549, 0x403B2147A0000000
  %1556 = fdiv float %1550, %1553
  %1557 = fdiv float %1551, %1554
  %1558 = fdiv float %1552, %1555
  %1559 = fadd float %1556, 0x3FB99999A0000000
  %1560 = fadd float %1557, 0x3FB99999A0000000
  %1561 = fadd float %1558, 0x3FB99999A0000000
  %1562 = fmul float %1560, 0x3FF1745D20000000
  %1563 = fsub float %1559, %1562
  %1564 = fmul float %1561, 0x3FB745D180000000
  %1565 = fadd float %1563, %1564
  %1566 = fadd float %1559, %1560
  %1567 = fmul float %1561, 2.000000e+00
  %1568 = fsub float %1566, %1567
  %1569 = fmul float %1568, 0x3FBC71C720000000
  %1570 = fmul float %1565, %1565
  %1571 = fmul float %1569, %1569
  %1572 = fadd float %1570, %1571
  %1573 = fmul float %1559, 2.000000e+00
  %1574 = fadd float %1573, %1560
  %1575 = fmul float %1561, 0x3FA99999A0000000
  %1576 = fadd float %1574, %1575
  %1577 = fadd float %1576, 0xBFD3851EC0000000
  %1578 = fmul float %1577, 0x3FF0013EC0000000
  %1579 = call float @dx.op.binary.f32(i32 35, float %1578, float 0x3EB0C6F7A0000000), !dx.precise !20
  %1580 = fmul float %1579, 0x3FA021A440000000
  %1581 = call float @dx.op.unary.f32(i32 23, float %1580), !dx.precise !20
  %1582 = fmul float %1581, 0x3FF23161A0000000
  %1583 = call float @dx.op.unary.f32(i32 21, float %1582), !dx.precise !20
  %1584 = fmul float %1583, 1.000000e+02
  %1585 = fcmp ogt float %1572, 0x3AF357C2A0000000
  br i1 %1585, label %1586, label %1636
; <label>:1586
  %1587 = call float @dx.op.unary.f32(i32 25, float %1572), !dx.precise !20
  %1588 = fmul float %1572, %1587
  %1589 = fmul float %1565, %1587
  %1590 = fmul float %1569, %1587
  %1591 = fmul float %1589, 2.000000e+00
  %1592 = fmul float %1589, %1591
  %1593 = fadd float %1592, -1.000000e+00
  %1594 = fmul float %1590, 2.000000e+00
  %1595 = fmul float %1589, %1594
  %1596 = fmul float %1593, 2.000000e+00
  %1597 = fadd float %1596, -1.000000e+00
  %1598 = fmul float %1589, %1597
  %1599 = fadd float %1596, 1.000000e+00
  %1600 = fmul float %1590, %1599
  %1601 = fmul float %1593, %1596
  %1602 = fadd float %1601, -1.000000e+00
  %1603 = fmul float %1595, 2.000000e+00
  %1604 = fmul float %1603, %1593
  %1605 = fmul float %1589, 0x3FC47AE140000000
  %1606 = fsub float 0x3FE9581060000000, %1605
  %1607 = fmul float %1593, 0x3FC0E56040000000
  %1608 = fadd float %1606, %1607
  %1609 = fmul float %1590, 0x3FD9EB8520000000
  %1610 = fsub float %1608, %1609
  %1611 = fmul float %1595, 0x3FB47AE140000000
  %1612 = fadd float %1611, %1610
  %1613 = fmul float %1589, 0x3FADCC6400000000
  %1614 = fsub float 1.000000e+00, %1613
  %1615 = fmul float %1593, 0x3F9A6B50C0000000
  %1616 = fsub float %1614, %1615
  %1617 = fmul float %1598, 0x3FC13DD980000000
  %1618 = fsub float %1616, %1617
  %1619 = fmul float %1602, 0x3F9D97F620000000
  %1620 = fadd float %1619, %1618
  %1621 = fmul float %1590, 0x3FC2E147A0000000
  %1622 = fsub float %1620, %1621
  %1623 = fmul float %1595, 0x3F9F8A0900000000
  %1624 = fsub float %1622, %1623
  %1625 = fmul float %1600, 0x3FA3B645A0000000
  %1626 = fadd float %1625, %1624
  %1627 = fmul float %1604, 0x3F83A92A40000000
  %1628 = fadd float %1627, %1626
  %1629 = fmul float %1628, 0x4045567FE0000000
  %1630 = fmul float %1588, %1629
  %1631 = call float @dx.op.binary.f32(i32 35, float %1630, float 0.000000e+00), !dx.precise !20
  %1632 = call float @dx.op.unary.f32(i32 23, float %1631), !dx.precise !20
  %1633 = fmul float %1632, 0x3FE2C8B440000000
  %1634 = call float @dx.op.unary.f32(i32 21, float %1633), !dx.precise !20
  %1635 = fmul float %1634, %1612
  br label %1636
; <label>:1636
  %1637 = phi float [ %1635, %1586 ], [ 0.000000e+00, %1532 ]
  %1638 = fadd float %1584, %1637
  %1639 = fcmp ogt float %1534, %1638
  br i1 %1639, label %1640, label %1662
; <label>:1640
  %1641 = call float @dx.op.binary.f32(i32 35, float %1430, float 0.000000e+00), !dx.precise !20
  %1642 = call float @dx.op.unary.f32(i32 23, float %1641), !dx.precise !20
  %1643 = fmul float %1642, 0x3FDAE147A0000000
  %1644 = call float @dx.op.unary.f32(i32 21, float %1643), !dx.precise !20
  %1645 = fadd float %1644, 0x403B2147A0000000
  %1646 = fdiv float 0x4026CA08E0000000, %1645
  %1647 = call float @dx.op.binary.f32(i32 35, float %1638, float 0x3EB0C6F7A0000000), !dx.precise !20
  %1648 = fdiv float 1.000000e+00, %1647
  %1649 = fmul float %1584, 0x3FF23161A0000000
  %1650 = fmul float %1637, 0x3FE2C8B440000000
  %1651 = fadd float %1649, %1650
  %1652 = fmul float %1651, %1646
  %1653 = fmul float %1652, %1648
  %1654 = call float @dx.op.binary.f32(i32 35, float %1653, float 0x3FC3333340000000), !dx.precise !20
  %1655 = fdiv float 1.000000e+00, %1654
  %1656 = fmul float %1534, %1648
  %1657 = call float @dx.op.binary.f32(i32 35, float %1656, float 1.000000e+00), !dx.precise !20
  %1658 = call float @dx.op.unary.f32(i32 23, float %1657), !dx.precise !20
  %1659 = fmul float %1655, %1658
  %1660 = call float @dx.op.unary.f32(i32 21, float %1659), !dx.precise !20
  %1661 = fadd float %1660, -1.000000e+00
  br label %1662
; <label>:1662
  %1663 = phi float [ %1661, %1640 ], [ 0.000000e+00, %1636 ]
  %1664 = call float @dx.op.binary.f32(i32 35, float %1663, float 0.000000e+00), !dx.precise !20
  %1665 = fcmp ogt float %1664, 0.000000e+00
  br i1 %1665, label %1666, label %1677
; <label>:1666
  %1667 = call float @dx.op.binary.f32(i32 35, float %1389, float 0x3D71979980000000), !dx.precise !20
  %1668 = fdiv float %95, %1667
  %1669 = fadd float %1668, -1.000000e+00
  %1670 = fmul float %1664, %1669
  %1671 = fadd float %1664, %1669
  %1672 = fdiv float %1670, %1671
  %1673 = fadd float %1672, 1.000000e+00
  %1674 = fmul float %1382, %1673
  %1675 = fmul float %1383, %1673
  %1676 = fmul float %1384, %1673
  br label %1677
; <label>:1677
  %1678 = phi float [ %1674, %1666 ], [ %1382, %1662 ], [ %1382, %1387 ], [ %1382, %1381 ]
  %1679 = phi float [ %1675, %1666 ], [ %1383, %1662 ], [ %1383, %1387 ], [ %1383, %1381 ]
  %1680 = phi float [ %1676, %1666 ], [ %1384, %1662 ], [ %1384, %1387 ], [ %1384, %1381 ]
  %1681 = call float @dx.op.binary.f32(i32 35, float %1678, float 0.000000e+00), !dx.precise !20
  %1682 = call float @dx.op.binary.f32(i32 35, float %1679, float 0.000000e+00), !dx.precise !20
  %1683 = call float @dx.op.binary.f32(i32 35, float %1680, float 0.000000e+00), !dx.precise !20
  %1684 = call float @dx.op.binary.f32(i32 36, float %1681, float %95), !dx.precise !20
  %1685 = call float @dx.op.binary.f32(i32 36, float %1682, float %95), !dx.precise !20
  %1686 = call float @dx.op.binary.f32(i32 36, float %1683, float %95), !dx.precise !20
  %1687 = fmul float %133, %1684
  %1688 = call float @dx.op.tertiary.f32(i32 46, float %136, float %1685, float %1687), !dx.precise !20
  %1689 = call float @dx.op.tertiary.f32(i32 46, float %139, float %1686, float %1688), !dx.precise !20
  %1690 = fmul float %134, %1684
  %1691 = call float @dx.op.tertiary.f32(i32 46, float %137, float %1685, float %1690), !dx.precise !20
  %1692 = call float @dx.op.tertiary.f32(i32 46, float %140, float %1686, float %1691), !dx.precise !20
  %1693 = fmul float %135, %1684
  %1694 = call float @dx.op.tertiary.f32(i32 46, float %138, float %1685, float %1693), !dx.precise !20
  %1695 = call float @dx.op.tertiary.f32(i32 46, float %141, float %1686, float %1694), !dx.precise !20
  br label %1696
; <label>:1696
  %1697 = phi float [ %735, %734 ], [ %952, %951 ], [ %996, %994 ], [ %1689, %1677 ], [ 0.000000e+00, %371 ], [ 0.000000e+00, %936 ]
  %1698 = phi float [ %95, %734 ], [ %95, %951 ], [ %995, %994 ], [ %1692, %1677 ], [ 0.000000e+00, %371 ], [ 0.000000e+00, %936 ]
  %1699 = phi float [ %736, %734 ], [ %953, %951 ], [ %997, %994 ], [ %1695, %1677 ], [ 0.000000e+00, %371 ], [ 0.000000e+00, %936 ]
  %1700 = fmul float %1697, 0x3FFA91C200000000
  %1701 = call float @dx.op.tertiary.f32(i32 46, float 0xBFD42DCD80000000, float %1698, float %1700), !dx.precise !20
  %1702 = call float @dx.op.tertiary.f32(i32 46, float 0xBFCEE9C720000000, float %1699, float %1701), !dx.precise !20
  %1703 = fmul float %1697, 0xBFE51E1D40000000
  %1704 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF9BBF8E0000000, float %1698, float %1703), !dx.precise !20
  %1705 = call float @dx.op.tertiary.f32(i32 46, float 0x3F91B6B900000000, float %1699, float %1704), !dx.precise !20
  %1706 = fmul float %1697, 0x3F826FF080000000
  %1707 = call float @dx.op.tertiary.f32(i32 46, float 0xBF6D384800000000, float %1698, float %1706), !dx.precise !20
  %1708 = call float @dx.op.tertiary.f32(i32 46, float 0x3FED3C90E0000000, float %1699, float %1707), !dx.precise !20
  %1709 = fmul float %1702, 4.800000e+01
  %1710 = fmul float %1705, 4.800000e+01
  %1711 = fmul float %1708, 4.800000e+01
  %1712 = fcmp ogt float %57, 0.000000e+00
  br i1 %1712, label %1713, label %1896
; <label>:1713
  %1714 = fmul float %1709, 0x3FF069C720000000
  %1715 = call float @dx.op.tertiary.f32(i32 46, float 0xBF9488D240000000, float %1710, float %1714), !dx.precise !20
  %1716 = call float @dx.op.tertiary.f32(i32 46, float 0xBF77A40000000000, float %1711, float %1715), !dx.precise !20
  %1717 = fmul float %1709, 0xBF624DE8C0000000
  %1718 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF012C940000000, float %1710, float %1717), !dx.precise !20
  %1719 = call float @dx.op.tertiary.f32(i32 46, float 0xBF6344C000000000, float %1711, float %1718), !dx.precise !20
  %1720 = fmul float %1709, 0xBF7488E120000000
  %1721 = call float @dx.op.tertiary.f32(i32 46, float 0xBF99E5A3E0000000, float %1710, float %1720), !dx.precise !20
  %1722 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF07C1FA0000000, float %1711, float %1721), !dx.precise !20
  %1723 = fmul float %1716, 0x3FDA600000000000
  %1724 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE0C40000000000, float %1719, float %1723), !dx.precise !20
  %1725 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB0600000000000, float %1722, float %1724), !dx.precise !20
  %1726 = fmul float %1716, 0x3FC5580000000000
  %1727 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE70E0000000000, float %1719, float %1726), !dx.precise !20
  %1728 = call float @dx.op.tertiary.f32(i32 46, float 0x3FBCE00000000000, float %1722, float %1727), !dx.precise !20
  %1729 = fmul float %1716, 0x3F98C00000000000
  %1730 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB3500000000000, float %1719, float %1729), !dx.precise !20
  %1731 = call float @dx.op.tertiary.f32(i32 46, float 0x3FECD00000000000, float %1722, float %1730), !dx.precise !20
  %1732 = fmul float %1725, 0x4000AAAAA0000000
  %1733 = fmul float %1728, 0x4000AAAAA0000000
  %1734 = fmul float %1731, 0x4000AAAAA0000000
  %1735 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %1732), !dx.precise !20
  %1736 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %1733), !dx.precise !20
  %1737 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %1734), !dx.precise !20
  %1738 = call float @dx.op.binary.f32(i32 35, float %1735, float 0.000000e+00), !dx.precise !20
  %1739 = call float @dx.op.binary.f32(i32 35, float %1736, float 0.000000e+00), !dx.precise !20
  %1740 = call float @dx.op.binary.f32(i32 35, float %1737, float 0.000000e+00), !dx.precise !20
  %1741 = fmul float %1738, 0x3F1A36E2E0000000
  %1742 = fmul float %1739, 0x3F1A36E2E0000000
  %1743 = fmul float %1740, 0x3F1A36E2E0000000
  %1744 = call float @dx.op.unary.f32(i32 23, float %1741), !dx.precise !20
  %1745 = call float @dx.op.unary.f32(i32 23, float %1742), !dx.precise !20
  %1746 = call float @dx.op.unary.f32(i32 23, float %1743), !dx.precise !20
  %1747 = fmul float %1744, 0x3FC4640000000000
  %1748 = fmul float %1745, 0x3FC4640000000000
  %1749 = fmul float %1746, 0x3FC4640000000000
  %1750 = call float @dx.op.unary.f32(i32 21, float %1747), !dx.precise !20
  %1751 = call float @dx.op.unary.f32(i32 21, float %1748), !dx.precise !20
  %1752 = call float @dx.op.unary.f32(i32 21, float %1749), !dx.precise !20
  %1753 = fmul float %1750, 0x4032DA0000000000
  %1754 = fmul float %1751, 0x4032DA0000000000
  %1755 = fmul float %1752, 0x4032DA0000000000
  %1756 = fadd float %1753, 8.359375e-01
  %1757 = fadd float %1754, 8.359375e-01
  %1758 = fadd float %1755, 8.359375e-01
  %1759 = fmul float %1750, 1.868750e+01
  %1760 = fmul float %1751, 1.868750e+01
  %1761 = fmul float %1752, 1.868750e+01
  %1762 = fadd float %1759, 1.000000e+00
  %1763 = fadd float %1760, 1.000000e+00
  %1764 = fadd float %1761, 1.000000e+00
  %1765 = fdiv float %1756, %1762
  %1766 = fdiv float %1757, %1763
  %1767 = fdiv float %1758, %1764
  %1768 = call float @dx.op.unary.f32(i32 23, float %1765), !dx.precise !20
  %1769 = call float @dx.op.unary.f32(i32 23, float %1766), !dx.precise !20
  %1770 = call float @dx.op.unary.f32(i32 23, float %1767), !dx.precise !20
  %1771 = fmul float %1768, 7.884375e+01
  %1772 = fmul float %1769, 7.884375e+01
  %1773 = fmul float %1770, 7.884375e+01
  %1774 = call float @dx.op.unary.f32(i32 21, float %1771), !dx.precise !20
  %1775 = call float @dx.op.unary.f32(i32 21, float %1772), !dx.precise !20
  %1776 = call float @dx.op.unary.f32(i32 21, float %1773), !dx.precise !20
  %1777 = fmul float %1774, 5.000000e-01
  %1778 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %1775, float %1777), !dx.precise !20
  %1779 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %1776, float %1778), !dx.precise !20
  %1780 = fmul float %1774, 0x3FF9D20000000000
  %1781 = call float @dx.op.tertiary.f32(i32 46, float 0xC00A968000000000, float %1775, float %1780), !dx.precise !20
  %1782 = call float @dx.op.tertiary.f32(i32 46, float 0x3FFB5B0000000000, float %1776, float %1781), !dx.precise !20
  %1783 = fmul float %1774, 0x4011834000000000
  %1784 = call float @dx.op.tertiary.f32(i32 46, float 0xC010FB8000000000, float %1775, float %1783), !dx.precise !20
  %1785 = call float @dx.op.tertiary.f32(i32 46, float 0xBFC0F80000000000, float %1776, float %1784), !dx.precise !20
  %1786 = call float @dx.op.dot3.f32(i32 55, float %1709, float %1710, float %1711, float 0x3FD16C3200000000, float 0x3FE59213E0000000, float 0x3FAB7D3140000000), !dx.precise !20
  %1787 = call float @dx.op.binary.f32(i32 35, float 0x3E45798EE0000000, float %1786), !dx.precise !20
  %1788 = fdiv float %1787, 0x4013333340000000
  %1789 = call float @dx.op.unary.f32(i32 23, float %1788), !dx.precise !20
  %1790 = fsub float %67, %66
  %1791 = fsub float %1789, %66
  %1792 = fdiv float %1791, %1790
  %1793 = call float @dx.op.unary.f32(i32 7, float %1792), !dx.precise !20
  %1794 = fmul float %1793, 2.000000e+00
  %1795 = fsub float 3.000000e+00, %1794
  %1796 = fmul float %1793, %1795
  %1797 = fmul float %1793, %1796
  %1798 = fsub float %72, %71
  %1799 = fsub float %1789, %71
  %1800 = fdiv float %1799, %1798
  %1801 = call float @dx.op.unary.f32(i32 7, float %1800), !dx.precise !20
  %1802 = fmul float %1801, 2.000000e+00
  %1803 = fsub float 3.000000e+00, %1802
  %1804 = fmul float %1801, %1803
  %1805 = fmul float %1801, %1804
  %1806 = fsub float 1.000000e+00, %1805
  %1807 = fmul float %1797, %1806
  %1808 = fmul float %75, 0x3FD32E4120000000
  %1809 = fmul float %1782, %1782
  %1810 = fmul float %1785, %1785
  %1811 = fadd float %1809, %1810
  %1812 = call float @dx.op.unary.f32(i32 24, float %1811), !dx.precise !20
  %1813 = call float @dx.op.binary.f32(i32 35, float %1779, float %1808), !dx.precise !20
  %1814 = call float @dx.op.binary.f32(i32 35, float %1813, float 0x3F1A36E2E0000000), !dx.precise !20
  %1815 = fdiv float %1812, %1814
  %1816 = fsub float %62, %61
  %1817 = fsub float %1815, %61
  %1818 = fdiv float %1817, %1816
  %1819 = call float @dx.op.unary.f32(i32 7, float %1818), !dx.precise !20
  %1820 = fmul float %1819, 2.000000e+00
  %1821 = fsub float 3.000000e+00, %1820
  %1822 = fmul float %1819, %1821
  %1823 = fmul float %1819, %1822
  %1824 = fsub float 1.000000e+00, %1823
  %1825 = fmul float %57, %1807
  %1826 = fmul float %1825, %1824
  %1827 = fadd float %1826, 1.000000e+00
  %1828 = fmul float %1782, %1827
  %1829 = fmul float %1785, %1827
  %1830 = call float @dx.op.tertiary.f32(i32 46, float 0x3F81A19D60000000, float %1828, float %1779), !dx.precise !20
  %1831 = call float @dx.op.tertiary.f32(i32 46, float 0x3FBC6C7000000000, float %1829, float %1830), !dx.precise !20
  %1832 = call float @dx.op.tertiary.f32(i32 46, float 0xBF81A19D60000000, float %1828, float %1779), !dx.precise !20
  %1833 = call float @dx.op.tertiary.f32(i32 46, float 0xBFBC6C7000000000, float %1829, float %1832), !dx.precise !20
  %1834 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE1EBC6E0000000, float %1828, float %1779), !dx.precise !20
  %1835 = call float @dx.op.tertiary.f32(i32 46, float 0xBFD48527E0000000, float %1829, float %1834), !dx.precise !20
  %1836 = call float @dx.op.unary.f32(i32 7, float %1831), !dx.precise !20
  %1837 = call float @dx.op.unary.f32(i32 7, float %1833), !dx.precise !20
  %1838 = call float @dx.op.unary.f32(i32 7, float %1835), !dx.precise !20
  %1839 = call float @dx.op.unary.f32(i32 23, float %1836), !dx.precise !20
  %1840 = call float @dx.op.unary.f32(i32 23, float %1837), !dx.precise !20
  %1841 = call float @dx.op.unary.f32(i32 23, float %1838), !dx.precise !20
  %1842 = fmul float %1839, 0x3F89F9B580000000
  %1843 = fmul float %1840, 0x3F89F9B580000000
  %1844 = fmul float %1841, 0x3F89F9B580000000
  %1845 = call float @dx.op.unary.f32(i32 21, float %1842), !dx.precise !20
  %1846 = call float @dx.op.unary.f32(i32 21, float %1843), !dx.precise !20
  %1847 = call float @dx.op.unary.f32(i32 21, float %1844), !dx.precise !20
  %1848 = fadd float %1845, -8.359375e-01
  %1849 = fadd float %1846, -8.359375e-01
  %1850 = fadd float %1847, -8.359375e-01
  %1851 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %1848), !dx.precise !20
  %1852 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %1849), !dx.precise !20
  %1853 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %1850), !dx.precise !20
  %1854 = fmul float %1845, 1.868750e+01
  %1855 = fmul float %1846, 1.868750e+01
  %1856 = fmul float %1847, 1.868750e+01
  %1857 = fsub float 0x4032DA0000000000, %1854
  %1858 = fsub float 0x4032DA0000000000, %1855
  %1859 = fsub float 0x4032DA0000000000, %1856
  %1860 = fdiv float %1851, %1857
  %1861 = fdiv float %1852, %1858
  %1862 = fdiv float %1853, %1859
  %1863 = call float @dx.op.unary.f32(i32 23, float %1860), !dx.precise !20
  %1864 = call float @dx.op.unary.f32(i32 23, float %1861), !dx.precise !20
  %1865 = call float @dx.op.unary.f32(i32 23, float %1862), !dx.precise !20
  %1866 = fmul float %1863, 0x40191C0D60000000
  %1867 = fmul float %1864, 0x40191C0D60000000
  %1868 = fmul float %1865, 0x40191C0D60000000
  %1869 = call float @dx.op.unary.f32(i32 21, float %1866), !dx.precise !20
  %1870 = call float @dx.op.unary.f32(i32 21, float %1867), !dx.precise !20
  %1871 = call float @dx.op.unary.f32(i32 21, float %1868), !dx.precise !20
  %1872 = fmul float %1869, 1.000000e+04
  %1873 = fmul float %1870, 1.000000e+04
  %1874 = fmul float %1871, 1.000000e+04
  %1875 = fmul float %1872, 0x400B7E2BA0000000
  %1876 = call float @dx.op.tertiary.f32(i32 46, float 0xC0040D36C0000000, float %1873, float %1875), !dx.precise !20
  %1877 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB1E163C0000000, float %1874, float %1876), !dx.precise !20
  %1878 = fmul float %1872, 0xBFE9529260000000
  %1879 = call float @dx.op.tertiary.f32(i32 46, float 0x3FFFBCD3E0000000, float %1873, float %1878), !dx.precise !20
  %1880 = call float @dx.op.tertiary.f32(i32 46, float 0xBFC89C5520000000, float %1874, float %1879), !dx.precise !20
  %1881 = fmul float %1872, 0xBF9A929C40000000
  %1882 = call float @dx.op.tertiary.f32(i32 46, float 0xBFB95268C0000000, float %1873, float %1881), !dx.precise !20
  %1883 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF1FF7100000000, float %1874, float %1882), !dx.precise !20
  %1884 = fmul float %1877, 0x3FEF325720000000
  %1885 = call float @dx.op.tertiary.f32(i32 46, float 0x3F9411CAC0000000, float %1880, float %1884), !dx.precise !20
  %1886 = call float @dx.op.tertiary.f32(i32 46, float 0x3F768D5800000000, float %1883, float %1885), !dx.precise !20
  %1887 = fmul float %1877, 0x3F61DAC740000000
  %1888 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEFDB6D40000000, float %1880, float %1887), !dx.precise !20
  %1889 = call float @dx.op.tertiary.f32(i32 46, float 0x3F62B7F400000000, float %1883, float %1888), !dx.precise !20
  %1890 = fmul float %1877, 0x3F73A64540000000
  %1891 = call float @dx.op.tertiary.f32(i32 46, float 0x3F991EEBA0000000, float %1880, float %1890), !dx.precise !20
  %1892 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEF0FBC40000000, float %1883, float %1891), !dx.precise !20
  %1893 = fdiv float %1886, 0x4000AAAAA0000000
  %1894 = fdiv float %1889, 0x4000AAAAA0000000
  %1895 = fdiv float %1892, 0x4000AAAAA0000000
  br label %1896
; <label>:1896
  %1897 = phi float [ %1893, %1713 ], [ %1709, %1696 ]
  %1898 = phi float [ %1894, %1713 ], [ %1710, %1696 ]
  %1899 = phi float [ %1895, %1713 ], [ %1711, %1696 ]
  %1900 = fdiv float %1897, 4.800000e+01
  %1901 = fdiv float %1898, 4.800000e+01
  %1902 = fdiv float %1899, 4.800000e+01
  br label %4747
; <label>:1903
  %1904 = icmp eq i32 %79, 3
  br i1 %1904, label %1905, label %2727
; <label>:1905
  %1906 = fdiv float %42, 0x3FEDC28F60000000
  %1907 = call %dx.types.CBufRet.f32 @dx.op.cbufferLoadLegacy.f32(i32 59, %dx.types.Handle %2, i32 2)
  %1908 = extractvalue %dx.types.CBufRet.f32 %1907, 0
  %1909 = fmul float %1906, %1908
  %1910 = extractvalue %dx.types.CBufRet.f32 %86, 3
  %1911 = extractvalue %dx.types.CBufRet.f32 %86, 2
  %1912 = extractvalue %dx.types.CBufRet.f32 %86, 1
  %1913 = fmul float %39, 0x3FF8E76C80000000
  %1914 = fmul float %39, 0xC00A9E6A00000000
  %1915 = call float @dx.op.unary.f32(i32 21, float %1914), !dx.precise !20
  %1916 = fdiv float %85, %82
  %1917 = call float @dx.op.binary.f32(i32 35, float %1916, float 0x3FC70A45E0000000), !dx.precise !20
  %1918 = fdiv float %1917, 0x3FC70A3D80000000
  %1919 = call float @dx.op.unary.f32(i32 23, float %1918), !dx.precise !20
  %1920 = fmul float %1919, 0x3FD3441360000000
  %1921 = fdiv float 0x3FFD9999A0000000, %1920
  %1922 = call float @dx.op.binary.f32(i32 35, float %1921, float 1.000000e+00), !dx.precise !20
  %1923 = fdiv float 0x3FC70A3D80000000, %1917
  %1924 = call float @dx.op.unary.f32(i32 23, float %1923), !dx.precise !20
  %1925 = fmul float %1922, %1924
  %1926 = call float @dx.op.unary.f32(i32 21, float %1925), !dx.precise !20
  %1927 = fdiv float %1915, %1917
  %1928 = call float @dx.op.unary.f32(i32 23, float %1927), !dx.precise !20
  %1929 = fmul float %1922, %1928
  %1930 = call float @dx.op.unary.f32(i32 21, float %1929), !dx.precise !20
  %1931 = fsub float 1.000000e+00, %1930
  %1932 = fdiv float %1931, %1913
  %1933 = fdiv float %1915, 0x3FC70A3D80000000
  %1934 = call float @dx.op.unary.f32(i32 23, float %1933), !dx.precise !20
  %1935 = fmul float %1932, %1934
  %1936 = call float @dx.op.unary.f32(i32 21, float %1935), !dx.precise !20
  %1937 = fdiv float %1932, %1922
  %1938 = fsub float 1.000000e+00, %1926
  %1939 = fdiv float %1938, %1931
  %1940 = call float @dx.op.unary.f32(i32 23, float %1939), !dx.precise !20
  %1941 = fmul float %1937, %1940
  %1942 = call float @dx.op.unary.f32(i32 21, float %1941), !dx.precise !20
  %1943 = fmul float %1936, %1942
  %1944 = fmul float %88, %1943
  %1945 = call float @dx.op.binary.f32(i32 35, float %1912, float 0x3F1A36E2E0000000), !dx.precise !20
  %1946 = call float @dx.op.binary.f32(i32 35, float %1911, float 0.000000e+00), !dx.precise !20
  %1947 = call float @dx.op.binary.f32(i32 35, float %1910, float 0x3F1A36E2E0000000), !dx.precise !20
  %1948 = call float @dx.op.binary.f32(i32 35, float %1909, float 0.000000e+00), !dx.precise !20
  %1949 = fmul float %1948, 0x3FECCCCCC0000000
  %1950 = fmul float %1913, %1938
  %1951 = fdiv float %1950, %1931
  %1952 = fmul float %26, 0x40042C69E0000000
  %1953 = call float @dx.op.tertiary.f32(i32 46, float 0xBFF22566A0000000, float %29, float %1952), !dx.precise !20
  %1954 = call float @dx.op.tertiary.f32(i32 46, float 0xBFD8CDB440000000, float %32, float %1953), !dx.precise !20
  %1955 = fmul float %26, 0xBFD1B1D860000000
  %1956 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF5F6A860000000, float %29, float %1955), !dx.precise !20
  %1957 = call float @dx.op.tertiary.f32(i32 46, float 0xBFB8A32140000000, float %32, float %1956), !dx.precise !20
  %1958 = fmul float %26, 0xBF8F7E8AA0000000
  %1959 = call float @dx.op.tertiary.f32(i32 46, float 0xBFC394B220000000, float %29, float %1958), !dx.precise !20
  %1960 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF2B19360000000, float %32, float %1959), !dx.precise !20
  %1961 = call float @dx.op.binary.f32(i32 35, float %1947, float 0x3F1A36E2E0000000), !dx.precise !20
  %1962 = fmul float %1944, %1954
  %1963 = fmul float %1944, %1957
  %1964 = fmul float %1944, %1960
  %1965 = fmul float %1962, 0x3FD16EBFE0000000
  %1966 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE4FC31E0000000, float %1963, float %1965), !dx.precise !20
  %1967 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB2637240000000, float %1964, float %1966), !dx.precise !20
  %1968 = fmul float %1962, 0x3FB960B3A0000000
  %1969 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE8E18B60000000, float %1963, float %1968), !dx.precise !20
  %1970 = call float @dx.op.tertiary.f32(i32 46, float 0x3FBF92F1E0000000, float %1964, float %1969), !dx.precise !20
  %1971 = fmul float %1962, 0x3F9B777640000000
  %1972 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB7B49DE0000000, float %1963, float %1971), !dx.precise !20
  %1973 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEC2DB0A0000000, float %1964, float %1972), !dx.precise !20
  %1974 = call float @dx.op.binary.f32(i32 35, float %1967, float 0.000000e+00), !dx.precise !20
  %1975 = call float @dx.op.binary.f32(i32 35, float %1970, float 0.000000e+00), !dx.precise !20
  %1976 = call float @dx.op.binary.f32(i32 35, float %1973, float 0.000000e+00), !dx.precise !20
  %1977 = fdiv float %1974, 0x3FC70A3D80000000
  %1978 = fdiv float %1975, 0x3FC70A3D80000000
  %1979 = fdiv float %1976, 0x3FC70A3D80000000
  %1980 = fcmp une float %1945, 1.000000e+00
  %1981 = fcmp une float %1946, 1.000000e+00
  %1982 = or i1 %1980, %1981
  br i1 %1982, label %1983, label %2062
; <label>:1983
  %1984 = call float @dx.op.dot3.f32(i32 55, float 0x3FE658ABA0000000, float 0x3FD34EA860000000, float 0.000000e+00, float %1977, float %1978, float %1979), !dx.precise !20
  %1985 = fmul float %1984, 0x3FC83385E0000000
  br i1 %1980, label %1986, label %2014
; <label>:1986
  %1987 = fdiv float %1985, 0x3FC83385E0000000
  %1988 = fcmp ogt float %1985, 0x3FC83385E0000000
  %1989 = call float @dx.op.unary.f32(i32 23, float %1987), !dx.precise !20
  br i1 %1988, label %1990, label %1993
; <label>:1990
  %1991 = fdiv float %1989, 0x40033952A0000000
  %1992 = call float @dx.op.unary.f32(i32 7, float %1991), !dx.precise !20
  br label %1993
; <label>:1993
  %1994 = phi float [ %1992, %1990 ], [ 0.000000e+00, %1986 ]
  %1995 = fmul float %1994, %1994
  %1996 = fmul float %1994, %1995
  %1997 = fmul float %1994, 6.000000e+00
  %1998 = fadd float %1997, -1.500000e+01
  %1999 = fmul float %1994, %1998
  %2000 = fadd float %1999, 1.000000e+01
  %2001 = fmul float %1996, %2000
  %2002 = fadd float %1945, -1.000000e+00
  %2003 = call float @dx.op.unary.f32(i32 6, float %2002), !dx.precise !20
  %2004 = fmul float %1989, %2003
  %2005 = call float @dx.op.unary.f32(i32 21, float %2004), !dx.precise !20
  %2006 = fcmp ogt float %1945, 1.000000e+00
  %2007 = fadd float %2005, -1.000000e+00
  %2008 = fmul float %2007, %2001
  %2009 = fadd float %2008, 1.000000e+00
  br i1 %2006, label %2010, label %2012
; <label>:2010
  %2011 = fmul float %1985, %2009
  br label %2014
; <label>:2012
  %2013 = fdiv float %1985, %2009
  br label %2014
; <label>:2014
  %2015 = phi float [ %1985, %1983 ], [ %2011, %2010 ], [ %2013, %2012 ]
  br i1 %1981, label %2016, label %2054
; <label>:2016
  %2017 = fdiv float %2015, 0x3FC83385E0000000
  %2018 = fcmp ogt float %2015, 0x3F883385E0000000
  br i1 %2018, label %2021, label %2019
; <label>:2019
  %2020 = call float @dx.op.unary.f32(i32 23, float %2017), !dx.precise !20
  br label %2025
; <label>:2021
  %2022 = call float @dx.op.unary.f32(i32 23, float %2017), !dx.precise !20
  %2023 = fmul float %2022, -2.500000e-01
  %2024 = call float @dx.op.unary.f32(i32 7, float %2023), !dx.precise !20
  br label %2025
; <label>:2025
  %2026 = phi float [ %2020, %2019 ], [ %2022, %2021 ]
  %2027 = phi float [ 1.000000e+00, %2019 ], [ %2024, %2021 ]
  %2028 = fmul float %2027, %2027
  %2029 = fmul float %2027, %2028
  %2030 = fmul float %2027, 6.000000e+00
  %2031 = fadd float %2030, -1.500000e+01
  %2032 = fmul float %2027, %2031
  %2033 = fadd float %2032, 1.000000e+01
  %2034 = fmul float %2029, %2033
  %2035 = fcmp ogt float %1946, 1.000000e+00
  br i1 %2035, label %2036, label %2043
; <label>:2036
  %2037 = fmul float %2015, 0x3FEEDB2640000000
  %2038 = fsub float 2.000000e+00, %1946
  %2039 = fmul float %2038, %2026
  %2040 = call float @dx.op.unary.f32(i32 21, float %2039), !dx.precise !20
  %2041 = fmul float %2040, 0x3F7BAF5A20000000
  %2042 = fadd float %2037, %2041
  br label %2049
; <label>:2043
  %2044 = fmul float %2015, 0x3FF0926CE0000000
  %2045 = fmul float %1946, %2026
  %2046 = call float @dx.op.unary.f32(i32 21, float %2045), !dx.precise !20
  %2047 = fmul float %2046, 0x3F7BAF5A20000000
  %2048 = fsub float %2044, %2047
  br label %2049
; <label>:2049
  %2050 = phi float [ %2042, %2036 ], [ %2048, %2043 ]
  %2051 = fsub float %2050, %2015
  %2052 = fmul float %2034, %2051
  %2053 = fadd float %2015, %2052
  br label %2054
; <label>:2054
  %2055 = phi float [ %2053, %2049 ], [ %2015, %2014 ]
  %2056 = fcmp une float %1985, 0.000000e+00
  br i1 %2056, label %2057, label %2062
; <label>:2057
  %2058 = fdiv float %2055, %1985
  %2059 = fmul float %1977, %2058
  %2060 = fmul float %1978, %2058
  %2061 = fmul float %1979, %2058
  br label %2062
; <label>:2062
  %2063 = phi float [ %2059, %2057 ], [ %1977, %2054 ], [ %1977, %1905 ]
  %2064 = phi float [ %2060, %2057 ], [ %1978, %2054 ], [ %1978, %1905 ]
  %2065 = phi float [ %2061, %2057 ], [ %1979, %2054 ], [ %1979, %1905 ]
  %2066 = fcmp une float %1949, %1961
  br i1 %2066, label %2067, label %2079
; <label>:2067
  %2068 = call float @dx.op.dot3.f32(i32 55, float 0x3FE658ABA0000000, float 0x3FD34EA860000000, float 0.000000e+00, float %2063, float %2064, float %2065), !dx.precise !20
  %2069 = fsub float %2063, %2068
  %2070 = fsub float %2064, %2068
  %2071 = fsub float %2065, %2068
  %2072 = fdiv float %1949, %1961
  %2073 = fmul float %2072, %2069
  %2074 = fmul float %2072, %2070
  %2075 = fmul float %2072, %2071
  %2076 = fadd float %2068, %2073
  %2077 = fadd float %2068, %2074
  %2078 = fadd float %2068, %2075
  br label %2079
; <label>:2079
  %2080 = phi float [ %2076, %2067 ], [ %2063, %2062 ]
  %2081 = phi float [ %2077, %2067 ], [ %2064, %2062 ]
  %2082 = phi float [ %2078, %2067 ], [ %2065, %2062 ]
  %2083 = fcmp oeq float %2080, 0.000000e+00
  %2084 = fcmp oeq float %2081, 0.000000e+00
  %2085 = fcmp oeq float %2082, 0.000000e+00
  %2086 = and i1 %2083, %2084
  %2087 = and i1 %2086, %2085
  br i1 %2087, label %2520, label %2088
; <label>:2088
  br i1 %2066, label %2089, label %2113
; <label>:2089
  %2090 = fcmp ole float %2080, 0.000000e+00
  %2091 = fcmp ole float %2081, 0.000000e+00
  %2092 = fcmp ole float %2082, 0.000000e+00
  %2093 = or i1 %2090, %2091
  %2094 = or i1 %2093, %2092
  br i1 %2094, label %2095, label %2117, !dx.controlflow.hints !29
; <label>:2095
  %2096 = call float @dx.op.binary.f32(i32 36, float %2081, float %2082), !dx.precise !20
  %2097 = call float @dx.op.binary.f32(i32 36, float %2080, float %2096), !dx.precise !20
  %2098 = fsub float %2080, %2097
  %2099 = fsub float %2081, %2097
  %2100 = fsub float %2082, %2097
  %2101 = fsub float 1.000000e+00, %2097
  %2102 = fdiv float %2098, %2101
  %2103 = fdiv float %2099, %2101
  %2104 = fdiv float %2100, %2101
  %2105 = fsub float -0.000000e+00, %2097
  %2106 = call float @dx.op.binary.f32(i32 35, float %2105, float 0.000000e+00), !dx.precise !20
  %2107 = fadd float %2102, %2106
  %2108 = fadd float %2103, %2106
  %2109 = fadd float %2104, %2106
  %2110 = call float @dx.op.binary.f32(i32 35, float %2107, float 0x3810000000000000), !dx.precise !20
  %2111 = call float @dx.op.binary.f32(i32 35, float %2108, float 0x3810000000000000), !dx.precise !20
  %2112 = call float @dx.op.binary.f32(i32 35, float %2109, float 0x3810000000000000), !dx.precise !20
  br label %2117
; <label>:2113
  %2114 = call float @dx.op.binary.f32(i32 35, float %2080, float 0x3810000000000000), !dx.precise !20
  %2115 = call float @dx.op.binary.f32(i32 35, float %2081, float 0x3810000000000000), !dx.precise !20
  %2116 = call float @dx.op.binary.f32(i32 35, float %2082, float 0x3810000000000000), !dx.precise !20
  br label %2117
; <label>:2117
  %2118 = phi float [ %2110, %2095 ], [ %2080, %2089 ], [ %2114, %2113 ]
  %2119 = phi float [ %2111, %2095 ], [ %2081, %2089 ], [ %2115, %2113 ]
  %2120 = phi float [ %2112, %2095 ], [ %2082, %2089 ], [ %2116, %2113 ]
  %2121 = fmul float %1951, %1961
  %2122 = call float @dx.op.unary.f32(i32 21, float %1924), !dx.precise !20
  %2123 = fsub float 1.000000e+00, %2122
  %2124 = fdiv float %2121, %2123
  %2125 = fcmp olt float %2118, %2119
  br i1 %2125, label %2126, label %2127
; <label>:2126
  br label %2127
; <label>:2127
  %2128 = phi float [ 0xC001948840000000, %2126 ], [ 0x4008BE1FE0000000, %2117 ]
  %2129 = phi float [ 0x3FF6801160000000, %2126 ], [ 0xBFCEF7E420000000, %2117 ]
  %2130 = phi float [ 0x3FA312CA40000000, %2126 ], [ 0xBFAB5DBE00000000, %2117 ]
  %2131 = phi float [ 0x4008BE1FE0000000, %2126 ], [ 0xC001948840000000, %2117 ]
  %2132 = phi float [ 0xBFCEF7E420000000, %2126 ], [ 0x3FF6801160000000, %2117 ]
  %2133 = phi float [ 0xBFAB5DBE00000000, %2126 ], [ 0x3FA312CA40000000, %2117 ]
  %2134 = phi float [ %2119, %2126 ], [ %2118, %2117 ]
  %2135 = phi float [ %2118, %2126 ], [ %2119, %2117 ]
  %2136 = phi float [ 0x3FD34EA860000000, %2126 ], [ 0x3FE658ABA0000000, %2117 ]
  %2137 = phi float [ 0x3FE658ABA0000000, %2126 ], [ 0x3FD34EA860000000, %2117 ]
  %2138 = fcmp olt float %2134, %2120
  br i1 %2138, label %2139, label %2140
; <label>:2139
  br label %2140
; <label>:2140
  %2141 = phi float [ 0x3FBACD0EC0000000, %2139 ], [ %2128, %2127 ]
  %2142 = phi float [ 0xBFC508A8A0000000, %2139 ], [ %2129, %2127 ]
  %2143 = phi float [ 0x3FF04257C0000000, %2139 ], [ %2130, %2127 ]
  %2144 = phi float [ %2128, %2139 ], [ 0x3FBACD0EC0000000, %2127 ]
  %2145 = phi float [ %2129, %2139 ], [ 0xBFC508A8A0000000, %2127 ]
  %2146 = phi float [ %2130, %2139 ], [ 0x3FF04257C0000000, %2127 ]
  %2147 = phi float [ %2120, %2139 ], [ %2134, %2127 ]
  %2148 = phi float [ %2134, %2139 ], [ %2120, %2127 ]
  %2149 = phi float [ 0.000000e+00, %2139 ], [ %2136, %2127 ]
  %2150 = phi float [ %2136, %2139 ], [ 0.000000e+00, %2127 ]
  %2151 = fdiv float 1.000000e+00, %2147
  %2152 = fmul float %2135, %2151
  %2153 = fmul float %2148, %2151
  %2154 = fmul float %2137, %2152
  %2155 = fadd float %2149, %2154
  %2156 = fmul float %2150, %2153
  %2157 = fadd float %2156, %2155
  %2158 = fmul float %2147, %2157
  %2159 = fcmp ogt float %2158, 0x39B4484C00000000
  %2160 = fcmp olt float %2158, 0x46293E5940000000
  %2161 = and i1 %2159, %2160
  br i1 %2161, label %2162, label %2164
; <label>:2162
  %2163 = call float @dx.op.unary.f32(i32 23, float %2158), !dx.precise !20
  br label %2168
; <label>:2164
  %2165 = call float @dx.op.unary.f32(i32 23, float %2157), !dx.precise !20
  %2166 = call float @dx.op.unary.f32(i32 23, float %2147), !dx.precise !20
  %2167 = fadd float %2165, %2166
  br label %2168
; <label>:2168
  %2169 = phi float [ %2163, %2162 ], [ %2167, %2164 ]
  %2170 = call float @dx.op.unary.f32(i32 23, float %2122), !dx.precise !20
  %2171 = call float @dx.op.unary.f32(i32 23, float %2123), !dx.precise !20
  %2172 = fsub float %2170, %2171
  %2173 = fmul float %2124, %2169
  %2174 = fadd float %2173, %2172
  %2175 = call float @dx.op.unary.f32(i32 6, float %2174), !dx.precise !20
  %2176 = fsub float -0.000000e+00, %2175
  %2177 = call float @dx.op.unary.f32(i32 21, float %2176), !dx.precise !20
  %2178 = fadd float %2177, 1.000000e+00
  %2179 = fdiv float 1.000000e+00, %2178
  %2180 = fmul float %2177, %2179
  %2181 = fcmp oge float %2174, 0.000000e+00
  %2182 = select i1 %2181, float %2179, float %2180
  %2183 = fcmp oeq float %2182, 0.000000e+00
  %2184 = fcmp oeq float %2182, 1.000000e+00
  %2185 = or i1 %2183, %2184
  br i1 %2185, label %2186, label %2188
; <label>:2186
  %2187 = fmul float %1917, %2182
  br label %2520
; <label>:2188
  %2189 = select i1 %2181, float %2180, float %2179
  %2190 = fmul float %2124, %2189
  %2191 = fcmp oge float %2152, 0x3810000000000000
  %2192 = fcmp oge float %2153, 0x3810000000000000
  %2193 = and i1 %2191, %2192
  br i1 %2193, label %2194, label %2197
; <label>:2194
  %2195 = call float @dx.op.unary.f32(i32 23, float %2152), !dx.precise !20
  %2196 = call float @dx.op.unary.f32(i32 23, float %2153), !dx.precise !20
  br label %2203
; <label>:2197
  %2198 = call float @dx.op.unary.f32(i32 23, float %2135), !dx.precise !20
  %2199 = call float @dx.op.unary.f32(i32 23, float %2148), !dx.precise !20
  %2200 = call float @dx.op.unary.f32(i32 23, float %2147), !dx.precise !20
  %2201 = fsub float %2198, %2200
  %2202 = fsub float %2199, %2200
  br label %2203
; <label>:2203
  %2204 = phi float [ %2195, %2194 ], [ %2201, %2197 ]
  %2205 = phi float [ %2196, %2194 ], [ %2202, %2197 ]
  %2206 = fmul float %2190, %2204
  %2207 = fmul float %2190, %2205
  %2208 = call float @dx.op.unary.f32(i32 21, float %2206), !dx.precise !20
  %2209 = call float @dx.op.unary.f32(i32 21, float %2207), !dx.precise !20
  %2210 = fmul float %2137, %2208
  %2211 = fadd float %2149, %2210
  %2212 = fmul float %2150, %2209
  %2213 = fadd float %2211, %2212
  %2214 = fcmp ogt float %2213, 0x3BC79CA100000000
  br i1 %2214, label %2215, label %2232, !dx.controlflow.hints !30
; <label>:2215
  %2216 = fdiv float %2182, %2213
  %2217 = fmul float %2131, %2208
  %2218 = fmul float %2132, %2208
  %2219 = fmul float %2133, %2208
  %2220 = fadd float %2141, %2217
  %2221 = fadd float %2142, %2218
  %2222 = fadd float %2143, %2219
  %2223 = fmul float %2144, %2209
  %2224 = fmul float %2145, %2209
  %2225 = fmul float %2146, %2209
  %2226 = fadd float %2220, %2223
  %2227 = fadd float %2221, %2224
  %2228 = fadd float %2222, %2225
  %2229 = fmul float %2226, %2216
  %2230 = fmul float %2227, %2216
  %2231 = fmul float %2228, %2216
  br label %2288
; <label>:2232
  %2233 = fcmp ogt float %2149, 0.000000e+00
  br i1 %2233, label %2234, label %2236
; <label>:2234
  %2235 = call float @dx.op.unary.f32(i32 23, float %2149), !dx.precise !20
  br label %2236
; <label>:2236
  %2237 = phi float [ %2235, %2234 ], [ 0xC7EFFFFFE0000000, %2232 ]
  %2238 = call float @dx.op.unary.f32(i32 23, float %2137), !dx.precise !20
  %2239 = fcmp ogt float %2150, 0.000000e+00
  br i1 %2239, label %2240, label %2242
; <label>:2240
  %2241 = call float @dx.op.unary.f32(i32 23, float %2150), !dx.precise !20
  br label %2242
; <label>:2242
  %2243 = phi float [ %2241, %2240 ], [ 0xC7EFFFFFE0000000, %2236 ]
  %2244 = fadd float %2237, 0.000000e+00
  %2245 = fadd float %2206, %2238
  %2246 = fadd float %2207, %2243
  %2247 = call float @dx.op.binary.f32(i32 35, float %2245, float %2246), !dx.precise !20
  %2248 = call float @dx.op.binary.f32(i32 35, float %2244, float %2247), !dx.precise !20
  %2249 = fsub float %2244, %2248
  %2250 = fsub float %2245, %2248
  %2251 = fsub float %2246, %2248
  %2252 = call float @dx.op.unary.f32(i32 21, float %2249), !dx.precise !20
  %2253 = call float @dx.op.unary.f32(i32 21, float %2250), !dx.precise !20
  %2254 = call float @dx.op.unary.f32(i32 21, float %2251), !dx.precise !20
  %2255 = fadd float %2252, %2253
  %2256 = fadd float %2255, %2254
  %2257 = call float @dx.op.binary.f32(i32 36, float %2174, float 0.000000e+00), !dx.precise !20
  %2258 = call float @dx.op.unary.f32(i32 23, float %2178), !dx.precise !20
  %2259 = fsub float %2257, %2258
  %2260 = fadd float %2259, 0.000000e+00
  %2261 = fadd float %2206, %2259
  %2262 = fadd float %2207, %2259
  %2263 = fsub float %2260, %2248
  %2264 = fsub float %2261, %2248
  %2265 = fsub float %2262, %2248
  %2266 = call float @dx.op.unary.f32(i32 23, float %2256), !dx.precise !20
  %2267 = fsub float %2263, %2266
  %2268 = fsub float %2264, %2266
  %2269 = fsub float %2265, %2266
  %2270 = call float @dx.op.unary.f32(i32 21, float %2267), !dx.precise !20
  %2271 = call float @dx.op.unary.f32(i32 21, float %2268), !dx.precise !20
  %2272 = call float @dx.op.unary.f32(i32 21, float %2269), !dx.precise !20
  %2273 = fmul float %2141, %2270
  %2274 = fmul float %2142, %2270
  %2275 = fmul float %2143, %2270
  %2276 = fmul float %2131, %2271
  %2277 = fmul float %2132, %2271
  %2278 = fmul float %2133, %2271
  %2279 = fadd float %2273, %2276
  %2280 = fadd float %2274, %2277
  %2281 = fadd float %2275, %2278
  %2282 = fmul float %2144, %2272
  %2283 = fmul float %2145, %2272
  %2284 = fmul float %2146, %2272
  %2285 = fadd float %2279, %2282
  %2286 = fadd float %2280, %2283
  %2287 = fadd float %2281, %2284
  br label %2288
; <label>:2288
  %2289 = phi float [ %2229, %2215 ], [ %2285, %2242 ]
  %2290 = phi float [ %2230, %2215 ], [ %2286, %2242 ]
  %2291 = phi float [ %2231, %2215 ], [ %2287, %2242 ]
  %2292 = call float @dx.op.binary.f32(i32 35, float %2290, float %2291), !dx.precise !20
  %2293 = call float @dx.op.binary.f32(i32 35, float %2289, float %2292), !dx.precise !20
  %2294 = fsub float %2293, %2182
  %2295 = fcmp ogt float %2294, 0.000000e+00
  br i1 %2295, label %2296, label %2501, !dx.controlflow.hints !31
; <label>:2296
  %2297 = fsub float 1.000000e+00, %2182
  %2298 = call float @dx.op.binary.f32(i32 35, float %2297, float 0.000000e+00), !dx.precise !20
  %2299 = fcmp ogt float %2298, 0.000000e+00
  br i1 %2299, label %2300, label %2310
; <label>:2300
  %2301 = call float @dx.op.binary.f32(i32 35, float %2294, float %2298), !dx.precise !20
  %2302 = fdiv float %2294, %2301
  %2303 = fdiv float %2298, %2301
  %2304 = fmul float %2298, %2302
  %2305 = fmul float %2302, %2302
  %2306 = fmul float %2303, %2303
  %2307 = fadd float %2305, %2306
  %2308 = call float @dx.op.unary.f32(i32 25, float %2307), !dx.precise !20
  %2309 = fmul float %2304, %2308
  br label %2310
; <label>:2310
  %2311 = phi float [ %2309, %2300 ], [ 0.000000e+00, %2296 ]
  %2312 = call float @dx.op.binary.f32(i32 35, float %2182, float 0x380B38FB80000000), !dx.precise !20
  %2313 = fdiv float 1.000000e+00, %2312
  %2314 = fmul float %2311, %2313
  %2315 = fadd float %2314, 1.000000e+00
  %2316 = fmul float %2182, 0x3F1A36E2E0000000
  %2317 = fcmp ogt float %2294, %2316
  %2318 = fcmp ogt float %2182, 0x3D71979980000000
  %2319 = and i1 %2318, %2317
  br i1 %2319, label %2320, label %2329
; <label>:2320
  %2321 = call float @dx.op.binary.f32(i32 35, float %2315, float 0x3D71979980000000), !dx.precise !20
  %2322 = call float @dx.op.unary.f32(i32 23, float %2321), !dx.precise !20
  %2323 = fmul float %2293, %2313
  %2324 = call float @dx.op.unary.f32(i32 23, float %2323), !dx.precise !20
  %2325 = call float @dx.op.binary.f32(i32 35, float %2324, float 0x3E7AD7F2A0000000), !dx.precise !20
  %2326 = fdiv float %2322, %2325
  %2327 = call float @dx.op.binary.f32(i32 35, float %2326, float 0.000000e+00), !dx.precise !20
  %2328 = call float @dx.op.binary.f32(i32 36, float %2327, float 1.000000e+00), !dx.precise !20
  br label %2332
; <label>:2329
  %2330 = fdiv float %2311, %2294
  %2331 = call float @dx.op.unary.f32(i32 7, float %2330), !dx.precise !20
  br label %2332
; <label>:2332
  %2333 = phi float [ %2328, %2320 ], [ %2331, %2329 ]
  %2334 = fmul float %2206, %2333
  %2335 = fmul float %2207, %2333
  %2336 = call float @dx.op.unary.f32(i32 21, float %2334), !dx.precise !20
  %2337 = call float @dx.op.unary.f32(i32 21, float %2335), !dx.precise !20
  %2338 = fmul float %2137, %2336
  %2339 = fadd float %2149, %2338
  %2340 = fmul float %2150, %2337
  %2341 = fadd float %2339, %2340
  %2342 = fcmp ogt float %2341, 0x3BC79CA100000000
  br i1 %2342, label %2343, label %2414, !dx.controlflow.hints !32
; <label>:2343
  %2344 = fmul float %2131, %2336
  %2345 = fmul float %2132, %2336
  %2346 = fmul float %2133, %2336
  %2347 = fadd float %2141, %2344
  %2348 = fadd float %2142, %2345
  %2349 = fadd float %2143, %2346
  %2350 = fmul float %2144, %2337
  %2351 = fmul float %2145, %2337
  %2352 = fmul float %2146, %2337
  %2353 = fadd float %2347, %2350
  %2354 = fadd float %2348, %2351
  %2355 = fadd float %2349, %2352
  %2356 = fmul float %2315, %2341
  %2357 = fsub float %2353, %2356
  %2358 = fsub float %2354, %2356
  %2359 = fsub float %2355, %2356
  %2360 = fcmp ogt float %2358, %2357
  %2361 = select i1 %2360, float %2358, float %2357
  %2362 = select i1 %2360, float %2132, float %2131
  %2363 = select i1 %2360, float %2145, float %2144
  %2364 = fcmp ogt float %2359, %2361
  %2365 = select i1 %2364, float %2359, float %2361
  %2366 = select i1 %2364, float %2133, float %2362
  %2367 = select i1 %2364, float %2146, float %2363
  %2368 = fmul float %2137, %2315
  %2369 = fsub float %2366, %2368
  %2370 = fmul float %2150, %2315
  %2371 = fsub float %2367, %2370
  %2372 = fmul float %2206, %2336
  %2373 = fmul float %2207, %2337
  %2374 = fmul float %2372, %2369
  %2375 = fmul float %2373, %2371
  %2376 = fadd float %2374, %2375
  %2377 = fmul float %2206, %2372
  %2378 = fmul float %2377, %2369
  %2379 = fmul float %2207, %2373
  %2380 = fmul float %2379, %2371
  %2381 = fadd float %2378, %2380
  %2382 = fcmp ogt float %2376, 0.000000e+00
  br i1 %2382, label %2383, label %2414
; <label>:2383
  %2384 = fmul float %2376, %2376
  %2385 = fmul float %2365, 2.000000e+00
  %2386 = fmul float %2385, %2381
  %2387 = fsub float %2384, %2386
  %2388 = fcmp ult float %2387, 0.000000e+00
  br i1 %2388, label %2407, label %2389
; <label>:2389
  %2390 = call float @dx.op.unary.f32(i32 24, float %2387), !dx.precise !20
  %2391 = fadd float %2376, %2390
  %2392 = fcmp ogt float %2365, 0.000000e+00
  %2393 = fcmp olt float %2381, 0.000000e+00
  %2394 = and i1 %2392, %2393
  br i1 %2394, label %2395, label %2400
; <label>:2395
  %2396 = fmul float %2376, 2.000000e+00
  %2397 = call float @dx.op.binary.f32(i32 35, float %2390, float 0x39B4484C00000000), !dx.precise !20
  %2398 = fdiv float %2396, %2397
  %2399 = call float @dx.op.unary.f32(i32 7, float %2398), !dx.precise !20
  br label %2400
; <label>:2400
  %2401 = phi float [ %2399, %2395 ], [ 1.000000e+00, %2389 ]
  %2402 = fcmp ogt float %2391, 0x39B4484C00000000
  br i1 %2402, label %2403, label %2410
; <label>:2403
  %2404 = fmul float %2365, 0x4007154760000000
  %2405 = fmul float %2404, %2401
  %2406 = fdiv float %2405, %2391
  br label %2410
; <label>:2407
  %2408 = fmul float %2376, 0x3FF7154760000000
  %2409 = fdiv float %2408, %2381
  br label %2410
; <label>:2410
  %2411 = phi float [ %2409, %2407 ], [ %2406, %2403 ], [ 0.000000e+00, %2400 ]
  %2412 = fsub float %2333, %2411
  %2413 = call float @dx.op.unary.f32(i32 7, float %2412), !dx.precise !20
  br label %2414
; <label>:2414
  %2415 = phi float [ %2413, %2410 ], [ %2333, %2343 ], [ %2333, %2332 ]
  %2416 = fadd float %2415, -1.000000e+00
  %2417 = fadd float %2416, 1.000000e+00
  %2418 = fmul float %2206, %2417
  %2419 = fmul float %2207, %2417
  %2420 = call float @dx.op.unary.f32(i32 21, float %2418), !dx.precise !20
  %2421 = call float @dx.op.unary.f32(i32 21, float %2419), !dx.precise !20
  %2422 = fmul float %2137, %2420
  %2423 = fadd float %2149, %2422
  %2424 = fmul float %2150, %2421
  %2425 = fadd float %2423, %2424
  %2426 = fcmp ogt float %2425, 0x3BC79CA100000000
  br i1 %2426, label %2427, label %2444, !dx.controlflow.hints !33
; <label>:2427
  %2428 = fdiv float %2182, %2425
  %2429 = fmul float %2131, %2420
  %2430 = fmul float %2132, %2420
  %2431 = fmul float %2133, %2420
  %2432 = fadd float %2141, %2429
  %2433 = fadd float %2142, %2430
  %2434 = fadd float %2143, %2431
  %2435 = fmul float %2144, %2421
  %2436 = fmul float %2145, %2421
  %2437 = fmul float %2146, %2421
  %2438 = fadd float %2432, %2435
  %2439 = fadd float %2433, %2436
  %2440 = fadd float %2434, %2437
  %2441 = fmul float %2438, %2428
  %2442 = fmul float %2439, %2428
  %2443 = fmul float %2440, %2428
  br label %2501
; <label>:2444
  %2445 = fcmp ogt float %2149, 0.000000e+00
  br i1 %2445, label %2446, label %2448
; <label>:2446
  %2447 = call float @dx.op.unary.f32(i32 23, float %2149), !dx.precise !20
  br label %2448
; <label>:2448
  %2449 = phi float [ %2447, %2446 ], [ 0xC7EFFFFFE0000000, %2444 ]
  %2450 = call float @dx.op.unary.f32(i32 23, float %2137), !dx.precise !20
  %2451 = fcmp ogt float %2150, 0.000000e+00
  br i1 %2451, label %2452, label %2454
; <label>:2452
  %2453 = call float @dx.op.unary.f32(i32 23, float %2150), !dx.precise !20
  br label %2454
; <label>:2454
  %2455 = phi float [ %2453, %2452 ], [ 0xC7EFFFFFE0000000, %2448 ]
  %2456 = fmul float %2417, 0.000000e+00
  %2457 = fadd float %2456, %2449
  %2458 = fadd float %2418, %2450
  %2459 = fadd float %2419, %2455
  %2460 = call float @dx.op.binary.f32(i32 35, float %2458, float %2459), !dx.precise !20
  %2461 = call float @dx.op.binary.f32(i32 35, float %2457, float %2460), !dx.precise !20
  %2462 = fsub float %2457, %2461
  %2463 = fsub float %2458, %2461
  %2464 = fsub float %2459, %2461
  %2465 = call float @dx.op.unary.f32(i32 21, float %2462), !dx.precise !20
  %2466 = call float @dx.op.unary.f32(i32 21, float %2463), !dx.precise !20
  %2467 = call float @dx.op.unary.f32(i32 21, float %2464), !dx.precise !20
  %2468 = fadd float %2465, %2466
  %2469 = fadd float %2468, %2467
  %2470 = call float @dx.op.binary.f32(i32 36, float %2174, float 0.000000e+00), !dx.precise !20
  %2471 = call float @dx.op.unary.f32(i32 23, float %2178), !dx.precise !20
  %2472 = fsub float %2470, %2471
  %2473 = fadd float %2456, %2472
  %2474 = fadd float %2418, %2472
  %2475 = fadd float %2419, %2472
  %2476 = fsub float %2473, %2461
  %2477 = fsub float %2474, %2461
  %2478 = fsub float %2475, %2461
  %2479 = call float @dx.op.unary.f32(i32 23, float %2469), !dx.precise !20
  %2480 = fsub float %2476, %2479
  %2481 = fsub float %2477, %2479
  %2482 = fsub float %2478, %2479
  %2483 = call float @dx.op.unary.f32(i32 21, float %2480), !dx.precise !20
  %2484 = call float @dx.op.unary.f32(i32 21, float %2481), !dx.precise !20
  %2485 = call float @dx.op.unary.f32(i32 21, float %2482), !dx.precise !20
  %2486 = fmul float %2141, %2483
  %2487 = fmul float %2142, %2483
  %2488 = fmul float %2143, %2483
  %2489 = fmul float %2131, %2484
  %2490 = fmul float %2132, %2484
  %2491 = fmul float %2133, %2484
  %2492 = fadd float %2486, %2489
  %2493 = fadd float %2487, %2490
  %2494 = fadd float %2488, %2491
  %2495 = fmul float %2144, %2485
  %2496 = fmul float %2145, %2485
  %2497 = fmul float %2146, %2485
  %2498 = fadd float %2492, %2495
  %2499 = fadd float %2493, %2496
  %2500 = fadd float %2494, %2497
  br label %2501
; <label>:2501
  %2502 = phi float [ %2441, %2427 ], [ %2498, %2454 ], [ %2289, %2288 ]
  %2503 = phi float [ %2442, %2427 ], [ %2499, %2454 ], [ %2290, %2288 ]
  %2504 = phi float [ %2443, %2427 ], [ %2500, %2454 ], [ %2291, %2288 ]
  %2505 = call float @dx.op.unary.f32(i32 7, float %2502), !dx.precise !20
  %2506 = call float @dx.op.unary.f32(i32 7, float %2503), !dx.precise !20
  %2507 = call float @dx.op.unary.f32(i32 7, float %2504), !dx.precise !20
  %2508 = fmul float %2505, 0x3FFA915F00000000
  %2509 = call float @dx.op.tertiary.f32(i32 46, float 0xBFE2CDF4C0000000, float %2506, float %2508), !dx.precise !20
  %2510 = call float @dx.op.tertiary.f32(i32 46, float 0xBFB2A64B00000000, float %2507, float %2509), !dx.precise !20
  %2511 = fmul float %2505, 0xBFBFE28B00000000
  %2512 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF2205BA0000000, float %2506, float %2511), !dx.precise !20
  %2513 = call float @dx.op.tertiary.f32(i32 46, float 0xBF81198080000000, float %2507, float %2512), !dx.precise !20
  %2514 = fmul float %2505, 0xBF92961CC0000000
  %2515 = call float @dx.op.tertiary.f32(i32 46, float 0xBFB9BF89C0000000, float %2506, float %2514), !dx.precise !20
  %2516 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF1E65140000000, float %2507, float %2515), !dx.precise !20
  %2517 = fmul float %1917, %2510
  %2518 = fmul float %1917, %2513
  %2519 = fmul float %1917, %2516
  br label %2520
; <label>:2520
  %2521 = phi float [ %2187, %2186 ], [ %2517, %2501 ], [ 0.000000e+00, %2079 ]
  %2522 = phi float [ %2187, %2186 ], [ %2518, %2501 ], [ 0.000000e+00, %2079 ]
  %2523 = phi float [ %2187, %2186 ], [ %2519, %2501 ], [ 0.000000e+00, %2079 ]
  %2524 = fmul float %2521, 4.800000e+01
  %2525 = fmul float %2522, 4.800000e+01
  %2526 = fmul float %2523, 4.800000e+01
  %2527 = fmul float %2524, 0x3FE39E7E60000000
  %2528 = call float @dx.op.tertiary.f32(i32 46, float 0x3FD5BABF40000000, float %2525, float %2527), !dx.precise !20
  %2529 = call float @dx.op.tertiary.f32(i32 46, float 0x3FA8421D80000000, float %2526, float %2528), !dx.precise !20
  %2530 = fmul float %2524, 0x3FB1F83740000000
  %2531 = call float @dx.op.tertiary.f32(i32 46, float 0x3FED52C560000000, float %2525, float %2530), !dx.precise !20
  %2532 = call float @dx.op.tertiary.f32(i32 46, float 0x3F8B8CF180000000, float %2526, float %2531), !dx.precise !20
  %2533 = fmul float %2524, 0x3F951C4100000000
  %2534 = call float @dx.op.tertiary.f32(i32 46, float 0x3FBC0CC3E0000000, float %2525, float %2533), !dx.precise !20
  %2535 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEBD58560000000, float %2526, float %2534), !dx.precise !20
  %2536 = fcmp ogt float %57, 0.000000e+00
  br i1 %2536, label %2537, label %2720
; <label>:2537
  %2538 = fmul float %2529, 0x3FF069C720000000
  %2539 = call float @dx.op.tertiary.f32(i32 46, float 0xBF9488D240000000, float %2532, float %2538), !dx.precise !20
  %2540 = call float @dx.op.tertiary.f32(i32 46, float 0xBF77A40000000000, float %2535, float %2539), !dx.precise !20
  %2541 = fmul float %2529, 0xBF624DE8C0000000
  %2542 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF012C940000000, float %2532, float %2541), !dx.precise !20
  %2543 = call float @dx.op.tertiary.f32(i32 46, float 0xBF6344C000000000, float %2535, float %2542), !dx.precise !20
  %2544 = fmul float %2529, 0xBF7488E120000000
  %2545 = call float @dx.op.tertiary.f32(i32 46, float 0xBF99E5A3E0000000, float %2532, float %2544), !dx.precise !20
  %2546 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF07C1FA0000000, float %2535, float %2545), !dx.precise !20
  %2547 = fmul float %2540, 0x3FDA600000000000
  %2548 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE0C40000000000, float %2543, float %2547), !dx.precise !20
  %2549 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB0600000000000, float %2546, float %2548), !dx.precise !20
  %2550 = fmul float %2540, 0x3FC5580000000000
  %2551 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE70E0000000000, float %2543, float %2550), !dx.precise !20
  %2552 = call float @dx.op.tertiary.f32(i32 46, float 0x3FBCE00000000000, float %2546, float %2551), !dx.precise !20
  %2553 = fmul float %2540, 0x3F98C00000000000
  %2554 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB3500000000000, float %2543, float %2553), !dx.precise !20
  %2555 = call float @dx.op.tertiary.f32(i32 46, float 0x3FECD00000000000, float %2546, float %2554), !dx.precise !20
  %2556 = fmul float %2549, 0x4000AAAAA0000000
  %2557 = fmul float %2552, 0x4000AAAAA0000000
  %2558 = fmul float %2555, 0x4000AAAAA0000000
  %2559 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %2556), !dx.precise !20
  %2560 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %2557), !dx.precise !20
  %2561 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %2558), !dx.precise !20
  %2562 = call float @dx.op.binary.f32(i32 35, float %2559, float 0.000000e+00), !dx.precise !20
  %2563 = call float @dx.op.binary.f32(i32 35, float %2560, float 0.000000e+00), !dx.precise !20
  %2564 = call float @dx.op.binary.f32(i32 35, float %2561, float 0.000000e+00), !dx.precise !20
  %2565 = fmul float %2562, 0x3F1A36E2E0000000
  %2566 = fmul float %2563, 0x3F1A36E2E0000000
  %2567 = fmul float %2564, 0x3F1A36E2E0000000
  %2568 = call float @dx.op.unary.f32(i32 23, float %2565), !dx.precise !20
  %2569 = call float @dx.op.unary.f32(i32 23, float %2566), !dx.precise !20
  %2570 = call float @dx.op.unary.f32(i32 23, float %2567), !dx.precise !20
  %2571 = fmul float %2568, 0x3FC4640000000000
  %2572 = fmul float %2569, 0x3FC4640000000000
  %2573 = fmul float %2570, 0x3FC4640000000000
  %2574 = call float @dx.op.unary.f32(i32 21, float %2571), !dx.precise !20
  %2575 = call float @dx.op.unary.f32(i32 21, float %2572), !dx.precise !20
  %2576 = call float @dx.op.unary.f32(i32 21, float %2573), !dx.precise !20
  %2577 = fmul float %2574, 0x4032DA0000000000
  %2578 = fmul float %2575, 0x4032DA0000000000
  %2579 = fmul float %2576, 0x4032DA0000000000
  %2580 = fadd float %2577, 8.359375e-01
  %2581 = fadd float %2578, 8.359375e-01
  %2582 = fadd float %2579, 8.359375e-01
  %2583 = fmul float %2574, 1.868750e+01
  %2584 = fmul float %2575, 1.868750e+01
  %2585 = fmul float %2576, 1.868750e+01
  %2586 = fadd float %2583, 1.000000e+00
  %2587 = fadd float %2584, 1.000000e+00
  %2588 = fadd float %2585, 1.000000e+00
  %2589 = fdiv float %2580, %2586
  %2590 = fdiv float %2581, %2587
  %2591 = fdiv float %2582, %2588
  %2592 = call float @dx.op.unary.f32(i32 23, float %2589), !dx.precise !20
  %2593 = call float @dx.op.unary.f32(i32 23, float %2590), !dx.precise !20
  %2594 = call float @dx.op.unary.f32(i32 23, float %2591), !dx.precise !20
  %2595 = fmul float %2592, 7.884375e+01
  %2596 = fmul float %2593, 7.884375e+01
  %2597 = fmul float %2594, 7.884375e+01
  %2598 = call float @dx.op.unary.f32(i32 21, float %2595), !dx.precise !20
  %2599 = call float @dx.op.unary.f32(i32 21, float %2596), !dx.precise !20
  %2600 = call float @dx.op.unary.f32(i32 21, float %2597), !dx.precise !20
  %2601 = fmul float %2598, 5.000000e-01
  %2602 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %2599, float %2601), !dx.precise !20
  %2603 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %2600, float %2602), !dx.precise !20
  %2604 = fmul float %2598, 0x3FF9D20000000000
  %2605 = call float @dx.op.tertiary.f32(i32 46, float 0xC00A968000000000, float %2599, float %2604), !dx.precise !20
  %2606 = call float @dx.op.tertiary.f32(i32 46, float 0x3FFB5B0000000000, float %2600, float %2605), !dx.precise !20
  %2607 = fmul float %2598, 0x4011834000000000
  %2608 = call float @dx.op.tertiary.f32(i32 46, float 0xC010FB8000000000, float %2599, float %2607), !dx.precise !20
  %2609 = call float @dx.op.tertiary.f32(i32 46, float 0xBFC0F80000000000, float %2600, float %2608), !dx.precise !20
  %2610 = call float @dx.op.dot3.f32(i32 55, float %2529, float %2532, float %2535, float 0x3FD16C3200000000, float 0x3FE59213E0000000, float 0x3FAB7D3140000000), !dx.precise !20
  %2611 = call float @dx.op.binary.f32(i32 35, float 0x3E45798EE0000000, float %2610), !dx.precise !20
  %2612 = fdiv float %2611, 0x4013333340000000
  %2613 = call float @dx.op.unary.f32(i32 23, float %2612), !dx.precise !20
  %2614 = fsub float %67, %66
  %2615 = fsub float %2613, %66
  %2616 = fdiv float %2615, %2614
  %2617 = call float @dx.op.unary.f32(i32 7, float %2616), !dx.precise !20
  %2618 = fmul float %2617, 2.000000e+00
  %2619 = fsub float 3.000000e+00, %2618
  %2620 = fmul float %2617, %2619
  %2621 = fmul float %2617, %2620
  %2622 = fsub float %72, %71
  %2623 = fsub float %2613, %71
  %2624 = fdiv float %2623, %2622
  %2625 = call float @dx.op.unary.f32(i32 7, float %2624), !dx.precise !20
  %2626 = fmul float %2625, 2.000000e+00
  %2627 = fsub float 3.000000e+00, %2626
  %2628 = fmul float %2625, %2627
  %2629 = fmul float %2625, %2628
  %2630 = fsub float 1.000000e+00, %2629
  %2631 = fmul float %2621, %2630
  %2632 = fmul float %75, 0x3FD32E4120000000
  %2633 = fmul float %2606, %2606
  %2634 = fmul float %2609, %2609
  %2635 = fadd float %2633, %2634
  %2636 = call float @dx.op.unary.f32(i32 24, float %2635), !dx.precise !20
  %2637 = call float @dx.op.binary.f32(i32 35, float %2603, float %2632), !dx.precise !20
  %2638 = call float @dx.op.binary.f32(i32 35, float %2637, float 0x3F1A36E2E0000000), !dx.precise !20
  %2639 = fdiv float %2636, %2638
  %2640 = fsub float %62, %61
  %2641 = fsub float %2639, %61
  %2642 = fdiv float %2641, %2640
  %2643 = call float @dx.op.unary.f32(i32 7, float %2642), !dx.precise !20
  %2644 = fmul float %2643, 2.000000e+00
  %2645 = fsub float 3.000000e+00, %2644
  %2646 = fmul float %2643, %2645
  %2647 = fmul float %2643, %2646
  %2648 = fsub float 1.000000e+00, %2647
  %2649 = fmul float %57, %2631
  %2650 = fmul float %2649, %2648
  %2651 = fadd float %2650, 1.000000e+00
  %2652 = fmul float %2606, %2651
  %2653 = fmul float %2609, %2651
  %2654 = call float @dx.op.tertiary.f32(i32 46, float 0x3F81A19D60000000, float %2652, float %2603), !dx.precise !20
  %2655 = call float @dx.op.tertiary.f32(i32 46, float 0x3FBC6C7000000000, float %2653, float %2654), !dx.precise !20
  %2656 = call float @dx.op.tertiary.f32(i32 46, float 0xBF81A19D60000000, float %2652, float %2603), !dx.precise !20
  %2657 = call float @dx.op.tertiary.f32(i32 46, float 0xBFBC6C7000000000, float %2653, float %2656), !dx.precise !20
  %2658 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE1EBC6E0000000, float %2652, float %2603), !dx.precise !20
  %2659 = call float @dx.op.tertiary.f32(i32 46, float 0xBFD48527E0000000, float %2653, float %2658), !dx.precise !20
  %2660 = call float @dx.op.unary.f32(i32 7, float %2655), !dx.precise !20
  %2661 = call float @dx.op.unary.f32(i32 7, float %2657), !dx.precise !20
  %2662 = call float @dx.op.unary.f32(i32 7, float %2659), !dx.precise !20
  %2663 = call float @dx.op.unary.f32(i32 23, float %2660), !dx.precise !20
  %2664 = call float @dx.op.unary.f32(i32 23, float %2661), !dx.precise !20
  %2665 = call float @dx.op.unary.f32(i32 23, float %2662), !dx.precise !20
  %2666 = fmul float %2663, 0x3F89F9B580000000
  %2667 = fmul float %2664, 0x3F89F9B580000000
  %2668 = fmul float %2665, 0x3F89F9B580000000
  %2669 = call float @dx.op.unary.f32(i32 21, float %2666), !dx.precise !20
  %2670 = call float @dx.op.unary.f32(i32 21, float %2667), !dx.precise !20
  %2671 = call float @dx.op.unary.f32(i32 21, float %2668), !dx.precise !20
  %2672 = fadd float %2669, -8.359375e-01
  %2673 = fadd float %2670, -8.359375e-01
  %2674 = fadd float %2671, -8.359375e-01
  %2675 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %2672), !dx.precise !20
  %2676 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %2673), !dx.precise !20
  %2677 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %2674), !dx.precise !20
  %2678 = fmul float %2669, 1.868750e+01
  %2679 = fmul float %2670, 1.868750e+01
  %2680 = fmul float %2671, 1.868750e+01
  %2681 = fsub float 0x4032DA0000000000, %2678
  %2682 = fsub float 0x4032DA0000000000, %2679
  %2683 = fsub float 0x4032DA0000000000, %2680
  %2684 = fdiv float %2675, %2681
  %2685 = fdiv float %2676, %2682
  %2686 = fdiv float %2677, %2683
  %2687 = call float @dx.op.unary.f32(i32 23, float %2684), !dx.precise !20
  %2688 = call float @dx.op.unary.f32(i32 23, float %2685), !dx.precise !20
  %2689 = call float @dx.op.unary.f32(i32 23, float %2686), !dx.precise !20
  %2690 = fmul float %2687, 0x40191C0D60000000
  %2691 = fmul float %2688, 0x40191C0D60000000
  %2692 = fmul float %2689, 0x40191C0D60000000
  %2693 = call float @dx.op.unary.f32(i32 21, float %2690), !dx.precise !20
  %2694 = call float @dx.op.unary.f32(i32 21, float %2691), !dx.precise !20
  %2695 = call float @dx.op.unary.f32(i32 21, float %2692), !dx.precise !20
  %2696 = fmul float %2693, 1.000000e+04
  %2697 = fmul float %2694, 1.000000e+04
  %2698 = fmul float %2695, 1.000000e+04
  %2699 = fmul float %2696, 0x400B7E2BA0000000
  %2700 = call float @dx.op.tertiary.f32(i32 46, float 0xC0040D36C0000000, float %2697, float %2699), !dx.precise !20
  %2701 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB1E163C0000000, float %2698, float %2700), !dx.precise !20
  %2702 = fmul float %2696, 0xBFE9529260000000
  %2703 = call float @dx.op.tertiary.f32(i32 46, float 0x3FFFBCD3E0000000, float %2697, float %2702), !dx.precise !20
  %2704 = call float @dx.op.tertiary.f32(i32 46, float 0xBFC89C5520000000, float %2698, float %2703), !dx.precise !20
  %2705 = fmul float %2696, 0xBF9A929C40000000
  %2706 = call float @dx.op.tertiary.f32(i32 46, float 0xBFB95268C0000000, float %2697, float %2705), !dx.precise !20
  %2707 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF1FF7100000000, float %2698, float %2706), !dx.precise !20
  %2708 = fmul float %2701, 0x3FEF325720000000
  %2709 = call float @dx.op.tertiary.f32(i32 46, float 0x3F9411CAC0000000, float %2704, float %2708), !dx.precise !20
  %2710 = call float @dx.op.tertiary.f32(i32 46, float 0x3F768D5800000000, float %2707, float %2709), !dx.precise !20
  %2711 = fmul float %2701, 0x3F61DAC740000000
  %2712 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEFDB6D40000000, float %2704, float %2711), !dx.precise !20
  %2713 = call float @dx.op.tertiary.f32(i32 46, float 0x3F62B7F400000000, float %2707, float %2712), !dx.precise !20
  %2714 = fmul float %2701, 0x3F73A64540000000
  %2715 = call float @dx.op.tertiary.f32(i32 46, float 0x3F991EEBA0000000, float %2704, float %2714), !dx.precise !20
  %2716 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEF0FBC40000000, float %2707, float %2715), !dx.precise !20
  %2717 = fdiv float %2710, 0x4000AAAAA0000000
  %2718 = fdiv float %2713, 0x4000AAAAA0000000
  %2719 = fdiv float %2716, 0x4000AAAAA0000000
  br label %2720
; <label>:2720
  %2721 = phi float [ %2717, %2537 ], [ %2529, %2520 ]
  %2722 = phi float [ %2718, %2537 ], [ %2532, %2520 ]
  %2723 = phi float [ %2719, %2537 ], [ %2535, %2520 ]
  %2724 = fdiv float %2721, 4.800000e+01
  %2725 = fdiv float %2722, 4.800000e+01
  %2726 = fdiv float %2723, 4.800000e+01
  br label %4747
; <label>:2727
  %2728 = fmul float %26, %88
  %2729 = fmul float %29, %88
  %2730 = fmul float %32, %88
  %2731 = icmp eq i32 %79, 4
  %2732 = call float @dx.op.binary.f32(i32 36, float %2728, float %2729), !dx.precise !20
  %2733 = call float @dx.op.binary.f32(i32 36, float %2732, float %2730), !dx.precise !20
  %2734 = call float @dx.op.binary.f32(i32 35, float %2728, float %2729), !dx.precise !20
  %2735 = call float @dx.op.binary.f32(i32 35, float %2734, float %2730), !dx.precise !20
  %2736 = call float @dx.op.binary.f32(i32 35, float %2735, float 0x3DDB7CDFE0000000), !dx.precise !20
  %2737 = call float @dx.op.binary.f32(i32 35, float %2733, float 0x3DDB7CDFE0000000), !dx.precise !20
  %2738 = fsub float %2736, %2737
  %2739 = call float @dx.op.binary.f32(i32 35, float %2735, float 0x3F847AE140000000), !dx.precise !20
  %2740 = fdiv float %2738, %2739
  %2741 = fadd float %2740, 0xBFD99999A0000000
  %2742 = fdiv float %2741, 0x3FC99999A0000000
  %2743 = fmul float %2742, 5.000000e-01
  %2744 = call float @dx.op.unary.f32(i32 6, float %2743), !dx.precise !20
  %2745 = fsub float 1.000000e+00, %2744
  %2746 = call float @dx.op.binary.f32(i32 35, float %2745, float 0.000000e+00), !dx.precise !20
  %2747 = fcmp ogt float %2742, 0.000000e+00
  %2748 = fcmp olt float %2742, 0.000000e+00
  %2749 = zext i1 %2747 to i32
  %2750 = zext i1 %2748 to i32
  %2751 = sub nsw i32 %2749, %2750
  %2752 = sitofp i32 %2751 to float
  %2753 = fmul float %2746, %2746
  %2754 = fsub float 1.000000e+00, %2753
  %2755 = fmul float %2752, %2754
  %2756 = fadd float %2755, 1.000000e+00
  %2757 = fmul float %2756, 5.000000e-01
  %2758 = fmul float %2757, 0x3FA99999A0000000
  %2759 = fsub float %2730, %2729
  %2760 = fmul float %2730, %2759
  %2761 = fsub float %2729, %2728
  %2762 = fmul float %2729, %2761
  %2763 = fadd float %2760, %2762
  %2764 = fsub float %2728, %2730
  %2765 = fmul float %2728, %2764
  %2766 = fadd float %2765, %2763
  %2767 = call float @dx.op.binary.f32(i32 35, float %2766, float 0.000000e+00), !dx.precise !20
  %2768 = call float @dx.op.unary.f32(i32 24, float %2767), !dx.precise !20
  %2769 = fadd float %2730, %2729
  %2770 = fadd float %2728, %2769
  %2771 = fmul float %2768, 1.750000e+00
  %2772 = fadd float %2770, %2771
  %2773 = fdiv float %2772, 3.000000e+00
  %2774 = fcmp ugt float %2773, 0x3FAB4E81C0000000
  br i1 %2774, label %2775, label %2781
; <label>:2775
  %2776 = fcmp ult float %2773, 0x3FC47AE140000000
  br i1 %2776, label %2777, label %2781
; <label>:2777
  %2778 = fdiv float 0x3FB47AE140000000, %2773
  %2779 = fadd float %2778, -5.000000e-01
  %2780 = fmul float %2758, %2779
  br label %2781
; <label>:2781
  %2782 = phi float [ %2780, %2777 ], [ %2758, %2727 ], [ 0.000000e+00, %2775 ]
  %2783 = fmul float %54, %2782
  %2784 = fadd float %2783, 1.000000e+00
  %2785 = fmul float %2728, %2784
  %2786 = fmul float %2729, %2784
  %2787 = fmul float %2730, %2784
  %2788 = fcmp oeq float %2785, %2786
  %2789 = fcmp oeq float %2786, %2787
  %2790 = and i1 %2788, %2789
  br i1 %2790, label %2814, label %2791
; <label>:2791
  %2792 = fmul float %2785, 2.000000e+00
  %2793 = fsub float %2792, %2786
  %2794 = fsub float %2793, %2787
  %2795 = fsub float %2786, %2787
  %2796 = fmul float %2795, 0x3FFBB67AE0000000
  %2797 = fdiv float %2796, %2794
  %2798 = call float @dx.op.unary.f32(i32 17, float %2797), !dx.precise !20
  %2799 = fadd float %2798, 0x400921FB60000000
  %2800 = fadd float %2798, 0xC00921FB60000000
  %2801 = fcmp olt float %2794, 0.000000e+00
  %2802 = fcmp oeq float %2794, 0.000000e+00
  %2803 = fcmp oge float %2796, 0.000000e+00
  %2804 = fcmp olt float %2796, 0.000000e+00
  %2805 = and i1 %2803, %2801
  %2806 = select i1 %2805, float %2799, float %2798
  %2807 = and i1 %2804, %2801
  %2808 = select i1 %2807, float %2800, float %2806
  %2809 = and i1 %2804, %2802
  %2810 = and i1 %2803, %2802
  %2811 = fmul float %2808, 0x404CA5DC00000000
  %2812 = select i1 %2809, float -9.000000e+01, float %2811
  %2813 = select i1 %2810, float 9.000000e+01, float %2812
  br label %2814
; <label>:2814
  %2815 = phi float [ %2813, %2791 ], [ 0.000000e+00, %2781 ]
  %2816 = fcmp olt float %2815, 0.000000e+00
  %2817 = fadd float %2815, 3.600000e+02
  %2818 = select i1 %2816, float %2817, float %2815
  %2819 = call float @dx.op.binary.f32(i32 35, float %2818, float 0.000000e+00), !dx.precise !20
  %2820 = call float @dx.op.binary.f32(i32 36, float %2819, float 3.600000e+02), !dx.precise !20
  %2821 = fcmp olt float %2820, -1.800000e+02
  br i1 %2821, label %2822, label %2824
; <label>:2822
  %2823 = fadd float %2820, 3.600000e+02
  br label %2828
; <label>:2824
  %2825 = fcmp ogt float %2820, 1.800000e+02
  br i1 %2825, label %2826, label %2828
; <label>:2826
  %2827 = fadd float %2820, -3.600000e+02
  br label %2828
; <label>:2828
  %2829 = phi float [ %2823, %2822 ], [ %2827, %2826 ], [ %2820, %2824 ]
  %2830 = fcmp ogt float %2829, -6.750000e+01
  %2831 = fcmp olt float %2829, 6.750000e+01
  %2832 = and i1 %2830, %2831
  br i1 %2832, label %2833, label %2873
; <label>:2833
  %2834 = fadd float %2829, 6.750000e+01
  %2835 = fmul float %2834, 4.000000e+00
  %2836 = fdiv float %2835, 1.350000e+02
  %2837 = fptosi float %2836 to i32
  %2838 = sitofp i32 %2837 to float
  %2839 = fsub float %2836, %2838
  %2840 = fmul float %2839, %2839
  %2841 = fmul float %2839, %2840
  %2842 = icmp eq i32 %2837, 3
  br i1 %2842, label %2843, label %2851
; <label>:2843
  %2844 = fsub float -0.000000e+00, %2841
  %2845 = fdiv float %2844, 6.000000e+00
  %2846 = fmul float %2840, 5.000000e-01
  %2847 = fadd float %2846, %2845
  %2848 = fmul float %2839, 5.000000e-01
  %2849 = fsub float %2847, %2848
  %2850 = fadd float %2849, 0x3FC5555560000000
  br label %2870
; <label>:2851
  %2852 = icmp eq i32 %2837, 2
  br i1 %2852, label %2853, label %2857
; <label>:2853
  %2854 = fmul float %2841, 5.000000e-01
  %2855 = fsub float %2854, %2840
  %2856 = fadd float %2855, 0x3FE5555560000000
  br label %2870
; <label>:2857
  %2858 = icmp eq i32 %2837, 1
  br i1 %2858, label %2859, label %2866
; <label>:2859
  %2860 = fmul float %2841, 5.000000e-01
  %2861 = fmul float %2840, 5.000000e-01
  %2862 = fsub float %2861, %2860
  %2863 = fmul float %2839, 5.000000e-01
  %2864 = fadd float %2863, %2862
  %2865 = fadd float %2864, 0x3FC5555560000000
  br label %2870
; <label>:2866
  %2867 = icmp eq i32 %2837, 0
  %2868 = fdiv float %2841, 6.000000e+00
  %2869 = select i1 %2867, float %2868, float 0.000000e+00
  br label %2870
; <label>:2870
  %2871 = phi float [ %2850, %2843 ], [ %2856, %2853 ], [ %2865, %2859 ], [ %2869, %2866 ]
  %2872 = fmul float %2871, 1.500000e+00
  br label %2873
; <label>:2873
  %2874 = phi float [ %2872, %2870 ], [ 0.000000e+00, %2828 ]
  %2875 = fmul float %2740, %2874
  %2876 = fsub float 0x3F9EB851E0000000, %2785
  %2877 = fmul float %2876, %2875
  %2878 = fmul float %2877, 0x3FC70A3D80000000
  %2879 = fmul float %51, %2878
  %2880 = fadd float %2785, %2879
  %2881 = call float @dx.op.binary.f32(i32 35, float %2880, float 0.000000e+00), !dx.precise !20
  %2882 = call float @dx.op.binary.f32(i32 35, float %2786, float 0.000000e+00), !dx.precise !20
  %2883 = call float @dx.op.binary.f32(i32 35, float %2787, float 0.000000e+00), !dx.precise !20
  %2884 = fmul float %2881, 0x3FF7391880000000
  %2885 = call float @dx.op.tertiary.f32(i32 46, float 0xBFCE45FC00000000, float %2882, float %2884), !dx.precise !20
  %2886 = call float @dx.op.tertiary.f32(i32 46, float 0xBFCB82C780000000, float %2883, float %2885), !dx.precise !20
  %2887 = fmul float %2881, 0xBFB3990600000000
  %2888 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF2D1D640000000, float %2882, float %2887), !dx.precise !20
  %2889 = call float @dx.op.tertiary.f32(i32 46, float 0xBFB9845C60000000, float %2883, float %2888), !dx.precise !20
  %2890 = fmul float %2881, 0x3F81080E80000000
  %2891 = call float @dx.op.tertiary.f32(i32 46, float 0xBF78B57B80000000, float %2882, float %2890), !dx.precise !20
  %2892 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEFED4AC0000000, float %2883, float %2891), !dx.precise !20
  %2893 = call float @dx.op.binary.f32(i32 35, float %2886, float 0.000000e+00), !dx.precise !20
  %2894 = call float @dx.op.binary.f32(i32 35, float %2889, float 0.000000e+00), !dx.precise !20
  %2895 = call float @dx.op.binary.f32(i32 35, float %2892, float 0.000000e+00), !dx.precise !20
  %2896 = call float @dx.op.binary.f32(i32 36, float %2893, float 6.550400e+04), !dx.precise !20
  %2897 = call float @dx.op.binary.f32(i32 36, float %2894, float 6.550400e+04), !dx.precise !20
  %2898 = call float @dx.op.binary.f32(i32 36, float %2895, float 6.550400e+04), !dx.precise !20
  %2899 = fmul float %2896, 0x3FEF1185C0000000
  %2900 = call float @dx.op.tertiary.f32(i32 46, float 0x3F9B9C4460000000, float %2897, float %2899), !dx.precise !20
  %2901 = call float @dx.op.tertiary.f32(i32 46, float 0x3F6197CD40000000, float %2898, float %2900), !dx.precise !20
  %2902 = fmul float %2896, 0x3F864D13A0000000
  %2903 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEF953360000000, float %2897, float %2902), !dx.precise !20
  %2904 = call float @dx.op.tertiary.f32(i32 46, float 0x3F6197CD40000000, float %2898, float %2903), !dx.precise !20
  %2905 = call float @dx.op.tertiary.f32(i32 46, float 0x3F9B9C4460000000, float %2897, float %2902), !dx.precise !20
  %2906 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEEC9EAA0000000, float %2898, float %2905), !dx.precise !20
  br i1 %2731, label %2907, label %3064
; <label>:2907
  %2908 = fcmp ogt float %2901, 0.000000e+00
  %2909 = select i1 %2908, float %2901, float 0x3F10000000000000
  %2910 = call float @dx.op.unary.f32(i32 23, float %2909), !dx.precise !20
  %2911 = fmul float %2910, 0x3FD3441360000000
  %2912 = fcmp ugt float %2911, 0xC0150A6C00000000
  br i1 %2912, label %2913, label %2956
; <label>:2913
  %2914 = fcmp olt float %2911, 0x4012B1FBE0000000
  br i1 %2914, label %2915, label %2956
; <label>:2915
  %2916 = fcmp olt float %2911, 0xBFE7D4CEC0000000
  br i1 %2916, label %2917, label %2921
; <label>:2917
  %2918 = fadd float %2911, 0x40150A6C00000000
  %2919 = fmul float %2918, 3.000000e+00
  %2920 = fdiv float %2919, 0x40120FD220000000
  br label %2925
; <label>:2921
  %2922 = fadd float %2911, 0x3FE7D4CEC0000000
  %2923 = fmul float %2922, 3.000000e+00
  %2924 = fdiv float %2923, 0x4015AC95C0000000
  br label %2925
; <label>:2925
  %2926 = phi float [ %2920, %2917 ], [ %2924, %2921 ]
  %2927 = fptosi float %2926 to i32
  %2928 = sitofp i32 %2927 to float
  %2929 = fsub float %2926, %2928
  %2930 = icmp eq i32 %2927, 0
  br i1 %2916, label %2931, label %2937
; <label>:2931
  br i1 %2930, label %2942, label %2932
; <label>:2932
  %2933 = icmp eq i32 %2927, 1
  %2934 = select i1 %2933, float -4.000000e+00, float 0xC009424EA0000000
  %2935 = select i1 %2933, float 0xC009424EA0000000, float 0xBFDF0E5600000000
  %2936 = select i1 %2933, float 0xBFDF0E5600000000, float 0x3FFD904FE0000000
  br label %2942
; <label>:2937
  br i1 %2930, label %2942, label %2938
; <label>:2938
  %2939 = icmp eq i32 %2927, 1
  %2940 = select i1 %2939, float 0x4000A5F360000000, float 0x400D585180000000
  %2941 = select i1 %2939, float 0x400D585180000000, float 4.000000e+00
  br label %2942
; <label>:2942
  %2943 = phi float [ -4.000000e+00, %2931 ], [ 0xBFE6FE58E0000000, %2937 ], [ %2934, %2932 ], [ %2940, %2938 ]
  %2944 = phi float [ -4.000000e+00, %2931 ], [ 0x4000A5F360000000, %2937 ], [ %2935, %2932 ], [ %2941, %2938 ]
  %2945 = phi float [ 0xC009424EA0000000, %2931 ], [ 0x400D585180000000, %2937 ], [ %2936, %2932 ], [ 4.000000e+00, %2938 ]
  %2946 = fmul float %2943, 5.000000e-01
  %2947 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %2944, float %2946), !dx.precise !20
  %2948 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %2945, float %2947), !dx.precise !20
  %2949 = fsub float -0.000000e+00, %2943
  %2950 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %2944, float %2949), !dx.precise !20
  %2951 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %2945, float %2950), !dx.precise !20
  %2952 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %2944, float %2946), !dx.precise !20
  %2953 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %2945, float %2952), !dx.precise !20
  %2954 = fmul float %2929, %2929
  %2955 = call float @dx.op.dot3.f32(i32 55, float %2954, float %2929, float 1.000000e+00, float %2948, float %2951, float %2953), !dx.precise !20
  br label %2956
; <label>:2956
  %2957 = phi float [ %2955, %2942 ], [ -4.000000e+00, %2907 ], [ 4.000000e+00, %2913 ]
  %2958 = fmul float %2957, 0x400A934F00000000
  %2959 = call float @dx.op.unary.f32(i32 21, float %2958), !dx.precise !20
  %2960 = fcmp ogt float %2904, 0.000000e+00
  %2961 = select i1 %2960, float %2904, float 0x3F10000000000000
  %2962 = call float @dx.op.unary.f32(i32 23, float %2961), !dx.precise !20
  %2963 = fmul float %2962, 0x3FD3441360000000
  %2964 = fcmp ugt float %2963, 0xC0150A6C00000000
  br i1 %2964, label %2965, label %3008
; <label>:2965
  %2966 = fcmp olt float %2963, 0x4012B1FBE0000000
  br i1 %2966, label %2967, label %3008
; <label>:2967
  %2968 = fcmp olt float %2963, 0xBFE7D4CEC0000000
  br i1 %2968, label %2969, label %2973
; <label>:2969
  %2970 = fadd float %2963, 0x40150A6C00000000
  %2971 = fmul float %2970, 3.000000e+00
  %2972 = fdiv float %2971, 0x40120FD220000000
  br label %2977
; <label>:2973
  %2974 = fadd float %2963, 0x3FE7D4CEC0000000
  %2975 = fmul float %2974, 3.000000e+00
  %2976 = fdiv float %2975, 0x4015AC95C0000000
  br label %2977
; <label>:2977
  %2978 = phi float [ %2972, %2969 ], [ %2976, %2973 ]
  %2979 = fptosi float %2978 to i32
  %2980 = sitofp i32 %2979 to float
  %2981 = fsub float %2978, %2980
  %2982 = icmp eq i32 %2979, 0
  br i1 %2968, label %2983, label %2989
; <label>:2983
  br i1 %2982, label %2994, label %2984
; <label>:2984
  %2985 = icmp eq i32 %2979, 1
  %2986 = select i1 %2985, float -4.000000e+00, float 0xC009424EA0000000
  %2987 = select i1 %2985, float 0xC009424EA0000000, float 0xBFDF0E5600000000
  %2988 = select i1 %2985, float 0xBFDF0E5600000000, float 0x3FFD904FE0000000
  br label %2994
; <label>:2989
  br i1 %2982, label %2994, label %2990
; <label>:2990
  %2991 = icmp eq i32 %2979, 1
  %2992 = select i1 %2991, float 0x4000A5F360000000, float 0x400D585180000000
  %2993 = select i1 %2991, float 0x400D585180000000, float 4.000000e+00
  br label %2994
; <label>:2994
  %2995 = phi float [ -4.000000e+00, %2983 ], [ 0xBFE6FE58E0000000, %2989 ], [ %2986, %2984 ], [ %2992, %2990 ]
  %2996 = phi float [ -4.000000e+00, %2983 ], [ 0x4000A5F360000000, %2989 ], [ %2987, %2984 ], [ %2993, %2990 ]
  %2997 = phi float [ 0xC009424EA0000000, %2983 ], [ 0x400D585180000000, %2989 ], [ %2988, %2984 ], [ 4.000000e+00, %2990 ]
  %2998 = fmul float %2995, 5.000000e-01
  %2999 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %2996, float %2998), !dx.precise !20
  %3000 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %2997, float %2999), !dx.precise !20
  %3001 = fsub float -0.000000e+00, %2995
  %3002 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %2996, float %3001), !dx.precise !20
  %3003 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %2997, float %3002), !dx.precise !20
  %3004 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %2996, float %2998), !dx.precise !20
  %3005 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %2997, float %3004), !dx.precise !20
  %3006 = fmul float %2981, %2981
  %3007 = call float @dx.op.dot3.f32(i32 55, float %3006, float %2981, float 1.000000e+00, float %3000, float %3003, float %3005), !dx.precise !20
  br label %3008
; <label>:3008
  %3009 = phi float [ %3007, %2994 ], [ -4.000000e+00, %2956 ], [ 4.000000e+00, %2965 ]
  %3010 = fmul float %3009, 0x400A934F00000000
  %3011 = call float @dx.op.unary.f32(i32 21, float %3010), !dx.precise !20
  %3012 = fcmp ogt float %2906, 0.000000e+00
  %3013 = select i1 %3012, float %2906, float 0x3F10000000000000
  %3014 = call float @dx.op.unary.f32(i32 23, float %3013), !dx.precise !20
  %3015 = fmul float %3014, 0x3FD3441360000000
  %3016 = fcmp ugt float %3015, 0xC0150A6C00000000
  br i1 %3016, label %3017, label %3060
; <label>:3017
  %3018 = fcmp olt float %3015, 0x4012B1FBE0000000
  br i1 %3018, label %3019, label %3060
; <label>:3019
  %3020 = fcmp olt float %3015, 0xBFE7D4CEC0000000
  br i1 %3020, label %3021, label %3025
; <label>:3021
  %3022 = fadd float %3015, 0x40150A6C00000000
  %3023 = fmul float %3022, 3.000000e+00
  %3024 = fdiv float %3023, 0x40120FD220000000
  br label %3029
; <label>:3025
  %3026 = fadd float %3015, 0x3FE7D4CEC0000000
  %3027 = fmul float %3026, 3.000000e+00
  %3028 = fdiv float %3027, 0x4015AC95C0000000
  br label %3029
; <label>:3029
  %3030 = phi float [ %3024, %3021 ], [ %3028, %3025 ]
  %3031 = fptosi float %3030 to i32
  %3032 = sitofp i32 %3031 to float
  %3033 = fsub float %3030, %3032
  %3034 = icmp eq i32 %3031, 0
  br i1 %3020, label %3035, label %3041
; <label>:3035
  br i1 %3034, label %3046, label %3036
; <label>:3036
  %3037 = icmp eq i32 %3031, 1
  %3038 = select i1 %3037, float -4.000000e+00, float 0xC009424EA0000000
  %3039 = select i1 %3037, float 0xC009424EA0000000, float 0xBFDF0E5600000000
  %3040 = select i1 %3037, float 0xBFDF0E5600000000, float 0x3FFD904FE0000000
  br label %3046
; <label>:3041
  br i1 %3034, label %3046, label %3042
; <label>:3042
  %3043 = icmp eq i32 %3031, 1
  %3044 = select i1 %3043, float 0x4000A5F360000000, float 0x400D585180000000
  %3045 = select i1 %3043, float 0x400D585180000000, float 4.000000e+00
  br label %3046
; <label>:3046
  %3047 = phi float [ -4.000000e+00, %3035 ], [ 0xBFE6FE58E0000000, %3041 ], [ %3038, %3036 ], [ %3044, %3042 ]
  %3048 = phi float [ -4.000000e+00, %3035 ], [ 0x4000A5F360000000, %3041 ], [ %3039, %3036 ], [ %3045, %3042 ]
  %3049 = phi float [ 0xC009424EA0000000, %3035 ], [ 0x400D585180000000, %3041 ], [ %3040, %3036 ], [ 4.000000e+00, %3042 ]
  %3050 = fmul float %3047, 5.000000e-01
  %3051 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %3048, float %3050), !dx.precise !20
  %3052 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3049, float %3051), !dx.precise !20
  %3053 = fsub float -0.000000e+00, %3047
  %3054 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %3048, float %3053), !dx.precise !20
  %3055 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3049, float %3054), !dx.precise !20
  %3056 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3048, float %3050), !dx.precise !20
  %3057 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3049, float %3056), !dx.precise !20
  %3058 = fmul float %3033, %3033
  %3059 = call float @dx.op.dot3.f32(i32 55, float %3058, float %3033, float 1.000000e+00, float %3052, float %3055, float %3057), !dx.precise !20
  br label %3060
; <label>:3060
  %3061 = phi float [ %3059, %3046 ], [ -4.000000e+00, %3008 ], [ 4.000000e+00, %3017 ]
  %3062 = fmul float %3061, 0x400A934F00000000
  %3063 = call float @dx.op.unary.f32(i32 21, float %3062), !dx.precise !20
  br label %3064
; <label>:3064
  %3065 = phi float [ %2959, %3060 ], [ %2901, %2873 ]
  %3066 = phi float [ %3011, %3060 ], [ %2904, %2873 ]
  %3067 = phi float [ %3063, %3060 ], [ %2906, %2873 ]
  br i1 %2731, label %4152, label %3068
; <label>:3068
  %3069 = fdiv float 1.000000e+00, %39
  %3070 = fdiv float 0x3F1A36E2E0000000, %82
  %3071 = call float @dx.op.unary.f32(i32 23, float %3070), !dx.precise !20
  %3072 = fmul float %3069, %3071
  %3073 = call float @dx.op.unary.f32(i32 21, float %3072), !dx.precise !20
  %3074 = fmul float %3073, 4.800000e+01
  %3075 = fsub float 0x3F9CD03140000000, %3074
  %3076 = fdiv float 0x3FA8DEF2E0000000, %3075
  %3077 = fdiv float %85, %82
  %3078 = call float @dx.op.unary.f32(i32 23, float %3077), !dx.precise !20
  %3079 = fmul float %3069, %3078
  %3080 = call float @dx.op.unary.f32(i32 21, float %3079), !dx.precise !20
  %3081 = fmul float %3080, 4.800000e+01
  %3082 = fdiv float %3081, 4.800000e+01
  %3083 = call float @dx.op.unary.f32(i32 23, float %3082), !dx.precise !20
  %3084 = fmul float %3083, 0x3FD3441360000000
  %3085 = fmul float %3084, 1.150000e+01
  %3086 = fdiv float %3085, 0x40028CD160000000
  %3087 = fadd float %3086, 6.500000e+00
  %3088 = fmul float %3082, 0x4047FD70A0000000
  %3089 = fadd float %3088, 0x3F947AE140000000
  %3090 = fdiv float %3089, 0x4013333340000000
  %3091 = call float @dx.op.unary.f32(i32 23, float %3090), !dx.precise !20
  %3092 = fmul float %3091, 0x3FD3441360000000
  %3093 = call float @dx.op.unary.f32(i32 21, float %3087), !dx.precise !20
  %3094 = fmul float %3093, 0x3FC70A3D80000000
  %3095 = fcmp ogt float %3094, 0.000000e+00
  %3096 = select i1 %3095, float %3094, float 0x3F10000000000000
  %3097 = call float @dx.op.unary.f32(i32 23, float %3096), !dx.precise !20
  %3098 = fmul float %3097, 0x3FD3441360000000
  %3099 = fcmp ugt float %3098, 0xC0150A6C00000000
  br i1 %3099, label %3100, label %3143
; <label>:3100
  %3101 = fcmp olt float %3098, 0x4012B1FBE0000000
  br i1 %3101, label %3102, label %3143
; <label>:3102
  %3103 = fcmp olt float %3098, 0xBFE7D4CEC0000000
  br i1 %3103, label %3104, label %3108
; <label>:3104
  %3105 = fadd float %3098, 0x40150A6C00000000
  %3106 = fmul float %3105, 3.000000e+00
  %3107 = fdiv float %3106, 0x40120FD220000000
  br label %3112
; <label>:3108
  %3109 = fadd float %3098, 0x3FE7D4CEC0000000
  %3110 = fmul float %3109, 3.000000e+00
  %3111 = fdiv float %3110, 0x4015AC95C0000000
  br label %3112
; <label>:3112
  %3113 = phi float [ %3107, %3104 ], [ %3111, %3108 ]
  %3114 = fptosi float %3113 to i32
  %3115 = sitofp i32 %3114 to float
  %3116 = fsub float %3113, %3115
  %3117 = icmp eq i32 %3114, 0
  br i1 %3103, label %3118, label %3124
; <label>:3118
  br i1 %3117, label %3129, label %3119
; <label>:3119
  %3120 = icmp eq i32 %3114, 1
  %3121 = select i1 %3120, float -4.000000e+00, float 0xC009424EA0000000
  %3122 = select i1 %3120, float 0xC009424EA0000000, float 0xBFDF0E5600000000
  %3123 = select i1 %3120, float 0xBFDF0E5600000000, float 0x3FFD904FE0000000
  br label %3129
; <label>:3124
  br i1 %3117, label %3129, label %3125
; <label>:3125
  %3126 = icmp eq i32 %3114, 1
  %3127 = select i1 %3126, float 0x4000A5F360000000, float 0x400D585180000000
  %3128 = select i1 %3126, float 0x400D585180000000, float 4.000000e+00
  br label %3129
; <label>:3129
  %3130 = phi float [ -4.000000e+00, %3118 ], [ 0xBFE6FE58E0000000, %3124 ], [ %3121, %3119 ], [ %3127, %3125 ]
  %3131 = phi float [ -4.000000e+00, %3118 ], [ 0x4000A5F360000000, %3124 ], [ %3122, %3119 ], [ %3128, %3125 ]
  %3132 = phi float [ 0xC009424EA0000000, %3118 ], [ 0x400D585180000000, %3124 ], [ %3123, %3119 ], [ 4.000000e+00, %3125 ]
  %3133 = fmul float %3130, 5.000000e-01
  %3134 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %3131, float %3133), !dx.precise !20
  %3135 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3132, float %3134), !dx.precise !20
  %3136 = fsub float -0.000000e+00, %3130
  %3137 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %3131, float %3136), !dx.precise !20
  %3138 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3132, float %3137), !dx.precise !20
  %3139 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3131, float %3133), !dx.precise !20
  %3140 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3132, float %3139), !dx.precise !20
  %3141 = fmul float %3116, %3116
  %3142 = call float @dx.op.dot3.f32(i32 55, float %3141, float %3116, float 1.000000e+00, float %3135, float %3138, float %3140), !dx.precise !20
  br label %3143
; <label>:3143
  %3144 = phi float [ %3142, %3129 ], [ -4.000000e+00, %3068 ], [ 4.000000e+00, %3100 ]
  %3145 = fmul float %3144, 0x400A934F00000000
  %3146 = call float @dx.op.unary.f32(i32 21, float %3145), !dx.precise !20
  %3147 = fdiv float %3146, 0x4013333340000000
  %3148 = call float @dx.op.unary.f32(i32 23, float %3147), !dx.precise !20
  %3149 = fmul float %3148, 0x3FD3441360000000
  %3150 = call float @dx.op.binary.f32(i32 36, float %3087, float 0x40204906E0000000), !dx.precise !20
  %3151 = call float @dx.op.unary.f32(i32 21, float %3150), !dx.precise !20
  %3152 = fmul float %3151, 0x3FC70A3D80000000
  %3153 = fcmp ogt float %3152, 0.000000e+00
  %3154 = select i1 %3153, float %3152, float 0x3F10000000000000
  %3155 = call float @dx.op.unary.f32(i32 23, float %3154), !dx.precise !20
  %3156 = fmul float %3155, 0x3FD3441360000000
  %3157 = fcmp ugt float %3156, 0xC0150A6C00000000
  br i1 %3157, label %3158, label %3201
; <label>:3158
  %3159 = fcmp olt float %3156, 0x4012B1FBE0000000
  br i1 %3159, label %3160, label %3201
; <label>:3160
  %3161 = fcmp olt float %3156, 0xBFE7D4CEC0000000
  br i1 %3161, label %3162, label %3166
; <label>:3162
  %3163 = fadd float %3156, 0x40150A6C00000000
  %3164 = fmul float %3163, 3.000000e+00
  %3165 = fdiv float %3164, 0x40120FD220000000
  br label %3170
; <label>:3166
  %3167 = fadd float %3156, 0x3FE7D4CEC0000000
  %3168 = fmul float %3167, 3.000000e+00
  %3169 = fdiv float %3168, 0x4015AC95C0000000
  br label %3170
; <label>:3170
  %3171 = phi float [ %3165, %3162 ], [ %3169, %3166 ]
  %3172 = fptosi float %3171 to i32
  %3173 = sitofp i32 %3172 to float
  %3174 = fsub float %3171, %3173
  %3175 = icmp eq i32 %3172, 0
  br i1 %3161, label %3176, label %3182
; <label>:3176
  br i1 %3175, label %3187, label %3177
; <label>:3177
  %3178 = icmp eq i32 %3172, 1
  %3179 = select i1 %3178, float -4.000000e+00, float 0xC009424EA0000000
  %3180 = select i1 %3178, float 0xC009424EA0000000, float 0xBFDF0E5600000000
  %3181 = select i1 %3178, float 0xBFDF0E5600000000, float 0x3FFD904FE0000000
  br label %3187
; <label>:3182
  br i1 %3175, label %3187, label %3183
; <label>:3183
  %3184 = icmp eq i32 %3172, 1
  %3185 = select i1 %3184, float 0x4000A5F360000000, float 0x400D585180000000
  %3186 = select i1 %3184, float 0x400D585180000000, float 4.000000e+00
  br label %3187
; <label>:3187
  %3188 = phi float [ -4.000000e+00, %3176 ], [ 0xBFE6FE58E0000000, %3182 ], [ %3179, %3177 ], [ %3185, %3183 ]
  %3189 = phi float [ -4.000000e+00, %3176 ], [ 0x4000A5F360000000, %3182 ], [ %3180, %3177 ], [ %3186, %3183 ]
  %3190 = phi float [ 0xC009424EA0000000, %3176 ], [ 0x400D585180000000, %3182 ], [ %3181, %3177 ], [ 4.000000e+00, %3183 ]
  %3191 = fmul float %3188, 5.000000e-01
  %3192 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %3189, float %3191), !dx.precise !20
  %3193 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3190, float %3192), !dx.precise !20
  %3194 = fsub float -0.000000e+00, %3188
  %3195 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %3189, float %3194), !dx.precise !20
  %3196 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3190, float %3195), !dx.precise !20
  %3197 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3189, float %3191), !dx.precise !20
  %3198 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3190, float %3197), !dx.precise !20
  %3199 = fmul float %3174, %3174
  %3200 = call float @dx.op.dot3.f32(i32 55, float %3199, float %3174, float 1.000000e+00, float %3193, float %3196, float %3198), !dx.precise !20
  br label %3201
; <label>:3201
  %3202 = phi float [ %3200, %3187 ], [ -4.000000e+00, %3143 ], [ 4.000000e+00, %3158 ]
  %3203 = fmul float %3202, 0x400A934F00000000
  %3204 = call float @dx.op.unary.f32(i32 21, float %3203), !dx.precise !20
  %3205 = fdiv float %3204, 0x4013333340000000
  %3206 = call float @dx.op.unary.f32(i32 23, float %3205), !dx.precise !20
  %3207 = fmul float %3206, 0x3FD3441360000000
  %3208 = fcmp olt float %3207, %3149
  br i1 %3208, label %3209, label %3260
; <label>:3209
  %3210 = fdiv float %3149, %3092
  %3211 = fadd float %3210, 0xBFF13B13C0000000
  %3212 = fdiv float %3211, 0x3FF3E8B440000000
  %3213 = call float @dx.op.binary.f32(i32 36, float %3212, float 1.000000e+00), !dx.precise !20
  %3214 = fmul float %3213, 0x3FB6C0CEE0000000
  %3215 = fsub float 0xBFB3B13B20000000, %3214
  %3216 = fmul float %3213, 0x3FB6C0CCE0000000
  %3217 = fadd float %3216, 0x3FB3B13B20000000
  %3218 = fmul float %3213, 0x3FCCA52240000000
  %3219 = fadd float %3218, 0x3FCD89D8C0000000
  %3220 = fmul float %3213, 0x3FD41E3380000000
  %3221 = fadd float %3220, 0x3FD89D8A00000000
  %3222 = fmul float %3213, 0x3FD3332780000000
  %3223 = fadd float %3222, 0x3FE13B13C0000000
  %3224 = fmul float %3213, 0x3FCCCB3180000000
  %3225 = fadd float %3224, 0x3FE62762A0000000
  %3226 = fmul float %3213, 0x3FBE8AC400000000
  %3227 = fadd float %3226, 0x3FEB13B140000000
  %3228 = fmul float %3207, 7.000000e+00
  %3229 = fdiv float %3228, %3149
  %3230 = fptosi float %3229 to i32
  %3231 = icmp eq i32 %3230, 0
  br i1 %3231, label %3244, label %3232
; <label>:3232
  %3233 = icmp eq i32 %3230, 1
  br i1 %3233, label %3244, label %3234
; <label>:3234
  %3235 = icmp eq i32 %3230, 2
  br i1 %3235, label %3244, label %3236
; <label>:3236
  %3237 = icmp eq i32 %3230, 3
  br i1 %3237, label %3244, label %3238
; <label>:3238
  %3239 = icmp eq i32 %3230, 4
  br i1 %3239, label %3244, label %3240
; <label>:3240
  %3241 = icmp eq i32 %3230, 5
  %3242 = select i1 %3241, float %3225, float %3227
  %3243 = select i1 %3241, float %3227, float 1.000000e+00
  br label %3244
; <label>:3244
  %3245 = phi float [ %3215, %3209 ], [ %3217, %3232 ], [ %3219, %3234 ], [ %3221, %3236 ], [ %3223, %3238 ], [ %3242, %3240 ]
  %3246 = phi float [ %3217, %3209 ], [ %3219, %3232 ], [ %3221, %3234 ], [ %3223, %3236 ], [ %3225, %3238 ], [ %3243, %3240 ]
  %3247 = phi float [ %3219, %3209 ], [ %3221, %3232 ], [ %3223, %3234 ], [ %3225, %3236 ], [ %3227, %3238 ], [ 1.000000e+00, %3240 ]
  %3248 = fmul float %3245, 5.000000e-01
  %3249 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %3246, float %3248), !dx.precise !20
  %3250 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3247, float %3249), !dx.precise !20
  %3251 = fsub float -0.000000e+00, %3245
  %3252 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %3246, float %3251), !dx.precise !20
  %3253 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3247, float %3252), !dx.precise !20
  %3254 = fmul float %3250, 2.000000e+00
  %3255 = sitofp i32 %3230 to float
  %3256 = fsub float %3229, %3255
  %3257 = fmul float %3256, %3254
  %3258 = fadd float %3257, %3253
  %3259 = fmul float %3229, %3258
  br label %3260
; <label>:3260
  %3261 = phi float [ %3259, %3244 ], [ 0.000000e+00, %3201 ]
  %3262 = fdiv float %3207, %3092
  %3263 = fmul float %3261, 5.000000e-01
  %3264 = fsub float 7.000000e+00, %3263
  %3265 = fdiv float %3264, 6.500000e+00
  %3266 = call float @dx.op.binary.f32(i32 35, float %3265, float %3261), !dx.precise !20
  %3267 = fsub float %3262, %3266
  %3268 = fsub float 0x400291E400000000, %3266
  %3269 = fdiv float %3267, %3268
  %3270 = call float @dx.op.binary.f32(i32 36, float %3269, float 1.000000e+00), !dx.precise !20
  %3271 = fmul float %3266, -5.000000e-01
  %3272 = fdiv float %3271, 7.000000e+00
  %3273 = fsub float 0xBFC5390500000000, %3272
  %3274 = fmul float %3270, %3273
  %3275 = fadd float %3272, %3274
  %3276 = fmul float %3266, 5.000000e-01
  %3277 = fdiv float %3276, 7.000000e+00
  %3278 = fsub float 0x3FC5390400000000, %3277
  %3279 = fmul float %3270, %3278
  %3280 = fadd float %3277, %3279
  %3281 = fmul float %3266, 1.500000e+00
  %3282 = fdiv float %3281, 7.000000e+00
  %3283 = fsub float 0x3FDD177D80000000, %3282
  %3284 = fmul float %3270, %3283
  %3285 = fadd float %3282, %3284
  %3286 = fmul float %3266, 2.500000e+00
  %3287 = fdiv float %3286, 7.000000e+00
  %3288 = fsub float 0x3FE65DDEC0000000, %3287
  %3289 = fmul float %3270, %3288
  %3290 = fadd float %3287, %3289
  %3291 = fmul float %3266, 3.500000e+00
  %3292 = fdiv float %3291, 7.000000e+00
  %3293 = fsub float 0x3FEAD4A780000000, %3292
  %3294 = fmul float %3270, %3293
  %3295 = fadd float %3292, %3294
  %3296 = fmul float %3266, 4.500000e+00
  %3297 = fdiv float %3296, 7.000000e+00
  %3298 = fsub float 0x3FED5A2F00000000, %3297
  %3299 = fmul float %3270, %3298
  %3300 = fadd float %3297, %3299
  %3301 = fmul float %3266, 5.500000e+00
  %3302 = fdiv float %3301, 7.000000e+00
  %3303 = fsub float 0x3FEEE509C0000000, %3302
  %3304 = fmul float %3270, %3303
  %3305 = fadd float %3302, %3304
  %3306 = fdiv float %3263, 7.000000e+00
  %3307 = fsub float 1.000000e+00, %3306
  %3308 = fadd float %3306, 1.000000e+00
  %3309 = fmul float %3092, %3275
  %3310 = fadd float %3309, 0x3FE5CCBA80000000
  %3311 = fmul float %3092, %3280
  %3312 = fadd float %3311, 0x3FE5CCBA80000000
  %3313 = fmul float %3092, %3285
  %3314 = fadd float %3313, 0x3FE5CCBA80000000
  %3315 = fmul float %3092, %3290
  %3316 = fadd float %3315, 0x3FE5CCBA80000000
  %3317 = fmul float %3092, %3295
  %3318 = fadd float %3317, 0x3FE5CCBA80000000
  %3319 = fmul float %3092, %3300
  %3320 = fadd float %3319, 0x3FE5CCBA80000000
  %3321 = fmul float %3092, %3305
  %3322 = fadd float %3321, 0x3FE5CCBA80000000
  %3323 = fmul float %3092, %3307
  %3324 = fadd float %3323, 0x3FE5CCBA80000000
  %3325 = fmul float %3092, %3308
  %3326 = fadd float %3325, 0x3FE5CCBA80000000
  %3327 = fadd float %3207, 0x3FE5CCBA80000000
  %3328 = fcmp olt float %3065, 0x3F804AAF80000000
  br i1 %3328, label %3329, label %3336
; <label>:3329
  %3330 = fdiv float %3065, 0x3F804AAF80000000
  %3331 = call float @dx.op.unary.f32(i32 23, float %3330), !dx.precise !20
  %3332 = fmul float %3076, %3331
  %3333 = call float @dx.op.unary.f32(i32 21, float %3332), !dx.precise !20
  %3334 = fmul float %3075, %3333
  %3335 = fadd float %3074, %3334
  br label %3467
; <label>:3336
  %3337 = fcmp ogt float %3065, 0.000000e+00
  %3338 = select i1 %3337, float %3065, float 0x3F10000000000000
  %3339 = call float @dx.op.unary.f32(i32 23, float %3338), !dx.precise !20
  %3340 = fmul float %3339, 0x3FD3441360000000
  %3341 = fcmp ugt float %3340, 0xC0150A6C00000000
  br i1 %3341, label %3342, label %3385
; <label>:3342
  %3343 = fcmp olt float %3340, 0x4012B1FBE0000000
  br i1 %3343, label %3344, label %3385
; <label>:3344
  %3345 = fcmp olt float %3340, 0xBFE7D4CEC0000000
  br i1 %3345, label %3346, label %3350
; <label>:3346
  %3347 = fadd float %3340, 0x40150A6C00000000
  %3348 = fmul float %3347, 3.000000e+00
  %3349 = fdiv float %3348, 0x40120FD220000000
  br label %3354
; <label>:3350
  %3351 = fadd float %3340, 0x3FE7D4CEC0000000
  %3352 = fmul float %3351, 3.000000e+00
  %3353 = fdiv float %3352, 0x4015AC95C0000000
  br label %3354
; <label>:3354
  %3355 = phi float [ %3349, %3346 ], [ %3353, %3350 ]
  %3356 = fptosi float %3355 to i32
  %3357 = sitofp i32 %3356 to float
  %3358 = fsub float %3355, %3357
  %3359 = icmp eq i32 %3356, 0
  br i1 %3345, label %3360, label %3366
; <label>:3360
  br i1 %3359, label %3371, label %3361
; <label>:3361
  %3362 = icmp eq i32 %3356, 1
  %3363 = select i1 %3362, float -4.000000e+00, float 0xC009424EA0000000
  %3364 = select i1 %3362, float 0xC009424EA0000000, float 0xBFDF0E5600000000
  %3365 = select i1 %3362, float 0xBFDF0E5600000000, float 0x3FFD904FE0000000
  br label %3371
; <label>:3366
  br i1 %3359, label %3371, label %3367
; <label>:3367
  %3368 = icmp eq i32 %3356, 1
  %3369 = select i1 %3368, float 0x4000A5F360000000, float 0x400D585180000000
  %3370 = select i1 %3368, float 0x400D585180000000, float 4.000000e+00
  br label %3371
; <label>:3371
  %3372 = phi float [ -4.000000e+00, %3360 ], [ 0xBFE6FE58E0000000, %3366 ], [ %3363, %3361 ], [ %3369, %3367 ]
  %3373 = phi float [ -4.000000e+00, %3360 ], [ 0x4000A5F360000000, %3366 ], [ %3364, %3361 ], [ %3370, %3367 ]
  %3374 = phi float [ 0xC009424EA0000000, %3360 ], [ 0x400D585180000000, %3366 ], [ %3365, %3361 ], [ 4.000000e+00, %3367 ]
  %3375 = fmul float %3372, 5.000000e-01
  %3376 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %3373, float %3375), !dx.precise !20
  %3377 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3374, float %3376), !dx.precise !20
  %3378 = fsub float -0.000000e+00, %3372
  %3379 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %3373, float %3378), !dx.precise !20
  %3380 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3374, float %3379), !dx.precise !20
  %3381 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3373, float %3375), !dx.precise !20
  %3382 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3374, float %3381), !dx.precise !20
  %3383 = fmul float %3358, %3358
  %3384 = call float @dx.op.dot3.f32(i32 55, float %3383, float %3358, float 1.000000e+00, float %3377, float %3380, float %3382), !dx.precise !20
  br label %3385
; <label>:3385
  %3386 = phi float [ %3384, %3371 ], [ -4.000000e+00, %3336 ], [ 4.000000e+00, %3342 ]
  %3387 = fmul float %3386, 0x400A934F00000000
  %3388 = call float @dx.op.unary.f32(i32 21, float %3387), !dx.precise !20
  %3389 = fcmp ogt float %3388, 0.000000e+00
  %3390 = select i1 %3389, float %3388, float 0x3F10000000000000
  %3391 = call float @dx.op.unary.f32(i32 23, float %3390), !dx.precise !20
  %3392 = fmul float %3391, 0x3FD3441360000000
  %3393 = fcmp ugt float %3392, 0xC004533280000000
  br i1 %3393, label %3394, label %3461
; <label>:3394
  %3395 = fcmp olt float %3392, %3327
  br i1 %3395, label %3396, label %3455
; <label>:3396
  %3397 = fcmp olt float %3392, 0x3FE5CCBA40000000
  br i1 %3397, label %3398, label %3402
; <label>:3398
  %3399 = fadd float %3392, 0x4004533280000000
  %3400 = fmul float %3399, 7.000000e+00
  %3401 = fdiv float %3400, 0x4009C66100000000
  br label %3407
; <label>:3402
  %3403 = fadd float %3392, 0xBFE5CCBA40000000
  %3404 = fmul float %3403, 7.000000e+00
  %3405 = fadd float %3327, 0xBFE5CCBA40000000
  %3406 = fdiv float %3404, %3405
  br label %3407
; <label>:3407
  %3408 = phi float [ %3401, %3398 ], [ %3406, %3402 ]
  %3409 = fptosi float %3408 to i32
  %3410 = sitofp i32 %3409 to float
  %3411 = fsub float %3408, %3410
  %3412 = icmp eq i32 %3409, 0
  br i1 %3397, label %3413, label %3427
; <label>:3413
  br i1 %3412, label %3441, label %3414
; <label>:3414
  %3415 = icmp eq i32 %3409, 1
  br i1 %3415, label %3441, label %3416
; <label>:3416
  %3417 = icmp eq i32 %3409, 2
  br i1 %3417, label %3441, label %3418
; <label>:3418
  %3419 = icmp eq i32 %3409, 3
  br i1 %3419, label %3441, label %3420
; <label>:3420
  %3421 = icmp eq i32 %3409, 4
  br i1 %3421, label %3441, label %3422
; <label>:3422
  %3423 = icmp eq i32 %3409, 5
  %3424 = select i1 %3423, float 0xBFDCAC0840000000, float 0x3F75379FA0000000
  %3425 = select i1 %3423, float 0x3F75379FA0000000, float 0x3FDCDEF440000000
  %3426 = select i1 %3423, float 0x3FDCDEF440000000, float 0x3FED29FAC0000000
  br label %3441
; <label>:3427
  br i1 %3412, label %3441, label %3428
; <label>:3428
  %3429 = icmp eq i32 %3409, 1
  br i1 %3429, label %3441, label %3430
; <label>:3430
  %3431 = icmp eq i32 %3409, 2
  br i1 %3431, label %3441, label %3432
; <label>:3432
  %3433 = icmp eq i32 %3409, 3
  br i1 %3433, label %3441, label %3434
; <label>:3434
  %3435 = icmp eq i32 %3409, 4
  br i1 %3435, label %3441, label %3436
; <label>:3436
  %3437 = icmp eq i32 %3409, 5
  %3438 = select i1 %3437, float %3320, float %3322
  %3439 = select i1 %3437, float %3322, float %3324
  %3440 = select i1 %3437, float %3324, float %3326
  br label %3441
; <label>:3441
  %3442 = phi float [ 0xBFFB2EFB20000000, %3413 ], [ 0xBFFB2EFB20000000, %3414 ], [ 0xBFF7A57A80000000, %3416 ], [ 0xBFF3AA64C0000000, %3418 ], [ 0xBFEBAC7100000000, %3420 ], [ %3424, %3422 ], [ %3310, %3427 ], [ %3312, %3428 ], [ %3314, %3430 ], [ %3316, %3432 ], [ %3318, %3434 ], [ %3438, %3436 ]
  %3443 = phi float [ 0xBFFB2EFB20000000, %3413 ], [ 0xBFF7A57A80000000, %3414 ], [ 0xBFF3AA64C0000000, %3416 ], [ 0xBFEBAC7100000000, %3418 ], [ 0xBFDCAC0840000000, %3420 ], [ %3425, %3422 ], [ %3312, %3427 ], [ %3314, %3428 ], [ %3316, %3430 ], [ %3318, %3432 ], [ %3320, %3434 ], [ %3439, %3436 ]
  %3444 = phi float [ 0xBFF7A57A80000000, %3413 ], [ 0xBFF3AA64C0000000, %3414 ], [ 0xBFEBAC7100000000, %3416 ], [ 0xBFDCAC0840000000, %3418 ], [ 0x3F75379FA0000000, %3420 ], [ %3426, %3422 ], [ %3314, %3427 ], [ %3316, %3428 ], [ %3318, %3430 ], [ %3320, %3432 ], [ %3322, %3434 ], [ %3440, %3436 ]
  %3445 = fmul float %3442, 5.000000e-01
  %3446 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %3443, float %3445), !dx.precise !20
  %3447 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3444, float %3446), !dx.precise !20
  %3448 = fsub float -0.000000e+00, %3442
  %3449 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %3443, float %3448), !dx.precise !20
  %3450 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3444, float %3449), !dx.precise !20
  %3451 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3443, float %3445), !dx.precise !20
  %3452 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3444, float %3451), !dx.precise !20
  %3453 = fmul float %3411, %3411
  %3454 = call float @dx.op.dot3.f32(i32 55, float %3453, float %3411, float 1.000000e+00, float %3447, float %3450, float %3452), !dx.precise !20
  br label %3461
; <label>:3455
  %3456 = fsub float %3392, %3327
  %3457 = fmul float %3456, 0.000000e+00
  %3458 = fadd float %3324, %3326
  %3459 = fmul float %3458, 5.000000e-01
  %3460 = fadd float %3459, %3457
  br label %3461
; <label>:3461
  %3462 = phi float [ %3454, %3441 ], [ %3460, %3455 ], [ 0xBFFB2EFB20000000, %3385 ]
  %3463 = fmul float %3462, 0x400A934F00000000
  %3464 = call float @dx.op.unary.f32(i32 21, float %3463), !dx.precise !20
  %3465 = fadd float %3464, 0xBF947AE140000000
  %3466 = fmul float %3465, 0x3FF001B520000000
  br label %3467
; <label>:3467
  %3468 = phi float [ %3335, %3329 ], [ %3466, %3461 ]
  %3469 = fcmp olt float %3066, 0x3F804AAF80000000
  br i1 %3469, label %3470, label %3477
; <label>:3470
  %3471 = fdiv float %3066, 0x3F804AAF80000000
  %3472 = call float @dx.op.unary.f32(i32 23, float %3471), !dx.precise !20
  %3473 = fmul float %3076, %3472
  %3474 = call float @dx.op.unary.f32(i32 21, float %3473), !dx.precise !20
  %3475 = fmul float %3075, %3474
  %3476 = fadd float %3074, %3475
  br label %3608
; <label>:3477
  %3478 = fcmp ogt float %3066, 0.000000e+00
  %3479 = select i1 %3478, float %3066, float 0x3F10000000000000
  %3480 = call float @dx.op.unary.f32(i32 23, float %3479), !dx.precise !20
  %3481 = fmul float %3480, 0x3FD3441360000000
  %3482 = fcmp ugt float %3481, 0xC0150A6C00000000
  br i1 %3482, label %3483, label %3526
; <label>:3483
  %3484 = fcmp olt float %3481, 0x4012B1FBE0000000
  br i1 %3484, label %3485, label %3526
; <label>:3485
  %3486 = fcmp olt float %3481, 0xBFE7D4CEC0000000
  br i1 %3486, label %3487, label %3491
; <label>:3487
  %3488 = fadd float %3481, 0x40150A6C00000000
  %3489 = fmul float %3488, 3.000000e+00
  %3490 = fdiv float %3489, 0x40120FD220000000
  br label %3495
; <label>:3491
  %3492 = fadd float %3481, 0x3FE7D4CEC0000000
  %3493 = fmul float %3492, 3.000000e+00
  %3494 = fdiv float %3493, 0x4015AC95C0000000
  br label %3495
; <label>:3495
  %3496 = phi float [ %3490, %3487 ], [ %3494, %3491 ]
  %3497 = fptosi float %3496 to i32
  %3498 = sitofp i32 %3497 to float
  %3499 = fsub float %3496, %3498
  %3500 = icmp eq i32 %3497, 0
  br i1 %3486, label %3501, label %3507
; <label>:3501
  br i1 %3500, label %3512, label %3502
; <label>:3502
  %3503 = icmp eq i32 %3497, 1
  %3504 = select i1 %3503, float -4.000000e+00, float 0xC009424EA0000000
  %3505 = select i1 %3503, float 0xC009424EA0000000, float 0xBFDF0E5600000000
  %3506 = select i1 %3503, float 0xBFDF0E5600000000, float 0x3FFD904FE0000000
  br label %3512
; <label>:3507
  br i1 %3500, label %3512, label %3508
; <label>:3508
  %3509 = icmp eq i32 %3497, 1
  %3510 = select i1 %3509, float 0x4000A5F360000000, float 0x400D585180000000
  %3511 = select i1 %3509, float 0x400D585180000000, float 4.000000e+00
  br label %3512
; <label>:3512
  %3513 = phi float [ -4.000000e+00, %3501 ], [ 0xBFE6FE58E0000000, %3507 ], [ %3504, %3502 ], [ %3510, %3508 ]
  %3514 = phi float [ -4.000000e+00, %3501 ], [ 0x4000A5F360000000, %3507 ], [ %3505, %3502 ], [ %3511, %3508 ]
  %3515 = phi float [ 0xC009424EA0000000, %3501 ], [ 0x400D585180000000, %3507 ], [ %3506, %3502 ], [ 4.000000e+00, %3508 ]
  %3516 = fmul float %3513, 5.000000e-01
  %3517 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %3514, float %3516), !dx.precise !20
  %3518 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3515, float %3517), !dx.precise !20
  %3519 = fsub float -0.000000e+00, %3513
  %3520 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %3514, float %3519), !dx.precise !20
  %3521 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3515, float %3520), !dx.precise !20
  %3522 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3514, float %3516), !dx.precise !20
  %3523 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3515, float %3522), !dx.precise !20
  %3524 = fmul float %3499, %3499
  %3525 = call float @dx.op.dot3.f32(i32 55, float %3524, float %3499, float 1.000000e+00, float %3518, float %3521, float %3523), !dx.precise !20
  br label %3526
; <label>:3526
  %3527 = phi float [ %3525, %3512 ], [ -4.000000e+00, %3477 ], [ 4.000000e+00, %3483 ]
  %3528 = fmul float %3527, 0x400A934F00000000
  %3529 = call float @dx.op.unary.f32(i32 21, float %3528), !dx.precise !20
  %3530 = fcmp ogt float %3529, 0.000000e+00
  %3531 = select i1 %3530, float %3529, float 0x3F10000000000000
  %3532 = call float @dx.op.unary.f32(i32 23, float %3531), !dx.precise !20
  %3533 = fmul float %3532, 0x3FD3441360000000
  %3534 = fcmp ugt float %3533, 0xC004533280000000
  br i1 %3534, label %3535, label %3602
; <label>:3535
  %3536 = fcmp olt float %3533, %3327
  br i1 %3536, label %3537, label %3596
; <label>:3537
  %3538 = fcmp olt float %3533, 0x3FE5CCBA40000000
  br i1 %3538, label %3539, label %3543
; <label>:3539
  %3540 = fadd float %3533, 0x4004533280000000
  %3541 = fmul float %3540, 7.000000e+00
  %3542 = fdiv float %3541, 0x4009C66100000000
  br label %3548
; <label>:3543
  %3544 = fadd float %3533, 0xBFE5CCBA40000000
  %3545 = fmul float %3544, 7.000000e+00
  %3546 = fadd float %3327, 0xBFE5CCBA40000000
  %3547 = fdiv float %3545, %3546
  br label %3548
; <label>:3548
  %3549 = phi float [ %3542, %3539 ], [ %3547, %3543 ]
  %3550 = fptosi float %3549 to i32
  %3551 = sitofp i32 %3550 to float
  %3552 = fsub float %3549, %3551
  %3553 = icmp eq i32 %3550, 0
  br i1 %3538, label %3554, label %3568
; <label>:3554
  br i1 %3553, label %3582, label %3555
; <label>:3555
  %3556 = icmp eq i32 %3550, 1
  br i1 %3556, label %3582, label %3557
; <label>:3557
  %3558 = icmp eq i32 %3550, 2
  br i1 %3558, label %3582, label %3559
; <label>:3559
  %3560 = icmp eq i32 %3550, 3
  br i1 %3560, label %3582, label %3561
; <label>:3561
  %3562 = icmp eq i32 %3550, 4
  br i1 %3562, label %3582, label %3563
; <label>:3563
  %3564 = icmp eq i32 %3550, 5
  %3565 = select i1 %3564, float 0xBFDCAC0840000000, float 0x3F75379FA0000000
  %3566 = select i1 %3564, float 0x3F75379FA0000000, float 0x3FDCDEF440000000
  %3567 = select i1 %3564, float 0x3FDCDEF440000000, float 0x3FED29FAC0000000
  br label %3582
; <label>:3568
  br i1 %3553, label %3582, label %3569
; <label>:3569
  %3570 = icmp eq i32 %3550, 1
  br i1 %3570, label %3582, label %3571
; <label>:3571
  %3572 = icmp eq i32 %3550, 2
  br i1 %3572, label %3582, label %3573
; <label>:3573
  %3574 = icmp eq i32 %3550, 3
  br i1 %3574, label %3582, label %3575
; <label>:3575
  %3576 = icmp eq i32 %3550, 4
  br i1 %3576, label %3582, label %3577
; <label>:3577
  %3578 = icmp eq i32 %3550, 5
  %3579 = select i1 %3578, float %3320, float %3322
  %3580 = select i1 %3578, float %3322, float %3324
  %3581 = select i1 %3578, float %3324, float %3326
  br label %3582
; <label>:3582
  %3583 = phi float [ 0xBFFB2EFB20000000, %3554 ], [ 0xBFFB2EFB20000000, %3555 ], [ 0xBFF7A57A80000000, %3557 ], [ 0xBFF3AA64C0000000, %3559 ], [ 0xBFEBAC7100000000, %3561 ], [ %3565, %3563 ], [ %3310, %3568 ], [ %3312, %3569 ], [ %3314, %3571 ], [ %3316, %3573 ], [ %3318, %3575 ], [ %3579, %3577 ]
  %3584 = phi float [ 0xBFFB2EFB20000000, %3554 ], [ 0xBFF7A57A80000000, %3555 ], [ 0xBFF3AA64C0000000, %3557 ], [ 0xBFEBAC7100000000, %3559 ], [ 0xBFDCAC0840000000, %3561 ], [ %3566, %3563 ], [ %3312, %3568 ], [ %3314, %3569 ], [ %3316, %3571 ], [ %3318, %3573 ], [ %3320, %3575 ], [ %3580, %3577 ]
  %3585 = phi float [ 0xBFF7A57A80000000, %3554 ], [ 0xBFF3AA64C0000000, %3555 ], [ 0xBFEBAC7100000000, %3557 ], [ 0xBFDCAC0840000000, %3559 ], [ 0x3F75379FA0000000, %3561 ], [ %3567, %3563 ], [ %3314, %3568 ], [ %3316, %3569 ], [ %3318, %3571 ], [ %3320, %3573 ], [ %3322, %3575 ], [ %3581, %3577 ]
  %3586 = fmul float %3583, 5.000000e-01
  %3587 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %3584, float %3586), !dx.precise !20
  %3588 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3585, float %3587), !dx.precise !20
  %3589 = fsub float -0.000000e+00, %3583
  %3590 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %3584, float %3589), !dx.precise !20
  %3591 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3585, float %3590), !dx.precise !20
  %3592 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3584, float %3586), !dx.precise !20
  %3593 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3585, float %3592), !dx.precise !20
  %3594 = fmul float %3552, %3552
  %3595 = call float @dx.op.dot3.f32(i32 55, float %3594, float %3552, float 1.000000e+00, float %3588, float %3591, float %3593), !dx.precise !20
  br label %3602
; <label>:3596
  %3597 = fsub float %3533, %3327
  %3598 = fmul float %3597, 0.000000e+00
  %3599 = fadd float %3324, %3326
  %3600 = fmul float %3599, 5.000000e-01
  %3601 = fadd float %3600, %3598
  br label %3602
; <label>:3602
  %3603 = phi float [ %3595, %3582 ], [ %3601, %3596 ], [ 0xBFFB2EFB20000000, %3526 ]
  %3604 = fmul float %3603, 0x400A934F00000000
  %3605 = call float @dx.op.unary.f32(i32 21, float %3604), !dx.precise !20
  %3606 = fadd float %3605, 0xBF947AE140000000
  %3607 = fmul float %3606, 0x3FF001B520000000
  br label %3608
; <label>:3608
  %3609 = phi float [ %3476, %3470 ], [ %3607, %3602 ]
  %3610 = fcmp olt float %3067, 0x3F804AAF80000000
  br i1 %3610, label %3611, label %3618
; <label>:3611
  %3612 = fdiv float %3067, 0x3F804AAF80000000
  %3613 = call float @dx.op.unary.f32(i32 23, float %3612), !dx.precise !20
  %3614 = fmul float %3076, %3613
  %3615 = call float @dx.op.unary.f32(i32 21, float %3614), !dx.precise !20
  %3616 = fmul float %3075, %3615
  %3617 = fadd float %3074, %3616
  br label %3749
; <label>:3618
  %3619 = fcmp ogt float %3067, 0.000000e+00
  %3620 = select i1 %3619, float %3067, float 0x3F10000000000000
  %3621 = call float @dx.op.unary.f32(i32 23, float %3620), !dx.precise !20
  %3622 = fmul float %3621, 0x3FD3441360000000
  %3623 = fcmp ugt float %3622, 0xC0150A6C00000000
  br i1 %3623, label %3624, label %3667
; <label>:3624
  %3625 = fcmp olt float %3622, 0x4012B1FBE0000000
  br i1 %3625, label %3626, label %3667
; <label>:3626
  %3627 = fcmp olt float %3622, 0xBFE7D4CEC0000000
  br i1 %3627, label %3628, label %3632
; <label>:3628
  %3629 = fadd float %3622, 0x40150A6C00000000
  %3630 = fmul float %3629, 3.000000e+00
  %3631 = fdiv float %3630, 0x40120FD220000000
  br label %3636
; <label>:3632
  %3633 = fadd float %3622, 0x3FE7D4CEC0000000
  %3634 = fmul float %3633, 3.000000e+00
  %3635 = fdiv float %3634, 0x4015AC95C0000000
  br label %3636
; <label>:3636
  %3637 = phi float [ %3631, %3628 ], [ %3635, %3632 ]
  %3638 = fptosi float %3637 to i32
  %3639 = sitofp i32 %3638 to float
  %3640 = fsub float %3637, %3639
  %3641 = icmp eq i32 %3638, 0
  br i1 %3627, label %3642, label %3648
; <label>:3642
  br i1 %3641, label %3653, label %3643
; <label>:3643
  %3644 = icmp eq i32 %3638, 1
  %3645 = select i1 %3644, float -4.000000e+00, float 0xC009424EA0000000
  %3646 = select i1 %3644, float 0xC009424EA0000000, float 0xBFDF0E5600000000
  %3647 = select i1 %3644, float 0xBFDF0E5600000000, float 0x3FFD904FE0000000
  br label %3653
; <label>:3648
  br i1 %3641, label %3653, label %3649
; <label>:3649
  %3650 = icmp eq i32 %3638, 1
  %3651 = select i1 %3650, float 0x4000A5F360000000, float 0x400D585180000000
  %3652 = select i1 %3650, float 0x400D585180000000, float 4.000000e+00
  br label %3653
; <label>:3653
  %3654 = phi float [ -4.000000e+00, %3642 ], [ 0xBFE6FE58E0000000, %3648 ], [ %3645, %3643 ], [ %3651, %3649 ]
  %3655 = phi float [ -4.000000e+00, %3642 ], [ 0x4000A5F360000000, %3648 ], [ %3646, %3643 ], [ %3652, %3649 ]
  %3656 = phi float [ 0xC009424EA0000000, %3642 ], [ 0x400D585180000000, %3648 ], [ %3647, %3643 ], [ 4.000000e+00, %3649 ]
  %3657 = fmul float %3654, 5.000000e-01
  %3658 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %3655, float %3657), !dx.precise !20
  %3659 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3656, float %3658), !dx.precise !20
  %3660 = fsub float -0.000000e+00, %3654
  %3661 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %3655, float %3660), !dx.precise !20
  %3662 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3656, float %3661), !dx.precise !20
  %3663 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3655, float %3657), !dx.precise !20
  %3664 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3656, float %3663), !dx.precise !20
  %3665 = fmul float %3640, %3640
  %3666 = call float @dx.op.dot3.f32(i32 55, float %3665, float %3640, float 1.000000e+00, float %3659, float %3662, float %3664), !dx.precise !20
  br label %3667
; <label>:3667
  %3668 = phi float [ %3666, %3653 ], [ -4.000000e+00, %3618 ], [ 4.000000e+00, %3624 ]
  %3669 = fmul float %3668, 0x400A934F00000000
  %3670 = call float @dx.op.unary.f32(i32 21, float %3669), !dx.precise !20
  %3671 = fcmp ogt float %3670, 0.000000e+00
  %3672 = select i1 %3671, float %3670, float 0x3F10000000000000
  %3673 = call float @dx.op.unary.f32(i32 23, float %3672), !dx.precise !20
  %3674 = fmul float %3673, 0x3FD3441360000000
  %3675 = fcmp ugt float %3674, 0xC004533280000000
  br i1 %3675, label %3676, label %3743
; <label>:3676
  %3677 = fcmp olt float %3674, %3327
  br i1 %3677, label %3678, label %3737
; <label>:3678
  %3679 = fcmp olt float %3674, 0x3FE5CCBA40000000
  br i1 %3679, label %3680, label %3684
; <label>:3680
  %3681 = fadd float %3674, 0x4004533280000000
  %3682 = fmul float %3681, 7.000000e+00
  %3683 = fdiv float %3682, 0x4009C66100000000
  br label %3689
; <label>:3684
  %3685 = fadd float %3674, 0xBFE5CCBA40000000
  %3686 = fmul float %3685, 7.000000e+00
  %3687 = fadd float %3327, 0xBFE5CCBA40000000
  %3688 = fdiv float %3686, %3687
  br label %3689
; <label>:3689
  %3690 = phi float [ %3683, %3680 ], [ %3688, %3684 ]
  %3691 = fptosi float %3690 to i32
  %3692 = sitofp i32 %3691 to float
  %3693 = fsub float %3690, %3692
  %3694 = icmp eq i32 %3691, 0
  br i1 %3679, label %3695, label %3709
; <label>:3695
  br i1 %3694, label %3723, label %3696
; <label>:3696
  %3697 = icmp eq i32 %3691, 1
  br i1 %3697, label %3723, label %3698
; <label>:3698
  %3699 = icmp eq i32 %3691, 2
  br i1 %3699, label %3723, label %3700
; <label>:3700
  %3701 = icmp eq i32 %3691, 3
  br i1 %3701, label %3723, label %3702
; <label>:3702
  %3703 = icmp eq i32 %3691, 4
  br i1 %3703, label %3723, label %3704
; <label>:3704
  %3705 = icmp eq i32 %3691, 5
  %3706 = select i1 %3705, float 0xBFDCAC0840000000, float 0x3F75379FA0000000
  %3707 = select i1 %3705, float 0x3F75379FA0000000, float 0x3FDCDEF440000000
  %3708 = select i1 %3705, float 0x3FDCDEF440000000, float 0x3FED29FAC0000000
  br label %3723
; <label>:3709
  br i1 %3694, label %3723, label %3710
; <label>:3710
  %3711 = icmp eq i32 %3691, 1
  br i1 %3711, label %3723, label %3712
; <label>:3712
  %3713 = icmp eq i32 %3691, 2
  br i1 %3713, label %3723, label %3714
; <label>:3714
  %3715 = icmp eq i32 %3691, 3
  br i1 %3715, label %3723, label %3716
; <label>:3716
  %3717 = icmp eq i32 %3691, 4
  br i1 %3717, label %3723, label %3718
; <label>:3718
  %3719 = icmp eq i32 %3691, 5
  %3720 = select i1 %3719, float %3320, float %3322
  %3721 = select i1 %3719, float %3322, float %3324
  %3722 = select i1 %3719, float %3324, float %3326
  br label %3723
; <label>:3723
  %3724 = phi float [ 0xBFFB2EFB20000000, %3695 ], [ 0xBFFB2EFB20000000, %3696 ], [ 0xBFF7A57A80000000, %3698 ], [ 0xBFF3AA64C0000000, %3700 ], [ 0xBFEBAC7100000000, %3702 ], [ %3706, %3704 ], [ %3310, %3709 ], [ %3312, %3710 ], [ %3314, %3712 ], [ %3316, %3714 ], [ %3318, %3716 ], [ %3720, %3718 ]
  %3725 = phi float [ 0xBFFB2EFB20000000, %3695 ], [ 0xBFF7A57A80000000, %3696 ], [ 0xBFF3AA64C0000000, %3698 ], [ 0xBFEBAC7100000000, %3700 ], [ 0xBFDCAC0840000000, %3702 ], [ %3707, %3704 ], [ %3312, %3709 ], [ %3314, %3710 ], [ %3316, %3712 ], [ %3318, %3714 ], [ %3320, %3716 ], [ %3721, %3718 ]
  %3726 = phi float [ 0xBFF7A57A80000000, %3695 ], [ 0xBFF3AA64C0000000, %3696 ], [ 0xBFEBAC7100000000, %3698 ], [ 0xBFDCAC0840000000, %3700 ], [ 0x3F75379FA0000000, %3702 ], [ %3708, %3704 ], [ %3314, %3709 ], [ %3316, %3710 ], [ %3318, %3712 ], [ %3320, %3714 ], [ %3322, %3716 ], [ %3722, %3718 ]
  %3727 = fmul float %3724, 5.000000e-01
  %3728 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %3725, float %3727), !dx.precise !20
  %3729 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3726, float %3728), !dx.precise !20
  %3730 = fsub float -0.000000e+00, %3724
  %3731 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %3725, float %3730), !dx.precise !20
  %3732 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3726, float %3731), !dx.precise !20
  %3733 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3725, float %3727), !dx.precise !20
  %3734 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3726, float %3733), !dx.precise !20
  %3735 = fmul float %3693, %3693
  %3736 = call float @dx.op.dot3.f32(i32 55, float %3735, float %3693, float 1.000000e+00, float %3729, float %3732, float %3734), !dx.precise !20
  br label %3743
; <label>:3737
  %3738 = fsub float %3674, %3327
  %3739 = fmul float %3738, 0.000000e+00
  %3740 = fadd float %3324, %3326
  %3741 = fmul float %3740, 5.000000e-01
  %3742 = fadd float %3741, %3739
  br label %3743
; <label>:3743
  %3744 = phi float [ %3736, %3723 ], [ %3742, %3737 ], [ 0xBFFB2EFB20000000, %3667 ]
  %3745 = fmul float %3744, 0x400A934F00000000
  %3746 = call float @dx.op.unary.f32(i32 21, float %3745), !dx.precise !20
  %3747 = fadd float %3746, 0xBF947AE140000000
  %3748 = fmul float %3747, 0x3FF001B520000000
  br label %3749
; <label>:3749
  %3750 = phi float [ %3617, %3611 ], [ %3748, %3743 ]
  br i1 %45, label %3751, label %3911
; <label>:3751
  %3752 = call float @dx.op.dot3.f32(i32 55, float %3065, float %3066, float %3067, float 0x3FD16C3200000000, float 0x3FE59213E0000000, float 0x3FAB7D3140000000), !dx.precise !20
  %3753 = fcmp olt float %3752, 0x3F804AAF80000000
  br i1 %3753, label %3754, label %3761
; <label>:3754
  %3755 = fdiv float %3752, 0x3F804AAF80000000
  %3756 = call float @dx.op.unary.f32(i32 23, float %3755), !dx.precise !20
  %3757 = fmul float %3076, %3756
  %3758 = call float @dx.op.unary.f32(i32 21, float %3757), !dx.precise !20
  %3759 = fmul float %3075, %3758
  %3760 = fadd float %3074, %3759
  br label %3892
; <label>:3761
  %3762 = fcmp ogt float %3752, 0.000000e+00
  %3763 = select i1 %3762, float %3752, float 0x3F10000000000000
  %3764 = call float @dx.op.unary.f32(i32 23, float %3763), !dx.precise !20
  %3765 = fmul float %3764, 0x3FD3441360000000
  %3766 = fcmp ugt float %3765, 0xC0150A6C00000000
  br i1 %3766, label %3767, label %3810
; <label>:3767
  %3768 = fcmp olt float %3765, 0x4012B1FBE0000000
  br i1 %3768, label %3769, label %3810
; <label>:3769
  %3770 = fcmp olt float %3765, 0xBFE7D4CEC0000000
  br i1 %3770, label %3771, label %3775
; <label>:3771
  %3772 = fadd float %3765, 0x40150A6C00000000
  %3773 = fmul float %3772, 3.000000e+00
  %3774 = fdiv float %3773, 0x40120FD220000000
  br label %3779
; <label>:3775
  %3776 = fadd float %3765, 0x3FE7D4CEC0000000
  %3777 = fmul float %3776, 3.000000e+00
  %3778 = fdiv float %3777, 0x4015AC95C0000000
  br label %3779
; <label>:3779
  %3780 = phi float [ %3774, %3771 ], [ %3778, %3775 ]
  %3781 = fptosi float %3780 to i32
  %3782 = sitofp i32 %3781 to float
  %3783 = fsub float %3780, %3782
  %3784 = icmp eq i32 %3781, 0
  br i1 %3770, label %3785, label %3791
; <label>:3785
  br i1 %3784, label %3796, label %3786
; <label>:3786
  %3787 = icmp eq i32 %3781, 1
  %3788 = select i1 %3787, float -4.000000e+00, float 0xC009424EA0000000
  %3789 = select i1 %3787, float 0xC009424EA0000000, float 0xBFDF0E5600000000
  %3790 = select i1 %3787, float 0xBFDF0E5600000000, float 0x3FFD904FE0000000
  br label %3796
; <label>:3791
  br i1 %3784, label %3796, label %3792
; <label>:3792
  %3793 = icmp eq i32 %3781, 1
  %3794 = select i1 %3793, float 0x4000A5F360000000, float 0x400D585180000000
  %3795 = select i1 %3793, float 0x400D585180000000, float 4.000000e+00
  br label %3796
; <label>:3796
  %3797 = phi float [ -4.000000e+00, %3785 ], [ 0xBFE6FE58E0000000, %3791 ], [ %3788, %3786 ], [ %3794, %3792 ]
  %3798 = phi float [ -4.000000e+00, %3785 ], [ 0x4000A5F360000000, %3791 ], [ %3789, %3786 ], [ %3795, %3792 ]
  %3799 = phi float [ 0xC009424EA0000000, %3785 ], [ 0x400D585180000000, %3791 ], [ %3790, %3786 ], [ 4.000000e+00, %3792 ]
  %3800 = fmul float %3797, 5.000000e-01
  %3801 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %3798, float %3800), !dx.precise !20
  %3802 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3799, float %3801), !dx.precise !20
  %3803 = fsub float -0.000000e+00, %3797
  %3804 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %3798, float %3803), !dx.precise !20
  %3805 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3799, float %3804), !dx.precise !20
  %3806 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3798, float %3800), !dx.precise !20
  %3807 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3799, float %3806), !dx.precise !20
  %3808 = fmul float %3783, %3783
  %3809 = call float @dx.op.dot3.f32(i32 55, float %3808, float %3783, float 1.000000e+00, float %3802, float %3805, float %3807), !dx.precise !20
  br label %3810
; <label>:3810
  %3811 = phi float [ %3809, %3796 ], [ -4.000000e+00, %3761 ], [ 4.000000e+00, %3767 ]
  %3812 = fmul float %3811, 0x400A934F00000000
  %3813 = call float @dx.op.unary.f32(i32 21, float %3812), !dx.precise !20
  %3814 = fcmp ogt float %3813, 0.000000e+00
  %3815 = select i1 %3814, float %3813, float 0x3F10000000000000
  %3816 = call float @dx.op.unary.f32(i32 23, float %3815), !dx.precise !20
  %3817 = fmul float %3816, 0x3FD3441360000000
  %3818 = fcmp ugt float %3817, 0xC004533280000000
  br i1 %3818, label %3819, label %3886
; <label>:3819
  %3820 = fcmp olt float %3817, %3327
  br i1 %3820, label %3821, label %3880
; <label>:3821
  %3822 = fcmp olt float %3817, 0x3FE5CCBA40000000
  br i1 %3822, label %3823, label %3827
; <label>:3823
  %3824 = fadd float %3817, 0x4004533280000000
  %3825 = fmul float %3824, 7.000000e+00
  %3826 = fdiv float %3825, 0x4009C66100000000
  br label %3832
; <label>:3827
  %3828 = fadd float %3817, 0xBFE5CCBA40000000
  %3829 = fmul float %3828, 7.000000e+00
  %3830 = fadd float %3327, 0xBFE5CCBA40000000
  %3831 = fdiv float %3829, %3830
  br label %3832
; <label>:3832
  %3833 = phi float [ %3826, %3823 ], [ %3831, %3827 ]
  %3834 = fptosi float %3833 to i32
  %3835 = sitofp i32 %3834 to float
  %3836 = fsub float %3833, %3835
  %3837 = icmp eq i32 %3834, 0
  br i1 %3822, label %3838, label %3852
; <label>:3838
  br i1 %3837, label %3866, label %3839
; <label>:3839
  %3840 = icmp eq i32 %3834, 1
  br i1 %3840, label %3866, label %3841
; <label>:3841
  %3842 = icmp eq i32 %3834, 2
  br i1 %3842, label %3866, label %3843
; <label>:3843
  %3844 = icmp eq i32 %3834, 3
  br i1 %3844, label %3866, label %3845
; <label>:3845
  %3846 = icmp eq i32 %3834, 4
  br i1 %3846, label %3866, label %3847
; <label>:3847
  %3848 = icmp eq i32 %3834, 5
  %3849 = select i1 %3848, float 0xBFDCAC0840000000, float 0x3F75379FA0000000
  %3850 = select i1 %3848, float 0x3F75379FA0000000, float 0x3FDCDEF440000000
  %3851 = select i1 %3848, float 0x3FDCDEF440000000, float 0x3FED29FAC0000000
  br label %3866
; <label>:3852
  br i1 %3837, label %3866, label %3853
; <label>:3853
  %3854 = icmp eq i32 %3834, 1
  br i1 %3854, label %3866, label %3855
; <label>:3855
  %3856 = icmp eq i32 %3834, 2
  br i1 %3856, label %3866, label %3857
; <label>:3857
  %3858 = icmp eq i32 %3834, 3
  br i1 %3858, label %3866, label %3859
; <label>:3859
  %3860 = icmp eq i32 %3834, 4
  br i1 %3860, label %3866, label %3861
; <label>:3861
  %3862 = icmp eq i32 %3834, 5
  %3863 = select i1 %3862, float %3320, float %3322
  %3864 = select i1 %3862, float %3322, float %3324
  %3865 = select i1 %3862, float %3324, float %3326
  br label %3866
; <label>:3866
  %3867 = phi float [ 0xBFFB2EFB20000000, %3838 ], [ 0xBFFB2EFB20000000, %3839 ], [ 0xBFF7A57A80000000, %3841 ], [ 0xBFF3AA64C0000000, %3843 ], [ 0xBFEBAC7100000000, %3845 ], [ %3849, %3847 ], [ %3310, %3852 ], [ %3312, %3853 ], [ %3314, %3855 ], [ %3316, %3857 ], [ %3318, %3859 ], [ %3863, %3861 ]
  %3868 = phi float [ 0xBFFB2EFB20000000, %3838 ], [ 0xBFF7A57A80000000, %3839 ], [ 0xBFF3AA64C0000000, %3841 ], [ 0xBFEBAC7100000000, %3843 ], [ 0xBFDCAC0840000000, %3845 ], [ %3850, %3847 ], [ %3312, %3852 ], [ %3314, %3853 ], [ %3316, %3855 ], [ %3318, %3857 ], [ %3320, %3859 ], [ %3864, %3861 ]
  %3869 = phi float [ 0xBFF7A57A80000000, %3838 ], [ 0xBFF3AA64C0000000, %3839 ], [ 0xBFEBAC7100000000, %3841 ], [ 0xBFDCAC0840000000, %3843 ], [ 0x3F75379FA0000000, %3845 ], [ %3851, %3847 ], [ %3314, %3852 ], [ %3316, %3853 ], [ %3318, %3855 ], [ %3320, %3857 ], [ %3322, %3859 ], [ %3865, %3861 ]
  %3870 = fmul float %3867, 5.000000e-01
  %3871 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %3868, float %3870), !dx.precise !20
  %3872 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3869, float %3871), !dx.precise !20
  %3873 = fsub float -0.000000e+00, %3867
  %3874 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %3868, float %3873), !dx.precise !20
  %3875 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3869, float %3874), !dx.precise !20
  %3876 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3868, float %3870), !dx.precise !20
  %3877 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3869, float %3876), !dx.precise !20
  %3878 = fmul float %3836, %3836
  %3879 = call float @dx.op.dot3.f32(i32 55, float %3878, float %3836, float 1.000000e+00, float %3872, float %3875, float %3877), !dx.precise !20
  br label %3886
; <label>:3880
  %3881 = fsub float %3817, %3327
  %3882 = fmul float %3881, 0.000000e+00
  %3883 = fadd float %3324, %3326
  %3884 = fmul float %3883, 5.000000e-01
  %3885 = fadd float %3884, %3882
  br label %3886
; <label>:3886
  %3887 = phi float [ %3879, %3866 ], [ %3885, %3880 ], [ 0xBFFB2EFB20000000, %3810 ]
  %3888 = fmul float %3887, 0x400A934F00000000
  %3889 = call float @dx.op.unary.f32(i32 21, float %3888), !dx.precise !20
  %3890 = fadd float %3889, 0xBF947AE140000000
  %3891 = fmul float %3890, 0x3FF001B520000000
  br label %3892
; <label>:3892
  %3893 = phi float [ %3760, %3754 ], [ %3891, %3886 ]
  %3894 = call float @dx.op.binary.f32(i32 35, float %3752, float 0x3E45798EE0000000), !dx.precise !20
  %3895 = fdiv float %3893, %3894
  %3896 = fmul float %3065, %3895
  %3897 = fmul float %3066, %3895
  %3898 = fmul float %3067, %3895
  %3899 = fsub float %3896, %3468
  %3900 = fsub float %3897, %3609
  %3901 = fsub float %3898, %3750
  %3902 = fmul float %48, %3899
  %3903 = fmul float %48, %3900
  %3904 = fmul float %48, %3901
  %3905 = fadd float %3468, %3902
  %3906 = fadd float %3609, %3903
  %3907 = fadd float %3750, %3904
  %3908 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %3905), !dx.precise !20
  %3909 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %3906), !dx.precise !20
  %3910 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %3907), !dx.precise !20
  br label %3911
; <label>:3911
  %3912 = phi float [ %3908, %3892 ], [ %3468, %3749 ]
  %3913 = phi float [ %3909, %3892 ], [ %3609, %3749 ]
  %3914 = phi float [ %3910, %3892 ], [ %3750, %3749 ]
  %3915 = fcmp ogt float %57, 0.000000e+00
  br i1 %3915, label %3916, label %4099
; <label>:3916
  %3917 = fmul float %3912, 0x3FF069C720000000
  %3918 = call float @dx.op.tertiary.f32(i32 46, float 0xBF9488D240000000, float %3913, float %3917), !dx.precise !20
  %3919 = call float @dx.op.tertiary.f32(i32 46, float 0xBF77A40000000000, float %3914, float %3918), !dx.precise !20
  %3920 = fmul float %3912, 0xBF624DE8C0000000
  %3921 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF012C940000000, float %3913, float %3920), !dx.precise !20
  %3922 = call float @dx.op.tertiary.f32(i32 46, float 0xBF6344C000000000, float %3914, float %3921), !dx.precise !20
  %3923 = fmul float %3912, 0xBF7488E120000000
  %3924 = call float @dx.op.tertiary.f32(i32 46, float 0xBF99E5A3E0000000, float %3913, float %3923), !dx.precise !20
  %3925 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF07C1FA0000000, float %3914, float %3924), !dx.precise !20
  %3926 = fmul float %3919, 0x3FDA600000000000
  %3927 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE0C40000000000, float %3922, float %3926), !dx.precise !20
  %3928 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB0600000000000, float %3925, float %3927), !dx.precise !20
  %3929 = fmul float %3919, 0x3FC5580000000000
  %3930 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE70E0000000000, float %3922, float %3929), !dx.precise !20
  %3931 = call float @dx.op.tertiary.f32(i32 46, float 0x3FBCE00000000000, float %3925, float %3930), !dx.precise !20
  %3932 = fmul float %3919, 0x3F98C00000000000
  %3933 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB3500000000000, float %3922, float %3932), !dx.precise !20
  %3934 = call float @dx.op.tertiary.f32(i32 46, float 0x3FECD00000000000, float %3925, float %3933), !dx.precise !20
  %3935 = fmul float %3928, 0x4000AAAAA0000000
  %3936 = fmul float %3931, 0x4000AAAAA0000000
  %3937 = fmul float %3934, 0x4000AAAAA0000000
  %3938 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %3935), !dx.precise !20
  %3939 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %3936), !dx.precise !20
  %3940 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %3937), !dx.precise !20
  %3941 = call float @dx.op.binary.f32(i32 35, float %3938, float 0.000000e+00), !dx.precise !20
  %3942 = call float @dx.op.binary.f32(i32 35, float %3939, float 0.000000e+00), !dx.precise !20
  %3943 = call float @dx.op.binary.f32(i32 35, float %3940, float 0.000000e+00), !dx.precise !20
  %3944 = fmul float %3941, 0x3F1A36E2E0000000
  %3945 = fmul float %3942, 0x3F1A36E2E0000000
  %3946 = fmul float %3943, 0x3F1A36E2E0000000
  %3947 = call float @dx.op.unary.f32(i32 23, float %3944), !dx.precise !20
  %3948 = call float @dx.op.unary.f32(i32 23, float %3945), !dx.precise !20
  %3949 = call float @dx.op.unary.f32(i32 23, float %3946), !dx.precise !20
  %3950 = fmul float %3947, 0x3FC4640000000000
  %3951 = fmul float %3948, 0x3FC4640000000000
  %3952 = fmul float %3949, 0x3FC4640000000000
  %3953 = call float @dx.op.unary.f32(i32 21, float %3950), !dx.precise !20
  %3954 = call float @dx.op.unary.f32(i32 21, float %3951), !dx.precise !20
  %3955 = call float @dx.op.unary.f32(i32 21, float %3952), !dx.precise !20
  %3956 = fmul float %3953, 0x4032DA0000000000
  %3957 = fmul float %3954, 0x4032DA0000000000
  %3958 = fmul float %3955, 0x4032DA0000000000
  %3959 = fadd float %3956, 8.359375e-01
  %3960 = fadd float %3957, 8.359375e-01
  %3961 = fadd float %3958, 8.359375e-01
  %3962 = fmul float %3953, 1.868750e+01
  %3963 = fmul float %3954, 1.868750e+01
  %3964 = fmul float %3955, 1.868750e+01
  %3965 = fadd float %3962, 1.000000e+00
  %3966 = fadd float %3963, 1.000000e+00
  %3967 = fadd float %3964, 1.000000e+00
  %3968 = fdiv float %3959, %3965
  %3969 = fdiv float %3960, %3966
  %3970 = fdiv float %3961, %3967
  %3971 = call float @dx.op.unary.f32(i32 23, float %3968), !dx.precise !20
  %3972 = call float @dx.op.unary.f32(i32 23, float %3969), !dx.precise !20
  %3973 = call float @dx.op.unary.f32(i32 23, float %3970), !dx.precise !20
  %3974 = fmul float %3971, 7.884375e+01
  %3975 = fmul float %3972, 7.884375e+01
  %3976 = fmul float %3973, 7.884375e+01
  %3977 = call float @dx.op.unary.f32(i32 21, float %3974), !dx.precise !20
  %3978 = call float @dx.op.unary.f32(i32 21, float %3975), !dx.precise !20
  %3979 = call float @dx.op.unary.f32(i32 21, float %3976), !dx.precise !20
  %3980 = fmul float %3977, 5.000000e-01
  %3981 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3978, float %3980), !dx.precise !20
  %3982 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3979, float %3981), !dx.precise !20
  %3983 = fmul float %3977, 0x3FF9D20000000000
  %3984 = call float @dx.op.tertiary.f32(i32 46, float 0xC00A968000000000, float %3978, float %3983), !dx.precise !20
  %3985 = call float @dx.op.tertiary.f32(i32 46, float 0x3FFB5B0000000000, float %3979, float %3984), !dx.precise !20
  %3986 = fmul float %3977, 0x4011834000000000
  %3987 = call float @dx.op.tertiary.f32(i32 46, float 0xC010FB8000000000, float %3978, float %3986), !dx.precise !20
  %3988 = call float @dx.op.tertiary.f32(i32 46, float 0xBFC0F80000000000, float %3979, float %3987), !dx.precise !20
  %3989 = call float @dx.op.dot3.f32(i32 55, float %3912, float %3913, float %3914, float 0x3FD16C3200000000, float 0x3FE59213E0000000, float 0x3FAB7D3140000000), !dx.precise !20
  %3990 = call float @dx.op.binary.f32(i32 35, float 0x3E45798EE0000000, float %3989), !dx.precise !20
  %3991 = fdiv float %3990, 0x4013333340000000
  %3992 = call float @dx.op.unary.f32(i32 23, float %3991), !dx.precise !20
  %3993 = fsub float %67, %66
  %3994 = fsub float %3992, %66
  %3995 = fdiv float %3994, %3993
  %3996 = call float @dx.op.unary.f32(i32 7, float %3995), !dx.precise !20
  %3997 = fmul float %3996, 2.000000e+00
  %3998 = fsub float 3.000000e+00, %3997
  %3999 = fmul float %3996, %3998
  %4000 = fmul float %3996, %3999
  %4001 = fsub float %72, %71
  %4002 = fsub float %3992, %71
  %4003 = fdiv float %4002, %4001
  %4004 = call float @dx.op.unary.f32(i32 7, float %4003), !dx.precise !20
  %4005 = fmul float %4004, 2.000000e+00
  %4006 = fsub float 3.000000e+00, %4005
  %4007 = fmul float %4004, %4006
  %4008 = fmul float %4004, %4007
  %4009 = fsub float 1.000000e+00, %4008
  %4010 = fmul float %4000, %4009
  %4011 = fmul float %75, 0x3FD32E4120000000
  %4012 = fmul float %3985, %3985
  %4013 = fmul float %3988, %3988
  %4014 = fadd float %4012, %4013
  %4015 = call float @dx.op.unary.f32(i32 24, float %4014), !dx.precise !20
  %4016 = call float @dx.op.binary.f32(i32 35, float %3982, float %4011), !dx.precise !20
  %4017 = call float @dx.op.binary.f32(i32 35, float %4016, float 0x3F1A36E2E0000000), !dx.precise !20
  %4018 = fdiv float %4015, %4017
  %4019 = fsub float %62, %61
  %4020 = fsub float %4018, %61
  %4021 = fdiv float %4020, %4019
  %4022 = call float @dx.op.unary.f32(i32 7, float %4021), !dx.precise !20
  %4023 = fmul float %4022, 2.000000e+00
  %4024 = fsub float 3.000000e+00, %4023
  %4025 = fmul float %4022, %4024
  %4026 = fmul float %4022, %4025
  %4027 = fsub float 1.000000e+00, %4026
  %4028 = fmul float %57, %4010
  %4029 = fmul float %4028, %4027
  %4030 = fadd float %4029, 1.000000e+00
  %4031 = fmul float %3985, %4030
  %4032 = fmul float %3988, %4030
  %4033 = call float @dx.op.tertiary.f32(i32 46, float 0x3F81A19D60000000, float %4031, float %3982), !dx.precise !20
  %4034 = call float @dx.op.tertiary.f32(i32 46, float 0x3FBC6C7000000000, float %4032, float %4033), !dx.precise !20
  %4035 = call float @dx.op.tertiary.f32(i32 46, float 0xBF81A19D60000000, float %4031, float %3982), !dx.precise !20
  %4036 = call float @dx.op.tertiary.f32(i32 46, float 0xBFBC6C7000000000, float %4032, float %4035), !dx.precise !20
  %4037 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE1EBC6E0000000, float %4031, float %3982), !dx.precise !20
  %4038 = call float @dx.op.tertiary.f32(i32 46, float 0xBFD48527E0000000, float %4032, float %4037), !dx.precise !20
  %4039 = call float @dx.op.unary.f32(i32 7, float %4034), !dx.precise !20
  %4040 = call float @dx.op.unary.f32(i32 7, float %4036), !dx.precise !20
  %4041 = call float @dx.op.unary.f32(i32 7, float %4038), !dx.precise !20
  %4042 = call float @dx.op.unary.f32(i32 23, float %4039), !dx.precise !20
  %4043 = call float @dx.op.unary.f32(i32 23, float %4040), !dx.precise !20
  %4044 = call float @dx.op.unary.f32(i32 23, float %4041), !dx.precise !20
  %4045 = fmul float %4042, 0x3F89F9B580000000
  %4046 = fmul float %4043, 0x3F89F9B580000000
  %4047 = fmul float %4044, 0x3F89F9B580000000
  %4048 = call float @dx.op.unary.f32(i32 21, float %4045), !dx.precise !20
  %4049 = call float @dx.op.unary.f32(i32 21, float %4046), !dx.precise !20
  %4050 = call float @dx.op.unary.f32(i32 21, float %4047), !dx.precise !20
  %4051 = fadd float %4048, -8.359375e-01
  %4052 = fadd float %4049, -8.359375e-01
  %4053 = fadd float %4050, -8.359375e-01
  %4054 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4051), !dx.precise !20
  %4055 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4052), !dx.precise !20
  %4056 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4053), !dx.precise !20
  %4057 = fmul float %4048, 1.868750e+01
  %4058 = fmul float %4049, 1.868750e+01
  %4059 = fmul float %4050, 1.868750e+01
  %4060 = fsub float 0x4032DA0000000000, %4057
  %4061 = fsub float 0x4032DA0000000000, %4058
  %4062 = fsub float 0x4032DA0000000000, %4059
  %4063 = fdiv float %4054, %4060
  %4064 = fdiv float %4055, %4061
  %4065 = fdiv float %4056, %4062
  %4066 = call float @dx.op.unary.f32(i32 23, float %4063), !dx.precise !20
  %4067 = call float @dx.op.unary.f32(i32 23, float %4064), !dx.precise !20
  %4068 = call float @dx.op.unary.f32(i32 23, float %4065), !dx.precise !20
  %4069 = fmul float %4066, 0x40191C0D60000000
  %4070 = fmul float %4067, 0x40191C0D60000000
  %4071 = fmul float %4068, 0x40191C0D60000000
  %4072 = call float @dx.op.unary.f32(i32 21, float %4069), !dx.precise !20
  %4073 = call float @dx.op.unary.f32(i32 21, float %4070), !dx.precise !20
  %4074 = call float @dx.op.unary.f32(i32 21, float %4071), !dx.precise !20
  %4075 = fmul float %4072, 1.000000e+04
  %4076 = fmul float %4073, 1.000000e+04
  %4077 = fmul float %4074, 1.000000e+04
  %4078 = fmul float %4075, 0x400B7E2BA0000000
  %4079 = call float @dx.op.tertiary.f32(i32 46, float 0xC0040D36C0000000, float %4076, float %4078), !dx.precise !20
  %4080 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB1E163C0000000, float %4077, float %4079), !dx.precise !20
  %4081 = fmul float %4075, 0xBFE9529260000000
  %4082 = call float @dx.op.tertiary.f32(i32 46, float 0x3FFFBCD3E0000000, float %4076, float %4081), !dx.precise !20
  %4083 = call float @dx.op.tertiary.f32(i32 46, float 0xBFC89C5520000000, float %4077, float %4082), !dx.precise !20
  %4084 = fmul float %4075, 0xBF9A929C40000000
  %4085 = call float @dx.op.tertiary.f32(i32 46, float 0xBFB95268C0000000, float %4076, float %4084), !dx.precise !20
  %4086 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF1FF7100000000, float %4077, float %4085), !dx.precise !20
  %4087 = fmul float %4080, 0x3FEF325720000000
  %4088 = call float @dx.op.tertiary.f32(i32 46, float 0x3F9411CAC0000000, float %4083, float %4087), !dx.precise !20
  %4089 = call float @dx.op.tertiary.f32(i32 46, float 0x3F768D5800000000, float %4086, float %4088), !dx.precise !20
  %4090 = fmul float %4080, 0x3F61DAC740000000
  %4091 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEFDB6D40000000, float %4083, float %4090), !dx.precise !20
  %4092 = call float @dx.op.tertiary.f32(i32 46, float 0x3F62B7F400000000, float %4086, float %4091), !dx.precise !20
  %4093 = fmul float %4080, 0x3F73A64540000000
  %4094 = call float @dx.op.tertiary.f32(i32 46, float 0x3F991EEBA0000000, float %4083, float %4093), !dx.precise !20
  %4095 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEF0FBC40000000, float %4086, float %4094), !dx.precise !20
  %4096 = fdiv float %4089, 0x4000AAAAA0000000
  %4097 = fdiv float %4092, 0x4000AAAAA0000000
  %4098 = fdiv float %4095, 0x4000AAAAA0000000
  br label %4099
; <label>:4099
  %4100 = phi float [ %4096, %3916 ], [ %3912, %3911 ]
  %4101 = phi float [ %4097, %3916 ], [ %3913, %3911 ]
  %4102 = phi float [ %4098, %3916 ], [ %3914, %3911 ]
  %4103 = fdiv float %4100, 4.800000e+01
  %4104 = fdiv float %4101, 4.800000e+01
  %4105 = fdiv float %4102, 4.800000e+01
  %4106 = fmul float %4103, 0x3FE532D320000000
  %4107 = call float @dx.op.tertiary.f32(i32 46, float 0x3FC1270CC0000000, float %4104, float %4106), !dx.precise !20
  %4108 = call float @dx.op.tertiary.f32(i32 46, float 0x3FC3FDF540000000, float %4105, float %4107), !dx.precise !20
  %4109 = fmul float %4103, 0x3FD16C3200000000
  %4110 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE59213E0000000, float %4104, float %4109), !dx.precise !20
  %4111 = call float @dx.op.tertiary.f32(i32 46, float 0x3FAB7D3140000000, float %4105, float %4110), !dx.precise !20
  %4112 = fmul float %4103, 0xBF76D571A0000000
  %4113 = call float @dx.op.tertiary.f32(i32 46, float 0x3F70A1FCE0000000, float %4104, float %4112), !dx.precise !20
  %4114 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF02A5960000000, float %4105, float %4113), !dx.precise !20
  %4115 = fadd float %4108, %4111
  %4116 = fadd float %4115, %4114
  %4117 = fcmp oeq float %4116, 0.000000e+00
  %4118 = select i1 %4117, float 0x3DDB7CDFE0000000, float %4116
  %4119 = fdiv float %4108, %4118
  %4120 = fdiv float %4111, %4118
  %4121 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4111), !dx.precise !20
  %4122 = call float @dx.op.unary.f32(i32 23, float %4121), !dx.precise !20
  %4123 = fmul float %39, %4122
  %4124 = call float @dx.op.unary.f32(i32 21, float %4123), !dx.precise !20
  %4125 = call float @dx.op.binary.f32(i32 35, float %4120, float 0x3DDB7CDFE0000000), !dx.precise !20
  %4126 = fdiv float 1.000000e+00, %4125
  %4127 = fmul float %4119, %4124
  %4128 = fmul float %4127, %4126
  %4129 = fsub float 1.000000e+00, %4119
  %4130 = fsub float %4129, %4120
  %4131 = fmul float %4130, %4124
  %4132 = fmul float %4131, %4126
  %4133 = fmul float %4128, 0x3FFA41A1C0000000
  %4134 = call float @dx.op.tertiary.f32(i32 46, float 0xBFD4C993C0000000, float %4124, float %4133), !dx.precise !20
  %4135 = call float @dx.op.tertiary.f32(i32 46, float 0xBFCE432A20000000, float %4132, float %4134), !dx.precise !20
  %4136 = fmul float %4128, 0xBFE53CB9E0000000
  %4137 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF9D86600000000, float %4124, float %4136), !dx.precise !20
  %4138 = call float @dx.op.tertiary.f32(i32 46, float 0x3F91289380000000, float %4132, float %4137), !dx.precise !20
  %4139 = fmul float %4128, 0x3F8801A600000000
  %4140 = call float @dx.op.tertiary.f32(i32 46, float 0xBF80F76F00000000, float %4124, float %4139), !dx.precise !20
  %4141 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEFA0EE40000000, float %4132, float %4140), !dx.precise !20
  %4142 = call float @dx.op.dot3.f32(i32 55, float %4135, float %4138, float %4141, float 0x3FD16C3200000000, float 0x3FE59213E0000000, float 0x3FAB7D3140000000), !dx.precise !20
  %4143 = fsub float %4135, %4142
  %4144 = fsub float %4138, %4142
  %4145 = fsub float %4141, %4142
  %4146 = fmul float %42, %4143
  %4147 = fmul float %42, %4144
  %4148 = fmul float %42, %4145
  %4149 = fadd float %4142, %4146
  %4150 = fadd float %4142, %4147
  %4151 = fadd float %4142, %4148
  br label %4747
; <label>:4152
  %4153 = fcmp ogt float %3065, 0.000000e+00
  %4154 = select i1 %4153, float %3065, float 0x3F10000000000000
  %4155 = call float @dx.op.unary.f32(i32 23, float %4154), !dx.precise !20
  %4156 = fmul float %4155, 0x3FD3441360000000
  %4157 = fcmp ugt float %4156, 0xC004533280000000
  br i1 %4157, label %4158, label %4222
; <label>:4158
  %4159 = fcmp olt float %4156, 0x4008051280000000
  br i1 %4159, label %4160, label %4218
; <label>:4160
  %4161 = fcmp olt float %4156, 0x3FE5CCBA40000000
  br i1 %4161, label %4162, label %4166
; <label>:4162
  %4163 = fadd float %4156, 0x4004533280000000
  %4164 = fmul float %4163, 7.000000e+00
  %4165 = fdiv float %4164, 0x4009C66100000000
  br label %4170
; <label>:4166
  %4167 = fadd float %4156, 0xBFE5CCBA40000000
  %4168 = fmul float %4167, 7.000000e+00
  %4169 = fdiv float %4168, 0x400291E400000000
  br label %4170
; <label>:4170
  %4171 = phi float [ %4165, %4162 ], [ %4169, %4166 ]
  %4172 = fptosi float %4171 to i32
  %4173 = sitofp i32 %4172 to float
  %4174 = fsub float %4171, %4173
  %4175 = icmp eq i32 %4172, 0
  br i1 %4161, label %4176, label %4190
; <label>:4176
  br i1 %4175, label %4204, label %4177
; <label>:4177
  %4178 = icmp eq i32 %4172, 1
  br i1 %4178, label %4204, label %4179
; <label>:4179
  %4180 = icmp eq i32 %4172, 2
  br i1 %4180, label %4204, label %4181
; <label>:4181
  %4182 = icmp eq i32 %4172, 3
  br i1 %4182, label %4204, label %4183
; <label>:4183
  %4184 = icmp eq i32 %4172, 4
  br i1 %4184, label %4204, label %4185
; <label>:4185
  %4186 = icmp eq i32 %4172, 5
  %4187 = select i1 %4186, float 0xBFDCAC0840000000, float 0x3F75379FA0000000
  %4188 = select i1 %4186, float 0x3F75379FA0000000, float 0x3FDCDEF440000000
  %4189 = select i1 %4186, float 0x3FDCDEF440000000, float 0x3FED29FAC0000000
  br label %4204
; <label>:4190
  br i1 %4175, label %4204, label %4191
; <label>:4191
  %4192 = icmp eq i32 %4172, 1
  br i1 %4192, label %4204, label %4193
; <label>:4193
  %4194 = icmp eq i32 %4172, 2
  br i1 %4194, label %4204, label %4195
; <label>:4195
  %4196 = icmp eq i32 %4172, 3
  br i1 %4196, label %4204, label %4197
; <label>:4197
  %4198 = icmp eq i32 %4172, 4
  br i1 %4198, label %4204, label %4199
; <label>:4199
  %4200 = icmp eq i32 %4172, 5
  %4201 = select i1 %4200, float 0x3FF99374C0000000, float 0x3FFA58E220000000
  %4202 = select i1 %4200, float 0x3FFA58E220000000, float 0x3FFACB3300000000
  %4203 = select i1 %4200, float 0x3FFACB3300000000, float 0x3FFB018780000000
  br label %4204
; <label>:4204
  %4205 = phi float [ 0xBFFB2EFB20000000, %4176 ], [ 0xBFFB2EFB20000000, %4177 ], [ 0xBFF7A57A80000000, %4179 ], [ 0xBFF3AA64C0000000, %4181 ], [ 0xBFEBAC7100000000, %4183 ], [ 0x3FE07E7940000000, %4190 ], [ 0x3FEB1AFB80000000, %4191 ], [ 0x3FF22C3CA0000000, %4193 ], [ 0x3FF6154CA0000000, %4195 ], [ 0x3FF850B100000000, %4197 ], [ %4187, %4185 ], [ %4201, %4199 ]
  %4206 = phi float [ 0xBFFB2EFB20000000, %4176 ], [ 0xBFF7A57A80000000, %4177 ], [ 0xBFF3AA64C0000000, %4179 ], [ 0xBFEBAC7100000000, %4181 ], [ 0xBFDCAC0840000000, %4183 ], [ 0x3FEB1AFB80000000, %4190 ], [ 0x3FF22C3CA0000000, %4191 ], [ 0x3FF6154CA0000000, %4193 ], [ 0x3FF850B100000000, %4195 ], [ 0x3FF99374C0000000, %4197 ], [ %4188, %4185 ], [ %4202, %4199 ]
  %4207 = phi float [ 0xBFF7A57A80000000, %4176 ], [ 0xBFF3AA64C0000000, %4177 ], [ 0xBFEBAC7100000000, %4179 ], [ 0xBFDCAC0840000000, %4181 ], [ 0x3F75379FA0000000, %4183 ], [ 0x3FF22C3CA0000000, %4190 ], [ 0x3FF6154CA0000000, %4191 ], [ 0x3FF850B100000000, %4193 ], [ 0x3FF99374C0000000, %4195 ], [ 0x3FFA58E220000000, %4197 ], [ %4189, %4185 ], [ %4203, %4199 ]
  %4208 = fmul float %4205, 5.000000e-01
  %4209 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %4206, float %4208), !dx.precise !20
  %4210 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %4207, float %4209), !dx.precise !20
  %4211 = fsub float -0.000000e+00, %4205
  %4212 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %4206, float %4211), !dx.precise !20
  %4213 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %4207, float %4212), !dx.precise !20
  %4214 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %4206, float %4208), !dx.precise !20
  %4215 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %4207, float %4214), !dx.precise !20
  %4216 = fmul float %4174, %4174
  %4217 = call float @dx.op.dot3.f32(i32 55, float %4216, float %4174, float 1.000000e+00, float %4210, float %4213, float %4215), !dx.precise !20
  br label %4222
; <label>:4218
  %4219 = fadd float %4156, 0xC008051280000000
  %4220 = fmul float %4219, 0x3FA47AE140000000
  %4221 = fadd float %4220, 0x3FFAE65D40000000
  br label %4222
; <label>:4222
  %4223 = phi float [ %4217, %4204 ], [ %4221, %4218 ], [ 0xBFFB2EFB20000000, %4152 ]
  %4224 = fmul float %4223, 0x400A934F00000000
  %4225 = call float @dx.op.unary.f32(i32 21, float %4224), !dx.precise !20
  %4226 = fcmp ogt float %3066, 0.000000e+00
  %4227 = select i1 %4226, float %3066, float 0x3F10000000000000
  %4228 = call float @dx.op.unary.f32(i32 23, float %4227), !dx.precise !20
  %4229 = fmul float %4228, 0x3FD3441360000000
  %4230 = fcmp ugt float %4229, 0xC004533280000000
  br i1 %4230, label %4231, label %4295
; <label>:4231
  %4232 = fcmp olt float %4229, 0x4008051280000000
  br i1 %4232, label %4233, label %4291
; <label>:4233
  %4234 = fcmp olt float %4229, 0x3FE5CCBA40000000
  br i1 %4234, label %4235, label %4239
; <label>:4235
  %4236 = fadd float %4229, 0x4004533280000000
  %4237 = fmul float %4236, 7.000000e+00
  %4238 = fdiv float %4237, 0x4009C66100000000
  br label %4243
; <label>:4239
  %4240 = fadd float %4229, 0xBFE5CCBA40000000
  %4241 = fmul float %4240, 7.000000e+00
  %4242 = fdiv float %4241, 0x400291E400000000
  br label %4243
; <label>:4243
  %4244 = phi float [ %4238, %4235 ], [ %4242, %4239 ]
  %4245 = fptosi float %4244 to i32
  %4246 = sitofp i32 %4245 to float
  %4247 = fsub float %4244, %4246
  %4248 = icmp eq i32 %4245, 0
  br i1 %4234, label %4249, label %4263
; <label>:4249
  br i1 %4248, label %4277, label %4250
; <label>:4250
  %4251 = icmp eq i32 %4245, 1
  br i1 %4251, label %4277, label %4252
; <label>:4252
  %4253 = icmp eq i32 %4245, 2
  br i1 %4253, label %4277, label %4254
; <label>:4254
  %4255 = icmp eq i32 %4245, 3
  br i1 %4255, label %4277, label %4256
; <label>:4256
  %4257 = icmp eq i32 %4245, 4
  br i1 %4257, label %4277, label %4258
; <label>:4258
  %4259 = icmp eq i32 %4245, 5
  %4260 = select i1 %4259, float 0xBFDCAC0840000000, float 0x3F75379FA0000000
  %4261 = select i1 %4259, float 0x3F75379FA0000000, float 0x3FDCDEF440000000
  %4262 = select i1 %4259, float 0x3FDCDEF440000000, float 0x3FED29FAC0000000
  br label %4277
; <label>:4263
  br i1 %4248, label %4277, label %4264
; <label>:4264
  %4265 = icmp eq i32 %4245, 1
  br i1 %4265, label %4277, label %4266
; <label>:4266
  %4267 = icmp eq i32 %4245, 2
  br i1 %4267, label %4277, label %4268
; <label>:4268
  %4269 = icmp eq i32 %4245, 3
  br i1 %4269, label %4277, label %4270
; <label>:4270
  %4271 = icmp eq i32 %4245, 4
  br i1 %4271, label %4277, label %4272
; <label>:4272
  %4273 = icmp eq i32 %4245, 5
  %4274 = select i1 %4273, float 0x3FF99374C0000000, float 0x3FFA58E220000000
  %4275 = select i1 %4273, float 0x3FFA58E220000000, float 0x3FFACB3300000000
  %4276 = select i1 %4273, float 0x3FFACB3300000000, float 0x3FFB018780000000
  br label %4277
; <label>:4277
  %4278 = phi float [ 0xBFFB2EFB20000000, %4249 ], [ 0xBFFB2EFB20000000, %4250 ], [ 0xBFF7A57A80000000, %4252 ], [ 0xBFF3AA64C0000000, %4254 ], [ 0xBFEBAC7100000000, %4256 ], [ 0x3FE07E7940000000, %4263 ], [ 0x3FEB1AFB80000000, %4264 ], [ 0x3FF22C3CA0000000, %4266 ], [ 0x3FF6154CA0000000, %4268 ], [ 0x3FF850B100000000, %4270 ], [ %4260, %4258 ], [ %4274, %4272 ]
  %4279 = phi float [ 0xBFFB2EFB20000000, %4249 ], [ 0xBFF7A57A80000000, %4250 ], [ 0xBFF3AA64C0000000, %4252 ], [ 0xBFEBAC7100000000, %4254 ], [ 0xBFDCAC0840000000, %4256 ], [ 0x3FEB1AFB80000000, %4263 ], [ 0x3FF22C3CA0000000, %4264 ], [ 0x3FF6154CA0000000, %4266 ], [ 0x3FF850B100000000, %4268 ], [ 0x3FF99374C0000000, %4270 ], [ %4261, %4258 ], [ %4275, %4272 ]
  %4280 = phi float [ 0xBFF7A57A80000000, %4249 ], [ 0xBFF3AA64C0000000, %4250 ], [ 0xBFEBAC7100000000, %4252 ], [ 0xBFDCAC0840000000, %4254 ], [ 0x3F75379FA0000000, %4256 ], [ 0x3FF22C3CA0000000, %4263 ], [ 0x3FF6154CA0000000, %4264 ], [ 0x3FF850B100000000, %4266 ], [ 0x3FF99374C0000000, %4268 ], [ 0x3FFA58E220000000, %4270 ], [ %4262, %4258 ], [ %4276, %4272 ]
  %4281 = fmul float %4278, 5.000000e-01
  %4282 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %4279, float %4281), !dx.precise !20
  %4283 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %4280, float %4282), !dx.precise !20
  %4284 = fsub float -0.000000e+00, %4278
  %4285 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %4279, float %4284), !dx.precise !20
  %4286 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %4280, float %4285), !dx.precise !20
  %4287 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %4279, float %4281), !dx.precise !20
  %4288 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %4280, float %4287), !dx.precise !20
  %4289 = fmul float %4247, %4247
  %4290 = call float @dx.op.dot3.f32(i32 55, float %4289, float %4247, float 1.000000e+00, float %4283, float %4286, float %4288), !dx.precise !20
  br label %4295
; <label>:4291
  %4292 = fadd float %4229, 0xC008051280000000
  %4293 = fmul float %4292, 0x3FA47AE140000000
  %4294 = fadd float %4293, 0x3FFAE65D40000000
  br label %4295
; <label>:4295
  %4296 = phi float [ %4290, %4277 ], [ %4294, %4291 ], [ 0xBFFB2EFB20000000, %4222 ]
  %4297 = fmul float %4296, 0x400A934F00000000
  %4298 = call float @dx.op.unary.f32(i32 21, float %4297), !dx.precise !20
  %4299 = fcmp ogt float %3067, 0.000000e+00
  %4300 = select i1 %4299, float %3067, float 0x3F10000000000000
  %4301 = call float @dx.op.unary.f32(i32 23, float %4300), !dx.precise !20
  %4302 = fmul float %4301, 0x3FD3441360000000
  %4303 = fcmp ugt float %4302, 0xC004533280000000
  br i1 %4303, label %4304, label %4368
; <label>:4304
  %4305 = fcmp olt float %4302, 0x4008051280000000
  br i1 %4305, label %4306, label %4364
; <label>:4306
  %4307 = fcmp olt float %4302, 0x3FE5CCBA40000000
  br i1 %4307, label %4308, label %4312
; <label>:4308
  %4309 = fadd float %4302, 0x4004533280000000
  %4310 = fmul float %4309, 7.000000e+00
  %4311 = fdiv float %4310, 0x4009C66100000000
  br label %4316
; <label>:4312
  %4313 = fadd float %4302, 0xBFE5CCBA40000000
  %4314 = fmul float %4313, 7.000000e+00
  %4315 = fdiv float %4314, 0x400291E400000000
  br label %4316
; <label>:4316
  %4317 = phi float [ %4311, %4308 ], [ %4315, %4312 ]
  %4318 = fptosi float %4317 to i32
  %4319 = sitofp i32 %4318 to float
  %4320 = fsub float %4317, %4319
  %4321 = icmp eq i32 %4318, 0
  br i1 %4307, label %4322, label %4336
; <label>:4322
  br i1 %4321, label %4350, label %4323
; <label>:4323
  %4324 = icmp eq i32 %4318, 1
  br i1 %4324, label %4350, label %4325
; <label>:4325
  %4326 = icmp eq i32 %4318, 2
  br i1 %4326, label %4350, label %4327
; <label>:4327
  %4328 = icmp eq i32 %4318, 3
  br i1 %4328, label %4350, label %4329
; <label>:4329
  %4330 = icmp eq i32 %4318, 4
  br i1 %4330, label %4350, label %4331
; <label>:4331
  %4332 = icmp eq i32 %4318, 5
  %4333 = select i1 %4332, float 0xBFDCAC0840000000, float 0x3F75379FA0000000
  %4334 = select i1 %4332, float 0x3F75379FA0000000, float 0x3FDCDEF440000000
  %4335 = select i1 %4332, float 0x3FDCDEF440000000, float 0x3FED29FAC0000000
  br label %4350
; <label>:4336
  br i1 %4321, label %4350, label %4337
; <label>:4337
  %4338 = icmp eq i32 %4318, 1
  br i1 %4338, label %4350, label %4339
; <label>:4339
  %4340 = icmp eq i32 %4318, 2
  br i1 %4340, label %4350, label %4341
; <label>:4341
  %4342 = icmp eq i32 %4318, 3
  br i1 %4342, label %4350, label %4343
; <label>:4343
  %4344 = icmp eq i32 %4318, 4
  br i1 %4344, label %4350, label %4345
; <label>:4345
  %4346 = icmp eq i32 %4318, 5
  %4347 = select i1 %4346, float 0x3FF99374C0000000, float 0x3FFA58E220000000
  %4348 = select i1 %4346, float 0x3FFA58E220000000, float 0x3FFACB3300000000
  %4349 = select i1 %4346, float 0x3FFACB3300000000, float 0x3FFB018780000000
  br label %4350
; <label>:4350
  %4351 = phi float [ 0xBFFB2EFB20000000, %4322 ], [ 0xBFFB2EFB20000000, %4323 ], [ 0xBFF7A57A80000000, %4325 ], [ 0xBFF3AA64C0000000, %4327 ], [ 0xBFEBAC7100000000, %4329 ], [ 0x3FE07E7940000000, %4336 ], [ 0x3FEB1AFB80000000, %4337 ], [ 0x3FF22C3CA0000000, %4339 ], [ 0x3FF6154CA0000000, %4341 ], [ 0x3FF850B100000000, %4343 ], [ %4333, %4331 ], [ %4347, %4345 ]
  %4352 = phi float [ 0xBFFB2EFB20000000, %4322 ], [ 0xBFF7A57A80000000, %4323 ], [ 0xBFF3AA64C0000000, %4325 ], [ 0xBFEBAC7100000000, %4327 ], [ 0xBFDCAC0840000000, %4329 ], [ 0x3FEB1AFB80000000, %4336 ], [ 0x3FF22C3CA0000000, %4337 ], [ 0x3FF6154CA0000000, %4339 ], [ 0x3FF850B100000000, %4341 ], [ 0x3FF99374C0000000, %4343 ], [ %4334, %4331 ], [ %4348, %4345 ]
  %4353 = phi float [ 0xBFF7A57A80000000, %4322 ], [ 0xBFF3AA64C0000000, %4323 ], [ 0xBFEBAC7100000000, %4325 ], [ 0xBFDCAC0840000000, %4327 ], [ 0x3F75379FA0000000, %4329 ], [ 0x3FF22C3CA0000000, %4336 ], [ 0x3FF6154CA0000000, %4337 ], [ 0x3FF850B100000000, %4339 ], [ 0x3FF99374C0000000, %4341 ], [ 0x3FFA58E220000000, %4343 ], [ %4335, %4331 ], [ %4349, %4345 ]
  %4354 = fmul float %4351, 5.000000e-01
  %4355 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %4352, float %4354), !dx.precise !20
  %4356 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %4353, float %4355), !dx.precise !20
  %4357 = fsub float -0.000000e+00, %4351
  %4358 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %4352, float %4357), !dx.precise !20
  %4359 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %4353, float %4358), !dx.precise !20
  %4360 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %4352, float %4354), !dx.precise !20
  %4361 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %4353, float %4360), !dx.precise !20
  %4362 = fmul float %4320, %4320
  %4363 = call float @dx.op.dot3.f32(i32 55, float %4362, float %4320, float 1.000000e+00, float %4356, float %4359, float %4361), !dx.precise !20
  br label %4368
; <label>:4364
  %4365 = fadd float %4302, 0xC008051280000000
  %4366 = fmul float %4365, 0x3FA47AE140000000
  %4367 = fadd float %4366, 0x3FFAE65D40000000
  br label %4368
; <label>:4368
  %4369 = phi float [ %4363, %4350 ], [ %4367, %4364 ], [ 0xBFFB2EFB20000000, %4295 ]
  %4370 = fmul float %4369, 0x400A934F00000000
  %4371 = call float @dx.op.unary.f32(i32 21, float %4370), !dx.precise !20
  br i1 %45, label %4372, label %4464
; <label>:4372
  %4373 = call float @dx.op.dot3.f32(i32 55, float %3065, float %3066, float %3067, float 0x3FD16C3200000000, float 0x3FE59213E0000000, float 0x3FAB7D3140000000), !dx.precise !20
  %4374 = fcmp ogt float %4373, 0.000000e+00
  %4375 = select i1 %4374, float %4373, float 0x3F10000000000000
  %4376 = call float @dx.op.unary.f32(i32 23, float %4375), !dx.precise !20
  %4377 = fmul float %4376, 0x3FD3441360000000
  %4378 = fcmp ugt float %4377, 0xC004533280000000
  br i1 %4378, label %4379, label %4443
; <label>:4379
  %4380 = fcmp olt float %4377, 0x4008051280000000
  br i1 %4380, label %4381, label %4439
; <label>:4381
  %4382 = fcmp olt float %4377, 0x3FE5CCBA40000000
  br i1 %4382, label %4383, label %4387
; <label>:4383
  %4384 = fadd float %4377, 0x4004533280000000
  %4385 = fmul float %4384, 7.000000e+00
  %4386 = fdiv float %4385, 0x4009C66100000000
  br label %4391
; <label>:4387
  %4388 = fadd float %4377, 0xBFE5CCBA40000000
  %4389 = fmul float %4388, 7.000000e+00
  %4390 = fdiv float %4389, 0x400291E400000000
  br label %4391
; <label>:4391
  %4392 = phi float [ %4386, %4383 ], [ %4390, %4387 ]
  %4393 = fptosi float %4392 to i32
  %4394 = sitofp i32 %4393 to float
  %4395 = fsub float %4392, %4394
  %4396 = icmp eq i32 %4393, 0
  br i1 %4382, label %4397, label %4411
; <label>:4397
  br i1 %4396, label %4425, label %4398
; <label>:4398
  %4399 = icmp eq i32 %4393, 1
  br i1 %4399, label %4425, label %4400
; <label>:4400
  %4401 = icmp eq i32 %4393, 2
  br i1 %4401, label %4425, label %4402
; <label>:4402
  %4403 = icmp eq i32 %4393, 3
  br i1 %4403, label %4425, label %4404
; <label>:4404
  %4405 = icmp eq i32 %4393, 4
  br i1 %4405, label %4425, label %4406
; <label>:4406
  %4407 = icmp eq i32 %4393, 5
  %4408 = select i1 %4407, float 0xBFDCAC0840000000, float 0x3F75379FA0000000
  %4409 = select i1 %4407, float 0x3F75379FA0000000, float 0x3FDCDEF440000000
  %4410 = select i1 %4407, float 0x3FDCDEF440000000, float 0x3FED29FAC0000000
  br label %4425
; <label>:4411
  br i1 %4396, label %4425, label %4412
; <label>:4412
  %4413 = icmp eq i32 %4393, 1
  br i1 %4413, label %4425, label %4414
; <label>:4414
  %4415 = icmp eq i32 %4393, 2
  br i1 %4415, label %4425, label %4416
; <label>:4416
  %4417 = icmp eq i32 %4393, 3
  br i1 %4417, label %4425, label %4418
; <label>:4418
  %4419 = icmp eq i32 %4393, 4
  br i1 %4419, label %4425, label %4420
; <label>:4420
  %4421 = icmp eq i32 %4393, 5
  %4422 = select i1 %4421, float 0x3FF99374C0000000, float 0x3FFA58E220000000
  %4423 = select i1 %4421, float 0x3FFA58E220000000, float 0x3FFACB3300000000
  %4424 = select i1 %4421, float 0x3FFACB3300000000, float 0x3FFB018780000000
  br label %4425
; <label>:4425
  %4426 = phi float [ 0xBFFB2EFB20000000, %4397 ], [ 0xBFFB2EFB20000000, %4398 ], [ 0xBFF7A57A80000000, %4400 ], [ 0xBFF3AA64C0000000, %4402 ], [ 0xBFEBAC7100000000, %4404 ], [ 0x3FE07E7940000000, %4411 ], [ 0x3FEB1AFB80000000, %4412 ], [ 0x3FF22C3CA0000000, %4414 ], [ 0x3FF6154CA0000000, %4416 ], [ 0x3FF850B100000000, %4418 ], [ %4408, %4406 ], [ %4422, %4420 ]
  %4427 = phi float [ 0xBFFB2EFB20000000, %4397 ], [ 0xBFF7A57A80000000, %4398 ], [ 0xBFF3AA64C0000000, %4400 ], [ 0xBFEBAC7100000000, %4402 ], [ 0xBFDCAC0840000000, %4404 ], [ 0x3FEB1AFB80000000, %4411 ], [ 0x3FF22C3CA0000000, %4412 ], [ 0x3FF6154CA0000000, %4414 ], [ 0x3FF850B100000000, %4416 ], [ 0x3FF99374C0000000, %4418 ], [ %4409, %4406 ], [ %4423, %4420 ]
  %4428 = phi float [ 0xBFF7A57A80000000, %4397 ], [ 0xBFF3AA64C0000000, %4398 ], [ 0xBFEBAC7100000000, %4400 ], [ 0xBFDCAC0840000000, %4402 ], [ 0x3F75379FA0000000, %4404 ], [ 0x3FF22C3CA0000000, %4411 ], [ 0x3FF6154CA0000000, %4412 ], [ 0x3FF850B100000000, %4414 ], [ 0x3FF99374C0000000, %4416 ], [ 0x3FFA58E220000000, %4418 ], [ %4410, %4406 ], [ %4424, %4420 ]
  %4429 = fmul float %4426, 5.000000e-01
  %4430 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %4427, float %4429), !dx.precise !20
  %4431 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %4428, float %4430), !dx.precise !20
  %4432 = fsub float -0.000000e+00, %4426
  %4433 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %4427, float %4432), !dx.precise !20
  %4434 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %4428, float %4433), !dx.precise !20
  %4435 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %4427, float %4429), !dx.precise !20
  %4436 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %4428, float %4435), !dx.precise !20
  %4437 = fmul float %4395, %4395
  %4438 = call float @dx.op.dot3.f32(i32 55, float %4437, float %4395, float 1.000000e+00, float %4431, float %4434, float %4436), !dx.precise !20
  br label %4443
; <label>:4439
  %4440 = fadd float %4377, 0xC008051280000000
  %4441 = fmul float %4440, 0x3FA47AE140000000
  %4442 = fadd float %4441, 0x3FFAE65D40000000
  br label %4443
; <label>:4443
  %4444 = phi float [ %4438, %4425 ], [ %4442, %4439 ], [ 0xBFFB2EFB20000000, %4372 ]
  %4445 = fmul float %4444, 0x400A934F00000000
  %4446 = call float @dx.op.unary.f32(i32 21, float %4445), !dx.precise !20
  %4447 = call float @dx.op.binary.f32(i32 35, float %4373, float 0x3E45798EE0000000), !dx.precise !20
  %4448 = fdiv float %4446, %4447
  %4449 = fmul float %3065, %4448
  %4450 = fmul float %3066, %4448
  %4451 = fmul float %3067, %4448
  %4452 = fsub float %4449, %4225
  %4453 = fsub float %4450, %4298
  %4454 = fsub float %4451, %4371
  %4455 = fmul float %48, %4452
  %4456 = fmul float %48, %4453
  %4457 = fmul float %48, %4454
  %4458 = fadd float %4225, %4455
  %4459 = fadd float %4298, %4456
  %4460 = fadd float %4371, %4457
  %4461 = call float @dx.op.binary.f32(i32 35, float 0x3F947AE140000000, float %4458), !dx.precise !20
  %4462 = call float @dx.op.binary.f32(i32 35, float 0x3F947AE140000000, float %4459), !dx.precise !20
  %4463 = call float @dx.op.binary.f32(i32 35, float 0x3F947AE140000000, float %4460), !dx.precise !20
  br label %4464
; <label>:4464
  %4465 = phi float [ %4461, %4443 ], [ %4225, %4368 ]
  %4466 = phi float [ %4462, %4443 ], [ %4298, %4368 ]
  %4467 = phi float [ %4463, %4443 ], [ %4371, %4368 ]
  %4468 = fcmp ogt float %57, 0.000000e+00
  br i1 %4468, label %4469, label %4652
; <label>:4469
  %4470 = fmul float %4465, 0x3FF069C720000000
  %4471 = call float @dx.op.tertiary.f32(i32 46, float 0xBF9488D240000000, float %4466, float %4470), !dx.precise !20
  %4472 = call float @dx.op.tertiary.f32(i32 46, float 0xBF77A40000000000, float %4467, float %4471), !dx.precise !20
  %4473 = fmul float %4465, 0xBF624DE8C0000000
  %4474 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF012C940000000, float %4466, float %4473), !dx.precise !20
  %4475 = call float @dx.op.tertiary.f32(i32 46, float 0xBF6344C000000000, float %4467, float %4474), !dx.precise !20
  %4476 = fmul float %4465, 0xBF7488E120000000
  %4477 = call float @dx.op.tertiary.f32(i32 46, float 0xBF99E5A3E0000000, float %4466, float %4476), !dx.precise !20
  %4478 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF07C1FA0000000, float %4467, float %4477), !dx.precise !20
  %4479 = fmul float %4472, 0x3FDA600000000000
  %4480 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE0C40000000000, float %4475, float %4479), !dx.precise !20
  %4481 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB0600000000000, float %4478, float %4480), !dx.precise !20
  %4482 = fmul float %4472, 0x3FC5580000000000
  %4483 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE70E0000000000, float %4475, float %4482), !dx.precise !20
  %4484 = call float @dx.op.tertiary.f32(i32 46, float 0x3FBCE00000000000, float %4478, float %4483), !dx.precise !20
  %4485 = fmul float %4472, 0x3F98C00000000000
  %4486 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB3500000000000, float %4475, float %4485), !dx.precise !20
  %4487 = call float @dx.op.tertiary.f32(i32 46, float 0x3FECD00000000000, float %4478, float %4486), !dx.precise !20
  %4488 = fmul float %4481, 0x4000AAAAA0000000
  %4489 = fmul float %4484, 0x4000AAAAA0000000
  %4490 = fmul float %4487, 0x4000AAAAA0000000
  %4491 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4488), !dx.precise !20
  %4492 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4489), !dx.precise !20
  %4493 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4490), !dx.precise !20
  %4494 = call float @dx.op.binary.f32(i32 35, float %4491, float 0.000000e+00), !dx.precise !20
  %4495 = call float @dx.op.binary.f32(i32 35, float %4492, float 0.000000e+00), !dx.precise !20
  %4496 = call float @dx.op.binary.f32(i32 35, float %4493, float 0.000000e+00), !dx.precise !20
  %4497 = fmul float %4494, 0x3F1A36E2E0000000
  %4498 = fmul float %4495, 0x3F1A36E2E0000000
  %4499 = fmul float %4496, 0x3F1A36E2E0000000
  %4500 = call float @dx.op.unary.f32(i32 23, float %4497), !dx.precise !20
  %4501 = call float @dx.op.unary.f32(i32 23, float %4498), !dx.precise !20
  %4502 = call float @dx.op.unary.f32(i32 23, float %4499), !dx.precise !20
  %4503 = fmul float %4500, 0x3FC4640000000000
  %4504 = fmul float %4501, 0x3FC4640000000000
  %4505 = fmul float %4502, 0x3FC4640000000000
  %4506 = call float @dx.op.unary.f32(i32 21, float %4503), !dx.precise !20
  %4507 = call float @dx.op.unary.f32(i32 21, float %4504), !dx.precise !20
  %4508 = call float @dx.op.unary.f32(i32 21, float %4505), !dx.precise !20
  %4509 = fmul float %4506, 0x4032DA0000000000
  %4510 = fmul float %4507, 0x4032DA0000000000
  %4511 = fmul float %4508, 0x4032DA0000000000
  %4512 = fadd float %4509, 8.359375e-01
  %4513 = fadd float %4510, 8.359375e-01
  %4514 = fadd float %4511, 8.359375e-01
  %4515 = fmul float %4506, 1.868750e+01
  %4516 = fmul float %4507, 1.868750e+01
  %4517 = fmul float %4508, 1.868750e+01
  %4518 = fadd float %4515, 1.000000e+00
  %4519 = fadd float %4516, 1.000000e+00
  %4520 = fadd float %4517, 1.000000e+00
  %4521 = fdiv float %4512, %4518
  %4522 = fdiv float %4513, %4519
  %4523 = fdiv float %4514, %4520
  %4524 = call float @dx.op.unary.f32(i32 23, float %4521), !dx.precise !20
  %4525 = call float @dx.op.unary.f32(i32 23, float %4522), !dx.precise !20
  %4526 = call float @dx.op.unary.f32(i32 23, float %4523), !dx.precise !20
  %4527 = fmul float %4524, 7.884375e+01
  %4528 = fmul float %4525, 7.884375e+01
  %4529 = fmul float %4526, 7.884375e+01
  %4530 = call float @dx.op.unary.f32(i32 21, float %4527), !dx.precise !20
  %4531 = call float @dx.op.unary.f32(i32 21, float %4528), !dx.precise !20
  %4532 = call float @dx.op.unary.f32(i32 21, float %4529), !dx.precise !20
  %4533 = fmul float %4530, 5.000000e-01
  %4534 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %4531, float %4533), !dx.precise !20
  %4535 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %4532, float %4534), !dx.precise !20
  %4536 = fmul float %4530, 0x3FF9D20000000000
  %4537 = call float @dx.op.tertiary.f32(i32 46, float 0xC00A968000000000, float %4531, float %4536), !dx.precise !20
  %4538 = call float @dx.op.tertiary.f32(i32 46, float 0x3FFB5B0000000000, float %4532, float %4537), !dx.precise !20
  %4539 = fmul float %4530, 0x4011834000000000
  %4540 = call float @dx.op.tertiary.f32(i32 46, float 0xC010FB8000000000, float %4531, float %4539), !dx.precise !20
  %4541 = call float @dx.op.tertiary.f32(i32 46, float 0xBFC0F80000000000, float %4532, float %4540), !dx.precise !20
  %4542 = call float @dx.op.dot3.f32(i32 55, float %4465, float %4466, float %4467, float 0x3FD16C3200000000, float 0x3FE59213E0000000, float 0x3FAB7D3140000000), !dx.precise !20
  %4543 = call float @dx.op.binary.f32(i32 35, float 0x3E45798EE0000000, float %4542), !dx.precise !20
  %4544 = fdiv float %4543, 0x4013333340000000
  %4545 = call float @dx.op.unary.f32(i32 23, float %4544), !dx.precise !20
  %4546 = fsub float %67, %66
  %4547 = fsub float %4545, %66
  %4548 = fdiv float %4547, %4546
  %4549 = call float @dx.op.unary.f32(i32 7, float %4548), !dx.precise !20
  %4550 = fmul float %4549, 2.000000e+00
  %4551 = fsub float 3.000000e+00, %4550
  %4552 = fmul float %4549, %4551
  %4553 = fmul float %4549, %4552
  %4554 = fsub float %72, %71
  %4555 = fsub float %4545, %71
  %4556 = fdiv float %4555, %4554
  %4557 = call float @dx.op.unary.f32(i32 7, float %4556), !dx.precise !20
  %4558 = fmul float %4557, 2.000000e+00
  %4559 = fsub float 3.000000e+00, %4558
  %4560 = fmul float %4557, %4559
  %4561 = fmul float %4557, %4560
  %4562 = fsub float 1.000000e+00, %4561
  %4563 = fmul float %4553, %4562
  %4564 = fmul float %75, 0x3FD32E4120000000
  %4565 = fmul float %4538, %4538
  %4566 = fmul float %4541, %4541
  %4567 = fadd float %4565, %4566
  %4568 = call float @dx.op.unary.f32(i32 24, float %4567), !dx.precise !20
  %4569 = call float @dx.op.binary.f32(i32 35, float %4535, float %4564), !dx.precise !20
  %4570 = call float @dx.op.binary.f32(i32 35, float %4569, float 0x3F1A36E2E0000000), !dx.precise !20
  %4571 = fdiv float %4568, %4570
  %4572 = fsub float %62, %61
  %4573 = fsub float %4571, %61
  %4574 = fdiv float %4573, %4572
  %4575 = call float @dx.op.unary.f32(i32 7, float %4574), !dx.precise !20
  %4576 = fmul float %4575, 2.000000e+00
  %4577 = fsub float 3.000000e+00, %4576
  %4578 = fmul float %4575, %4577
  %4579 = fmul float %4575, %4578
  %4580 = fsub float 1.000000e+00, %4579
  %4581 = fmul float %57, %4563
  %4582 = fmul float %4581, %4580
  %4583 = fadd float %4582, 1.000000e+00
  %4584 = fmul float %4538, %4583
  %4585 = fmul float %4541, %4583
  %4586 = call float @dx.op.tertiary.f32(i32 46, float 0x3F81A19D60000000, float %4584, float %4535), !dx.precise !20
  %4587 = call float @dx.op.tertiary.f32(i32 46, float 0x3FBC6C7000000000, float %4585, float %4586), !dx.precise !20
  %4588 = call float @dx.op.tertiary.f32(i32 46, float 0xBF81A19D60000000, float %4584, float %4535), !dx.precise !20
  %4589 = call float @dx.op.tertiary.f32(i32 46, float 0xBFBC6C7000000000, float %4585, float %4588), !dx.precise !20
  %4590 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE1EBC6E0000000, float %4584, float %4535), !dx.precise !20
  %4591 = call float @dx.op.tertiary.f32(i32 46, float 0xBFD48527E0000000, float %4585, float %4590), !dx.precise !20
  %4592 = call float @dx.op.unary.f32(i32 7, float %4587), !dx.precise !20
  %4593 = call float @dx.op.unary.f32(i32 7, float %4589), !dx.precise !20
  %4594 = call float @dx.op.unary.f32(i32 7, float %4591), !dx.precise !20
  %4595 = call float @dx.op.unary.f32(i32 23, float %4592), !dx.precise !20
  %4596 = call float @dx.op.unary.f32(i32 23, float %4593), !dx.precise !20
  %4597 = call float @dx.op.unary.f32(i32 23, float %4594), !dx.precise !20
  %4598 = fmul float %4595, 0x3F89F9B580000000
  %4599 = fmul float %4596, 0x3F89F9B580000000
  %4600 = fmul float %4597, 0x3F89F9B580000000
  %4601 = call float @dx.op.unary.f32(i32 21, float %4598), !dx.precise !20
  %4602 = call float @dx.op.unary.f32(i32 21, float %4599), !dx.precise !20
  %4603 = call float @dx.op.unary.f32(i32 21, float %4600), !dx.precise !20
  %4604 = fadd float %4601, -8.359375e-01
  %4605 = fadd float %4602, -8.359375e-01
  %4606 = fadd float %4603, -8.359375e-01
  %4607 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4604), !dx.precise !20
  %4608 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4605), !dx.precise !20
  %4609 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4606), !dx.precise !20
  %4610 = fmul float %4601, 1.868750e+01
  %4611 = fmul float %4602, 1.868750e+01
  %4612 = fmul float %4603, 1.868750e+01
  %4613 = fsub float 0x4032DA0000000000, %4610
  %4614 = fsub float 0x4032DA0000000000, %4611
  %4615 = fsub float 0x4032DA0000000000, %4612
  %4616 = fdiv float %4607, %4613
  %4617 = fdiv float %4608, %4614
  %4618 = fdiv float %4609, %4615
  %4619 = call float @dx.op.unary.f32(i32 23, float %4616), !dx.precise !20
  %4620 = call float @dx.op.unary.f32(i32 23, float %4617), !dx.precise !20
  %4621 = call float @dx.op.unary.f32(i32 23, float %4618), !dx.precise !20
  %4622 = fmul float %4619, 0x40191C0D60000000
  %4623 = fmul float %4620, 0x40191C0D60000000
  %4624 = fmul float %4621, 0x40191C0D60000000
  %4625 = call float @dx.op.unary.f32(i32 21, float %4622), !dx.precise !20
  %4626 = call float @dx.op.unary.f32(i32 21, float %4623), !dx.precise !20
  %4627 = call float @dx.op.unary.f32(i32 21, float %4624), !dx.precise !20
  %4628 = fmul float %4625, 1.000000e+04
  %4629 = fmul float %4626, 1.000000e+04
  %4630 = fmul float %4627, 1.000000e+04
  %4631 = fmul float %4628, 0x400B7E2BA0000000
  %4632 = call float @dx.op.tertiary.f32(i32 46, float 0xC0040D36C0000000, float %4629, float %4631), !dx.precise !20
  %4633 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB1E163C0000000, float %4630, float %4632), !dx.precise !20
  %4634 = fmul float %4628, 0xBFE9529260000000
  %4635 = call float @dx.op.tertiary.f32(i32 46, float 0x3FFFBCD3E0000000, float %4629, float %4634), !dx.precise !20
  %4636 = call float @dx.op.tertiary.f32(i32 46, float 0xBFC89C5520000000, float %4630, float %4635), !dx.precise !20
  %4637 = fmul float %4628, 0xBF9A929C40000000
  %4638 = call float @dx.op.tertiary.f32(i32 46, float 0xBFB95268C0000000, float %4629, float %4637), !dx.precise !20
  %4639 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF1FF7100000000, float %4630, float %4638), !dx.precise !20
  %4640 = fmul float %4633, 0x3FEF325720000000
  %4641 = call float @dx.op.tertiary.f32(i32 46, float 0x3F9411CAC0000000, float %4636, float %4640), !dx.precise !20
  %4642 = call float @dx.op.tertiary.f32(i32 46, float 0x3F768D5800000000, float %4639, float %4641), !dx.precise !20
  %4643 = fmul float %4633, 0x3F61DAC740000000
  %4644 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEFDB6D40000000, float %4636, float %4643), !dx.precise !20
  %4645 = call float @dx.op.tertiary.f32(i32 46, float 0x3F62B7F400000000, float %4639, float %4644), !dx.precise !20
  %4646 = fmul float %4633, 0x3F73A64540000000
  %4647 = call float @dx.op.tertiary.f32(i32 46, float 0x3F991EEBA0000000, float %4636, float %4646), !dx.precise !20
  %4648 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEF0FBC40000000, float %4639, float %4647), !dx.precise !20
  %4649 = fdiv float %4642, 0x4000AAAAA0000000
  %4650 = fdiv float %4645, 0x4000AAAAA0000000
  %4651 = fdiv float %4648, 0x4000AAAAA0000000
  br label %4652
; <label>:4652
  %4653 = phi float [ %4649, %4469 ], [ %4465, %4464 ]
  %4654 = phi float [ %4650, %4469 ], [ %4466, %4464 ]
  %4655 = phi float [ %4651, %4469 ], [ %4467, %4464 ]
  %4656 = fadd float %4653, 0xBF947AE140000000
  %4657 = fadd float %4654, 0xBF947AE140000000
  %4658 = fadd float %4655, 0xBF947AE140000000
  %4659 = fdiv float %4656, 0x4047FD70A0000000
  %4660 = fdiv float %4657, 0x4047FD70A0000000
  %4661 = fdiv float %4658, 0x4047FD70A0000000
  %4662 = fmul float %4659, 0x3FE532D320000000
  %4663 = call float @dx.op.tertiary.f32(i32 46, float 0x3FC1270CC0000000, float %4660, float %4662), !dx.precise !20
  %4664 = call float @dx.op.tertiary.f32(i32 46, float 0x3FC3FDF540000000, float %4661, float %4663), !dx.precise !20
  %4665 = fmul float %4659, 0x3FD16C3200000000
  %4666 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE59213E0000000, float %4660, float %4665), !dx.precise !20
  %4667 = call float @dx.op.tertiary.f32(i32 46, float 0x3FAB7D3140000000, float %4661, float %4666), !dx.precise !20
  %4668 = fmul float %4659, 0xBF76D571A0000000
  %4669 = call float @dx.op.tertiary.f32(i32 46, float 0x3F70A1FCE0000000, float %4660, float %4668), !dx.precise !20
  %4670 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF02A5960000000, float %4661, float %4669), !dx.precise !20
  %4671 = fadd float %4664, %4667
  %4672 = fadd float %4671, %4670
  %4673 = fcmp oeq float %4672, 0.000000e+00
  %4674 = select i1 %4673, float 0x3DDB7CDFE0000000, float %4672
  %4675 = fdiv float %4664, %4674
  %4676 = fdiv float %4667, %4674
  %4677 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4667), !dx.precise !20
  %4678 = call float @dx.op.unary.f32(i32 23, float %4677), !dx.precise !20
  %4679 = fmul float %39, %4678
  %4680 = call float @dx.op.unary.f32(i32 21, float %4679), !dx.precise !20
  %4681 = call float @dx.op.binary.f32(i32 35, float %4676, float 0x3DDB7CDFE0000000), !dx.precise !20
  %4682 = fdiv float 1.000000e+00, %4681
  %4683 = fmul float %4675, %4680
  %4684 = fmul float %4683, %4682
  %4685 = fsub float 1.000000e+00, %4675
  %4686 = fsub float %4685, %4676
  %4687 = fmul float %4686, %4680
  %4688 = fmul float %4687, %4682
  %4689 = fmul float %4684, 0x3FFA41A1C0000000
  %4690 = call float @dx.op.tertiary.f32(i32 46, float 0xBFD4C993C0000000, float %4680, float %4689), !dx.precise !20
  %4691 = call float @dx.op.tertiary.f32(i32 46, float 0xBFCE432A20000000, float %4688, float %4690), !dx.precise !20
  %4692 = fmul float %4684, 0xBFE53CB9E0000000
  %4693 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF9D86600000000, float %4680, float %4692), !dx.precise !20
  %4694 = call float @dx.op.tertiary.f32(i32 46, float 0x3F91289380000000, float %4688, float %4693), !dx.precise !20
  %4695 = fmul float %4684, 0x3F8801A600000000
  %4696 = call float @dx.op.tertiary.f32(i32 46, float 0xBF80F76F00000000, float %4680, float %4695), !dx.precise !20
  %4697 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEFA0EE40000000, float %4688, float %4696), !dx.precise !20
  %4698 = call float @dx.op.dot3.f32(i32 55, float %4691, float %4694, float %4697, float 0x3FD16C3200000000, float 0x3FE59213E0000000, float 0x3FAB7D3140000000), !dx.precise !20
  %4699 = fsub float %4691, %4698
  %4700 = fsub float %4694, %4698
  %4701 = fsub float %4697, %4698
  %4702 = fmul float %42, %4699
  %4703 = fmul float %42, %4700
  %4704 = fmul float %42, %4701
  %4705 = fadd float %4698, %4702
  %4706 = fadd float %4698, %4703
  %4707 = fadd float %4698, %4704
  %4708 = fmul float %4705, 0x3FE532D320000000
  %4709 = call float @dx.op.tertiary.f32(i32 46, float 0x3FC1270CC0000000, float %4706, float %4708), !dx.precise !20
  %4710 = call float @dx.op.tertiary.f32(i32 46, float 0x3FC3FDF540000000, float %4707, float %4709), !dx.precise !20
  %4711 = fmul float %4705, 0x3FD16C3200000000
  %4712 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE59213E0000000, float %4706, float %4711), !dx.precise !20
  %4713 = call float @dx.op.tertiary.f32(i32 46, float 0x3FAB7D3140000000, float %4707, float %4712), !dx.precise !20
  %4714 = fmul float %4705, 0xBF76D571A0000000
  %4715 = call float @dx.op.tertiary.f32(i32 46, float 0x3F70A1FCE0000000, float %4706, float %4714), !dx.precise !20
  %4716 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF02A5960000000, float %4707, float %4715), !dx.precise !20
  %4717 = fmul float %4710, 0x3FEF9756C0000000
  %4718 = call float @dx.op.tertiary.f32(i32 46, float 0xBF790A2F40000000, float %4713, float %4717), !dx.precise !20
  %4719 = call float @dx.op.tertiary.f32(i32 46, float 0x3F90560F00000000, float %4716, float %4718), !dx.precise !20
  %4720 = fmul float %4710, 0xBF7F1F7860000000
  %4721 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF0079FE0000000, float %4713, float %4720), !dx.precise !20
  %4722 = call float @dx.op.tertiary.f32(i32 46, float 0x3F75D4F2A0000000, float %4716, float %4721), !dx.precise !20
  %4723 = fmul float %4710, 0x3F692BA920000000
  %4724 = call float @dx.op.tertiary.f32(i32 46, float 0xBF74DF80C0000000, float %4713, float %4723), !dx.precise !20
  %4725 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF14E9060000000, float %4716, float %4724), !dx.precise !20
  %4726 = fmul float %4719, 0x4009ED81A0000000
  %4727 = call float @dx.op.tertiary.f32(i32 46, float 0xBFF8991F20000000, float %4722, float %4726), !dx.precise !20
  %4728 = call float @dx.op.tertiary.f32(i32 46, float 0xBFDFE93D20000000, float %4725, float %4727), !dx.precise !20
  %4729 = fmul float %4719, 0xBFEF040B40000000
  %4730 = call float @dx.op.tertiary.f32(i32 46, float 0x3FFE03F680000000, float %4722, float %4729), !dx.precise !20
  %4731 = call float @dx.op.tertiary.f32(i32 46, float 0x3FA546B460000000, float %4725, float %4730), !dx.precise !20
  %4732 = fmul float %4719, 0x3FAC7B8BC0000000
  %4733 = call float @dx.op.tertiary.f32(i32 46, float 0xBFCA1BEAC0000000, float %4722, float %4732), !dx.precise !20
  %4734 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF0E95B00000000, float %4725, float %4733), !dx.precise !20
  %4735 = call float @dx.op.unary.f32(i32 7, float %4728), !dx.precise !20
  %4736 = call float @dx.op.unary.f32(i32 7, float %4731), !dx.precise !20
  %4737 = call float @dx.op.unary.f32(i32 7, float %4734), !dx.precise !20
  %4738 = fmul float %4735, 0x3FE39E7E60000000
  %4739 = call float @dx.op.tertiary.f32(i32 46, float 0x3FD5BABF40000000, float %4736, float %4738), !dx.precise !20
  %4740 = call float @dx.op.tertiary.f32(i32 46, float 0x3FA8421D80000000, float %4737, float %4739), !dx.precise !20
  %4741 = fmul float %4735, 0x3FB1F83740000000
  %4742 = call float @dx.op.tertiary.f32(i32 46, float 0x3FED52C560000000, float %4736, float %4741), !dx.precise !20
  %4743 = call float @dx.op.tertiary.f32(i32 46, float 0x3F8B8CF180000000, float %4737, float %4742), !dx.precise !20
  %4744 = fmul float %4735, 0x3F951C4100000000
  %4745 = call float @dx.op.tertiary.f32(i32 46, float 0x3FBC0CC3E0000000, float %4736, float %4744), !dx.precise !20
  %4746 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEBD58560000000, float %4737, float %4745), !dx.precise !20
  br label %4747
; <label>:4747
  %4748 = phi float [ %1900, %1896 ], [ %2724, %2720 ], [ %4740, %4652 ], [ %4149, %4099 ]
  %4749 = phi float [ %1901, %1896 ], [ %2725, %2720 ], [ %4743, %4652 ], [ %4150, %4099 ]
  %4750 = phi float [ %1902, %1896 ], [ %2726, %2720 ], [ %4746, %4652 ], [ %4151, %4099 ]
  %4751 = fmul float %82, %4748
  %4752 = fmul float %82, %4749
  %4753 = fmul float %82, %4750
  %4754 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %4751)
  br i1 %4754, label %4755, label %4757
; <label>:4755
  %4756 = call float @dx.op.binary.f32(i32 35, float %4751, float 0.000000e+00), !dx.precise !20
  br label %4757
; <label>:4757
  %4758 = phi float [ %4756, %4755 ], [ 0.000000e+00, %4747 ]
  %4759 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %4752)
  br i1 %4759, label %4760, label %4762
; <label>:4760
  %4761 = call float @dx.op.binary.f32(i32 35, float %4752, float 0.000000e+00), !dx.precise !20
  br label %4762
; <label>:4762
  %4763 = phi float [ %4761, %4760 ], [ 0.000000e+00, %4757 ]
  %4764 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %4753)
  br i1 %4764, label %4765, label %4767
; <label>:4765
  %4766 = call float @dx.op.binary.f32(i32 35, float %4753, float 0.000000e+00), !dx.precise !20
  br label %4767
; <label>:4767
  %4768 = phi float [ %4766, %4765 ], [ 0.000000e+00, %4762 ]
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 0, float %4758)
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 1, float %4763)
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 2, float %4768)
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 3, float 1.000000e+00)
  ret void
}
