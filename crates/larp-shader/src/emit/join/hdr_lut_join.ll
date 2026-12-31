; dxc 1.10(5607-b6a4228f)(1.10.2611.19) | -T ps_6_0 -E main -HV 2021 -O3 -Gis
; src-fnv1a64: 9bc3c5065ba31959
; LarpHdrConfig                     cbuffer      NA          NA     CB0   cb13,space50     1
; b_params                          texture    byte         r/o      T0             t0     1
; b_lut                             texture    byte         r/o      T1             t1     1
define void @main() {
  %1 = call %dx.types.Handle @dx.op.createHandle(i32 57, i8 0, i32 1, i32 1, i1 false)
  %2 = call %dx.types.Handle @dx.op.createHandle(i32 57, i8 0, i32 0, i32 0, i1 false)
  %3 = call %dx.types.Handle @dx.op.createHandle(i32 57, i8 2, i32 0, i32 13, i1 false)
  %4 = call i32 @dx.op.loadInput.i32(i32 4, i32 1, i32 0, i8 0, i32 undef)
  %5 = call i32 @dx.op.loadInput.i32(i32 4, i32 0, i32 0, i8 0, i32 undef)
  %6 = call i32 @dx.op.loadInput.i32(i32 4, i32 0, i32 0, i8 1, i32 undef)
  %7 = call i32 @dx.op.loadInput.i32(i32 4, i32 0, i32 0, i8 2, i32 undef)
  %8 = icmp ne i32 %4, 0
  %9 = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %1, i32 0, i32 undef)
  %10 = extractvalue %dx.types.ResRet.i32 %9, 0
  %11 = bitcast i32 %10 to float
  %12 = uitofp i32 %5 to float
  %13 = uitofp i32 %6 to float
  %14 = uitofp i32 %7 to float
  %15 = fmul float %12, %11
  %16 = fmul float %13, %11
  %17 = fmul float %14, %11
  %18 = fadd float %15, 0xBFDAC6B1A0000000
  %19 = fadd float %16, 0xBFDAC6B1A0000000
  %20 = fadd float %17, 0xBFDAC6B1A0000000
  %21 = fmul float %18, 1.400000e+01
  %22 = fmul float %19, 1.400000e+01
  %23 = fmul float %20, 1.400000e+01
  %24 = call float @dx.op.unary.f32(i32 21, float %21), !dx.precise !23
  %25 = call float @dx.op.unary.f32(i32 21, float %22), !dx.precise !23
  %26 = call float @dx.op.unary.f32(i32 21, float %23), !dx.precise !23
  %27 = call float @dx.op.tertiary.f32(i32 46, float 0x3FC70A3D80000000, float %24, float 0xBF696F8E80000000), !dx.precise !23
  %28 = call float @dx.op.tertiary.f32(i32 46, float 0x3FC70A3D80000000, float %25, float 0xBF696F8E80000000), !dx.precise !23
  %29 = call float @dx.op.tertiary.f32(i32 46, float 0x3FC70A3D80000000, float %26, float 0xBF696F8E80000000), !dx.precise !23
  %30 = call float @dx.op.binary.f32(i32 35, float 0x3D71979980000000, float %27), !dx.precise !23
  %31 = call float @dx.op.binary.f32(i32 35, float 0x3D71979980000000, float %28), !dx.precise !23
  %32 = call float @dx.op.binary.f32(i32 35, float 0x3D71979980000000, float %29), !dx.precise !23
  %33 = call %dx.types.CBufRet.f32 @dx.op.cbufferLoadLegacy.f32(i32 59, %dx.types.Handle %3, i32 0)
  %34 = extractvalue %dx.types.CBufRet.f32 %33, 0
  %35 = call float @dx.op.unary.f32(i32 26, float %34), !dx.precise !23
  %36 = fptosi float %35 to i32
  %37 = fmul float %30, 0x3FDA649C60000000
  %38 = call float @dx.op.tertiary.f32(i32 46, float 0x3FD6E2A960000000, float %31, float %37), !dx.precise !23
  %39 = call float @dx.op.tertiary.f32(i32 46, float 0x3FC719FEA0000000, float %32, float %38), !dx.precise !23
  %40 = fmul float %30, 0x3FCB37C140000000
  %41 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE6E2A960000000, float %31, float %40), !dx.precise !23
  %42 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB27B3220000000, float %32, float %41), !dx.precise !23
  %43 = fmul float %30, 0x3F93CB7540000000
  %44 = call float @dx.op.tertiary.f32(i32 46, float 0x3FBE838CA0000000, float %31, float %43), !dx.precise !23
  %45 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEE6AC260000000, float %32, float %44), !dx.precise !23
  %46 = fmul float %39, 0x3FF0355F00000000
  %47 = call float @dx.op.tertiary.f32(i32 46, float 0x3F7901E1A0000000, float %42, float %46), !dx.precise !23
  %48 = call float @dx.op.tertiary.f32(i32 46, float 0xBF8EA91DA0000000, float %45, float %47), !dx.precise !23
  %49 = fmul float %39, 0x3F7F882DE0000000
  %50 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEFF0F7C0000000, float %42, float %49), !dx.precise !23
  %51 = call float @dx.op.tertiary.f32(i32 46, float 0xBF749C7740000000, float %45, float %50), !dx.precise !23
  %52 = fmul float %39, 0xBF6746A8C0000000
  %53 = call float @dx.op.tertiary.f32(i32 46, float 0x3F7330BF00000000, float %42, float %52), !dx.precise !23
  %54 = call float @dx.op.tertiary.f32(i32 46, float 0x3FED958FC0000000, float %45, float %53), !dx.precise !23
  %55 = fmul float %48, 0x3FF0CC06A0000000
  %56 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %51, float %55), !dx.precise !23
  %57 = call float @dx.op.tertiary.f32(i32 46, float 0xBF198E1300000000, float %54, float %56), !dx.precise !23
  %58 = fmul float %48, 0xBFDFBCE000000000
  %59 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF5F91720000000, float %51, float %58), !dx.precise !23
  %60 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB9264240000000, float %54, float %59), !dx.precise !23
  %61 = fmul float %48, 0.000000e+00
  %62 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %51, float %61), !dx.precise !23
  %63 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEFB85620000000, float %54, float %62), !dx.precise !23
  %64 = and i32 %36, -2
  %65 = icmp ne i32 %64, 2
  %66 = and i1 %8, %65
  br i1 %66, label %67, label %204
; <label>:67
  %68 = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %1, i32 16, i32 undef)
  %69 = extractvalue %dx.types.ResRet.i32 %68, 0
  %70 = extractvalue %dx.types.ResRet.i32 %68, 1
  %71 = extractvalue %dx.types.ResRet.i32 %68, 2
  %72 = bitcast i32 %69 to float
  %73 = bitcast i32 %70 to float
  %74 = bitcast i32 %71 to float
  %75 = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %1, i32 28, i32 undef)
  %76 = extractvalue %dx.types.ResRet.i32 %75, 0
  %77 = extractvalue %dx.types.ResRet.i32 %75, 1
  %78 = extractvalue %dx.types.ResRet.i32 %75, 2
  %79 = bitcast i32 %76 to float
  %80 = bitcast i32 %77 to float
  %81 = bitcast i32 %78 to float
  %82 = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %1, i32 40, i32 undef)
  %83 = extractvalue %dx.types.ResRet.i32 %82, 0
  %84 = bitcast i32 %83 to float
  %85 = fmul float %57, 0x3FF7391880000000
  %86 = call float @dx.op.tertiary.f32(i32 46, float 0xBFCE45FC00000000, float %60, float %85), !dx.precise !23
  %87 = call float @dx.op.tertiary.f32(i32 46, float 0xBFCB82C780000000, float %63, float %86), !dx.precise !23
  %88 = fmul float %57, 0xBFB3990600000000
  %89 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF2D1D640000000, float %60, float %88), !dx.precise !23
  %90 = call float @dx.op.tertiary.f32(i32 46, float 0xBFB9845C60000000, float %63, float %89), !dx.precise !23
  %91 = fmul float %57, 0x3F81080E80000000
  %92 = call float @dx.op.tertiary.f32(i32 46, float 0xBF78B57B80000000, float %60, float %91), !dx.precise !23
  %93 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEFED4AC0000000, float %63, float %92), !dx.precise !23
  %94 = call float @dx.op.binary.f32(i32 35, float %87, float %90), !dx.precise !23
  %95 = call float @dx.op.binary.f32(i32 35, float %94, float %93), !dx.precise !23
  %96 = fcmp une float %95, 0.000000e+00
  %97 = call float @dx.op.unary.f32(i32 6, float %95), !dx.precise !23
  br i1 %96, label %98, label %105
; <label>:98
  %99 = fsub float %95, %87
  %100 = fsub float %95, %90
  %101 = fsub float %95, %93
  %102 = fdiv float %99, %97
  %103 = fdiv float %100, %97
  %104 = fdiv float %101, %97
  br label %105
; <label>:105
  %106 = phi float [ %102, %98 ], [ 0.000000e+00, %67 ]
  %107 = phi float [ %103, %98 ], [ 0.000000e+00, %67 ]
  %108 = phi float [ %104, %98 ], [ 0.000000e+00, %67 ]
  %109 = fsub float %72, %79
  %110 = fsub float %73, %80
  %111 = fsub float %74, %81
  %112 = fdiv float 1.000000e+00, %84
  %113 = fsub float -0.000000e+00, %84
  %114 = fsub float 1.000000e+00, %79
  %115 = fsub float 1.000000e+00, %80
  %116 = fsub float 1.000000e+00, %81
  %117 = fdiv float %114, %109
  %118 = fdiv float %115, %110
  %119 = fdiv float %116, %111
  %120 = call float @dx.op.unary.f32(i32 23, float %117), !dx.precise !23
  %121 = call float @dx.op.unary.f32(i32 23, float %118), !dx.precise !23
  %122 = call float @dx.op.unary.f32(i32 23, float %119), !dx.precise !23
  %123 = fmul float %120, %113
  %124 = fmul float %121, %113
  %125 = fmul float %122, %113
  %126 = call float @dx.op.unary.f32(i32 21, float %123), !dx.precise !23
  %127 = call float @dx.op.unary.f32(i32 21, float %124), !dx.precise !23
  %128 = call float @dx.op.unary.f32(i32 21, float %125), !dx.precise !23
  %129 = fadd float %126, -1.000000e+00
  %130 = fadd float %127, -1.000000e+00
  %131 = fadd float %128, -1.000000e+00
  %132 = call float @dx.op.unary.f32(i32 23, float %129), !dx.precise !23
  %133 = call float @dx.op.unary.f32(i32 23, float %130), !dx.precise !23
  %134 = call float @dx.op.unary.f32(i32 23, float %131), !dx.precise !23
  %135 = fmul float %112, %132
  %136 = fmul float %112, %133
  %137 = fmul float %112, %134
  %138 = call float @dx.op.unary.f32(i32 21, float %135), !dx.precise !23
  %139 = call float @dx.op.unary.f32(i32 21, float %136), !dx.precise !23
  %140 = call float @dx.op.unary.f32(i32 21, float %137), !dx.precise !23
  %141 = fdiv float %109, %138
  %142 = fdiv float %110, %139
  %143 = fdiv float %111, %140
  %144 = fsub float %106, %79
  %145 = fsub float %107, %80
  %146 = fsub float %108, %81
  %147 = fdiv float %144, %141
  %148 = fdiv float %145, %142
  %149 = fdiv float %146, %143
  %150 = fmul float %141, %147
  %151 = fmul float %142, %148
  %152 = fmul float %143, %149
  %153 = call float @dx.op.binary.f32(i32 35, float %147, float 0.000000e+00), !dx.precise !23
  %154 = call float @dx.op.binary.f32(i32 35, float %148, float 0.000000e+00), !dx.precise !23
  %155 = call float @dx.op.binary.f32(i32 35, float %149, float 0.000000e+00), !dx.precise !23
  %156 = call float @dx.op.unary.f32(i32 23, float %153), !dx.precise !23
  %157 = call float @dx.op.unary.f32(i32 23, float %154), !dx.precise !23
  %158 = call float @dx.op.unary.f32(i32 23, float %155), !dx.precise !23
  %159 = fmul float %84, %156
  %160 = fmul float %84, %157
  %161 = fmul float %84, %158
  %162 = call float @dx.op.unary.f32(i32 21, float %159), !dx.precise !23
  %163 = call float @dx.op.unary.f32(i32 21, float %160), !dx.precise !23
  %164 = call float @dx.op.unary.f32(i32 21, float %161), !dx.precise !23
  %165 = fadd float %162, 1.000000e+00
  %166 = fadd float %163, 1.000000e+00
  %167 = fadd float %164, 1.000000e+00
  %168 = call float @dx.op.unary.f32(i32 23, float %165), !dx.precise !23
  %169 = call float @dx.op.unary.f32(i32 23, float %166), !dx.precise !23
  %170 = call float @dx.op.unary.f32(i32 23, float %167), !dx.precise !23
  %171 = fmul float %112, %168
  %172 = fmul float %112, %169
  %173 = fmul float %112, %170
  %174 = call float @dx.op.unary.f32(i32 21, float %171), !dx.precise !23
  %175 = call float @dx.op.unary.f32(i32 21, float %172), !dx.precise !23
  %176 = call float @dx.op.unary.f32(i32 21, float %173), !dx.precise !23
  %177 = fdiv float %150, %174
  %178 = fdiv float %151, %175
  %179 = fdiv float %152, %176
  %180 = fadd float %79, %177
  %181 = fadd float %80, %178
  %182 = fadd float %81, %179
  %183 = fcmp olt float %106, %79
  %184 = fcmp olt float %107, %80
  %185 = fcmp olt float %108, %81
  %186 = select i1 %183, float %106, float %180
  %187 = select i1 %184, float %107, float %181
  %188 = select i1 %185, float %108, float %182
  %189 = fmul float %97, %186
  %190 = fmul float %97, %187
  %191 = fmul float %97, %188
  %192 = fsub float %95, %189
  %193 = fsub float %95, %190
  %194 = fsub float %95, %191
  %195 = fmul float %192, 0x3FE6412500000000
  %196 = call float @dx.op.tertiary.f32(i32 46, float 0x3FC201C260000000, float %193, float %195), !dx.precise !23
  %197 = call float @dx.op.tertiary.f32(i32 46, float 0x3FC4F9A940000000, float %194, float %196), !dx.precise !23
  %198 = fmul float %192, 0x3FA6EF50C0000000
  %199 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEB826D00000000, float %193, float %198), !dx.precise !23
  %200 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB874F000000000, float %194, float %199), !dx.precise !23
  %201 = fmul float %192, 0xBF76A24EE0000000
  %202 = call float @dx.op.tertiary.f32(i32 46, float 0x3F707CBD20000000, float %193, float %201), !dx.precise !23
  %203 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF00625A0000000, float %194, float %202), !dx.precise !23
  br label %204
; <label>:204
  %205 = phi float [ %197, %105 ], [ %57, %0 ]
  %206 = phi float [ %200, %105 ], [ %60, %0 ]
  %207 = phi float [ %203, %105 ], [ %63, %0 ]
  %208 = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %2, i32 288, i32 undef)
  %209 = extractvalue %dx.types.ResRet.i32 %208, 0
  %210 = bitcast i32 %209 to float
  %211 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %210)
  %212 = fcmp ogt float %210, 0.000000e+00
  %213 = and i1 %211, %212
  %214 = select i1 %213, float %210, float 0x3FEF652BE0000000
  %215 = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %2, i32 308, i32 undef)
  %216 = extractvalue %dx.types.ResRet.i32 %215, 0
  %217 = bitcast i32 %216 to float
  %218 = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %2, i32 316, i32 undef)
  %219 = extractvalue %dx.types.ResRet.i32 %218, 0
  %220 = icmp ne i32 %219, 0
  %221 = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %2, i32 284, i32 undef)
  %222 = extractvalue %dx.types.ResRet.i32 %221, 0
  %223 = bitcast i32 %222 to float
  %224 = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %2, i32 320, i32 undef)
  %225 = extractvalue %dx.types.ResRet.i32 %224, 0
  %226 = bitcast i32 %225 to float
  %227 = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %2, i32 324, i32 undef)
  %228 = extractvalue %dx.types.ResRet.i32 %227, 0
  %229 = bitcast i32 %228 to float
  %230 = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %2, i32 332, i32 undef)
  %231 = extractvalue %dx.types.ResRet.i32 %230, 0
  %232 = bitcast i32 %231 to float
  %233 = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %2, i32 336, i32 undef)
  %234 = extractvalue %dx.types.ResRet.i32 %233, 0
  %235 = extractvalue %dx.types.ResRet.i32 %233, 1
  %236 = bitcast i32 %234 to float
  %237 = bitcast i32 %235 to float
  %238 = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %2, i32 344, i32 undef)
  %239 = extractvalue %dx.types.ResRet.i32 %238, 0
  %240 = extractvalue %dx.types.ResRet.i32 %238, 1
  %241 = bitcast i32 %239 to float
  %242 = bitcast i32 %240 to float
  %243 = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %2, i32 352, i32 undef)
  %244 = extractvalue %dx.types.ResRet.i32 %243, 0
  %245 = extractvalue %dx.types.ResRet.i32 %243, 1
  %246 = bitcast i32 %244 to float
  %247 = bitcast i32 %245 to float
  %248 = call %dx.types.ResRet.i32 @dx.op.bufferLoad.i32(i32 68, %dx.types.Handle %2, i32 364, i32 undef)
  %249 = extractvalue %dx.types.ResRet.i32 %248, 0
  %250 = bitcast i32 %249 to float
  %251 = extractvalue %dx.types.CBufRet.f32 %33, 2
  %252 = call float @dx.op.binary.f32(i32 35, float %251, float 4.000000e+01), !dx.precise !23
  %253 = call float @dx.op.binary.f32(i32 36, float %252, float 1.000000e+03), !dx.precise !23
  %254 = fadd float %253, 1.000000e+00
  %255 = extractvalue %dx.types.CBufRet.f32 %33, 1
  %256 = call float @dx.op.binary.f32(i32 35, float %255, float %254), !dx.precise !23
  %257 = call %dx.types.CBufRet.f32 @dx.op.cbufferLoadLegacy.f32(i32 59, %dx.types.Handle %3, i32 1)
  %258 = extractvalue %dx.types.CBufRet.f32 %257, 0
  %259 = call float @dx.op.binary.f32(i32 35, float %258, float 0.000000e+00), !dx.precise !23
  %260 = icmp eq i32 %36, 2
  br i1 %260, label %261, label %2074
; <label>:261
  %262 = fmul float %214, 0xC00A9E6A00000000
  %263 = call float @dx.op.unary.f32(i32 21, float %262), !dx.precise !23
  %264 = fadd float %263, 0x3EB0C6F7A0000000
  %265 = fdiv float %256, %253
  %266 = call float @dx.op.binary.f32(i32 35, float %265, float %264), !dx.precise !23
  %267 = fmul float %214, 0x3FF8E76C80000000
  %268 = extractvalue %dx.types.CBufRet.f32 %257, 3
  %269 = call float @dx.op.binary.f32(i32 35, float %268, float 0x3F1A36E2E0000000), !dx.precise !23
  %270 = fmul float %267, %269
  %271 = extractvalue %dx.types.CBufRet.f32 %257, 1
  %272 = call float @dx.op.binary.f32(i32 35, float %271, float 0x3F1A36E2E0000000), !dx.precise !23
  %273 = extractvalue %dx.types.CBufRet.f32 %257, 2
  %274 = call float @dx.op.binary.f32(i32 35, float %273, float 0.000000e+00), !dx.precise !23
  %275 = call float @dx.op.binary.f32(i32 36, float %274, float 2.000000e+00), !dx.precise !23
  %276 = fmul float %275, 0x3FED70A3E0000000
  %277 = call %dx.types.CBufRet.f32 @dx.op.cbufferLoadLegacy.f32(i32 59, %dx.types.Handle %3, i32 2)
  %278 = extractvalue %dx.types.CBufRet.f32 %277, 2
  %279 = call float @dx.op.binary.f32(i32 35, float %278, float 0.000000e+00), !dx.precise !23
  %280 = call float @dx.op.binary.f32(i32 36, float %279, float 1.500000e+00), !dx.precise !23
  %281 = fdiv float %217, 0x3FEDC28F60000000
  %282 = fmul float %281, 0x3FEBD70A40000000
  %283 = extractvalue %dx.types.CBufRet.f32 %277, 0
  %284 = call float @dx.op.binary.f32(i32 35, float %283, float 0.000000e+00), !dx.precise !23
  %285 = fmul float %282, %284
  %286 = extractvalue %dx.types.CBufRet.f32 %277, 1
  %287 = call float @dx.op.binary.f32(i32 35, float %286, float 0.000000e+00), !dx.precise !23
  %288 = call float @dx.op.binary.f32(i32 36, float %287, float 1.000000e+00), !dx.precise !23
  %289 = call %dx.types.CBufRet.f32 @dx.op.cbufferLoadLegacy.f32(i32 59, %dx.types.Handle %3, i32 5)
  %290 = extractvalue %dx.types.CBufRet.f32 %289, 0
  %291 = fcmp ogt float %290, 0.000000e+00
  br i1 %291, label %292, label %303
; <label>:292
  %293 = call %dx.types.CBufRet.f32 @dx.op.cbufferLoadLegacy.f32(i32 59, %dx.types.Handle %3, i32 4)
  %294 = extractvalue %dx.types.CBufRet.f32 %293, 0
  %295 = extractvalue %dx.types.CBufRet.f32 %293, 1
  %296 = extractvalue %dx.types.CBufRet.f32 %293, 2
  %297 = extractvalue %dx.types.CBufRet.f32 %293, 3
  %298 = extractvalue %dx.types.CBufRet.f32 %289, 1
  %299 = extractvalue %dx.types.CBufRet.f32 %289, 2
  %300 = extractvalue %dx.types.CBufRet.f32 %289, 3
  %301 = call %dx.types.CBufRet.f32 @dx.op.cbufferLoadLegacy.f32(i32 59, %dx.types.Handle %3, i32 6)
  %302 = extractvalue %dx.types.CBufRet.f32 %301, 2
  br label %303
; <label>:303
  %304 = phi float [ %294, %292 ], [ 0x3FE461F5E0000000, %261 ]
  %305 = phi float [ %297, %292 ], [ 0x3FD0D01480000000, %261 ]
  %306 = phi float [ %299, %292 ], [ 0.000000e+00, %261 ]
  %307 = phi float [ %295, %292 ], [ 0x3FC282CE80000000, %261 ]
  %308 = phi float [ %290, %292 ], [ 0x3FE5B22900000000, %261 ]
  %309 = phi float [ %300, %292 ], [ 0x3F9CBF1680000000, %261 ]
  %310 = phi float [ %296, %292 ], [ 0x3FC59DE440000000, %261 ]
  %311 = phi float [ %298, %292 ], [ 0x3FAE5CCB60000000, %261 ]
  %312 = phi float [ %302, %292 ], [ 0x3FF0F9CB80000000, %261 ]
  %313 = fmul float %205, 0x3FF7391880000000
  %314 = call float @dx.op.tertiary.f32(i32 46, float 0xBFCE45FC00000000, float %206, float %313), !dx.precise !23
  %315 = call float @dx.op.tertiary.f32(i32 46, float 0xBFCB82C780000000, float %207, float %314), !dx.precise !23
  %316 = fmul float %205, 0xBFB3990600000000
  %317 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF2D1D640000000, float %206, float %316), !dx.precise !23
  %318 = call float @dx.op.tertiary.f32(i32 46, float 0xBFB9845C60000000, float %207, float %317), !dx.precise !23
  %319 = fmul float %205, 0x3F81080E80000000
  %320 = call float @dx.op.tertiary.f32(i32 46, float 0xBF78B57B80000000, float %206, float %319), !dx.precise !23
  %321 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEFED4AC0000000, float %207, float %320), !dx.precise !23
  %322 = fdiv float %259, 0x3FC70A3D80000000
  %323 = fdiv float %263, %266
  %324 = fsub float %272, %270
  %325 = fadd float %276, -1.000000e+00
  %326 = fmul float %270, %325
  %327 = fcmp ogt float %280, 0.000000e+00
  br i1 %327, label %328, label %333
; <label>:328
  %329 = call float @dx.op.unary.f32(i32 23, float %280), !dx.precise !23
  %330 = fmul float %329, 2.000000e+00
  %331 = fsub float 3.000000e+00, %330
  %332 = fmul float %331, 0x3FF3C37740000000
  br label %333
; <label>:333
  %334 = phi float [ %332, %328 ], [ 1.000000e+00, %303 ]
  %335 = fdiv float 1.000000e+00, %334
  %336 = fdiv float %266, %263
  %337 = fmul float %270, 0x40204906E0000000
  %338 = fcmp une float %324, 0.000000e+00
  %339 = fmul float %324, 0x40193271A0000000
  %340 = fadd float %337, %339
  %341 = select i1 %338, float %340, float %337
  %342 = fadd float %336, -1.000000e+00
  %343 = call float @dx.op.unary.f32(i32 21, float %341), !dx.precise !23
  %344 = fadd float %343, -1.000000e+00
  %345 = call float @dx.op.binary.f32(i32 36, float %344, float %342), !dx.precise !23
  %346 = fdiv float 1.000000e+00, %345
  %347 = fmul float %344, %346
  %348 = call float @dx.op.unary.f32(i32 23, float %347), !dx.precise !23
  %349 = fmul float %348, 0x3FD73C5A00000000
  %350 = fadd float %349, 0x3FDE8C0900000000
  %351 = call float @dx.op.binary.f32(i32 35, float %350, float -8.500000e+00), !dx.precise !23
  %352 = call float @dx.op.binary.f32(i32 36, float %351, float 8.500000e+00), !dx.precise !23
  %353 = fmul float %352, %352
  %354 = fmul float %353, 0x3FA2B0B100000000
  %355 = fadd float %354, 0x3FD97C9BC0000000
  %356 = fmul float %353, %355
  %357 = fadd float %356, 0x3FF20DE0A0000000
  %358 = fmul float %352, %357
  %359 = fmul float %353, 0x3F8158C5A0000000
  %360 = fadd float %359, 0x3FD0C36120000000
  %361 = fmul float %353, %360
  %362 = fadd float %361, 1.000000e+00
  %363 = fdiv float %358, %362
  %364 = fmul float %363, -2.000000e+00
  %365 = fmul float %364, 0x3FF7154760000000
  %366 = call float @dx.op.unary.f32(i32 21, float %365), !dx.precise !23
  %367 = fadd float %366, 1.000000e+00
  %368 = fdiv float 1.000000e+00, %367
  %369 = fadd float %349, 0xBFDE8C0900000000
  %370 = call float @dx.op.binary.f32(i32 35, float %369, float -8.500000e+00), !dx.precise !23
  %371 = call float @dx.op.binary.f32(i32 36, float %370, float 8.500000e+00), !dx.precise !23
  %372 = fmul float %371, %371
  %373 = fmul float %372, 0x3FA2B0B100000000
  %374 = fadd float %373, 0x3FD97C9BC0000000
  %375 = fmul float %372, %374
  %376 = fadd float %375, 0x3FF20DE0A0000000
  %377 = fmul float %371, %376
  %378 = fmul float %372, 0x3F8158C5A0000000
  %379 = fadd float %378, 0x3FD0C36120000000
  %380 = fmul float %372, %379
  %381 = fadd float %380, 1.000000e+00
  %382 = fdiv float %377, %381
  %383 = fmul float %382, -2.000000e+00
  %384 = fmul float %383, 0x3FF7154760000000
  %385 = call float @dx.op.unary.f32(i32 21, float %384), !dx.precise !23
  %386 = fadd float %385, 1.000000e+00
  %387 = fdiv float 1.000000e+00, %386
  %388 = fsub float -0.000000e+00, %350
  %389 = call float @dx.op.binary.f32(i32 35, float %388, float -8.500000e+00), !dx.precise !23
  %390 = call float @dx.op.binary.f32(i32 36, float %389, float 8.500000e+00), !dx.precise !23
  %391 = fmul float %390, %390
  %392 = fmul float %391, 0x3FA2B0B100000000
  %393 = fadd float %392, 0x3FD97C9BC0000000
  %394 = fmul float %391, %393
  %395 = fadd float %394, 0x3FF20DE0A0000000
  %396 = fmul float %390, %395
  %397 = fmul float %391, 0x3F8158C5A0000000
  %398 = fadd float %397, 0x3FD0C36120000000
  %399 = fmul float %391, %398
  %400 = fadd float %399, 1.000000e+00
  %401 = fdiv float %396, %400
  %402 = fmul float %401, -2.000000e+00
  %403 = fmul float %402, 0x3FF7154760000000
  %404 = call float @dx.op.unary.f32(i32 21, float %403), !dx.precise !23
  %405 = fadd float %404, 1.000000e+00
  %406 = fdiv float 1.000000e+00, %405
  %407 = fsub float -0.000000e+00, %369
  %408 = call float @dx.op.binary.f32(i32 35, float %407, float -8.500000e+00), !dx.precise !23
  %409 = call float @dx.op.binary.f32(i32 36, float %408, float 8.500000e+00), !dx.precise !23
  %410 = fmul float %409, %409
  %411 = fmul float %410, 0x3FA2B0B100000000
  %412 = fadd float %411, 0x3FD97C9BC0000000
  %413 = fmul float %410, %412
  %414 = fadd float %413, 0x3FF20DE0A0000000
  %415 = fmul float %409, %414
  %416 = fmul float %410, 0x3F8158C5A0000000
  %417 = fadd float %416, 0x3FD0C36120000000
  %418 = fmul float %410, %417
  %419 = fadd float %418, 1.000000e+00
  %420 = fdiv float %415, %419
  %421 = fmul float %420, -2.000000e+00
  %422 = fmul float %421, 0x3FF7154760000000
  %423 = call float @dx.op.unary.f32(i32 21, float %422), !dx.precise !23
  %424 = fadd float %423, 1.000000e+00
  %425 = fdiv float 1.000000e+00, %424
  %426 = fmul float %344, %368
  %427 = fmul float %345, %387
  %428 = fsub float %426, %427
  %429 = fdiv float 1.000000e+00, %428
  %430 = fsub float %344, %342
  %431 = fmul float %430, %429
  %432 = fcmp oge float %344, %342
  %433 = fmul float %342, %425
  %434 = fsub float %342, %427
  %435 = select i1 %432, float %433, float %434
  %436 = fmul float %344, %406
  %437 = fsub float %435, %436
  %438 = fmul float %429, %437
  %439 = fmul float %308, %312
  %440 = fmul float %309, %311
  %441 = fsub float %439, %440
  %442 = fmul float %305, %312
  %443 = fmul float %306, %311
  %444 = fsub float %442, %443
  %445 = fsub float -0.000000e+00, %444
  %446 = fmul float %305, %309
  %447 = fmul float %306, %308
  %448 = fsub float %446, %447
  %449 = fmul float %307, %312
  %450 = fmul float %309, %310
  %451 = fsub float %449, %450
  %452 = fmul float %304, %312
  %453 = fmul float %306, %310
  %454 = fsub float %452, %453
  %455 = fmul float %304, %309
  %456 = fmul float %306, %307
  %457 = fsub float %455, %456
  %458 = fmul float %307, %311
  %459 = fmul float %308, %310
  %460 = fsub float %458, %459
  %461 = fmul float %304, %311
  %462 = fmul float %305, %310
  %463 = fsub float %461, %462
  %464 = fmul float %304, %308
  %465 = fmul float %305, %307
  %466 = fsub float %464, %465
  %467 = fmul float %304, %441
  %468 = fmul float %307, %445
  %469 = fadd float %467, %468
  %470 = fmul float %310, %448
  %471 = fadd float %470, %469
  %472 = fcmp une float %471, 0.000000e+00
  %473 = fdiv float 1.000000e+00, %471
  %474 = select i1 %472, float %473, float 0.000000e+00
  %475 = fmul float %441, %474
  %476 = fmul float %451, %474
  %477 = fsub float -0.000000e+00, %476
  %478 = fmul float %460, %474
  %479 = fmul float %474, %445
  %480 = fmul float %454, %474
  %481 = fmul float %463, %474
  %482 = fsub float -0.000000e+00, %481
  %483 = fmul float %448, %474
  %484 = fmul float %457, %474
  %485 = fsub float -0.000000e+00, %484
  %486 = fmul float %466, %474
  %487 = fmul float %475, 0x3FFD107080000000
  %488 = call float @dx.op.tertiary.f32(i32 46, float %477, float 0x3FD831E7A0000000, float %487), !dx.precise !23
  %489 = call float @dx.op.tertiary.f32(i32 46, float %478, float 0xBF8FA651A0000000, float %488), !dx.precise !23
  %490 = fmul float %475, 0xBFF0725F80000000
  %491 = call float @dx.op.tertiary.f32(i32 46, float %477, float 0x3FE436CF80000000, float %490), !dx.precise !23
  %492 = call float @dx.op.tertiary.f32(i32 46, float %478, float 0xBFA1C24860000000, float %491), !dx.precise !23
  %493 = fmul float %475, 0x3FC4B80320000000
  %494 = call float @dx.op.tertiary.f32(i32 46, float %477, float 0xBF83F0CF20000000, float %493), !dx.precise !23
  %495 = call float @dx.op.tertiary.f32(i32 46, float %478, float 0x3FF23A26A0000000, float %494), !dx.precise !23
  %496 = fmul float %479, 0x3FFD107080000000
  %497 = call float @dx.op.tertiary.f32(i32 46, float %480, float 0x3FD831E7A0000000, float %496), !dx.precise !23
  %498 = call float @dx.op.tertiary.f32(i32 46, float %482, float 0xBF8FA651A0000000, float %497), !dx.precise !23
  %499 = fmul float %479, 0xBFF0725F80000000
  %500 = call float @dx.op.tertiary.f32(i32 46, float %480, float 0x3FE436CF80000000, float %499), !dx.precise !23
  %501 = call float @dx.op.tertiary.f32(i32 46, float %482, float 0xBFA1C24860000000, float %500), !dx.precise !23
  %502 = fmul float %479, 0x3FC4B80320000000
  %503 = call float @dx.op.tertiary.f32(i32 46, float %480, float 0xBF83F0CF20000000, float %502), !dx.precise !23
  %504 = call float @dx.op.tertiary.f32(i32 46, float %482, float 0x3FF23A26A0000000, float %503), !dx.precise !23
  %505 = fmul float %483, 0x3FFD107080000000
  %506 = call float @dx.op.tertiary.f32(i32 46, float %485, float 0x3FD831E7A0000000, float %505), !dx.precise !23
  %507 = call float @dx.op.tertiary.f32(i32 46, float %486, float 0xBF8FA651A0000000, float %506), !dx.precise !23
  %508 = fmul float %483, 0xBFF0725F80000000
  %509 = call float @dx.op.tertiary.f32(i32 46, float %485, float 0x3FE436CF80000000, float %508), !dx.precise !23
  %510 = call float @dx.op.tertiary.f32(i32 46, float %486, float 0xBFA1C24860000000, float %509), !dx.precise !23
  %511 = fmul float %483, 0x3FC4B80320000000
  %512 = call float @dx.op.tertiary.f32(i32 46, float %485, float 0xBF83F0CF20000000, float %511), !dx.precise !23
  %513 = call float @dx.op.tertiary.f32(i32 46, float %486, float 0x3FF23A26A0000000, float %512), !dx.precise !23
  %514 = fmul float %315, %322
  %515 = fmul float %318, %322
  %516 = fmul float %321, %322
  %517 = fmul float %514, 0x3FDC9B5380000000
  %518 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE0114A40000000, float %515, float %517), !dx.precise !23
  %519 = call float @dx.op.tertiary.f32(i32 46, float 0x3FAA10BB40000000, float %516, float %518), !dx.precise !23
  %520 = fmul float %514, 0x3FC402A1C0000000
  %521 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE88F62A0000000, float %515, float %520), !dx.precise !23
  %522 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB37FA500000000, float %516, float %521), !dx.precise !23
  %523 = fmul float %514, 0x3F78FB7540000000
  %524 = call float @dx.op.tertiary.f32(i32 46, float 0x3FA0113EC0000000, float %515, float %523), !dx.precise !23
  %525 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEECCF580000000, float %516, float %524), !dx.precise !23
  %526 = call float @dx.op.binary.f32(i32 36, float %522, float %525), !dx.precise !23
  %527 = call float @dx.op.binary.f32(i32 36, float %519, float %526), !dx.precise !23
  %528 = fcmp olt float %527, 0.000000e+00
  br i1 %528, label %529, label %542, !dx.controlflow.hints !24
; <label>:529
  %530 = call float @dx.op.dot3.f32(i32 55, float 0x3FDC457920000000, float 0x3FE17FFCE0000000, float 0x3F875198A0000000, float %519, float %522, float %525), !dx.precise !23
  %531 = fcmp ogt float %530, 0.000000e+00
  br i1 %531, label %532, label %542
; <label>:532
  %533 = fsub float %519, %527
  %534 = fsub float %522, %527
  %535 = fsub float %525, %527
  %536 = fsub float %530, %527
  %537 = call float @dx.op.binary.f32(i32 35, float %536, float 0x3810000000000000), !dx.precise !23
  %538 = fdiv float %530, %537
  %539 = fmul float %533, %538
  %540 = fmul float %534, %538
  %541 = fmul float %535, %538
  br label %542
; <label>:542
  %543 = phi float [ %519, %333 ], [ %539, %532 ], [ 0.000000e+00, %529 ]
  %544 = phi float [ %522, %333 ], [ %540, %532 ], [ 0.000000e+00, %529 ]
  %545 = phi float [ %525, %333 ], [ %541, %532 ], [ 0.000000e+00, %529 ]
  %546 = fcmp oeq float %543, 0.000000e+00
  %547 = fcmp oeq float %544, 0.000000e+00
  %548 = fcmp oeq float %545, 0.000000e+00
  %549 = and i1 %546, %547
  %550 = and i1 %549, %548
  br i1 %550, label %1867, label %551
; <label>:551
  %552 = fcmp ogt float %543, 0.000000e+00
  %553 = fcmp ogt float %544, 0.000000e+00
  %554 = fcmp ogt float %545, 0.000000e+00
  %555 = select i1 %552, float %543, float 1.000000e+00
  %556 = select i1 %553, float %544, float 1.000000e+00
  %557 = select i1 %554, float %545, float 1.000000e+00
  %558 = call float @dx.op.unary.f32(i32 23, float %555), !dx.precise !23
  %559 = call float @dx.op.unary.f32(i32 23, float %556), !dx.precise !23
  %560 = call float @dx.op.unary.f32(i32 23, float %557), !dx.precise !23
  %561 = fmul float %270, %558
  %562 = fmul float %270, %559
  %563 = fmul float %270, %560
  br i1 %338, label %564, label %570
; <label>:564
  %565 = fcmp ogt float %558, 0.000000e+00
  %566 = fcmp ogt float %559, 0.000000e+00
  %567 = fcmp ogt float %560, 0.000000e+00
  %568 = or i1 %565, %566
  %569 = or i1 %568, %567
  br i1 %569, label %578, label %570
; <label>:570
  %571 = fcmp une float %326, 0.000000e+00
  br i1 %571, label %572, label %735
; <label>:572
  %573 = fcmp olt float %558, 0.000000e+00
  %574 = fcmp olt float %559, 0.000000e+00
  %575 = fcmp olt float %560, 0.000000e+00
  %576 = or i1 %573, %574
  %577 = or i1 %576, %575
  br i1 %577, label %578, label %735, !dx.controlflow.hints !25
; <label>:578
  %579 = call float @dx.op.unary.f32(i32 6, float %558), !dx.precise !23
  %580 = call float @dx.op.unary.f32(i32 6, float %559), !dx.precise !23
  %581 = call float @dx.op.unary.f32(i32 6, float %560), !dx.precise !23
  %582 = fcmp ogt float %579, 0.000000e+00
  %583 = fcmp ogt float %580, 0.000000e+00
  %584 = fcmp ogt float %581, 0.000000e+00
  %585 = select i1 %582, float %579, float 1.000000e+00
  %586 = select i1 %583, float %580, float 1.000000e+00
  %587 = select i1 %584, float %581, float 1.000000e+00
  %588 = fmul float %585, 0x3FE1455720000000
  %589 = fmul float %586, 0x3FE1455720000000
  %590 = fmul float %587, 0x3FE1455720000000
  %591 = call float @dx.op.unary.f32(i32 23, float %588), !dx.precise !23
  %592 = call float @dx.op.unary.f32(i32 23, float %589), !dx.precise !23
  %593 = call float @dx.op.unary.f32(i32 23, float %590), !dx.precise !23
  %594 = fmul float %591, 0x3FE8212280000000
  %595 = fmul float %592, 0x3FE8212280000000
  %596 = fmul float %593, 0x3FE8212280000000
  %597 = fadd float %594, 0x3FCD6A6760000000
  %598 = fadd float %595, 0x3FCD6A6760000000
  %599 = fadd float %596, 0x3FCD6A6760000000
  %600 = call float @dx.op.binary.f32(i32 35, float %597, float -8.500000e+00), !dx.precise !23
  %601 = call float @dx.op.binary.f32(i32 35, float %598, float -8.500000e+00), !dx.precise !23
  %602 = call float @dx.op.binary.f32(i32 35, float %599, float -8.500000e+00), !dx.precise !23
  %603 = call float @dx.op.binary.f32(i32 36, float %600, float 8.500000e+00), !dx.precise !23
  %604 = call float @dx.op.binary.f32(i32 36, float %601, float 8.500000e+00), !dx.precise !23
  %605 = call float @dx.op.binary.f32(i32 36, float %602, float 8.500000e+00), !dx.precise !23
  %606 = fmul float %603, %603
  %607 = fmul float %604, %604
  %608 = fmul float %605, %605
  %609 = fmul float %606, 0x3FA2B0B100000000
  %610 = fmul float %607, 0x3FA2B0B100000000
  %611 = fmul float %608, 0x3FA2B0B100000000
  %612 = fadd float %609, 0x3FD97C9BC0000000
  %613 = fadd float %610, 0x3FD97C9BC0000000
  %614 = fadd float %611, 0x3FD97C9BC0000000
  %615 = fmul float %606, %612
  %616 = fmul float %607, %613
  %617 = fmul float %608, %614
  %618 = fadd float %615, 0x3FF20DE0A0000000
  %619 = fadd float %616, 0x3FF20DE0A0000000
  %620 = fadd float %617, 0x3FF20DE0A0000000
  %621 = fmul float %603, %618
  %622 = fmul float %604, %619
  %623 = fmul float %605, %620
  %624 = fmul float %606, 0x3F8158C5A0000000
  %625 = fmul float %607, 0x3F8158C5A0000000
  %626 = fmul float %608, 0x3F8158C5A0000000
  %627 = fadd float %624, 0x3FD0C36120000000
  %628 = fadd float %625, 0x3FD0C36120000000
  %629 = fadd float %626, 0x3FD0C36120000000
  %630 = fmul float %606, %627
  %631 = fmul float %607, %628
  %632 = fmul float %608, %629
  %633 = fadd float %630, 1.000000e+00
  %634 = fadd float %631, 1.000000e+00
  %635 = fadd float %632, 1.000000e+00
  %636 = fdiv float %621, %633
  %637 = fdiv float %622, %634
  %638 = fdiv float %623, %635
  %639 = fmul float %636, -2.000000e+00
  %640 = fmul float %637, -2.000000e+00
  %641 = fmul float %638, -2.000000e+00
  %642 = fmul float %639, 0x3FF7154760000000
  %643 = fmul float %640, 0x3FF7154760000000
  %644 = fmul float %641, 0x3FF7154760000000
  %645 = call float @dx.op.unary.f32(i32 21, float %642), !dx.precise !23
  %646 = call float @dx.op.unary.f32(i32 21, float %643), !dx.precise !23
  %647 = call float @dx.op.unary.f32(i32 21, float %644), !dx.precise !23
  %648 = fadd float %645, 1.000000e+00
  %649 = fadd float %646, 1.000000e+00
  %650 = fadd float %647, 1.000000e+00
  %651 = fdiv float 1.000000e+00, %648
  %652 = fdiv float 1.000000e+00, %649
  %653 = fdiv float 1.000000e+00, %650
  %654 = fmul float %585, %651
  %655 = fmul float %586, %652
  %656 = fmul float %587, %653
  %657 = fadd float %594, 0xBFCD6A6760000000
  %658 = fadd float %595, 0xBFCD6A6760000000
  %659 = fadd float %596, 0xBFCD6A6760000000
  %660 = call float @dx.op.binary.f32(i32 35, float %657, float -8.500000e+00), !dx.precise !23
  %661 = call float @dx.op.binary.f32(i32 35, float %658, float -8.500000e+00), !dx.precise !23
  %662 = call float @dx.op.binary.f32(i32 35, float %659, float -8.500000e+00), !dx.precise !23
  %663 = call float @dx.op.binary.f32(i32 36, float %660, float 8.500000e+00), !dx.precise !23
  %664 = call float @dx.op.binary.f32(i32 36, float %661, float 8.500000e+00), !dx.precise !23
  %665 = call float @dx.op.binary.f32(i32 36, float %662, float 8.500000e+00), !dx.precise !23
  %666 = fmul float %663, %663
  %667 = fmul float %664, %664
  %668 = fmul float %665, %665
  %669 = fmul float %666, 0x3FA2B0B100000000
  %670 = fmul float %667, 0x3FA2B0B100000000
  %671 = fmul float %668, 0x3FA2B0B100000000
  %672 = fadd float %669, 0x3FD97C9BC0000000
  %673 = fadd float %670, 0x3FD97C9BC0000000
  %674 = fadd float %671, 0x3FD97C9BC0000000
  %675 = fmul float %666, %672
  %676 = fmul float %667, %673
  %677 = fmul float %668, %674
  %678 = fadd float %675, 0x3FF20DE0A0000000
  %679 = fadd float %676, 0x3FF20DE0A0000000
  %680 = fadd float %677, 0x3FF20DE0A0000000
  %681 = fmul float %663, %678
  %682 = fmul float %664, %679
  %683 = fmul float %665, %680
  %684 = fmul float %666, 0x3F8158C5A0000000
  %685 = fmul float %667, 0x3F8158C5A0000000
  %686 = fmul float %668, 0x3F8158C5A0000000
  %687 = fadd float %684, 0x3FD0C36120000000
  %688 = fadd float %685, 0x3FD0C36120000000
  %689 = fadd float %686, 0x3FD0C36120000000
  %690 = fmul float %666, %687
  %691 = fmul float %667, %688
  %692 = fmul float %668, %689
  %693 = fadd float %690, 1.000000e+00
  %694 = fadd float %691, 1.000000e+00
  %695 = fadd float %692, 1.000000e+00
  %696 = fdiv float %681, %693
  %697 = fdiv float %682, %694
  %698 = fdiv float %683, %695
  %699 = fmul float %696, -2.000000e+00
  %700 = fmul float %697, -2.000000e+00
  %701 = fmul float %698, -2.000000e+00
  %702 = fmul float %699, 0x3FF7154760000000
  %703 = fmul float %700, 0x3FF7154760000000
  %704 = fmul float %701, 0x3FF7154760000000
  %705 = call float @dx.op.unary.f32(i32 21, float %702), !dx.precise !23
  %706 = call float @dx.op.unary.f32(i32 21, float %703), !dx.precise !23
  %707 = call float @dx.op.unary.f32(i32 21, float %704), !dx.precise !23
  %708 = fadd float %705, 1.000000e+00
  %709 = fadd float %706, 1.000000e+00
  %710 = fadd float %707, 1.000000e+00
  %711 = fdiv float 1.000000e+00, %708
  %712 = fdiv float 1.000000e+00, %709
  %713 = fdiv float 1.000000e+00, %710
  %714 = fmul float %711, 0x3FFDA532E0000000
  %715 = fmul float %712, 0x3FFDA532E0000000
  %716 = fmul float %713, 0x3FFDA532E0000000
  %717 = fsub float %654, %714
  %718 = fsub float %655, %715
  %719 = fsub float %656, %716
  %720 = select i1 %582, float %717, float 0.000000e+00
  %721 = select i1 %583, float %718, float 0.000000e+00
  %722 = select i1 %584, float %719, float 0.000000e+00
  %723 = fcmp oge float %558, 0.000000e+00
  %724 = fcmp oge float %559, 0.000000e+00
  %725 = fcmp oge float %560, 0.000000e+00
  %726 = select i1 %723, float %324, float %326
  %727 = select i1 %724, float %324, float %326
  %728 = select i1 %725, float %324, float %326
  %729 = fmul float %726, %720
  %730 = fmul float %727, %721
  %731 = fmul float %728, %722
  %732 = fadd float %561, %729
  %733 = fadd float %562, %730
  %734 = fadd float %563, %731
  br label %735
; <label>:735
  %736 = phi float [ %732, %578 ], [ %561, %572 ], [ %561, %570 ]
  %737 = phi float [ %733, %578 ], [ %562, %572 ], [ %562, %570 ]
  %738 = phi float [ %734, %578 ], [ %563, %572 ], [ %563, %570 ]
  br i1 %327, label %739, label %893
; <label>:739
  %740 = fcmp olt float %558, 0.000000e+00
  %741 = fcmp olt float %559, 0.000000e+00
  %742 = fcmp olt float %560, 0.000000e+00
  %743 = or i1 %740, %741
  %744 = or i1 %743, %742
  br i1 %744, label %745, label %893, !dx.controlflow.hints !26
; <label>:745
  %746 = fsub float -0.000000e+00, %558
  %747 = fsub float -0.000000e+00, %559
  %748 = fsub float -0.000000e+00, %560
  %749 = fcmp olt float %558, -0.000000e+00
  %750 = fcmp olt float %559, -0.000000e+00
  %751 = fcmp olt float %560, -0.000000e+00
  %752 = select i1 %749, float %746, float 1.000000e+00
  %753 = select i1 %750, float %747, float 1.000000e+00
  %754 = select i1 %751, float %748, float 1.000000e+00
  %755 = fmul float %335, %752
  %756 = fmul float %335, %753
  %757 = fmul float %335, %754
  %758 = call float @dx.op.unary.f32(i32 23, float %755), !dx.precise !23
  %759 = call float @dx.op.unary.f32(i32 23, float %756), !dx.precise !23
  %760 = call float @dx.op.unary.f32(i32 23, float %757), !dx.precise !23
  %761 = fmul float %758, 0x3FE8212280000000
  %762 = fmul float %759, 0x3FE8212280000000
  %763 = fmul float %760, 0x3FE8212280000000
  %764 = fadd float %761, 0x3FCD6A6760000000
  %765 = fadd float %762, 0x3FCD6A6760000000
  %766 = fadd float %763, 0x3FCD6A6760000000
  %767 = call float @dx.op.binary.f32(i32 35, float %764, float -8.500000e+00), !dx.precise !23
  %768 = call float @dx.op.binary.f32(i32 35, float %765, float -8.500000e+00), !dx.precise !23
  %769 = call float @dx.op.binary.f32(i32 35, float %766, float -8.500000e+00), !dx.precise !23
  %770 = call float @dx.op.binary.f32(i32 36, float %767, float 8.500000e+00), !dx.precise !23
  %771 = call float @dx.op.binary.f32(i32 36, float %768, float 8.500000e+00), !dx.precise !23
  %772 = call float @dx.op.binary.f32(i32 36, float %769, float 8.500000e+00), !dx.precise !23
  %773 = fmul float %770, %770
  %774 = fmul float %771, %771
  %775 = fmul float %772, %772
  %776 = fmul float %773, 0x3FA2B0B100000000
  %777 = fmul float %774, 0x3FA2B0B100000000
  %778 = fmul float %775, 0x3FA2B0B100000000
  %779 = fadd float %776, 0x3FD97C9BC0000000
  %780 = fadd float %777, 0x3FD97C9BC0000000
  %781 = fadd float %778, 0x3FD97C9BC0000000
  %782 = fmul float %773, %779
  %783 = fmul float %774, %780
  %784 = fmul float %775, %781
  %785 = fadd float %782, 0x3FF20DE0A0000000
  %786 = fadd float %783, 0x3FF20DE0A0000000
  %787 = fadd float %784, 0x3FF20DE0A0000000
  %788 = fmul float %770, %785
  %789 = fmul float %771, %786
  %790 = fmul float %772, %787
  %791 = fmul float %773, 0x3F8158C5A0000000
  %792 = fmul float %774, 0x3F8158C5A0000000
  %793 = fmul float %775, 0x3F8158C5A0000000
  %794 = fadd float %791, 0x3FD0C36120000000
  %795 = fadd float %792, 0x3FD0C36120000000
  %796 = fadd float %793, 0x3FD0C36120000000
  %797 = fmul float %773, %794
  %798 = fmul float %774, %795
  %799 = fmul float %775, %796
  %800 = fadd float %797, 1.000000e+00
  %801 = fadd float %798, 1.000000e+00
  %802 = fadd float %799, 1.000000e+00
  %803 = fdiv float %788, %800
  %804 = fdiv float %789, %801
  %805 = fdiv float %790, %802
  %806 = fmul float %803, -2.000000e+00
  %807 = fmul float %804, -2.000000e+00
  %808 = fmul float %805, -2.000000e+00
  %809 = fmul float %806, 0x3FF7154760000000
  %810 = fmul float %807, 0x3FF7154760000000
  %811 = fmul float %808, 0x3FF7154760000000
  %812 = call float @dx.op.unary.f32(i32 21, float %809), !dx.precise !23
  %813 = call float @dx.op.unary.f32(i32 21, float %810), !dx.precise !23
  %814 = call float @dx.op.unary.f32(i32 21, float %811), !dx.precise !23
  %815 = fadd float %812, 1.000000e+00
  %816 = fadd float %813, 1.000000e+00
  %817 = fadd float %814, 1.000000e+00
  %818 = fdiv float 1.000000e+00, %815
  %819 = fdiv float 1.000000e+00, %816
  %820 = fdiv float 1.000000e+00, %817
  %821 = fmul float %752, %818
  %822 = fmul float %753, %819
  %823 = fmul float %754, %820
  %824 = fadd float %761, 0xBFCD6A6760000000
  %825 = fadd float %762, 0xBFCD6A6760000000
  %826 = fadd float %763, 0xBFCD6A6760000000
  %827 = call float @dx.op.binary.f32(i32 35, float %824, float -8.500000e+00), !dx.precise !23
  %828 = call float @dx.op.binary.f32(i32 35, float %825, float -8.500000e+00), !dx.precise !23
  %829 = call float @dx.op.binary.f32(i32 35, float %826, float -8.500000e+00), !dx.precise !23
  %830 = call float @dx.op.binary.f32(i32 36, float %827, float 8.500000e+00), !dx.precise !23
  %831 = call float @dx.op.binary.f32(i32 36, float %828, float 8.500000e+00), !dx.precise !23
  %832 = call float @dx.op.binary.f32(i32 36, float %829, float 8.500000e+00), !dx.precise !23
  %833 = fmul float %830, %830
  %834 = fmul float %831, %831
  %835 = fmul float %832, %832
  %836 = fmul float %833, 0x3FA2B0B100000000
  %837 = fmul float %834, 0x3FA2B0B100000000
  %838 = fmul float %835, 0x3FA2B0B100000000
  %839 = fadd float %836, 0x3FD97C9BC0000000
  %840 = fadd float %837, 0x3FD97C9BC0000000
  %841 = fadd float %838, 0x3FD97C9BC0000000
  %842 = fmul float %833, %839
  %843 = fmul float %834, %840
  %844 = fmul float %835, %841
  %845 = fadd float %842, 0x3FF20DE0A0000000
  %846 = fadd float %843, 0x3FF20DE0A0000000
  %847 = fadd float %844, 0x3FF20DE0A0000000
  %848 = fmul float %830, %845
  %849 = fmul float %831, %846
  %850 = fmul float %832, %847
  %851 = fmul float %833, 0x3F8158C5A0000000
  %852 = fmul float %834, 0x3F8158C5A0000000
  %853 = fmul float %835, 0x3F8158C5A0000000
  %854 = fadd float %851, 0x3FD0C36120000000
  %855 = fadd float %852, 0x3FD0C36120000000
  %856 = fadd float %853, 0x3FD0C36120000000
  %857 = fmul float %833, %854
  %858 = fmul float %834, %855
  %859 = fmul float %835, %856
  %860 = fadd float %857, 1.000000e+00
  %861 = fadd float %858, 1.000000e+00
  %862 = fadd float %859, 1.000000e+00
  %863 = fdiv float %848, %860
  %864 = fdiv float %849, %861
  %865 = fdiv float %850, %862
  %866 = fmul float %863, -2.000000e+00
  %867 = fmul float %864, -2.000000e+00
  %868 = fmul float %865, -2.000000e+00
  %869 = fmul float %866, 0x3FF7154760000000
  %870 = fmul float %867, 0x3FF7154760000000
  %871 = fmul float %868, 0x3FF7154760000000
  %872 = call float @dx.op.unary.f32(i32 21, float %869), !dx.precise !23
  %873 = call float @dx.op.unary.f32(i32 21, float %870), !dx.precise !23
  %874 = call float @dx.op.unary.f32(i32 21, float %871), !dx.precise !23
  %875 = fadd float %872, 1.000000e+00
  %876 = fadd float %873, 1.000000e+00
  %877 = fadd float %874, 1.000000e+00
  %878 = fdiv float 1.000000e+00, %875
  %879 = fdiv float 1.000000e+00, %876
  %880 = fdiv float 1.000000e+00, %877
  %881 = fmul float %334, %878
  %882 = fmul float %334, %879
  %883 = fmul float %334, %880
  %884 = fsub float %821, %881
  %885 = fsub float %822, %882
  %886 = fsub float %823, %883
  %887 = select i1 %749, float %884, float 0.000000e+00
  %888 = select i1 %750, float %885, float 0.000000e+00
  %889 = select i1 %751, float %886, float 0.000000e+00
  %890 = fsub float %736, %887
  %891 = fsub float %737, %888
  %892 = fsub float %738, %889
  br label %893
; <label>:893
  %894 = phi float [ %890, %745 ], [ %736, %739 ], [ %736, %735 ]
  %895 = phi float [ %891, %745 ], [ %737, %739 ], [ %737, %735 ]
  %896 = phi float [ %892, %745 ], [ %738, %739 ], [ %738, %735 ]
  %897 = and i1 %552, %553
  %898 = and i1 %897, %554
  br i1 %898, label %899, label %908
; <label>:899
  %900 = fcmp oge float %894, %341
  %901 = fcmp oge float %895, %341
  %902 = fcmp oge float %896, %341
  %903 = and i1 %900, %901
  %904 = and i1 %903, %902
  br i1 %904, label %905, label %908
; <label>:905
  %906 = fmul float %266, 0x3FEE6A22A0000000
  %907 = fmul float %266, 0x3FF16CC7C0000000
  br label %1867
; <label>:908
  %909 = call float @dx.op.binary.f32(i32 36, float %894, float %341), !dx.precise !23
  %910 = call float @dx.op.binary.f32(i32 36, float %895, float %341), !dx.precise !23
  %911 = call float @dx.op.binary.f32(i32 36, float %896, float %341), !dx.precise !23
  %912 = call float @dx.op.unary.f32(i32 21, float %909), !dx.precise !23
  %913 = call float @dx.op.unary.f32(i32 21, float %910), !dx.precise !23
  %914 = call float @dx.op.unary.f32(i32 21, float %911), !dx.precise !23
  %915 = fcmp ogt float %894, 0.000000e+00
  %916 = fcmp ogt float %895, 0.000000e+00
  %917 = fcmp ogt float %896, 0.000000e+00
  %918 = or i1 %915, %916
  %919 = or i1 %918, %917
  br i1 %919, label %920, label %1107, !dx.controlflow.hints !27
; <label>:920
  %921 = fadd float %912, -1.000000e+00
  %922 = fadd float %913, -1.000000e+00
  %923 = fadd float %914, -1.000000e+00
  %924 = call float @dx.op.binary.f32(i32 35, float %921, float 0.000000e+00), !dx.precise !23
  %925 = call float @dx.op.binary.f32(i32 35, float %922, float 0.000000e+00), !dx.precise !23
  %926 = call float @dx.op.binary.f32(i32 35, float %923, float 0.000000e+00), !dx.precise !23
  %927 = fcmp ogt float %924, 0.000000e+00
  %928 = fcmp ogt float %925, 0.000000e+00
  %929 = fcmp ogt float %926, 0.000000e+00
  %930 = select i1 %927, float %924, float 1.000000e+00
  %931 = select i1 %928, float %925, float 1.000000e+00
  %932 = select i1 %929, float %926, float 1.000000e+00
  %933 = fmul float %346, %930
  %934 = fmul float %346, %931
  %935 = fmul float %346, %932
  %936 = call float @dx.op.unary.f32(i32 23, float %933), !dx.precise !23
  %937 = call float @dx.op.unary.f32(i32 23, float %934), !dx.precise !23
  %938 = call float @dx.op.unary.f32(i32 23, float %935), !dx.precise !23
  %939 = fmul float %936, 0x3FD73C5A00000000
  %940 = fmul float %937, 0x3FD73C5A00000000
  %941 = fmul float %938, 0x3FD73C5A00000000
  %942 = fadd float %939, 0x3FDE8C0900000000
  %943 = fadd float %940, 0x3FDE8C0900000000
  %944 = fadd float %941, 0x3FDE8C0900000000
  %945 = fsub float -0.000000e+00, %942
  %946 = fsub float -0.000000e+00, %943
  %947 = fsub float -0.000000e+00, %944
  %948 = call float @dx.op.binary.f32(i32 35, float %945, float -8.500000e+00), !dx.precise !23
  %949 = call float @dx.op.binary.f32(i32 35, float %946, float -8.500000e+00), !dx.precise !23
  %950 = call float @dx.op.binary.f32(i32 35, float %947, float -8.500000e+00), !dx.precise !23
  %951 = call float @dx.op.binary.f32(i32 36, float %948, float 8.500000e+00), !dx.precise !23
  %952 = call float @dx.op.binary.f32(i32 36, float %949, float 8.500000e+00), !dx.precise !23
  %953 = call float @dx.op.binary.f32(i32 36, float %950, float 8.500000e+00), !dx.precise !23
  %954 = fmul float %951, %951
  %955 = fmul float %952, %952
  %956 = fmul float %953, %953
  %957 = fmul float %954, 0x3FA2B0B100000000
  %958 = fmul float %955, 0x3FA2B0B100000000
  %959 = fmul float %956, 0x3FA2B0B100000000
  %960 = fadd float %957, 0x3FD97C9BC0000000
  %961 = fadd float %958, 0x3FD97C9BC0000000
  %962 = fadd float %959, 0x3FD97C9BC0000000
  %963 = fmul float %954, %960
  %964 = fmul float %955, %961
  %965 = fmul float %956, %962
  %966 = fadd float %963, 0x3FF20DE0A0000000
  %967 = fadd float %964, 0x3FF20DE0A0000000
  %968 = fadd float %965, 0x3FF20DE0A0000000
  %969 = fmul float %951, %966
  %970 = fmul float %952, %967
  %971 = fmul float %953, %968
  %972 = fmul float %954, 0x3F8158C5A0000000
  %973 = fmul float %955, 0x3F8158C5A0000000
  %974 = fmul float %956, 0x3F8158C5A0000000
  %975 = fadd float %972, 0x3FD0C36120000000
  %976 = fadd float %973, 0x3FD0C36120000000
  %977 = fadd float %974, 0x3FD0C36120000000
  %978 = fmul float %954, %975
  %979 = fmul float %955, %976
  %980 = fmul float %956, %977
  %981 = fadd float %978, 1.000000e+00
  %982 = fadd float %979, 1.000000e+00
  %983 = fadd float %980, 1.000000e+00
  %984 = fdiv float %969, %981
  %985 = fdiv float %970, %982
  %986 = fdiv float %971, %983
  %987 = fmul float %984, -2.000000e+00
  %988 = fmul float %985, -2.000000e+00
  %989 = fmul float %986, -2.000000e+00
  %990 = fmul float %987, 0x3FF7154760000000
  %991 = fmul float %988, 0x3FF7154760000000
  %992 = fmul float %989, 0x3FF7154760000000
  %993 = call float @dx.op.unary.f32(i32 21, float %990), !dx.precise !23
  %994 = call float @dx.op.unary.f32(i32 21, float %991), !dx.precise !23
  %995 = call float @dx.op.unary.f32(i32 21, float %992), !dx.precise !23
  %996 = fadd float %993, 1.000000e+00
  %997 = fadd float %994, 1.000000e+00
  %998 = fadd float %995, 1.000000e+00
  %999 = fdiv float 1.000000e+00, %996
  %1000 = fdiv float 1.000000e+00, %997
  %1001 = fdiv float 1.000000e+00, %998
  %1002 = select i1 %927, float %999, float 1.000000e+00
  %1003 = select i1 %928, float %1000, float 1.000000e+00
  %1004 = select i1 %929, float %1001, float 1.000000e+00
  %1005 = fadd float %939, 0xBFDE8C0900000000
  %1006 = fadd float %940, 0xBFDE8C0900000000
  %1007 = fadd float %941, 0xBFDE8C0900000000
  %1008 = call float @dx.op.binary.f32(i32 35, float %1005, float -8.500000e+00), !dx.precise !23
  %1009 = call float @dx.op.binary.f32(i32 35, float %1006, float -8.500000e+00), !dx.precise !23
  %1010 = call float @dx.op.binary.f32(i32 35, float %1007, float -8.500000e+00), !dx.precise !23
  %1011 = call float @dx.op.binary.f32(i32 36, float %1008, float 8.500000e+00), !dx.precise !23
  %1012 = call float @dx.op.binary.f32(i32 36, float %1009, float 8.500000e+00), !dx.precise !23
  %1013 = call float @dx.op.binary.f32(i32 36, float %1010, float 8.500000e+00), !dx.precise !23
  %1014 = fmul float %1011, %1011
  %1015 = fmul float %1012, %1012
  %1016 = fmul float %1013, %1013
  %1017 = fmul float %1014, 0x3FA2B0B100000000
  %1018 = fmul float %1015, 0x3FA2B0B100000000
  %1019 = fmul float %1016, 0x3FA2B0B100000000
  %1020 = fadd float %1017, 0x3FD97C9BC0000000
  %1021 = fadd float %1018, 0x3FD97C9BC0000000
  %1022 = fadd float %1019, 0x3FD97C9BC0000000
  %1023 = fmul float %1014, %1020
  %1024 = fmul float %1015, %1021
  %1025 = fmul float %1016, %1022
  %1026 = fadd float %1023, 0x3FF20DE0A0000000
  %1027 = fadd float %1024, 0x3FF20DE0A0000000
  %1028 = fadd float %1025, 0x3FF20DE0A0000000
  %1029 = fmul float %1011, %1026
  %1030 = fmul float %1012, %1027
  %1031 = fmul float %1013, %1028
  %1032 = fmul float %1014, 0x3F8158C5A0000000
  %1033 = fmul float %1015, 0x3F8158C5A0000000
  %1034 = fmul float %1016, 0x3F8158C5A0000000
  %1035 = fadd float %1032, 0x3FD0C36120000000
  %1036 = fadd float %1033, 0x3FD0C36120000000
  %1037 = fadd float %1034, 0x3FD0C36120000000
  %1038 = fmul float %1014, %1035
  %1039 = fmul float %1015, %1036
  %1040 = fmul float %1016, %1037
  %1041 = fadd float %1038, 1.000000e+00
  %1042 = fadd float %1039, 1.000000e+00
  %1043 = fadd float %1040, 1.000000e+00
  %1044 = fdiv float %1029, %1041
  %1045 = fdiv float %1030, %1042
  %1046 = fdiv float %1031, %1043
  %1047 = fmul float %1044, -2.000000e+00
  %1048 = fmul float %1045, -2.000000e+00
  %1049 = fmul float %1046, -2.000000e+00
  %1050 = fmul float %1047, 0x3FF7154760000000
  %1051 = fmul float %1048, 0x3FF7154760000000
  %1052 = fmul float %1049, 0x3FF7154760000000
  %1053 = call float @dx.op.unary.f32(i32 21, float %1050), !dx.precise !23
  %1054 = call float @dx.op.unary.f32(i32 21, float %1051), !dx.precise !23
  %1055 = call float @dx.op.unary.f32(i32 21, float %1052), !dx.precise !23
  %1056 = fadd float %1053, 1.000000e+00
  %1057 = fadd float %1054, 1.000000e+00
  %1058 = fadd float %1055, 1.000000e+00
  %1059 = fdiv float 1.000000e+00, %1056
  %1060 = fdiv float 1.000000e+00, %1057
  %1061 = fdiv float 1.000000e+00, %1058
  %1062 = select i1 %927, float %1059, float 0.000000e+00
  %1063 = select i1 %928, float %1060, float 0.000000e+00
  %1064 = select i1 %929, float %1061, float 0.000000e+00
  %1065 = fmul float %438, %924
  %1066 = fmul float %438, %925
  %1067 = fmul float %438, %926
  %1068 = fadd float %1065, 1.000000e+00
  %1069 = fadd float %1066, 1.000000e+00
  %1070 = fadd float %1067, 1.000000e+00
  %1071 = fmul float %924, %1002
  %1072 = fmul float %925, %1003
  %1073 = fmul float %926, %1004
  %1074 = fmul float %345, %1062
  %1075 = fmul float %345, %1063
  %1076 = fmul float %345, %1064
  %1077 = fadd float %1071, %1074
  %1078 = fadd float %1072, %1075
  %1079 = fadd float %1073, %1076
  %1080 = fmul float %431, %1077
  %1081 = fmul float %431, %1078
  %1082 = fmul float %431, %1079
  %1083 = fadd float %1068, %1080
  %1084 = fadd float %1069, %1081
  %1085 = fadd float %1070, %1082
  %1086 = fcmp oge float %894, %341
  %1087 = fcmp oge float %895, %341
  %1088 = fcmp oge float %896, %341
  %1089 = select i1 %1086, float %336, float %1083
  %1090 = select i1 %1087, float %336, float %1084
  %1091 = select i1 %1088, float %336, float %1085
  %1092 = select i1 %915, float %1089, float %912
  %1093 = select i1 %916, float %1090, float %913
  %1094 = select i1 %917, float %1091, float %914
  %1095 = fsub float 1.000000e+00, %1002
  %1096 = fsub float 1.000000e+00, %1003
  %1097 = fsub float 1.000000e+00, %1004
  %1098 = fmul float %431, %1095
  %1099 = fmul float %431, %1096
  %1100 = fmul float %431, %1097
  %1101 = call float @dx.op.unary.f32(i32 7, float %1098), !dx.precise !23
  %1102 = call float @dx.op.unary.f32(i32 7, float %1099), !dx.precise !23
  %1103 = call float @dx.op.unary.f32(i32 7, float %1100), !dx.precise !23
  %1104 = select i1 %915, float %1101, float 0.000000e+00
  %1105 = select i1 %916, float %1102, float 0.000000e+00
  %1106 = select i1 %917, float %1103, float 0.000000e+00
  br label %1107
; <label>:1107
  %1108 = phi float [ %1092, %920 ], [ %912, %908 ]
  %1109 = phi float [ %1093, %920 ], [ %913, %908 ]
  %1110 = phi float [ %1094, %920 ], [ %914, %908 ]
  %1111 = phi float [ %1104, %920 ], [ 0.000000e+00, %908 ]
  %1112 = phi float [ %1105, %920 ], [ 0.000000e+00, %908 ]
  %1113 = phi float [ %1106, %920 ], [ 0.000000e+00, %908 ]
  %1114 = select i1 %552, float %1108, float 0.000000e+00
  %1115 = select i1 %553, float %1109, float 0.000000e+00
  %1116 = select i1 %554, float %1110, float 0.000000e+00
  %1117 = call float @dx.op.dot3.f32(i32 55, float 0x3FDC457920000000, float 0x3FE17FFCE0000000, float 0x3F875198A0000000, float %1114, float %1115, float %1116), !dx.precise !23
  %1118 = fcmp ugt float %1117, 0.000000e+00
  br i1 %1118, label %1119, label %1867
; <label>:1119
  %1120 = fmul float %323, %1117
  %1121 = fcmp ult float %1120, 1.000000e+00
  br i1 %1121, label %1125, label %1122
; <label>:1122
  %1123 = fmul float %266, 0x3FEE6A22A0000000
  %1124 = fmul float %266, 0x3FF16CC7C0000000
  br label %1867
; <label>:1125
  %1126 = call float @dx.op.binary.f32(i32 35, float %1117, float 0x3810000000000000), !dx.precise !23
  %1127 = fdiv float 1.000000e+00, %1126
  %1128 = fmul float %1114, %1127
  %1129 = fmul float %1115, %1127
  %1130 = fmul float %1116, %1127
  %1131 = call float @dx.op.binary.f32(i32 35, float %1128, float 0.000000e+00), !dx.precise !23
  %1132 = call float @dx.op.binary.f32(i32 35, float %1129, float 0.000000e+00), !dx.precise !23
  %1133 = call float @dx.op.binary.f32(i32 35, float %1130, float 0.000000e+00), !dx.precise !23
  %1134 = call float @dx.op.unary.f32(i32 23, float %1131), !dx.precise !23
  %1135 = call float @dx.op.unary.f32(i32 23, float %1132), !dx.precise !23
  %1136 = call float @dx.op.unary.f32(i32 23, float %1133), !dx.precise !23
  %1137 = fmul float %1134, 0x3FD5555560000000
  %1138 = fmul float %1135, 0x3FD5555560000000
  %1139 = fmul float %1136, 0x3FD5555560000000
  %1140 = call float @dx.op.unary.f32(i32 21, float %1137), !dx.precise !23
  %1141 = call float @dx.op.unary.f32(i32 21, float %1138), !dx.precise !23
  %1142 = call float @dx.op.unary.f32(i32 21, float %1139), !dx.precise !23
  %1143 = fcmp ogt float %1114, 0.000000e+00
  %1144 = fcmp ogt float %1115, 0.000000e+00
  %1145 = fcmp ogt float %1116, 0.000000e+00
  %1146 = call float @dx.op.dot3.f32(i32 55, float 0x3FDC457920000000, float 0x3FE17FFCE0000000, float 0x3F875198A0000000, float %1111, float %1112, float %1113), !dx.precise !23
  %1147 = fmul float %288, %1146
  %1148 = fsub float 1.000000e+00, %1147
  %1149 = fmul float %285, %1148
  %1150 = fadd float %1140, -1.000000e+00
  %1151 = select i1 %1143, float %1150, float -1.000000e+00
  %1152 = fadd float %1141, -1.000000e+00
  %1153 = select i1 %1144, float %1152, float -1.000000e+00
  %1154 = fadd float %1142, -1.000000e+00
  %1155 = select i1 %1145, float %1154, float -1.000000e+00
  %1156 = fmul float %1151, %1149
  %1157 = fmul float %1153, %1149
  %1158 = fmul float %1155, %1149
  %1159 = call float @dx.op.unary.f32(i32 6, float %1156), !dx.precise !23
  %1160 = call float @dx.op.unary.f32(i32 6, float %1157), !dx.precise !23
  %1161 = call float @dx.op.unary.f32(i32 6, float %1158), !dx.precise !23
  %1162 = call float @dx.op.binary.f32(i32 35, float %1160, float %1161), !dx.precise !23
  %1163 = call float @dx.op.binary.f32(i32 35, float %1159, float %1162), !dx.precise !23
  %1164 = fcmp ugt float %1163, 0x3E7AD7F2A0000000
  br i1 %1164, label %1169, label %1165
; <label>:1165
  %1166 = fmul float %266, %1120
  %1167 = fmul float %1166, 0x3FEE6A22A0000000
  %1168 = fmul float %1166, 0x3FF16CC7C0000000
  br label %1867
; <label>:1169
  %1170 = fsub float 1.000000e+00, %1120
  %1171 = fdiv float %1120, %1170
  %1172 = call float @dx.op.binary.f32(i32 36, float %1157, float %1158), !dx.precise !23
  %1173 = call float @dx.op.binary.f32(i32 36, float %1156, float %1172), !dx.precise !23
  %1174 = fcmp olt float %1173, 0xBEB0C6F7A0000000
  br i1 %1174, label %1175, label %1178
; <label>:1175
  %1176 = fdiv float -1.000000e+00, %1173
  %1177 = call float @dx.op.binary.f32(i32 36, float 1.600000e+01, float %1176), !dx.precise !23
  br label %1178
; <label>:1178
  %1179 = phi float [ %1177, %1175 ], [ 1.600000e+01, %1169 ]
  %1180 = fmul float %1156, %1156
  %1181 = fmul float %1157, %1157
  %1182 = fmul float %1158, %1158
  %1183 = call float @dx.op.dot3.f32(i32 55, float 0x3FDC457920000000, float 0x3FE17FFCE0000000, float 0x3F875198A0000000, float %1156, float %1157, float %1158), !dx.precise !23
  %1184 = fmul float %1183, 3.000000e+00
  %1185 = call float @dx.op.dot3.f32(i32 55, float 0x3FDC457920000000, float 0x3FE17FFCE0000000, float 0x3F875198A0000000, float %1180, float %1181, float %1182), !dx.precise !23
  %1186 = fmul float %1185, 3.000000e+00
  %1187 = fmul float %489, %1156
  %1188 = call float @dx.op.tertiary.f32(i32 46, float %492, float %1157, float %1187), !dx.precise !23
  %1189 = call float @dx.op.tertiary.f32(i32 46, float %495, float %1158, float %1188), !dx.precise !23
  %1190 = fmul float %498, %1156
  %1191 = call float @dx.op.tertiary.f32(i32 46, float %501, float %1157, float %1190), !dx.precise !23
  %1192 = call float @dx.op.tertiary.f32(i32 46, float %504, float %1158, float %1191), !dx.precise !23
  %1193 = fmul float %507, %1156
  %1194 = call float @dx.op.tertiary.f32(i32 46, float %510, float %1157, float %1193), !dx.precise !23
  %1195 = call float @dx.op.tertiary.f32(i32 46, float %513, float %1158, float %1194), !dx.precise !23
  %1196 = fmul float %1189, 3.000000e+00
  %1197 = fmul float %1192, 3.000000e+00
  %1198 = fmul float %1195, 3.000000e+00
  %1199 = fsub float %1196, %1184
  %1200 = fsub float %1197, %1184
  %1201 = fsub float %1198, %1184
  %1202 = fmul float %489, %1180
  %1203 = call float @dx.op.tertiary.f32(i32 46, float %492, float %1181, float %1202), !dx.precise !23
  %1204 = call float @dx.op.tertiary.f32(i32 46, float %495, float %1182, float %1203), !dx.precise !23
  %1205 = fmul float %498, %1180
  %1206 = call float @dx.op.tertiary.f32(i32 46, float %501, float %1181, float %1205), !dx.precise !23
  %1207 = call float @dx.op.tertiary.f32(i32 46, float %504, float %1182, float %1206), !dx.precise !23
  %1208 = fmul float %507, %1180
  %1209 = call float @dx.op.tertiary.f32(i32 46, float %510, float %1181, float %1208), !dx.precise !23
  %1210 = call float @dx.op.tertiary.f32(i32 46, float %513, float %1182, float %1209), !dx.precise !23
  %1211 = fmul float %1204, 3.000000e+00
  %1212 = fmul float %1207, 3.000000e+00
  %1213 = fmul float %1210, 3.000000e+00
  %1214 = fsub float %1211, %1186
  %1215 = fsub float %1212, %1186
  %1216 = fsub float %1213, %1186
  %1217 = fcmp oge float %1199, 0.000000e+00
  %1218 = fcmp oge float %1200, 0.000000e+00
  %1219 = fcmp oge float %1201, 0.000000e+00
  %1220 = select i1 %1217, float %1171, float -1.000000e+00
  %1221 = select i1 %1218, float %1171, float -1.000000e+00
  %1222 = select i1 %1219, float %1171, float -1.000000e+00
  %1223 = fmul float %1220, %1214
  %1224 = fmul float %1221, %1215
  %1225 = fmul float %1222, %1216
  %1226 = fsub float %1223, %1186
  %1227 = fsub float %1224, %1186
  %1228 = fsub float %1225, %1186
  %1229 = fmul float %1199, %1220
  %1230 = fmul float %1200, %1221
  %1231 = fmul float %1201, %1222
  %1232 = fsub float %1229, %1184
  %1233 = fsub float %1230, %1184
  %1234 = fsub float %1231, %1184
  %1235 = fmul float %1232, %1232
  %1236 = fmul float %1233, %1233
  %1237 = fmul float %1234, %1234
  %1238 = fmul float %1226, 4.000000e+00
  %1239 = fmul float %1227, 4.000000e+00
  %1240 = fmul float %1228, 4.000000e+00
  %1241 = fadd float %1235, %1238
  %1242 = fadd float %1236, %1239
  %1243 = fadd float %1237, %1240
  %1244 = call float @dx.op.binary.f32(i32 35, float %1241, float 0.000000e+00), !dx.precise !23
  %1245 = call float @dx.op.binary.f32(i32 35, float %1242, float 0.000000e+00), !dx.precise !23
  %1246 = call float @dx.op.binary.f32(i32 35, float %1243, float 0.000000e+00), !dx.precise !23
  %1247 = call float @dx.op.unary.f32(i32 24, float %1244), !dx.precise !23
  %1248 = call float @dx.op.unary.f32(i32 24, float %1245), !dx.precise !23
  %1249 = call float @dx.op.unary.f32(i32 24, float %1246), !dx.precise !23
  %1250 = fadd float %1232, %1247
  %1251 = fadd float %1233, %1248
  %1252 = fadd float %1234, %1249
  %1253 = fdiv float 2.000000e+00, %1250
  %1254 = fdiv float 2.000000e+00, %1251
  %1255 = fdiv float 2.000000e+00, %1252
  %1256 = fcmp ogt float %1250, 0x3D71979980000000
  %1257 = fcmp ogt float %1251, 0x3D71979980000000
  %1258 = fcmp ogt float %1252, 0x3D71979980000000
  %1259 = select i1 %1256, float %1253, float %1179
  %1260 = select i1 %1257, float %1254, float %1179
  %1261 = select i1 %1258, float %1255, float %1179
  %1262 = call float @dx.op.binary.f32(i32 36, float %1260, float %1261), !dx.precise !23
  %1263 = call float @dx.op.binary.f32(i32 36, float %1259, float %1262), !dx.precise !23
  %1264 = call float @dx.op.binary.f32(i32 35, float %1263, float 0x3EB0C6F7A0000000), !dx.precise !23
  %1265 = call float @dx.op.binary.f32(i32 36, float %1264, float %1179), !dx.precise !23
  %1266 = fcmp olt float %1265, 3.000000e+00
  br i1 %1266, label %1267, label %1513, !dx.controlflow.hints !28
; <label>:1267
  %1268 = fmul float %1156, %1180
  %1269 = fmul float %1157, %1181
  %1270 = fmul float %1158, %1182
  %1271 = call float @dx.op.dot3.f32(i32 55, float 0x3FDC457920000000, float 0x3FE17FFCE0000000, float 0x3F875198A0000000, float %1268, float %1269, float %1270), !dx.precise !23
  %1272 = fmul float %489, %1268
  %1273 = call float @dx.op.tertiary.f32(i32 46, float %492, float %1269, float %1272), !dx.precise !23
  %1274 = call float @dx.op.tertiary.f32(i32 46, float %495, float %1270, float %1273), !dx.precise !23
  %1275 = fmul float %498, %1268
  %1276 = call float @dx.op.tertiary.f32(i32 46, float %501, float %1269, float %1275), !dx.precise !23
  %1277 = call float @dx.op.tertiary.f32(i32 46, float %504, float %1270, float %1276), !dx.precise !23
  %1278 = fmul float %507, %1268
  %1279 = call float @dx.op.tertiary.f32(i32 46, float %510, float %1269, float %1278), !dx.precise !23
  %1280 = call float @dx.op.tertiary.f32(i32 46, float %513, float %1270, float %1279), !dx.precise !23
  %1281 = fsub float %1274, %1271
  %1282 = fsub float %1277, %1271
  %1283 = fsub float %1280, %1271
  br label %1284
; <label>:1284
  %1285 = phi float [ %1265, %1267 ], [ %1451, %1445 ]
  %1286 = phi float [ 0.000000e+00, %1267 ], [ %1447, %1445 ]
  %1287 = phi float [ %1179, %1267 ], [ %1448, %1445 ]
  %1288 = phi i32 [ 0, %1267 ], [ %1449, %1445 ]
  %1289 = phi i32 [ 0, %1267 ], [ %1452, %1445 ]
  %1290 = fmul float %1281, %1285
  %1291 = fmul float %1282, %1285
  %1292 = fmul float %1283, %1285
  %1293 = fadd float %1214, %1290
  %1294 = fadd float %1215, %1291
  %1295 = fadd float %1216, %1292
  %1296 = fmul float %1285, %1293
  %1297 = fmul float %1285, %1294
  %1298 = fmul float %1285, %1295
  %1299 = fadd float %1199, %1296
  %1300 = fadd float %1200, %1297
  %1301 = fadd float %1201, %1298
  %1302 = fmul float %1285, %1299
  %1303 = fmul float %1285, %1300
  %1304 = fmul float %1285, %1301
  %1305 = fmul float %1281, 3.000000e+00
  %1306 = fmul float %1282, 3.000000e+00
  %1307 = fmul float %1283, 3.000000e+00
  %1308 = fmul float %1305, %1285
  %1309 = fmul float %1306, %1285
  %1310 = fmul float %1307, %1285
  %1311 = fmul float %1214, 2.000000e+00
  %1312 = fmul float %1215, 2.000000e+00
  %1313 = fmul float %1216, 2.000000e+00
  %1314 = fadd float %1311, %1308
  %1315 = fadd float %1312, %1309
  %1316 = fadd float %1313, %1310
  %1317 = fmul float %1285, %1314
  %1318 = fmul float %1285, %1315
  %1319 = fmul float %1285, %1316
  %1320 = fadd float %1199, %1317
  %1321 = fadd float %1200, %1318
  %1322 = fadd float %1201, %1319
  %1323 = fmul float %1271, %1285
  %1324 = fadd float %1186, %1323
  %1325 = fmul float %1285, %1324
  %1326 = fadd float %1184, %1325
  %1327 = fmul float %1285, %1326
  %1328 = fadd float %1327, 1.000000e+00
  %1329 = fmul float %1271, 3.000000e+00
  %1330 = fmul float %1329, %1285
  %1331 = fmul float %1186, 2.000000e+00
  %1332 = fadd float %1331, %1330
  %1333 = fmul float %1285, %1332
  %1334 = fadd float %1184, %1333
  %1335 = fdiv float 1.000000e+00, %1328
  %1336 = fcmp oge float %1302, 0.000000e+00
  %1337 = fcmp oge float %1303, 0.000000e+00
  %1338 = fcmp oge float %1304, 0.000000e+00
  %1339 = select i1 %1336, float %1171, float -1.000000e+00
  %1340 = select i1 %1337, float %1171, float -1.000000e+00
  %1341 = select i1 %1338, float %1171, float -1.000000e+00
  %1342 = fmul float %1302, %1339
  %1343 = fmul float %1303, %1340
  %1344 = fmul float %1304, %1341
  %1345 = call float @dx.op.binary.f32(i32 35, float %1342, float 0.000000e+00), !dx.precise !23
  %1346 = call float @dx.op.binary.f32(i32 35, float %1343, float 0.000000e+00), !dx.precise !23
  %1347 = call float @dx.op.binary.f32(i32 35, float %1344, float 0.000000e+00), !dx.precise !23
  %1348 = call float @dx.op.binary.f32(i32 35, float %1346, float %1347), !dx.precise !23
  %1349 = call float @dx.op.binary.f32(i32 35, float %1345, float %1348), !dx.precise !23
  %1350 = call float @dx.op.binary.f32(i32 35, float %1349, float 0x3D71979980000000), !dx.precise !23
  %1351 = fdiv float %1345, %1350
  %1352 = fdiv float %1346, %1350
  %1353 = fdiv float %1347, %1350
  %1354 = fmul float %1351, %1351
  %1355 = fmul float %1352, %1352
  %1356 = fmul float %1353, %1353
  %1357 = fmul float %1354, %1354
  %1358 = fmul float %1355, %1355
  %1359 = fmul float %1356, %1356
  %1360 = fmul float %1357, %1357
  %1361 = fmul float %1358, %1358
  %1362 = fmul float %1359, %1359
  %1363 = fmul float %1360, %1360
  %1364 = fmul float %1361, %1361
  %1365 = fmul float %1362, %1362
  %1366 = call float @dx.op.dot3.f32(i32 55, float %1363, float %1364, float %1365, float %1363, float %1364, float %1365), !dx.precise !23
  %1367 = call float @dx.op.binary.f32(i32 35, float %1366, float 0x3810000000000000), !dx.precise !23
  %1368 = call float @dx.op.unary.f32(i32 23, float %1367), !dx.precise !23
  %1369 = fmul float %1368, 3.125000e-02
  %1370 = call float @dx.op.unary.f32(i32 21, float %1369), !dx.precise !23
  %1371 = fmul float %1335, %1350
  %1372 = fmul float %1371, %1370
  %1373 = fmul float %1334, %1335
  %1374 = fmul float %1302, %1373
  %1375 = fmul float %1303, %1373
  %1376 = fmul float %1304, %1373
  %1377 = fsub float %1320, %1374
  %1378 = fsub float %1321, %1375
  %1379 = fsub float %1322, %1376
  %1380 = fmul float %1339, %1377
  %1381 = fmul float %1340, %1378
  %1382 = fmul float %1341, %1379
  %1383 = fmul float %1360, %1363
  %1384 = fmul float %1361, %1364
  %1385 = fmul float %1362, %1365
  %1386 = fmul float %1354, %1357
  %1387 = fmul float %1355, %1358
  %1388 = fmul float %1356, %1359
  %1389 = fmul float %1351, %1386
  %1390 = fmul float %1352, %1387
  %1391 = fmul float %1353, %1388
  %1392 = fmul float %1389, %1383
  %1393 = fmul float %1390, %1384
  %1394 = fmul float %1391, %1385
  %1395 = call float @dx.op.dot3.f32(i32 55, float %1392, float %1393, float %1394, float %1380, float %1381, float %1382), !dx.precise !23
  %1396 = fmul float %1335, %1370
  %1397 = fdiv float %1396, %1367
  %1398 = fmul float %1395, %1397
  %1399 = fadd float %1372, -1.000000e+00
  %1400 = call float @dx.op.unary.f32(i32 6, float %1399), !dx.precise !23
  %1401 = fcmp ugt float %1400, 0x3EE4F8B580000000
  br i1 %1401, label %1402, label %1454
; <label>:1402
  %1403 = fcmp oge float %1285, %1179
  %1404 = fcmp olt float %1372, 1.000000e+00
  %1405 = and i1 %1403, %1404
  br i1 %1405, label %1454, label %1406
; <label>:1406
  %1407 = call float @dx.op.unary.f32(i32 24, float %1372), !dx.precise !23
  %1408 = fsub float %1372, %1407
  %1409 = fmul float %1408, 2.000000e+00
  %1410 = call float @dx.op.binary.f32(i32 35, float %1398, float 0x3D71979980000000), !dx.precise !23
  %1411 = fdiv float %1409, %1410
  %1412 = fsub float %1285, %1411
  %1413 = fcmp ogt float %1398, 0x3EB0C6F7A0000000
  br i1 %1404, label %1414, label %1436
; <label>:1414
  %1415 = call float @dx.op.binary.f32(i32 35, float %1286, float %1285), !dx.precise !23
  %1416 = icmp eq i32 %1288, 0
  br i1 %1413, label %1417, label %1429
; <label>:1417
  br i1 %1416, label %1425, label %1418
; <label>:1418
  %1419 = fcmp oge float %1412, %1415
  %1420 = fcmp ole float %1412, %1287
  %1421 = and i1 %1420, %1419
  br i1 %1421, label %1445, label %1422
; <label>:1422
  %1423 = fadd float %1287, %1415
  %1424 = fmul float %1423, 5.000000e-01
  br label %1445
; <label>:1425
  %1426 = fmul float %1285, 2.000000e+00
  %1427 = call float @dx.op.binary.f32(i32 36, float %1426, float %1179), !dx.precise !23
  %1428 = call float @dx.op.binary.f32(i32 36, float %1412, float %1427), !dx.precise !23
  br label %1445
; <label>:1429
  br i1 %1416, label %1433, label %1430
; <label>:1430
  %1431 = fadd float %1287, %1415
  %1432 = fmul float %1431, 5.000000e-01
  br label %1445
; <label>:1433
  %1434 = fmul float %1285, 1.500000e+00
  %1435 = call float @dx.op.binary.f32(i32 36, float %1434, float %1179), !dx.precise !23
  br label %1445
; <label>:1436
  %1437 = call float @dx.op.binary.f32(i32 36, float %1287, float %1285), !dx.precise !23
  %1438 = fcmp oge float %1412, %1286
  %1439 = and i1 %1413, %1438
  %1440 = fcmp ole float %1412, %1437
  %1441 = and i1 %1439, %1440
  %1442 = fadd float %1286, %1437
  %1443 = fmul float %1442, 5.000000e-01
  %1444 = select i1 %1441, float %1412, float %1443
  br label %1445
; <label>:1445
  %1446 = phi float [ %1428, %1425 ], [ %1424, %1422 ], [ %1412, %1418 ], [ %1432, %1430 ], [ %1435, %1433 ], [ %1444, %1436 ]
  %1447 = phi float [ %1415, %1425 ], [ %1415, %1422 ], [ %1415, %1418 ], [ %1415, %1430 ], [ %1415, %1433 ], [ %1286, %1436 ]
  %1448 = phi float [ %1287, %1425 ], [ %1287, %1422 ], [ %1287, %1418 ], [ %1287, %1430 ], [ %1287, %1433 ], [ %1437, %1436 ]
  %1449 = phi i32 [ 0, %1425 ], [ %1288, %1422 ], [ %1288, %1418 ], [ %1288, %1430 ], [ 0, %1433 ], [ 1, %1436 ]
  %1450 = call float @dx.op.binary.f32(i32 35, float %1446, float 0x3EB0C6F7A0000000), !dx.precise !23
  %1451 = call float @dx.op.binary.f32(i32 36, float %1450, float %1179), !dx.precise !23
  %1452 = add nuw nsw i32 %1289, 1
  %1453 = icmp slt i32 %1452, 3
  br i1 %1453, label %1284, label %1454, !llvm.loop !29
; <label>:1454
  %1455 = phi float [ %1285, %1402 ], [ %1285, %1284 ], [ %1451, %1445 ]
  %1456 = fcmp ult float %1455, 0x3F947AE140000000
  br i1 %1456, label %1477, label %1457
; <label>:1457
  %1458 = call float @dx.op.binary.f32(i32 35, float %1455, float 1.000000e+00), !dx.precise !23
  %1459 = fdiv float 1.000000e+00, %1458
  %1460 = fmul float %1455, %1459
  %1461 = fmul float %1459, %1459
  %1462 = fmul float %1460, %1460
  %1463 = fmul float %1461, %1461
  %1464 = fmul float %1462, %1462
  %1465 = fmul float %1463, %1463
  %1466 = fmul float %1464, %1464
  %1467 = fmul float %1466, 5.000000e-01
  %1468 = fmul float %1466, %1467
  %1469 = fmul float %1465, %1466
  %1470 = fadd float %1469, %1468
  %1471 = fmul float %1465, %1465
  %1472 = fadd float %1471, %1470
  %1473 = fdiv float %1470, %1472
  %1474 = call float @dx.op.unary.f32(i32 24, float %1473), !dx.precise !23
  %1475 = call float @dx.op.unary.f32(i32 24, float %1474), !dx.precise !23
  %1476 = call float @dx.op.unary.f32(i32 24, float %1475), !dx.precise !23
  br label %1477
; <label>:1477
  %1478 = phi float [ %1476, %1457 ], [ %1455, %1454 ]
  %1479 = fadd float %1478, -1.000000e+00
  %1480 = fadd float %1479, 1.000000e+00
  %1481 = fmul float %1271, %1480
  %1482 = fadd float %1186, %1481
  %1483 = fmul float %1480, %1482
  %1484 = fadd float %1184, %1483
  %1485 = fmul float %1480, %1484
  %1486 = fadd float %1485, 1.000000e+00
  %1487 = fdiv float 1.000000e+00, %1486
  %1488 = fmul float %1281, %1480
  %1489 = fmul float %1282, %1480
  %1490 = fmul float %1283, %1480
  %1491 = fadd float %1214, %1488
  %1492 = fadd float %1215, %1489
  %1493 = fadd float %1216, %1490
  %1494 = fmul float %1480, %1491
  %1495 = fmul float %1480, %1492
  %1496 = fmul float %1480, %1493
  %1497 = fadd float %1199, %1494
  %1498 = fadd float %1200, %1495
  %1499 = fadd float %1201, %1496
  %1500 = fmul float %1480, %1497
  %1501 = fmul float %1480, %1498
  %1502 = fmul float %1480, %1499
  %1503 = fmul float %266, %1120
  %1504 = fmul float %1487, %1500
  %1505 = fmul float %1487, %1501
  %1506 = fmul float %1487, %1502
  %1507 = fadd float %1504, 1.000000e+00
  %1508 = fadd float %1505, 1.000000e+00
  %1509 = fadd float %1506, 1.000000e+00
  %1510 = fmul float %1503, %1507
  %1511 = fmul float %1503, %1508
  %1512 = fmul float %1503, %1509
  br label %1513
; <label>:1513
  %1514 = phi float [ %1510, %1477 ], [ 0.000000e+00, %1178 ]
  %1515 = phi float [ %1511, %1477 ], [ 0.000000e+00, %1178 ]
  %1516 = phi float [ %1512, %1477 ], [ 0.000000e+00, %1178 ]
  %1517 = phi float [ %1480, %1477 ], [ 1.000000e+00, %1178 ]
  %1518 = phi float [ %1487, %1477 ], [ 1.000000e+00, %1178 ]
  %1519 = phi i1 [ true, %1477 ], [ false, %1178 ]
  br i1 %1519, label %1552, label %1520
; <label>:1520
  %1521 = fmul float %1156, %1517
  %1522 = fmul float %1157, %1517
  %1523 = fmul float %1158, %1517
  %1524 = fadd float %1521, 1.000000e+00
  %1525 = fadd float %1522, 1.000000e+00
  %1526 = fadd float %1523, 1.000000e+00
  %1527 = call float @dx.op.binary.f32(i32 35, float %1524, float 0.000000e+00), !dx.precise !23
  %1528 = call float @dx.op.binary.f32(i32 35, float %1525, float 0.000000e+00), !dx.precise !23
  %1529 = call float @dx.op.binary.f32(i32 35, float %1526, float 0.000000e+00), !dx.precise !23
  %1530 = fmul float %1527, %1527
  %1531 = fmul float %1528, %1528
  %1532 = fmul float %1529, %1529
  %1533 = fmul float %1527, %1530
  %1534 = fmul float %1528, %1531
  %1535 = fmul float %1529, %1532
  %1536 = call float @dx.op.dot3.f32(i32 55, float 0x3FDC457920000000, float 0x3FE17FFCE0000000, float 0x3F875198A0000000, float %1533, float %1534, float %1535), !dx.precise !23
  %1537 = fdiv float 1.000000e+00, %1536
  %1538 = fmul float %266, %1120
  %1539 = fmul float %1538, %1537
  %1540 = fmul float %489, %1533
  %1541 = call float @dx.op.tertiary.f32(i32 46, float %492, float %1534, float %1540), !dx.precise !23
  %1542 = call float @dx.op.tertiary.f32(i32 46, float %495, float %1535, float %1541), !dx.precise !23
  %1543 = fmul float %498, %1533
  %1544 = call float @dx.op.tertiary.f32(i32 46, float %501, float %1534, float %1543), !dx.precise !23
  %1545 = call float @dx.op.tertiary.f32(i32 46, float %504, float %1535, float %1544), !dx.precise !23
  %1546 = fmul float %507, %1533
  %1547 = call float @dx.op.tertiary.f32(i32 46, float %510, float %1534, float %1546), !dx.precise !23
  %1548 = call float @dx.op.tertiary.f32(i32 46, float %513, float %1535, float %1547), !dx.precise !23
  %1549 = fmul float %1539, %1542
  %1550 = fmul float %1539, %1545
  %1551 = fmul float %1539, %1548
  br label %1552
; <label>:1552
  %1553 = phi float [ %1514, %1513 ], [ %1549, %1520 ]
  %1554 = phi float [ %1515, %1513 ], [ %1550, %1520 ]
  %1555 = phi float [ %1516, %1513 ], [ %1551, %1520 ]
  %1556 = phi float [ %1518, %1513 ], [ %1537, %1520 ]
  %1557 = fcmp olt float %1517, 0x3FEFFBE760000000
  br i1 %1557, label %1558, label %1848
; <label>:1558
  %1559 = call float @dx.op.binary.f32(i32 35, float %1554, float %1555), !dx.precise !23
  %1560 = call float @dx.op.binary.f32(i32 35, float %1553, float %1559), !dx.precise !23
  %1561 = fmul float %266, 0x3FEFFF2E40000000
  %1562 = fcmp olt float %1560, %1561
  br i1 %1562, label %1563, label %1848, !dx.controlflow.hints !31
; <label>:1563
  %1564 = fmul float %263, %1117
  %1565 = call float @dx.op.binary.f32(i32 35, float %1564, float 0x3F1A36E2E0000000), !dx.precise !23
  %1566 = fmul float %1156, %1517
  %1567 = fmul float %1157, %1517
  %1568 = fmul float %1158, %1517
  %1569 = fadd float %1566, 1.000000e+00
  %1570 = fadd float %1567, 1.000000e+00
  %1571 = fadd float %1568, 1.000000e+00
  %1572 = call float @dx.op.binary.f32(i32 35, float %1569, float 0.000000e+00), !dx.precise !23
  %1573 = call float @dx.op.binary.f32(i32 35, float %1570, float 0.000000e+00), !dx.precise !23
  %1574 = call float @dx.op.binary.f32(i32 35, float %1571, float 0.000000e+00), !dx.precise !23
  %1575 = fadd float %1156, 1.000000e+00
  %1576 = fadd float %1157, 1.000000e+00
  %1577 = fadd float %1158, 1.000000e+00
  %1578 = call float @dx.op.binary.f32(i32 35, float %1575, float 0.000000e+00), !dx.precise !23
  %1579 = call float @dx.op.binary.f32(i32 35, float %1576, float 0.000000e+00), !dx.precise !23
  %1580 = call float @dx.op.binary.f32(i32 35, float %1577, float 0.000000e+00), !dx.precise !23
  %1581 = fmul float %1578, %1578
  %1582 = fmul float %1579, %1579
  %1583 = fmul float %1580, %1580
  %1584 = fmul float %1578, %1581
  %1585 = fmul float %1579, %1582
  %1586 = fmul float %1580, %1583
  %1587 = call float @dx.op.dot3.f32(i32 55, float 0x3FDC457920000000, float 0x3FE17FFCE0000000, float 0x3F875198A0000000, float %1584, float %1585, float %1586), !dx.precise !23
  %1588 = call float @dx.op.binary.f32(i32 35, float %1587, float 0x3D71979980000000), !dx.precise !23
  %1589 = fdiv float %1584, %1588
  %1590 = fdiv float %1585, %1588
  %1591 = fdiv float %1586, %1588
  %1592 = fmul float %1572, %1572
  %1593 = fmul float %1573, %1573
  %1594 = fmul float %1574, %1574
  %1595 = fmul float %1572, %1592
  %1596 = fmul float %1573, %1593
  %1597 = fmul float %1574, %1594
  %1598 = fmul float %1556, %1595
  %1599 = fmul float %1556, %1596
  %1600 = fmul float %1556, %1597
  %1601 = fmul float %1565, 0x3FDDB4C860000000
  %1602 = fmul float %1601, %1589
  %1603 = fmul float %1601, %1590
  %1604 = fmul float %1601, %1591
  %1605 = call float @dx.op.binary.f32(i32 35, float %1602, float 0.000000e+00), !dx.precise !23
  %1606 = call float @dx.op.binary.f32(i32 35, float %1603, float 0.000000e+00), !dx.precise !23
  %1607 = call float @dx.op.binary.f32(i32 35, float %1604, float 0.000000e+00), !dx.precise !23
  %1608 = call float @dx.op.unary.f32(i32 23, float %1605), !dx.precise !23
  %1609 = call float @dx.op.unary.f32(i32 23, float %1606), !dx.precise !23
  %1610 = call float @dx.op.unary.f32(i32 23, float %1607), !dx.precise !23
  %1611 = fmul float %1608, 0x3FDAE147A0000000
  %1612 = fmul float %1609, 0x3FDAE147A0000000
  %1613 = fmul float %1610, 0x3FDAE147A0000000
  %1614 = call float @dx.op.unary.f32(i32 21, float %1611), !dx.precise !23
  %1615 = call float @dx.op.unary.f32(i32 21, float %1612), !dx.precise !23
  %1616 = call float @dx.op.unary.f32(i32 21, float %1613), !dx.precise !23
  %1617 = fmul float %1614, 4.000000e+02
  %1618 = fmul float %1615, 4.000000e+02
  %1619 = fmul float %1616, 4.000000e+02
  %1620 = fadd float %1614, 0x403B2147A0000000
  %1621 = fadd float %1615, 0x403B2147A0000000
  %1622 = fadd float %1616, 0x403B2147A0000000
  %1623 = fdiv float %1617, %1620
  %1624 = fdiv float %1618, %1621
  %1625 = fdiv float %1619, %1622
  %1626 = fadd float %1623, 0x3FB99999A0000000
  %1627 = fadd float %1624, 0x3FB99999A0000000
  %1628 = fadd float %1625, 0x3FB99999A0000000
  %1629 = fmul float %1627, 0x3FF1745D20000000
  %1630 = fsub float %1626, %1629
  %1631 = fmul float %1628, 0x3FB745D180000000
  %1632 = fadd float %1630, %1631
  %1633 = fadd float %1626, %1627
  %1634 = fmul float %1628, 2.000000e+00
  %1635 = fsub float %1633, %1634
  %1636 = fmul float %1635, 0x3FBC71C720000000
  %1637 = fmul float %1632, %1632
  %1638 = fmul float %1636, %1636
  %1639 = fadd float %1637, %1638
  %1640 = fmul float %1626, 2.000000e+00
  %1641 = fadd float %1640, %1627
  %1642 = fmul float %1628, 0x3FA99999A0000000
  %1643 = fadd float %1641, %1642
  %1644 = fadd float %1643, 0xBFD3851EC0000000
  %1645 = fmul float %1644, 0x3FF0013EC0000000
  %1646 = call float @dx.op.binary.f32(i32 35, float %1645, float 0x3EB0C6F7A0000000), !dx.precise !23
  %1647 = fmul float %1646, 0x3FA021A440000000
  %1648 = call float @dx.op.unary.f32(i32 23, float %1647), !dx.precise !23
  %1649 = fmul float %1648, 0x3FF23161A0000000
  %1650 = call float @dx.op.unary.f32(i32 21, float %1649), !dx.precise !23
  %1651 = fmul float %1650, 1.000000e+02
  %1652 = fcmp ogt float %1639, 0x3AF357C2A0000000
  br i1 %1652, label %1653, label %1703
; <label>:1653
  %1654 = call float @dx.op.unary.f32(i32 25, float %1639), !dx.precise !23
  %1655 = fmul float %1639, %1654
  %1656 = fmul float %1632, %1654
  %1657 = fmul float %1636, %1654
  %1658 = fmul float %1656, 2.000000e+00
  %1659 = fmul float %1656, %1658
  %1660 = fadd float %1659, -1.000000e+00
  %1661 = fmul float %1657, 2.000000e+00
  %1662 = fmul float %1656, %1661
  %1663 = fmul float %1660, 2.000000e+00
  %1664 = fadd float %1663, -1.000000e+00
  %1665 = fmul float %1656, %1664
  %1666 = fadd float %1663, 1.000000e+00
  %1667 = fmul float %1657, %1666
  %1668 = fmul float %1660, %1663
  %1669 = fadd float %1668, -1.000000e+00
  %1670 = fmul float %1662, 2.000000e+00
  %1671 = fmul float %1670, %1660
  %1672 = fmul float %1656, 0x3FC47AE140000000
  %1673 = fsub float 0x3FE9581060000000, %1672
  %1674 = fmul float %1660, 0x3FC0E56040000000
  %1675 = fadd float %1673, %1674
  %1676 = fmul float %1657, 0x3FD9EB8520000000
  %1677 = fsub float %1675, %1676
  %1678 = fmul float %1662, 0x3FB47AE140000000
  %1679 = fadd float %1678, %1677
  %1680 = fmul float %1656, 0x3FADCC6400000000
  %1681 = fsub float 1.000000e+00, %1680
  %1682 = fmul float %1660, 0x3F9A6B50C0000000
  %1683 = fsub float %1681, %1682
  %1684 = fmul float %1665, 0x3FC13DD980000000
  %1685 = fsub float %1683, %1684
  %1686 = fmul float %1669, 0x3F9D97F620000000
  %1687 = fadd float %1686, %1685
  %1688 = fmul float %1657, 0x3FC2E147A0000000
  %1689 = fsub float %1687, %1688
  %1690 = fmul float %1662, 0x3F9F8A0900000000
  %1691 = fsub float %1689, %1690
  %1692 = fmul float %1667, 0x3FA3B645A0000000
  %1693 = fadd float %1692, %1691
  %1694 = fmul float %1671, 0x3F83A92A40000000
  %1695 = fadd float %1694, %1693
  %1696 = fmul float %1695, 0x4045567FE0000000
  %1697 = fmul float %1655, %1696
  %1698 = call float @dx.op.binary.f32(i32 35, float %1697, float 0.000000e+00), !dx.precise !23
  %1699 = call float @dx.op.unary.f32(i32 23, float %1698), !dx.precise !23
  %1700 = fmul float %1699, 0x3FE2C8B440000000
  %1701 = call float @dx.op.unary.f32(i32 21, float %1700), !dx.precise !23
  %1702 = fmul float %1701, %1679
  br label %1703
; <label>:1703
  %1704 = phi float [ %1702, %1653 ], [ 0.000000e+00, %1563 ]
  %1705 = fadd float %1651, %1704
  %1706 = fmul float %1601, %1598
  %1707 = fmul float %1601, %1599
  %1708 = fmul float %1601, %1600
  %1709 = call float @dx.op.binary.f32(i32 35, float %1706, float 0.000000e+00), !dx.precise !23
  %1710 = call float @dx.op.binary.f32(i32 35, float %1707, float 0.000000e+00), !dx.precise !23
  %1711 = call float @dx.op.binary.f32(i32 35, float %1708, float 0.000000e+00), !dx.precise !23
  %1712 = call float @dx.op.unary.f32(i32 23, float %1709), !dx.precise !23
  %1713 = call float @dx.op.unary.f32(i32 23, float %1710), !dx.precise !23
  %1714 = call float @dx.op.unary.f32(i32 23, float %1711), !dx.precise !23
  %1715 = fmul float %1712, 0x3FDAE147A0000000
  %1716 = fmul float %1713, 0x3FDAE147A0000000
  %1717 = fmul float %1714, 0x3FDAE147A0000000
  %1718 = call float @dx.op.unary.f32(i32 21, float %1715), !dx.precise !23
  %1719 = call float @dx.op.unary.f32(i32 21, float %1716), !dx.precise !23
  %1720 = call float @dx.op.unary.f32(i32 21, float %1717), !dx.precise !23
  %1721 = fmul float %1718, 4.000000e+02
  %1722 = fmul float %1719, 4.000000e+02
  %1723 = fmul float %1720, 4.000000e+02
  %1724 = fadd float %1718, 0x403B2147A0000000
  %1725 = fadd float %1719, 0x403B2147A0000000
  %1726 = fadd float %1720, 0x403B2147A0000000
  %1727 = fdiv float %1721, %1724
  %1728 = fdiv float %1722, %1725
  %1729 = fdiv float %1723, %1726
  %1730 = fadd float %1727, 0x3FB99999A0000000
  %1731 = fadd float %1728, 0x3FB99999A0000000
  %1732 = fadd float %1729, 0x3FB99999A0000000
  %1733 = fmul float %1731, 0x3FF1745D20000000
  %1734 = fsub float %1730, %1733
  %1735 = fmul float %1732, 0x3FB745D180000000
  %1736 = fadd float %1734, %1735
  %1737 = fadd float %1730, %1731
  %1738 = fmul float %1732, 2.000000e+00
  %1739 = fsub float %1737, %1738
  %1740 = fmul float %1739, 0x3FBC71C720000000
  %1741 = fmul float %1736, %1736
  %1742 = fmul float %1740, %1740
  %1743 = fadd float %1741, %1742
  %1744 = fmul float %1730, 2.000000e+00
  %1745 = fadd float %1744, %1731
  %1746 = fmul float %1732, 0x3FA99999A0000000
  %1747 = fadd float %1745, %1746
  %1748 = fadd float %1747, 0xBFD3851EC0000000
  %1749 = fmul float %1748, 0x3FF0013EC0000000
  %1750 = call float @dx.op.binary.f32(i32 35, float %1749, float 0x3EB0C6F7A0000000), !dx.precise !23
  %1751 = fmul float %1750, 0x3FA021A440000000
  %1752 = call float @dx.op.unary.f32(i32 23, float %1751), !dx.precise !23
  %1753 = fmul float %1752, 0x3FF23161A0000000
  %1754 = call float @dx.op.unary.f32(i32 21, float %1753), !dx.precise !23
  %1755 = fmul float %1754, 1.000000e+02
  %1756 = fcmp ogt float %1743, 0x3AF357C2A0000000
  br i1 %1756, label %1757, label %1807
; <label>:1757
  %1758 = call float @dx.op.unary.f32(i32 25, float %1743), !dx.precise !23
  %1759 = fmul float %1743, %1758
  %1760 = fmul float %1736, %1758
  %1761 = fmul float %1740, %1758
  %1762 = fmul float %1760, 2.000000e+00
  %1763 = fmul float %1760, %1762
  %1764 = fadd float %1763, -1.000000e+00
  %1765 = fmul float %1761, 2.000000e+00
  %1766 = fmul float %1760, %1765
  %1767 = fmul float %1764, 2.000000e+00
  %1768 = fadd float %1767, -1.000000e+00
  %1769 = fmul float %1760, %1768
  %1770 = fadd float %1767, 1.000000e+00
  %1771 = fmul float %1761, %1770
  %1772 = fmul float %1764, %1767
  %1773 = fadd float %1772, -1.000000e+00
  %1774 = fmul float %1766, 2.000000e+00
  %1775 = fmul float %1774, %1764
  %1776 = fmul float %1760, 0x3FC47AE140000000
  %1777 = fsub float 0x3FE9581060000000, %1776
  %1778 = fmul float %1764, 0x3FC0E56040000000
  %1779 = fadd float %1777, %1778
  %1780 = fmul float %1761, 0x3FD9EB8520000000
  %1781 = fsub float %1779, %1780
  %1782 = fmul float %1766, 0x3FB47AE140000000
  %1783 = fadd float %1782, %1781
  %1784 = fmul float %1760, 0x3FADCC6400000000
  %1785 = fsub float 1.000000e+00, %1784
  %1786 = fmul float %1764, 0x3F9A6B50C0000000
  %1787 = fsub float %1785, %1786
  %1788 = fmul float %1769, 0x3FC13DD980000000
  %1789 = fsub float %1787, %1788
  %1790 = fmul float %1773, 0x3F9D97F620000000
  %1791 = fadd float %1790, %1789
  %1792 = fmul float %1761, 0x3FC2E147A0000000
  %1793 = fsub float %1791, %1792
  %1794 = fmul float %1766, 0x3F9F8A0900000000
  %1795 = fsub float %1793, %1794
  %1796 = fmul float %1771, 0x3FA3B645A0000000
  %1797 = fadd float %1796, %1795
  %1798 = fmul float %1775, 0x3F83A92A40000000
  %1799 = fadd float %1798, %1797
  %1800 = fmul float %1799, 0x4045567FE0000000
  %1801 = fmul float %1759, %1800
  %1802 = call float @dx.op.binary.f32(i32 35, float %1801, float 0.000000e+00), !dx.precise !23
  %1803 = call float @dx.op.unary.f32(i32 23, float %1802), !dx.precise !23
  %1804 = fmul float %1803, 0x3FE2C8B440000000
  %1805 = call float @dx.op.unary.f32(i32 21, float %1804), !dx.precise !23
  %1806 = fmul float %1805, %1783
  br label %1807
; <label>:1807
  %1808 = phi float [ %1806, %1757 ], [ 0.000000e+00, %1703 ]
  %1809 = fadd float %1755, %1808
  %1810 = fcmp ogt float %1705, %1809
  br i1 %1810, label %1811, label %1833
; <label>:1811
  %1812 = call float @dx.op.binary.f32(i32 35, float %1601, float 0.000000e+00), !dx.precise !23
  %1813 = call float @dx.op.unary.f32(i32 23, float %1812), !dx.precise !23
  %1814 = fmul float %1813, 0x3FDAE147A0000000
  %1815 = call float @dx.op.unary.f32(i32 21, float %1814), !dx.precise !23
  %1816 = fadd float %1815, 0x403B2147A0000000
  %1817 = fdiv float 0x4026CA08E0000000, %1816
  %1818 = call float @dx.op.binary.f32(i32 35, float %1809, float 0x3EB0C6F7A0000000), !dx.precise !23
  %1819 = fdiv float 1.000000e+00, %1818
  %1820 = fmul float %1755, 0x3FF23161A0000000
  %1821 = fmul float %1808, 0x3FE2C8B440000000
  %1822 = fadd float %1820, %1821
  %1823 = fmul float %1822, %1817
  %1824 = fmul float %1823, %1819
  %1825 = call float @dx.op.binary.f32(i32 35, float %1824, float 0x3FC3333340000000), !dx.precise !23
  %1826 = fdiv float 1.000000e+00, %1825
  %1827 = fmul float %1705, %1819
  %1828 = call float @dx.op.binary.f32(i32 35, float %1827, float 1.000000e+00), !dx.precise !23
  %1829 = call float @dx.op.unary.f32(i32 23, float %1828), !dx.precise !23
  %1830 = fmul float %1826, %1829
  %1831 = call float @dx.op.unary.f32(i32 21, float %1830), !dx.precise !23
  %1832 = fadd float %1831, -1.000000e+00
  br label %1833
; <label>:1833
  %1834 = phi float [ %1832, %1811 ], [ 0.000000e+00, %1807 ]
  %1835 = call float @dx.op.binary.f32(i32 35, float %1834, float 0.000000e+00), !dx.precise !23
  %1836 = fcmp ogt float %1835, 0.000000e+00
  br i1 %1836, label %1837, label %1848
; <label>:1837
  %1838 = call float @dx.op.binary.f32(i32 35, float %1560, float 0x3D71979980000000), !dx.precise !23
  %1839 = fdiv float %266, %1838
  %1840 = fadd float %1839, -1.000000e+00
  %1841 = fmul float %1835, %1840
  %1842 = fadd float %1835, %1840
  %1843 = fdiv float %1841, %1842
  %1844 = fadd float %1843, 1.000000e+00
  %1845 = fmul float %1553, %1844
  %1846 = fmul float %1554, %1844
  %1847 = fmul float %1555, %1844
  br label %1848
; <label>:1848
  %1849 = phi float [ %1845, %1837 ], [ %1553, %1833 ], [ %1553, %1558 ], [ %1553, %1552 ]
  %1850 = phi float [ %1846, %1837 ], [ %1554, %1833 ], [ %1554, %1558 ], [ %1554, %1552 ]
  %1851 = phi float [ %1847, %1837 ], [ %1555, %1833 ], [ %1555, %1558 ], [ %1555, %1552 ]
  %1852 = call float @dx.op.binary.f32(i32 35, float %1849, float 0.000000e+00), !dx.precise !23
  %1853 = call float @dx.op.binary.f32(i32 35, float %1850, float 0.000000e+00), !dx.precise !23
  %1854 = call float @dx.op.binary.f32(i32 35, float %1851, float 0.000000e+00), !dx.precise !23
  %1855 = call float @dx.op.binary.f32(i32 36, float %1852, float %266), !dx.precise !23
  %1856 = call float @dx.op.binary.f32(i32 36, float %1853, float %266), !dx.precise !23
  %1857 = call float @dx.op.binary.f32(i32 36, float %1854, float %266), !dx.precise !23
  %1858 = fmul float %304, %1855
  %1859 = call float @dx.op.tertiary.f32(i32 46, float %307, float %1856, float %1858), !dx.precise !23
  %1860 = call float @dx.op.tertiary.f32(i32 46, float %310, float %1857, float %1859), !dx.precise !23
  %1861 = fmul float %305, %1855
  %1862 = call float @dx.op.tertiary.f32(i32 46, float %308, float %1856, float %1861), !dx.precise !23
  %1863 = call float @dx.op.tertiary.f32(i32 46, float %311, float %1857, float %1862), !dx.precise !23
  %1864 = fmul float %306, %1855
  %1865 = call float @dx.op.tertiary.f32(i32 46, float %309, float %1856, float %1864), !dx.precise !23
  %1866 = call float @dx.op.tertiary.f32(i32 46, float %312, float %1857, float %1865), !dx.precise !23
  br label %1867
; <label>:1867
  %1868 = phi float [ %906, %905 ], [ %1123, %1122 ], [ %1167, %1165 ], [ %1860, %1848 ], [ 0.000000e+00, %542 ], [ 0.000000e+00, %1107 ]
  %1869 = phi float [ %266, %905 ], [ %266, %1122 ], [ %1166, %1165 ], [ %1863, %1848 ], [ 0.000000e+00, %542 ], [ 0.000000e+00, %1107 ]
  %1870 = phi float [ %907, %905 ], [ %1124, %1122 ], [ %1168, %1165 ], [ %1866, %1848 ], [ 0.000000e+00, %542 ], [ 0.000000e+00, %1107 ]
  %1871 = fmul float %1868, 0x3FFA91C200000000
  %1872 = call float @dx.op.tertiary.f32(i32 46, float 0xBFD42DCD80000000, float %1869, float %1871), !dx.precise !23
  %1873 = call float @dx.op.tertiary.f32(i32 46, float 0xBFCEE9C720000000, float %1870, float %1872), !dx.precise !23
  %1874 = fmul float %1868, 0xBFE51E1D40000000
  %1875 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF9BBF8E0000000, float %1869, float %1874), !dx.precise !23
  %1876 = call float @dx.op.tertiary.f32(i32 46, float 0x3F91B6B900000000, float %1870, float %1875), !dx.precise !23
  %1877 = fmul float %1868, 0x3F826FF080000000
  %1878 = call float @dx.op.tertiary.f32(i32 46, float 0xBF6D384800000000, float %1869, float %1877), !dx.precise !23
  %1879 = call float @dx.op.tertiary.f32(i32 46, float 0x3FED3C90E0000000, float %1870, float %1878), !dx.precise !23
  %1880 = fmul float %1873, 4.800000e+01
  %1881 = fmul float %1876, 4.800000e+01
  %1882 = fmul float %1879, 4.800000e+01
  %1883 = fcmp ogt float %232, 0.000000e+00
  br i1 %1883, label %1884, label %2067
; <label>:1884
  %1885 = fmul float %1880, 0x3FF069C720000000
  %1886 = call float @dx.op.tertiary.f32(i32 46, float 0xBF9488D240000000, float %1881, float %1885), !dx.precise !23
  %1887 = call float @dx.op.tertiary.f32(i32 46, float 0xBF77A40000000000, float %1882, float %1886), !dx.precise !23
  %1888 = fmul float %1880, 0xBF624DE8C0000000
  %1889 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF012C940000000, float %1881, float %1888), !dx.precise !23
  %1890 = call float @dx.op.tertiary.f32(i32 46, float 0xBF6344C000000000, float %1882, float %1889), !dx.precise !23
  %1891 = fmul float %1880, 0xBF7488E120000000
  %1892 = call float @dx.op.tertiary.f32(i32 46, float 0xBF99E5A3E0000000, float %1881, float %1891), !dx.precise !23
  %1893 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF07C1FA0000000, float %1882, float %1892), !dx.precise !23
  %1894 = fmul float %1887, 0x3FDA600000000000
  %1895 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE0C40000000000, float %1890, float %1894), !dx.precise !23
  %1896 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB0600000000000, float %1893, float %1895), !dx.precise !23
  %1897 = fmul float %1887, 0x3FC5580000000000
  %1898 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE70E0000000000, float %1890, float %1897), !dx.precise !23
  %1899 = call float @dx.op.tertiary.f32(i32 46, float 0x3FBCE00000000000, float %1893, float %1898), !dx.precise !23
  %1900 = fmul float %1887, 0x3F98C00000000000
  %1901 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB3500000000000, float %1890, float %1900), !dx.precise !23
  %1902 = call float @dx.op.tertiary.f32(i32 46, float 0x3FECD00000000000, float %1893, float %1901), !dx.precise !23
  %1903 = fmul float %1896, 0x4000AAAAA0000000
  %1904 = fmul float %1899, 0x4000AAAAA0000000
  %1905 = fmul float %1902, 0x4000AAAAA0000000
  %1906 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %1903), !dx.precise !23
  %1907 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %1904), !dx.precise !23
  %1908 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %1905), !dx.precise !23
  %1909 = call float @dx.op.binary.f32(i32 35, float %1906, float 0.000000e+00), !dx.precise !23
  %1910 = call float @dx.op.binary.f32(i32 35, float %1907, float 0.000000e+00), !dx.precise !23
  %1911 = call float @dx.op.binary.f32(i32 35, float %1908, float 0.000000e+00), !dx.precise !23
  %1912 = fmul float %1909, 0x3F1A36E2E0000000
  %1913 = fmul float %1910, 0x3F1A36E2E0000000
  %1914 = fmul float %1911, 0x3F1A36E2E0000000
  %1915 = call float @dx.op.unary.f32(i32 23, float %1912), !dx.precise !23
  %1916 = call float @dx.op.unary.f32(i32 23, float %1913), !dx.precise !23
  %1917 = call float @dx.op.unary.f32(i32 23, float %1914), !dx.precise !23
  %1918 = fmul float %1915, 0x3FC4640000000000
  %1919 = fmul float %1916, 0x3FC4640000000000
  %1920 = fmul float %1917, 0x3FC4640000000000
  %1921 = call float @dx.op.unary.f32(i32 21, float %1918), !dx.precise !23
  %1922 = call float @dx.op.unary.f32(i32 21, float %1919), !dx.precise !23
  %1923 = call float @dx.op.unary.f32(i32 21, float %1920), !dx.precise !23
  %1924 = fmul float %1921, 0x4032DA0000000000
  %1925 = fmul float %1922, 0x4032DA0000000000
  %1926 = fmul float %1923, 0x4032DA0000000000
  %1927 = fadd float %1924, 8.359375e-01
  %1928 = fadd float %1925, 8.359375e-01
  %1929 = fadd float %1926, 8.359375e-01
  %1930 = fmul float %1921, 1.868750e+01
  %1931 = fmul float %1922, 1.868750e+01
  %1932 = fmul float %1923, 1.868750e+01
  %1933 = fadd float %1930, 1.000000e+00
  %1934 = fadd float %1931, 1.000000e+00
  %1935 = fadd float %1932, 1.000000e+00
  %1936 = fdiv float %1927, %1933
  %1937 = fdiv float %1928, %1934
  %1938 = fdiv float %1929, %1935
  %1939 = call float @dx.op.unary.f32(i32 23, float %1936), !dx.precise !23
  %1940 = call float @dx.op.unary.f32(i32 23, float %1937), !dx.precise !23
  %1941 = call float @dx.op.unary.f32(i32 23, float %1938), !dx.precise !23
  %1942 = fmul float %1939, 7.884375e+01
  %1943 = fmul float %1940, 7.884375e+01
  %1944 = fmul float %1941, 7.884375e+01
  %1945 = call float @dx.op.unary.f32(i32 21, float %1942), !dx.precise !23
  %1946 = call float @dx.op.unary.f32(i32 21, float %1943), !dx.precise !23
  %1947 = call float @dx.op.unary.f32(i32 21, float %1944), !dx.precise !23
  %1948 = fmul float %1945, 5.000000e-01
  %1949 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %1946, float %1948), !dx.precise !23
  %1950 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %1947, float %1949), !dx.precise !23
  %1951 = fmul float %1945, 0x3FF9D20000000000
  %1952 = call float @dx.op.tertiary.f32(i32 46, float 0xC00A968000000000, float %1946, float %1951), !dx.precise !23
  %1953 = call float @dx.op.tertiary.f32(i32 46, float 0x3FFB5B0000000000, float %1947, float %1952), !dx.precise !23
  %1954 = fmul float %1945, 0x4011834000000000
  %1955 = call float @dx.op.tertiary.f32(i32 46, float 0xC010FB8000000000, float %1946, float %1954), !dx.precise !23
  %1956 = call float @dx.op.tertiary.f32(i32 46, float 0xBFC0F80000000000, float %1947, float %1955), !dx.precise !23
  %1957 = call float @dx.op.dot3.f32(i32 55, float %1880, float %1881, float %1882, float 0x3FD16C3200000000, float 0x3FE59213E0000000, float 0x3FAB7D3140000000), !dx.precise !23
  %1958 = call float @dx.op.binary.f32(i32 35, float 0x3E45798EE0000000, float %1957), !dx.precise !23
  %1959 = fdiv float %1958, 0x4013333340000000
  %1960 = call float @dx.op.unary.f32(i32 23, float %1959), !dx.precise !23
  %1961 = fsub float %242, %241
  %1962 = fsub float %1960, %241
  %1963 = fdiv float %1962, %1961
  %1964 = call float @dx.op.unary.f32(i32 7, float %1963), !dx.precise !23
  %1965 = fmul float %1964, 2.000000e+00
  %1966 = fsub float 3.000000e+00, %1965
  %1967 = fmul float %1964, %1966
  %1968 = fmul float %1964, %1967
  %1969 = fsub float %247, %246
  %1970 = fsub float %1960, %246
  %1971 = fdiv float %1970, %1969
  %1972 = call float @dx.op.unary.f32(i32 7, float %1971), !dx.precise !23
  %1973 = fmul float %1972, 2.000000e+00
  %1974 = fsub float 3.000000e+00, %1973
  %1975 = fmul float %1972, %1974
  %1976 = fmul float %1972, %1975
  %1977 = fsub float 1.000000e+00, %1976
  %1978 = fmul float %1968, %1977
  %1979 = fmul float %250, 0x3FD32E4120000000
  %1980 = fmul float %1953, %1953
  %1981 = fmul float %1956, %1956
  %1982 = fadd float %1980, %1981
  %1983 = call float @dx.op.unary.f32(i32 24, float %1982), !dx.precise !23
  %1984 = call float @dx.op.binary.f32(i32 35, float %1950, float %1979), !dx.precise !23
  %1985 = call float @dx.op.binary.f32(i32 35, float %1984, float 0x3F1A36E2E0000000), !dx.precise !23
  %1986 = fdiv float %1983, %1985
  %1987 = fsub float %237, %236
  %1988 = fsub float %1986, %236
  %1989 = fdiv float %1988, %1987
  %1990 = call float @dx.op.unary.f32(i32 7, float %1989), !dx.precise !23
  %1991 = fmul float %1990, 2.000000e+00
  %1992 = fsub float 3.000000e+00, %1991
  %1993 = fmul float %1990, %1992
  %1994 = fmul float %1990, %1993
  %1995 = fsub float 1.000000e+00, %1994
  %1996 = fmul float %232, %1978
  %1997 = fmul float %1996, %1995
  %1998 = fadd float %1997, 1.000000e+00
  %1999 = fmul float %1953, %1998
  %2000 = fmul float %1956, %1998
  %2001 = call float @dx.op.tertiary.f32(i32 46, float 0x3F81A19D60000000, float %1999, float %1950), !dx.precise !23
  %2002 = call float @dx.op.tertiary.f32(i32 46, float 0x3FBC6C7000000000, float %2000, float %2001), !dx.precise !23
  %2003 = call float @dx.op.tertiary.f32(i32 46, float 0xBF81A19D60000000, float %1999, float %1950), !dx.precise !23
  %2004 = call float @dx.op.tertiary.f32(i32 46, float 0xBFBC6C7000000000, float %2000, float %2003), !dx.precise !23
  %2005 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE1EBC6E0000000, float %1999, float %1950), !dx.precise !23
  %2006 = call float @dx.op.tertiary.f32(i32 46, float 0xBFD48527E0000000, float %2000, float %2005), !dx.precise !23
  %2007 = call float @dx.op.unary.f32(i32 7, float %2002), !dx.precise !23
  %2008 = call float @dx.op.unary.f32(i32 7, float %2004), !dx.precise !23
  %2009 = call float @dx.op.unary.f32(i32 7, float %2006), !dx.precise !23
  %2010 = call float @dx.op.unary.f32(i32 23, float %2007), !dx.precise !23
  %2011 = call float @dx.op.unary.f32(i32 23, float %2008), !dx.precise !23
  %2012 = call float @dx.op.unary.f32(i32 23, float %2009), !dx.precise !23
  %2013 = fmul float %2010, 0x3F89F9B580000000
  %2014 = fmul float %2011, 0x3F89F9B580000000
  %2015 = fmul float %2012, 0x3F89F9B580000000
  %2016 = call float @dx.op.unary.f32(i32 21, float %2013), !dx.precise !23
  %2017 = call float @dx.op.unary.f32(i32 21, float %2014), !dx.precise !23
  %2018 = call float @dx.op.unary.f32(i32 21, float %2015), !dx.precise !23
  %2019 = fadd float %2016, -8.359375e-01
  %2020 = fadd float %2017, -8.359375e-01
  %2021 = fadd float %2018, -8.359375e-01
  %2022 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %2019), !dx.precise !23
  %2023 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %2020), !dx.precise !23
  %2024 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %2021), !dx.precise !23
  %2025 = fmul float %2016, 1.868750e+01
  %2026 = fmul float %2017, 1.868750e+01
  %2027 = fmul float %2018, 1.868750e+01
  %2028 = fsub float 0x4032DA0000000000, %2025
  %2029 = fsub float 0x4032DA0000000000, %2026
  %2030 = fsub float 0x4032DA0000000000, %2027
  %2031 = fdiv float %2022, %2028
  %2032 = fdiv float %2023, %2029
  %2033 = fdiv float %2024, %2030
  %2034 = call float @dx.op.unary.f32(i32 23, float %2031), !dx.precise !23
  %2035 = call float @dx.op.unary.f32(i32 23, float %2032), !dx.precise !23
  %2036 = call float @dx.op.unary.f32(i32 23, float %2033), !dx.precise !23
  %2037 = fmul float %2034, 0x40191C0D60000000
  %2038 = fmul float %2035, 0x40191C0D60000000
  %2039 = fmul float %2036, 0x40191C0D60000000
  %2040 = call float @dx.op.unary.f32(i32 21, float %2037), !dx.precise !23
  %2041 = call float @dx.op.unary.f32(i32 21, float %2038), !dx.precise !23
  %2042 = call float @dx.op.unary.f32(i32 21, float %2039), !dx.precise !23
  %2043 = fmul float %2040, 1.000000e+04
  %2044 = fmul float %2041, 1.000000e+04
  %2045 = fmul float %2042, 1.000000e+04
  %2046 = fmul float %2043, 0x400B7E2BA0000000
  %2047 = call float @dx.op.tertiary.f32(i32 46, float 0xC0040D36C0000000, float %2044, float %2046), !dx.precise !23
  %2048 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB1E163C0000000, float %2045, float %2047), !dx.precise !23
  %2049 = fmul float %2043, 0xBFE9529260000000
  %2050 = call float @dx.op.tertiary.f32(i32 46, float 0x3FFFBCD3E0000000, float %2044, float %2049), !dx.precise !23
  %2051 = call float @dx.op.tertiary.f32(i32 46, float 0xBFC89C5520000000, float %2045, float %2050), !dx.precise !23
  %2052 = fmul float %2043, 0xBF9A929C40000000
  %2053 = call float @dx.op.tertiary.f32(i32 46, float 0xBFB95268C0000000, float %2044, float %2052), !dx.precise !23
  %2054 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF1FF7100000000, float %2045, float %2053), !dx.precise !23
  %2055 = fmul float %2048, 0x3FEF325720000000
  %2056 = call float @dx.op.tertiary.f32(i32 46, float 0x3F9411CAC0000000, float %2051, float %2055), !dx.precise !23
  %2057 = call float @dx.op.tertiary.f32(i32 46, float 0x3F768D5800000000, float %2054, float %2056), !dx.precise !23
  %2058 = fmul float %2048, 0x3F61DAC740000000
  %2059 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEFDB6D40000000, float %2051, float %2058), !dx.precise !23
  %2060 = call float @dx.op.tertiary.f32(i32 46, float 0x3F62B7F400000000, float %2054, float %2059), !dx.precise !23
  %2061 = fmul float %2048, 0x3F73A64540000000
  %2062 = call float @dx.op.tertiary.f32(i32 46, float 0x3F991EEBA0000000, float %2051, float %2061), !dx.precise !23
  %2063 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEF0FBC40000000, float %2054, float %2062), !dx.precise !23
  %2064 = fdiv float %2057, 0x4000AAAAA0000000
  %2065 = fdiv float %2060, 0x4000AAAAA0000000
  %2066 = fdiv float %2063, 0x4000AAAAA0000000
  br label %2067
; <label>:2067
  %2068 = phi float [ %2064, %1884 ], [ %1880, %1867 ]
  %2069 = phi float [ %2065, %1884 ], [ %1881, %1867 ]
  %2070 = phi float [ %2066, %1884 ], [ %1882, %1867 ]
  %2071 = fdiv float %2068, 4.800000e+01
  %2072 = fdiv float %2069, 4.800000e+01
  %2073 = fdiv float %2070, 4.800000e+01
  br label %4918
; <label>:2074
  %2075 = icmp eq i32 %36, 3
  br i1 %2075, label %2076, label %2898
; <label>:2076
  %2077 = fdiv float %217, 0x3FEDC28F60000000
  %2078 = call %dx.types.CBufRet.f32 @dx.op.cbufferLoadLegacy.f32(i32 59, %dx.types.Handle %3, i32 2)
  %2079 = extractvalue %dx.types.CBufRet.f32 %2078, 0
  %2080 = fmul float %2077, %2079
  %2081 = extractvalue %dx.types.CBufRet.f32 %257, 3
  %2082 = extractvalue %dx.types.CBufRet.f32 %257, 2
  %2083 = extractvalue %dx.types.CBufRet.f32 %257, 1
  %2084 = fmul float %214, 0x3FF8E76C80000000
  %2085 = fmul float %214, 0xC00A9E6A00000000
  %2086 = call float @dx.op.unary.f32(i32 21, float %2085), !dx.precise !23
  %2087 = fdiv float %256, %253
  %2088 = call float @dx.op.binary.f32(i32 35, float %2087, float 0x3FC70A45E0000000), !dx.precise !23
  %2089 = fdiv float %2088, 0x3FC70A3D80000000
  %2090 = call float @dx.op.unary.f32(i32 23, float %2089), !dx.precise !23
  %2091 = fmul float %2090, 0x3FD3441360000000
  %2092 = fdiv float 0x3FFD9999A0000000, %2091
  %2093 = call float @dx.op.binary.f32(i32 35, float %2092, float 1.000000e+00), !dx.precise !23
  %2094 = fdiv float 0x3FC70A3D80000000, %2088
  %2095 = call float @dx.op.unary.f32(i32 23, float %2094), !dx.precise !23
  %2096 = fmul float %2093, %2095
  %2097 = call float @dx.op.unary.f32(i32 21, float %2096), !dx.precise !23
  %2098 = fdiv float %2086, %2088
  %2099 = call float @dx.op.unary.f32(i32 23, float %2098), !dx.precise !23
  %2100 = fmul float %2093, %2099
  %2101 = call float @dx.op.unary.f32(i32 21, float %2100), !dx.precise !23
  %2102 = fsub float 1.000000e+00, %2101
  %2103 = fdiv float %2102, %2084
  %2104 = fdiv float %2086, 0x3FC70A3D80000000
  %2105 = call float @dx.op.unary.f32(i32 23, float %2104), !dx.precise !23
  %2106 = fmul float %2103, %2105
  %2107 = call float @dx.op.unary.f32(i32 21, float %2106), !dx.precise !23
  %2108 = fdiv float %2103, %2093
  %2109 = fsub float 1.000000e+00, %2097
  %2110 = fdiv float %2109, %2102
  %2111 = call float @dx.op.unary.f32(i32 23, float %2110), !dx.precise !23
  %2112 = fmul float %2108, %2111
  %2113 = call float @dx.op.unary.f32(i32 21, float %2112), !dx.precise !23
  %2114 = fmul float %2107, %2113
  %2115 = fmul float %259, %2114
  %2116 = call float @dx.op.binary.f32(i32 35, float %2083, float 0x3F1A36E2E0000000), !dx.precise !23
  %2117 = call float @dx.op.binary.f32(i32 35, float %2082, float 0.000000e+00), !dx.precise !23
  %2118 = call float @dx.op.binary.f32(i32 35, float %2081, float 0x3F1A36E2E0000000), !dx.precise !23
  %2119 = call float @dx.op.binary.f32(i32 35, float %2080, float 0.000000e+00), !dx.precise !23
  %2120 = fmul float %2119, 0x3FECCCCCC0000000
  %2121 = fmul float %2084, %2109
  %2122 = fdiv float %2121, %2102
  %2123 = fmul float %205, 0x40042C69E0000000
  %2124 = call float @dx.op.tertiary.f32(i32 46, float 0xBFF22566A0000000, float %206, float %2123), !dx.precise !23
  %2125 = call float @dx.op.tertiary.f32(i32 46, float 0xBFD8CDB440000000, float %207, float %2124), !dx.precise !23
  %2126 = fmul float %205, 0xBFD1B1D860000000
  %2127 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF5F6A860000000, float %206, float %2126), !dx.precise !23
  %2128 = call float @dx.op.tertiary.f32(i32 46, float 0xBFB8A32140000000, float %207, float %2127), !dx.precise !23
  %2129 = fmul float %205, 0xBF8F7E8AA0000000
  %2130 = call float @dx.op.tertiary.f32(i32 46, float 0xBFC394B220000000, float %206, float %2129), !dx.precise !23
  %2131 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF2B19360000000, float %207, float %2130), !dx.precise !23
  %2132 = call float @dx.op.binary.f32(i32 35, float %2118, float 0x3F1A36E2E0000000), !dx.precise !23
  %2133 = fmul float %2115, %2125
  %2134 = fmul float %2115, %2128
  %2135 = fmul float %2115, %2131
  %2136 = fmul float %2133, 0x3FD16EBFE0000000
  %2137 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE4FC31E0000000, float %2134, float %2136), !dx.precise !23
  %2138 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB2637240000000, float %2135, float %2137), !dx.precise !23
  %2139 = fmul float %2133, 0x3FB960B3A0000000
  %2140 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE8E18B60000000, float %2134, float %2139), !dx.precise !23
  %2141 = call float @dx.op.tertiary.f32(i32 46, float 0x3FBF92F1E0000000, float %2135, float %2140), !dx.precise !23
  %2142 = fmul float %2133, 0x3F9B777640000000
  %2143 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB7B49DE0000000, float %2134, float %2142), !dx.precise !23
  %2144 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEC2DB0A0000000, float %2135, float %2143), !dx.precise !23
  %2145 = call float @dx.op.binary.f32(i32 35, float %2138, float 0.000000e+00), !dx.precise !23
  %2146 = call float @dx.op.binary.f32(i32 35, float %2141, float 0.000000e+00), !dx.precise !23
  %2147 = call float @dx.op.binary.f32(i32 35, float %2144, float 0.000000e+00), !dx.precise !23
  %2148 = fdiv float %2145, 0x3FC70A3D80000000
  %2149 = fdiv float %2146, 0x3FC70A3D80000000
  %2150 = fdiv float %2147, 0x3FC70A3D80000000
  %2151 = fcmp une float %2116, 1.000000e+00
  %2152 = fcmp une float %2117, 1.000000e+00
  %2153 = or i1 %2151, %2152
  br i1 %2153, label %2154, label %2233
; <label>:2154
  %2155 = call float @dx.op.dot3.f32(i32 55, float 0x3FE658ABA0000000, float 0x3FD34EA860000000, float 0.000000e+00, float %2148, float %2149, float %2150), !dx.precise !23
  %2156 = fmul float %2155, 0x3FC83385E0000000
  br i1 %2151, label %2157, label %2185
; <label>:2157
  %2158 = fdiv float %2156, 0x3FC83385E0000000
  %2159 = fcmp ogt float %2156, 0x3FC83385E0000000
  %2160 = call float @dx.op.unary.f32(i32 23, float %2158), !dx.precise !23
  br i1 %2159, label %2161, label %2164
; <label>:2161
  %2162 = fdiv float %2160, 0x40033952A0000000
  %2163 = call float @dx.op.unary.f32(i32 7, float %2162), !dx.precise !23
  br label %2164
; <label>:2164
  %2165 = phi float [ %2163, %2161 ], [ 0.000000e+00, %2157 ]
  %2166 = fmul float %2165, %2165
  %2167 = fmul float %2165, %2166
  %2168 = fmul float %2165, 6.000000e+00
  %2169 = fadd float %2168, -1.500000e+01
  %2170 = fmul float %2165, %2169
  %2171 = fadd float %2170, 1.000000e+01
  %2172 = fmul float %2167, %2171
  %2173 = fadd float %2116, -1.000000e+00
  %2174 = call float @dx.op.unary.f32(i32 6, float %2173), !dx.precise !23
  %2175 = fmul float %2160, %2174
  %2176 = call float @dx.op.unary.f32(i32 21, float %2175), !dx.precise !23
  %2177 = fcmp ogt float %2116, 1.000000e+00
  %2178 = fadd float %2176, -1.000000e+00
  %2179 = fmul float %2178, %2172
  %2180 = fadd float %2179, 1.000000e+00
  br i1 %2177, label %2181, label %2183
; <label>:2181
  %2182 = fmul float %2156, %2180
  br label %2185
; <label>:2183
  %2184 = fdiv float %2156, %2180
  br label %2185
; <label>:2185
  %2186 = phi float [ %2156, %2154 ], [ %2182, %2181 ], [ %2184, %2183 ]
  br i1 %2152, label %2187, label %2225
; <label>:2187
  %2188 = fdiv float %2186, 0x3FC83385E0000000
  %2189 = fcmp ogt float %2186, 0x3F883385E0000000
  br i1 %2189, label %2192, label %2190
; <label>:2190
  %2191 = call float @dx.op.unary.f32(i32 23, float %2188), !dx.precise !23
  br label %2196
; <label>:2192
  %2193 = call float @dx.op.unary.f32(i32 23, float %2188), !dx.precise !23
  %2194 = fmul float %2193, -2.500000e-01
  %2195 = call float @dx.op.unary.f32(i32 7, float %2194), !dx.precise !23
  br label %2196
; <label>:2196
  %2197 = phi float [ %2191, %2190 ], [ %2193, %2192 ]
  %2198 = phi float [ 1.000000e+00, %2190 ], [ %2195, %2192 ]
  %2199 = fmul float %2198, %2198
  %2200 = fmul float %2198, %2199
  %2201 = fmul float %2198, 6.000000e+00
  %2202 = fadd float %2201, -1.500000e+01
  %2203 = fmul float %2198, %2202
  %2204 = fadd float %2203, 1.000000e+01
  %2205 = fmul float %2200, %2204
  %2206 = fcmp ogt float %2117, 1.000000e+00
  br i1 %2206, label %2207, label %2214
; <label>:2207
  %2208 = fmul float %2186, 0x3FEEDB2640000000
  %2209 = fsub float 2.000000e+00, %2117
  %2210 = fmul float %2209, %2197
  %2211 = call float @dx.op.unary.f32(i32 21, float %2210), !dx.precise !23
  %2212 = fmul float %2211, 0x3F7BAF5A20000000
  %2213 = fadd float %2208, %2212
  br label %2220
; <label>:2214
  %2215 = fmul float %2186, 0x3FF0926CE0000000
  %2216 = fmul float %2117, %2197
  %2217 = call float @dx.op.unary.f32(i32 21, float %2216), !dx.precise !23
  %2218 = fmul float %2217, 0x3F7BAF5A20000000
  %2219 = fsub float %2215, %2218
  br label %2220
; <label>:2220
  %2221 = phi float [ %2213, %2207 ], [ %2219, %2214 ]
  %2222 = fsub float %2221, %2186
  %2223 = fmul float %2205, %2222
  %2224 = fadd float %2186, %2223
  br label %2225
; <label>:2225
  %2226 = phi float [ %2224, %2220 ], [ %2186, %2185 ]
  %2227 = fcmp une float %2156, 0.000000e+00
  br i1 %2227, label %2228, label %2233
; <label>:2228
  %2229 = fdiv float %2226, %2156
  %2230 = fmul float %2148, %2229
  %2231 = fmul float %2149, %2229
  %2232 = fmul float %2150, %2229
  br label %2233
; <label>:2233
  %2234 = phi float [ %2230, %2228 ], [ %2148, %2225 ], [ %2148, %2076 ]
  %2235 = phi float [ %2231, %2228 ], [ %2149, %2225 ], [ %2149, %2076 ]
  %2236 = phi float [ %2232, %2228 ], [ %2150, %2225 ], [ %2150, %2076 ]
  %2237 = fcmp une float %2120, %2132
  br i1 %2237, label %2238, label %2250
; <label>:2238
  %2239 = call float @dx.op.dot3.f32(i32 55, float 0x3FE658ABA0000000, float 0x3FD34EA860000000, float 0.000000e+00, float %2234, float %2235, float %2236), !dx.precise !23
  %2240 = fsub float %2234, %2239
  %2241 = fsub float %2235, %2239
  %2242 = fsub float %2236, %2239
  %2243 = fdiv float %2120, %2132
  %2244 = fmul float %2243, %2240
  %2245 = fmul float %2243, %2241
  %2246 = fmul float %2243, %2242
  %2247 = fadd float %2239, %2244
  %2248 = fadd float %2239, %2245
  %2249 = fadd float %2239, %2246
  br label %2250
; <label>:2250
  %2251 = phi float [ %2247, %2238 ], [ %2234, %2233 ]
  %2252 = phi float [ %2248, %2238 ], [ %2235, %2233 ]
  %2253 = phi float [ %2249, %2238 ], [ %2236, %2233 ]
  %2254 = fcmp oeq float %2251, 0.000000e+00
  %2255 = fcmp oeq float %2252, 0.000000e+00
  %2256 = fcmp oeq float %2253, 0.000000e+00
  %2257 = and i1 %2254, %2255
  %2258 = and i1 %2257, %2256
  br i1 %2258, label %2691, label %2259
; <label>:2259
  br i1 %2237, label %2260, label %2284
; <label>:2260
  %2261 = fcmp ole float %2251, 0.000000e+00
  %2262 = fcmp ole float %2252, 0.000000e+00
  %2263 = fcmp ole float %2253, 0.000000e+00
  %2264 = or i1 %2261, %2262
  %2265 = or i1 %2264, %2263
  br i1 %2265, label %2266, label %2288, !dx.controlflow.hints !32
; <label>:2266
  %2267 = call float @dx.op.binary.f32(i32 36, float %2252, float %2253), !dx.precise !23
  %2268 = call float @dx.op.binary.f32(i32 36, float %2251, float %2267), !dx.precise !23
  %2269 = fsub float %2251, %2268
  %2270 = fsub float %2252, %2268
  %2271 = fsub float %2253, %2268
  %2272 = fsub float 1.000000e+00, %2268
  %2273 = fdiv float %2269, %2272
  %2274 = fdiv float %2270, %2272
  %2275 = fdiv float %2271, %2272
  %2276 = fsub float -0.000000e+00, %2268
  %2277 = call float @dx.op.binary.f32(i32 35, float %2276, float 0.000000e+00), !dx.precise !23
  %2278 = fadd float %2273, %2277
  %2279 = fadd float %2274, %2277
  %2280 = fadd float %2275, %2277
  %2281 = call float @dx.op.binary.f32(i32 35, float %2278, float 0x3810000000000000), !dx.precise !23
  %2282 = call float @dx.op.binary.f32(i32 35, float %2279, float 0x3810000000000000), !dx.precise !23
  %2283 = call float @dx.op.binary.f32(i32 35, float %2280, float 0x3810000000000000), !dx.precise !23
  br label %2288
; <label>:2284
  %2285 = call float @dx.op.binary.f32(i32 35, float %2251, float 0x3810000000000000), !dx.precise !23
  %2286 = call float @dx.op.binary.f32(i32 35, float %2252, float 0x3810000000000000), !dx.precise !23
  %2287 = call float @dx.op.binary.f32(i32 35, float %2253, float 0x3810000000000000), !dx.precise !23
  br label %2288
; <label>:2288
  %2289 = phi float [ %2281, %2266 ], [ %2251, %2260 ], [ %2285, %2284 ]
  %2290 = phi float [ %2282, %2266 ], [ %2252, %2260 ], [ %2286, %2284 ]
  %2291 = phi float [ %2283, %2266 ], [ %2253, %2260 ], [ %2287, %2284 ]
  %2292 = fmul float %2122, %2132
  %2293 = call float @dx.op.unary.f32(i32 21, float %2095), !dx.precise !23
  %2294 = fsub float 1.000000e+00, %2293
  %2295 = fdiv float %2292, %2294
  %2296 = fcmp olt float %2289, %2290
  br i1 %2296, label %2297, label %2298
; <label>:2297
  br label %2298
; <label>:2298
  %2299 = phi float [ 0xC001948840000000, %2297 ], [ 0x4008BE1FE0000000, %2288 ]
  %2300 = phi float [ 0x3FF6801160000000, %2297 ], [ 0xBFCEF7E420000000, %2288 ]
  %2301 = phi float [ 0x3FA312CA40000000, %2297 ], [ 0xBFAB5DBE00000000, %2288 ]
  %2302 = phi float [ 0x4008BE1FE0000000, %2297 ], [ 0xC001948840000000, %2288 ]
  %2303 = phi float [ 0xBFCEF7E420000000, %2297 ], [ 0x3FF6801160000000, %2288 ]
  %2304 = phi float [ 0xBFAB5DBE00000000, %2297 ], [ 0x3FA312CA40000000, %2288 ]
  %2305 = phi float [ %2290, %2297 ], [ %2289, %2288 ]
  %2306 = phi float [ %2289, %2297 ], [ %2290, %2288 ]
  %2307 = phi float [ 0x3FD34EA860000000, %2297 ], [ 0x3FE658ABA0000000, %2288 ]
  %2308 = phi float [ 0x3FE658ABA0000000, %2297 ], [ 0x3FD34EA860000000, %2288 ]
  %2309 = fcmp olt float %2305, %2291
  br i1 %2309, label %2310, label %2311
; <label>:2310
  br label %2311
; <label>:2311
  %2312 = phi float [ 0x3FBACD0EC0000000, %2310 ], [ %2299, %2298 ]
  %2313 = phi float [ 0xBFC508A8A0000000, %2310 ], [ %2300, %2298 ]
  %2314 = phi float [ 0x3FF04257C0000000, %2310 ], [ %2301, %2298 ]
  %2315 = phi float [ %2299, %2310 ], [ 0x3FBACD0EC0000000, %2298 ]
  %2316 = phi float [ %2300, %2310 ], [ 0xBFC508A8A0000000, %2298 ]
  %2317 = phi float [ %2301, %2310 ], [ 0x3FF04257C0000000, %2298 ]
  %2318 = phi float [ %2291, %2310 ], [ %2305, %2298 ]
  %2319 = phi float [ %2305, %2310 ], [ %2291, %2298 ]
  %2320 = phi float [ 0.000000e+00, %2310 ], [ %2307, %2298 ]
  %2321 = phi float [ %2307, %2310 ], [ 0.000000e+00, %2298 ]
  %2322 = fdiv float 1.000000e+00, %2318
  %2323 = fmul float %2306, %2322
  %2324 = fmul float %2319, %2322
  %2325 = fmul float %2308, %2323
  %2326 = fadd float %2320, %2325
  %2327 = fmul float %2321, %2324
  %2328 = fadd float %2327, %2326
  %2329 = fmul float %2318, %2328
  %2330 = fcmp ogt float %2329, 0x39B4484C00000000
  %2331 = fcmp olt float %2329, 0x46293E5940000000
  %2332 = and i1 %2330, %2331
  br i1 %2332, label %2333, label %2335
; <label>:2333
  %2334 = call float @dx.op.unary.f32(i32 23, float %2329), !dx.precise !23
  br label %2339
; <label>:2335
  %2336 = call float @dx.op.unary.f32(i32 23, float %2328), !dx.precise !23
  %2337 = call float @dx.op.unary.f32(i32 23, float %2318), !dx.precise !23
  %2338 = fadd float %2336, %2337
  br label %2339
; <label>:2339
  %2340 = phi float [ %2334, %2333 ], [ %2338, %2335 ]
  %2341 = call float @dx.op.unary.f32(i32 23, float %2293), !dx.precise !23
  %2342 = call float @dx.op.unary.f32(i32 23, float %2294), !dx.precise !23
  %2343 = fsub float %2341, %2342
  %2344 = fmul float %2295, %2340
  %2345 = fadd float %2344, %2343
  %2346 = call float @dx.op.unary.f32(i32 6, float %2345), !dx.precise !23
  %2347 = fsub float -0.000000e+00, %2346
  %2348 = call float @dx.op.unary.f32(i32 21, float %2347), !dx.precise !23
  %2349 = fadd float %2348, 1.000000e+00
  %2350 = fdiv float 1.000000e+00, %2349
  %2351 = fmul float %2348, %2350
  %2352 = fcmp oge float %2345, 0.000000e+00
  %2353 = select i1 %2352, float %2350, float %2351
  %2354 = fcmp oeq float %2353, 0.000000e+00
  %2355 = fcmp oeq float %2353, 1.000000e+00
  %2356 = or i1 %2354, %2355
  br i1 %2356, label %2357, label %2359
; <label>:2357
  %2358 = fmul float %2088, %2353
  br label %2691
; <label>:2359
  %2360 = select i1 %2352, float %2351, float %2350
  %2361 = fmul float %2295, %2360
  %2362 = fcmp oge float %2323, 0x3810000000000000
  %2363 = fcmp oge float %2324, 0x3810000000000000
  %2364 = and i1 %2362, %2363
  br i1 %2364, label %2365, label %2368
; <label>:2365
  %2366 = call float @dx.op.unary.f32(i32 23, float %2323), !dx.precise !23
  %2367 = call float @dx.op.unary.f32(i32 23, float %2324), !dx.precise !23
  br label %2374
; <label>:2368
  %2369 = call float @dx.op.unary.f32(i32 23, float %2306), !dx.precise !23
  %2370 = call float @dx.op.unary.f32(i32 23, float %2319), !dx.precise !23
  %2371 = call float @dx.op.unary.f32(i32 23, float %2318), !dx.precise !23
  %2372 = fsub float %2369, %2371
  %2373 = fsub float %2370, %2371
  br label %2374
; <label>:2374
  %2375 = phi float [ %2366, %2365 ], [ %2372, %2368 ]
  %2376 = phi float [ %2367, %2365 ], [ %2373, %2368 ]
  %2377 = fmul float %2361, %2375
  %2378 = fmul float %2361, %2376
  %2379 = call float @dx.op.unary.f32(i32 21, float %2377), !dx.precise !23
  %2380 = call float @dx.op.unary.f32(i32 21, float %2378), !dx.precise !23
  %2381 = fmul float %2308, %2379
  %2382 = fadd float %2320, %2381
  %2383 = fmul float %2321, %2380
  %2384 = fadd float %2382, %2383
  %2385 = fcmp ogt float %2384, 0x3BC79CA100000000
  br i1 %2385, label %2386, label %2403, !dx.controlflow.hints !33
; <label>:2386
  %2387 = fdiv float %2353, %2384
  %2388 = fmul float %2302, %2379
  %2389 = fmul float %2303, %2379
  %2390 = fmul float %2304, %2379
  %2391 = fadd float %2312, %2388
  %2392 = fadd float %2313, %2389
  %2393 = fadd float %2314, %2390
  %2394 = fmul float %2315, %2380
  %2395 = fmul float %2316, %2380
  %2396 = fmul float %2317, %2380
  %2397 = fadd float %2391, %2394
  %2398 = fadd float %2392, %2395
  %2399 = fadd float %2393, %2396
  %2400 = fmul float %2397, %2387
  %2401 = fmul float %2398, %2387
  %2402 = fmul float %2399, %2387
  br label %2459
; <label>:2403
  %2404 = fcmp ogt float %2320, 0.000000e+00
  br i1 %2404, label %2405, label %2407
; <label>:2405
  %2406 = call float @dx.op.unary.f32(i32 23, float %2320), !dx.precise !23
  br label %2407
; <label>:2407
  %2408 = phi float [ %2406, %2405 ], [ 0xC7EFFFFFE0000000, %2403 ]
  %2409 = call float @dx.op.unary.f32(i32 23, float %2308), !dx.precise !23
  %2410 = fcmp ogt float %2321, 0.000000e+00
  br i1 %2410, label %2411, label %2413
; <label>:2411
  %2412 = call float @dx.op.unary.f32(i32 23, float %2321), !dx.precise !23
  br label %2413
; <label>:2413
  %2414 = phi float [ %2412, %2411 ], [ 0xC7EFFFFFE0000000, %2407 ]
  %2415 = fadd float %2408, 0.000000e+00
  %2416 = fadd float %2377, %2409
  %2417 = fadd float %2378, %2414
  %2418 = call float @dx.op.binary.f32(i32 35, float %2416, float %2417), !dx.precise !23
  %2419 = call float @dx.op.binary.f32(i32 35, float %2415, float %2418), !dx.precise !23
  %2420 = fsub float %2415, %2419
  %2421 = fsub float %2416, %2419
  %2422 = fsub float %2417, %2419
  %2423 = call float @dx.op.unary.f32(i32 21, float %2420), !dx.precise !23
  %2424 = call float @dx.op.unary.f32(i32 21, float %2421), !dx.precise !23
  %2425 = call float @dx.op.unary.f32(i32 21, float %2422), !dx.precise !23
  %2426 = fadd float %2423, %2424
  %2427 = fadd float %2426, %2425
  %2428 = call float @dx.op.binary.f32(i32 36, float %2345, float 0.000000e+00), !dx.precise !23
  %2429 = call float @dx.op.unary.f32(i32 23, float %2349), !dx.precise !23
  %2430 = fsub float %2428, %2429
  %2431 = fadd float %2430, 0.000000e+00
  %2432 = fadd float %2377, %2430
  %2433 = fadd float %2378, %2430
  %2434 = fsub float %2431, %2419
  %2435 = fsub float %2432, %2419
  %2436 = fsub float %2433, %2419
  %2437 = call float @dx.op.unary.f32(i32 23, float %2427), !dx.precise !23
  %2438 = fsub float %2434, %2437
  %2439 = fsub float %2435, %2437
  %2440 = fsub float %2436, %2437
  %2441 = call float @dx.op.unary.f32(i32 21, float %2438), !dx.precise !23
  %2442 = call float @dx.op.unary.f32(i32 21, float %2439), !dx.precise !23
  %2443 = call float @dx.op.unary.f32(i32 21, float %2440), !dx.precise !23
  %2444 = fmul float %2312, %2441
  %2445 = fmul float %2313, %2441
  %2446 = fmul float %2314, %2441
  %2447 = fmul float %2302, %2442
  %2448 = fmul float %2303, %2442
  %2449 = fmul float %2304, %2442
  %2450 = fadd float %2444, %2447
  %2451 = fadd float %2445, %2448
  %2452 = fadd float %2446, %2449
  %2453 = fmul float %2315, %2443
  %2454 = fmul float %2316, %2443
  %2455 = fmul float %2317, %2443
  %2456 = fadd float %2450, %2453
  %2457 = fadd float %2451, %2454
  %2458 = fadd float %2452, %2455
  br label %2459
; <label>:2459
  %2460 = phi float [ %2400, %2386 ], [ %2456, %2413 ]
  %2461 = phi float [ %2401, %2386 ], [ %2457, %2413 ]
  %2462 = phi float [ %2402, %2386 ], [ %2458, %2413 ]
  %2463 = call float @dx.op.binary.f32(i32 35, float %2461, float %2462), !dx.precise !23
  %2464 = call float @dx.op.binary.f32(i32 35, float %2460, float %2463), !dx.precise !23
  %2465 = fsub float %2464, %2353
  %2466 = fcmp ogt float %2465, 0.000000e+00
  br i1 %2466, label %2467, label %2672, !dx.controlflow.hints !34
; <label>:2467
  %2468 = fsub float 1.000000e+00, %2353
  %2469 = call float @dx.op.binary.f32(i32 35, float %2468, float 0.000000e+00), !dx.precise !23
  %2470 = fcmp ogt float %2469, 0.000000e+00
  br i1 %2470, label %2471, label %2481
; <label>:2471
  %2472 = call float @dx.op.binary.f32(i32 35, float %2465, float %2469), !dx.precise !23
  %2473 = fdiv float %2465, %2472
  %2474 = fdiv float %2469, %2472
  %2475 = fmul float %2469, %2473
  %2476 = fmul float %2473, %2473
  %2477 = fmul float %2474, %2474
  %2478 = fadd float %2476, %2477
  %2479 = call float @dx.op.unary.f32(i32 25, float %2478), !dx.precise !23
  %2480 = fmul float %2475, %2479
  br label %2481
; <label>:2481
  %2482 = phi float [ %2480, %2471 ], [ 0.000000e+00, %2467 ]
  %2483 = call float @dx.op.binary.f32(i32 35, float %2353, float 0x380B38FB80000000), !dx.precise !23
  %2484 = fdiv float 1.000000e+00, %2483
  %2485 = fmul float %2482, %2484
  %2486 = fadd float %2485, 1.000000e+00
  %2487 = fmul float %2353, 0x3F1A36E2E0000000
  %2488 = fcmp ogt float %2465, %2487
  %2489 = fcmp ogt float %2353, 0x3D71979980000000
  %2490 = and i1 %2489, %2488
  br i1 %2490, label %2491, label %2500
; <label>:2491
  %2492 = call float @dx.op.binary.f32(i32 35, float %2486, float 0x3D71979980000000), !dx.precise !23
  %2493 = call float @dx.op.unary.f32(i32 23, float %2492), !dx.precise !23
  %2494 = fmul float %2464, %2484
  %2495 = call float @dx.op.unary.f32(i32 23, float %2494), !dx.precise !23
  %2496 = call float @dx.op.binary.f32(i32 35, float %2495, float 0x3E7AD7F2A0000000), !dx.precise !23
  %2497 = fdiv float %2493, %2496
  %2498 = call float @dx.op.binary.f32(i32 35, float %2497, float 0.000000e+00), !dx.precise !23
  %2499 = call float @dx.op.binary.f32(i32 36, float %2498, float 1.000000e+00), !dx.precise !23
  br label %2503
; <label>:2500
  %2501 = fdiv float %2482, %2465
  %2502 = call float @dx.op.unary.f32(i32 7, float %2501), !dx.precise !23
  br label %2503
; <label>:2503
  %2504 = phi float [ %2499, %2491 ], [ %2502, %2500 ]
  %2505 = fmul float %2377, %2504
  %2506 = fmul float %2378, %2504
  %2507 = call float @dx.op.unary.f32(i32 21, float %2505), !dx.precise !23
  %2508 = call float @dx.op.unary.f32(i32 21, float %2506), !dx.precise !23
  %2509 = fmul float %2308, %2507
  %2510 = fadd float %2320, %2509
  %2511 = fmul float %2321, %2508
  %2512 = fadd float %2510, %2511
  %2513 = fcmp ogt float %2512, 0x3BC79CA100000000
  br i1 %2513, label %2514, label %2585, !dx.controlflow.hints !35
; <label>:2514
  %2515 = fmul float %2302, %2507
  %2516 = fmul float %2303, %2507
  %2517 = fmul float %2304, %2507
  %2518 = fadd float %2312, %2515
  %2519 = fadd float %2313, %2516
  %2520 = fadd float %2314, %2517
  %2521 = fmul float %2315, %2508
  %2522 = fmul float %2316, %2508
  %2523 = fmul float %2317, %2508
  %2524 = fadd float %2518, %2521
  %2525 = fadd float %2519, %2522
  %2526 = fadd float %2520, %2523
  %2527 = fmul float %2486, %2512
  %2528 = fsub float %2524, %2527
  %2529 = fsub float %2525, %2527
  %2530 = fsub float %2526, %2527
  %2531 = fcmp ogt float %2529, %2528
  %2532 = select i1 %2531, float %2529, float %2528
  %2533 = select i1 %2531, float %2303, float %2302
  %2534 = select i1 %2531, float %2316, float %2315
  %2535 = fcmp ogt float %2530, %2532
  %2536 = select i1 %2535, float %2530, float %2532
  %2537 = select i1 %2535, float %2304, float %2533
  %2538 = select i1 %2535, float %2317, float %2534
  %2539 = fmul float %2308, %2486
  %2540 = fsub float %2537, %2539
  %2541 = fmul float %2321, %2486
  %2542 = fsub float %2538, %2541
  %2543 = fmul float %2377, %2507
  %2544 = fmul float %2378, %2508
  %2545 = fmul float %2543, %2540
  %2546 = fmul float %2544, %2542
  %2547 = fadd float %2545, %2546
  %2548 = fmul float %2377, %2543
  %2549 = fmul float %2548, %2540
  %2550 = fmul float %2378, %2544
  %2551 = fmul float %2550, %2542
  %2552 = fadd float %2549, %2551
  %2553 = fcmp ogt float %2547, 0.000000e+00
  br i1 %2553, label %2554, label %2585
; <label>:2554
  %2555 = fmul float %2547, %2547
  %2556 = fmul float %2536, 2.000000e+00
  %2557 = fmul float %2556, %2552
  %2558 = fsub float %2555, %2557
  %2559 = fcmp ult float %2558, 0.000000e+00
  br i1 %2559, label %2578, label %2560
; <label>:2560
  %2561 = call float @dx.op.unary.f32(i32 24, float %2558), !dx.precise !23
  %2562 = fadd float %2547, %2561
  %2563 = fcmp ogt float %2536, 0.000000e+00
  %2564 = fcmp olt float %2552, 0.000000e+00
  %2565 = and i1 %2563, %2564
  br i1 %2565, label %2566, label %2571
; <label>:2566
  %2567 = fmul float %2547, 2.000000e+00
  %2568 = call float @dx.op.binary.f32(i32 35, float %2561, float 0x39B4484C00000000), !dx.precise !23
  %2569 = fdiv float %2567, %2568
  %2570 = call float @dx.op.unary.f32(i32 7, float %2569), !dx.precise !23
  br label %2571
; <label>:2571
  %2572 = phi float [ %2570, %2566 ], [ 1.000000e+00, %2560 ]
  %2573 = fcmp ogt float %2562, 0x39B4484C00000000
  br i1 %2573, label %2574, label %2581
; <label>:2574
  %2575 = fmul float %2536, 0x4007154760000000
  %2576 = fmul float %2575, %2572
  %2577 = fdiv float %2576, %2562
  br label %2581
; <label>:2578
  %2579 = fmul float %2547, 0x3FF7154760000000
  %2580 = fdiv float %2579, %2552
  br label %2581
; <label>:2581
  %2582 = phi float [ %2580, %2578 ], [ %2577, %2574 ], [ 0.000000e+00, %2571 ]
  %2583 = fsub float %2504, %2582
  %2584 = call float @dx.op.unary.f32(i32 7, float %2583), !dx.precise !23
  br label %2585
; <label>:2585
  %2586 = phi float [ %2584, %2581 ], [ %2504, %2514 ], [ %2504, %2503 ]
  %2587 = fadd float %2586, -1.000000e+00
  %2588 = fadd float %2587, 1.000000e+00
  %2589 = fmul float %2377, %2588
  %2590 = fmul float %2378, %2588
  %2591 = call float @dx.op.unary.f32(i32 21, float %2589), !dx.precise !23
  %2592 = call float @dx.op.unary.f32(i32 21, float %2590), !dx.precise !23
  %2593 = fmul float %2308, %2591
  %2594 = fadd float %2320, %2593
  %2595 = fmul float %2321, %2592
  %2596 = fadd float %2594, %2595
  %2597 = fcmp ogt float %2596, 0x3BC79CA100000000
  br i1 %2597, label %2598, label %2615, !dx.controlflow.hints !36
; <label>:2598
  %2599 = fdiv float %2353, %2596
  %2600 = fmul float %2302, %2591
  %2601 = fmul float %2303, %2591
  %2602 = fmul float %2304, %2591
  %2603 = fadd float %2312, %2600
  %2604 = fadd float %2313, %2601
  %2605 = fadd float %2314, %2602
  %2606 = fmul float %2315, %2592
  %2607 = fmul float %2316, %2592
  %2608 = fmul float %2317, %2592
  %2609 = fadd float %2603, %2606
  %2610 = fadd float %2604, %2607
  %2611 = fadd float %2605, %2608
  %2612 = fmul float %2609, %2599
  %2613 = fmul float %2610, %2599
  %2614 = fmul float %2611, %2599
  br label %2672
; <label>:2615
  %2616 = fcmp ogt float %2320, 0.000000e+00
  br i1 %2616, label %2617, label %2619
; <label>:2617
  %2618 = call float @dx.op.unary.f32(i32 23, float %2320), !dx.precise !23
  br label %2619
; <label>:2619
  %2620 = phi float [ %2618, %2617 ], [ 0xC7EFFFFFE0000000, %2615 ]
  %2621 = call float @dx.op.unary.f32(i32 23, float %2308), !dx.precise !23
  %2622 = fcmp ogt float %2321, 0.000000e+00
  br i1 %2622, label %2623, label %2625
; <label>:2623
  %2624 = call float @dx.op.unary.f32(i32 23, float %2321), !dx.precise !23
  br label %2625
; <label>:2625
  %2626 = phi float [ %2624, %2623 ], [ 0xC7EFFFFFE0000000, %2619 ]
  %2627 = fmul float %2588, 0.000000e+00
  %2628 = fadd float %2627, %2620
  %2629 = fadd float %2589, %2621
  %2630 = fadd float %2590, %2626
  %2631 = call float @dx.op.binary.f32(i32 35, float %2629, float %2630), !dx.precise !23
  %2632 = call float @dx.op.binary.f32(i32 35, float %2628, float %2631), !dx.precise !23
  %2633 = fsub float %2628, %2632
  %2634 = fsub float %2629, %2632
  %2635 = fsub float %2630, %2632
  %2636 = call float @dx.op.unary.f32(i32 21, float %2633), !dx.precise !23
  %2637 = call float @dx.op.unary.f32(i32 21, float %2634), !dx.precise !23
  %2638 = call float @dx.op.unary.f32(i32 21, float %2635), !dx.precise !23
  %2639 = fadd float %2636, %2637
  %2640 = fadd float %2639, %2638
  %2641 = call float @dx.op.binary.f32(i32 36, float %2345, float 0.000000e+00), !dx.precise !23
  %2642 = call float @dx.op.unary.f32(i32 23, float %2349), !dx.precise !23
  %2643 = fsub float %2641, %2642
  %2644 = fadd float %2627, %2643
  %2645 = fadd float %2589, %2643
  %2646 = fadd float %2590, %2643
  %2647 = fsub float %2644, %2632
  %2648 = fsub float %2645, %2632
  %2649 = fsub float %2646, %2632
  %2650 = call float @dx.op.unary.f32(i32 23, float %2640), !dx.precise !23
  %2651 = fsub float %2647, %2650
  %2652 = fsub float %2648, %2650
  %2653 = fsub float %2649, %2650
  %2654 = call float @dx.op.unary.f32(i32 21, float %2651), !dx.precise !23
  %2655 = call float @dx.op.unary.f32(i32 21, float %2652), !dx.precise !23
  %2656 = call float @dx.op.unary.f32(i32 21, float %2653), !dx.precise !23
  %2657 = fmul float %2312, %2654
  %2658 = fmul float %2313, %2654
  %2659 = fmul float %2314, %2654
  %2660 = fmul float %2302, %2655
  %2661 = fmul float %2303, %2655
  %2662 = fmul float %2304, %2655
  %2663 = fadd float %2657, %2660
  %2664 = fadd float %2658, %2661
  %2665 = fadd float %2659, %2662
  %2666 = fmul float %2315, %2656
  %2667 = fmul float %2316, %2656
  %2668 = fmul float %2317, %2656
  %2669 = fadd float %2663, %2666
  %2670 = fadd float %2664, %2667
  %2671 = fadd float %2665, %2668
  br label %2672
; <label>:2672
  %2673 = phi float [ %2612, %2598 ], [ %2669, %2625 ], [ %2460, %2459 ]
  %2674 = phi float [ %2613, %2598 ], [ %2670, %2625 ], [ %2461, %2459 ]
  %2675 = phi float [ %2614, %2598 ], [ %2671, %2625 ], [ %2462, %2459 ]
  %2676 = call float @dx.op.unary.f32(i32 7, float %2673), !dx.precise !23
  %2677 = call float @dx.op.unary.f32(i32 7, float %2674), !dx.precise !23
  %2678 = call float @dx.op.unary.f32(i32 7, float %2675), !dx.precise !23
  %2679 = fmul float %2676, 0x3FFA915F00000000
  %2680 = call float @dx.op.tertiary.f32(i32 46, float 0xBFE2CDF4C0000000, float %2677, float %2679), !dx.precise !23
  %2681 = call float @dx.op.tertiary.f32(i32 46, float 0xBFB2A64B00000000, float %2678, float %2680), !dx.precise !23
  %2682 = fmul float %2676, 0xBFBFE28B00000000
  %2683 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF2205BA0000000, float %2677, float %2682), !dx.precise !23
  %2684 = call float @dx.op.tertiary.f32(i32 46, float 0xBF81198080000000, float %2678, float %2683), !dx.precise !23
  %2685 = fmul float %2676, 0xBF92961CC0000000
  %2686 = call float @dx.op.tertiary.f32(i32 46, float 0xBFB9BF89C0000000, float %2677, float %2685), !dx.precise !23
  %2687 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF1E65140000000, float %2678, float %2686), !dx.precise !23
  %2688 = fmul float %2088, %2681
  %2689 = fmul float %2088, %2684
  %2690 = fmul float %2088, %2687
  br label %2691
; <label>:2691
  %2692 = phi float [ %2358, %2357 ], [ %2688, %2672 ], [ 0.000000e+00, %2250 ]
  %2693 = phi float [ %2358, %2357 ], [ %2689, %2672 ], [ 0.000000e+00, %2250 ]
  %2694 = phi float [ %2358, %2357 ], [ %2690, %2672 ], [ 0.000000e+00, %2250 ]
  %2695 = fmul float %2692, 4.800000e+01
  %2696 = fmul float %2693, 4.800000e+01
  %2697 = fmul float %2694, 4.800000e+01
  %2698 = fmul float %2695, 0x3FE39E7E60000000
  %2699 = call float @dx.op.tertiary.f32(i32 46, float 0x3FD5BABF40000000, float %2696, float %2698), !dx.precise !23
  %2700 = call float @dx.op.tertiary.f32(i32 46, float 0x3FA8421D80000000, float %2697, float %2699), !dx.precise !23
  %2701 = fmul float %2695, 0x3FB1F83740000000
  %2702 = call float @dx.op.tertiary.f32(i32 46, float 0x3FED52C560000000, float %2696, float %2701), !dx.precise !23
  %2703 = call float @dx.op.tertiary.f32(i32 46, float 0x3F8B8CF180000000, float %2697, float %2702), !dx.precise !23
  %2704 = fmul float %2695, 0x3F951C4100000000
  %2705 = call float @dx.op.tertiary.f32(i32 46, float 0x3FBC0CC3E0000000, float %2696, float %2704), !dx.precise !23
  %2706 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEBD58560000000, float %2697, float %2705), !dx.precise !23
  %2707 = fcmp ogt float %232, 0.000000e+00
  br i1 %2707, label %2708, label %2891
; <label>:2708
  %2709 = fmul float %2700, 0x3FF069C720000000
  %2710 = call float @dx.op.tertiary.f32(i32 46, float 0xBF9488D240000000, float %2703, float %2709), !dx.precise !23
  %2711 = call float @dx.op.tertiary.f32(i32 46, float 0xBF77A40000000000, float %2706, float %2710), !dx.precise !23
  %2712 = fmul float %2700, 0xBF624DE8C0000000
  %2713 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF012C940000000, float %2703, float %2712), !dx.precise !23
  %2714 = call float @dx.op.tertiary.f32(i32 46, float 0xBF6344C000000000, float %2706, float %2713), !dx.precise !23
  %2715 = fmul float %2700, 0xBF7488E120000000
  %2716 = call float @dx.op.tertiary.f32(i32 46, float 0xBF99E5A3E0000000, float %2703, float %2715), !dx.precise !23
  %2717 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF07C1FA0000000, float %2706, float %2716), !dx.precise !23
  %2718 = fmul float %2711, 0x3FDA600000000000
  %2719 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE0C40000000000, float %2714, float %2718), !dx.precise !23
  %2720 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB0600000000000, float %2717, float %2719), !dx.precise !23
  %2721 = fmul float %2711, 0x3FC5580000000000
  %2722 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE70E0000000000, float %2714, float %2721), !dx.precise !23
  %2723 = call float @dx.op.tertiary.f32(i32 46, float 0x3FBCE00000000000, float %2717, float %2722), !dx.precise !23
  %2724 = fmul float %2711, 0x3F98C00000000000
  %2725 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB3500000000000, float %2714, float %2724), !dx.precise !23
  %2726 = call float @dx.op.tertiary.f32(i32 46, float 0x3FECD00000000000, float %2717, float %2725), !dx.precise !23
  %2727 = fmul float %2720, 0x4000AAAAA0000000
  %2728 = fmul float %2723, 0x4000AAAAA0000000
  %2729 = fmul float %2726, 0x4000AAAAA0000000
  %2730 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %2727), !dx.precise !23
  %2731 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %2728), !dx.precise !23
  %2732 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %2729), !dx.precise !23
  %2733 = call float @dx.op.binary.f32(i32 35, float %2730, float 0.000000e+00), !dx.precise !23
  %2734 = call float @dx.op.binary.f32(i32 35, float %2731, float 0.000000e+00), !dx.precise !23
  %2735 = call float @dx.op.binary.f32(i32 35, float %2732, float 0.000000e+00), !dx.precise !23
  %2736 = fmul float %2733, 0x3F1A36E2E0000000
  %2737 = fmul float %2734, 0x3F1A36E2E0000000
  %2738 = fmul float %2735, 0x3F1A36E2E0000000
  %2739 = call float @dx.op.unary.f32(i32 23, float %2736), !dx.precise !23
  %2740 = call float @dx.op.unary.f32(i32 23, float %2737), !dx.precise !23
  %2741 = call float @dx.op.unary.f32(i32 23, float %2738), !dx.precise !23
  %2742 = fmul float %2739, 0x3FC4640000000000
  %2743 = fmul float %2740, 0x3FC4640000000000
  %2744 = fmul float %2741, 0x3FC4640000000000
  %2745 = call float @dx.op.unary.f32(i32 21, float %2742), !dx.precise !23
  %2746 = call float @dx.op.unary.f32(i32 21, float %2743), !dx.precise !23
  %2747 = call float @dx.op.unary.f32(i32 21, float %2744), !dx.precise !23
  %2748 = fmul float %2745, 0x4032DA0000000000
  %2749 = fmul float %2746, 0x4032DA0000000000
  %2750 = fmul float %2747, 0x4032DA0000000000
  %2751 = fadd float %2748, 8.359375e-01
  %2752 = fadd float %2749, 8.359375e-01
  %2753 = fadd float %2750, 8.359375e-01
  %2754 = fmul float %2745, 1.868750e+01
  %2755 = fmul float %2746, 1.868750e+01
  %2756 = fmul float %2747, 1.868750e+01
  %2757 = fadd float %2754, 1.000000e+00
  %2758 = fadd float %2755, 1.000000e+00
  %2759 = fadd float %2756, 1.000000e+00
  %2760 = fdiv float %2751, %2757
  %2761 = fdiv float %2752, %2758
  %2762 = fdiv float %2753, %2759
  %2763 = call float @dx.op.unary.f32(i32 23, float %2760), !dx.precise !23
  %2764 = call float @dx.op.unary.f32(i32 23, float %2761), !dx.precise !23
  %2765 = call float @dx.op.unary.f32(i32 23, float %2762), !dx.precise !23
  %2766 = fmul float %2763, 7.884375e+01
  %2767 = fmul float %2764, 7.884375e+01
  %2768 = fmul float %2765, 7.884375e+01
  %2769 = call float @dx.op.unary.f32(i32 21, float %2766), !dx.precise !23
  %2770 = call float @dx.op.unary.f32(i32 21, float %2767), !dx.precise !23
  %2771 = call float @dx.op.unary.f32(i32 21, float %2768), !dx.precise !23
  %2772 = fmul float %2769, 5.000000e-01
  %2773 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %2770, float %2772), !dx.precise !23
  %2774 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %2771, float %2773), !dx.precise !23
  %2775 = fmul float %2769, 0x3FF9D20000000000
  %2776 = call float @dx.op.tertiary.f32(i32 46, float 0xC00A968000000000, float %2770, float %2775), !dx.precise !23
  %2777 = call float @dx.op.tertiary.f32(i32 46, float 0x3FFB5B0000000000, float %2771, float %2776), !dx.precise !23
  %2778 = fmul float %2769, 0x4011834000000000
  %2779 = call float @dx.op.tertiary.f32(i32 46, float 0xC010FB8000000000, float %2770, float %2778), !dx.precise !23
  %2780 = call float @dx.op.tertiary.f32(i32 46, float 0xBFC0F80000000000, float %2771, float %2779), !dx.precise !23
  %2781 = call float @dx.op.dot3.f32(i32 55, float %2700, float %2703, float %2706, float 0x3FD16C3200000000, float 0x3FE59213E0000000, float 0x3FAB7D3140000000), !dx.precise !23
  %2782 = call float @dx.op.binary.f32(i32 35, float 0x3E45798EE0000000, float %2781), !dx.precise !23
  %2783 = fdiv float %2782, 0x4013333340000000
  %2784 = call float @dx.op.unary.f32(i32 23, float %2783), !dx.precise !23
  %2785 = fsub float %242, %241
  %2786 = fsub float %2784, %241
  %2787 = fdiv float %2786, %2785
  %2788 = call float @dx.op.unary.f32(i32 7, float %2787), !dx.precise !23
  %2789 = fmul float %2788, 2.000000e+00
  %2790 = fsub float 3.000000e+00, %2789
  %2791 = fmul float %2788, %2790
  %2792 = fmul float %2788, %2791
  %2793 = fsub float %247, %246
  %2794 = fsub float %2784, %246
  %2795 = fdiv float %2794, %2793
  %2796 = call float @dx.op.unary.f32(i32 7, float %2795), !dx.precise !23
  %2797 = fmul float %2796, 2.000000e+00
  %2798 = fsub float 3.000000e+00, %2797
  %2799 = fmul float %2796, %2798
  %2800 = fmul float %2796, %2799
  %2801 = fsub float 1.000000e+00, %2800
  %2802 = fmul float %2792, %2801
  %2803 = fmul float %250, 0x3FD32E4120000000
  %2804 = fmul float %2777, %2777
  %2805 = fmul float %2780, %2780
  %2806 = fadd float %2804, %2805
  %2807 = call float @dx.op.unary.f32(i32 24, float %2806), !dx.precise !23
  %2808 = call float @dx.op.binary.f32(i32 35, float %2774, float %2803), !dx.precise !23
  %2809 = call float @dx.op.binary.f32(i32 35, float %2808, float 0x3F1A36E2E0000000), !dx.precise !23
  %2810 = fdiv float %2807, %2809
  %2811 = fsub float %237, %236
  %2812 = fsub float %2810, %236
  %2813 = fdiv float %2812, %2811
  %2814 = call float @dx.op.unary.f32(i32 7, float %2813), !dx.precise !23
  %2815 = fmul float %2814, 2.000000e+00
  %2816 = fsub float 3.000000e+00, %2815
  %2817 = fmul float %2814, %2816
  %2818 = fmul float %2814, %2817
  %2819 = fsub float 1.000000e+00, %2818
  %2820 = fmul float %232, %2802
  %2821 = fmul float %2820, %2819
  %2822 = fadd float %2821, 1.000000e+00
  %2823 = fmul float %2777, %2822
  %2824 = fmul float %2780, %2822
  %2825 = call float @dx.op.tertiary.f32(i32 46, float 0x3F81A19D60000000, float %2823, float %2774), !dx.precise !23
  %2826 = call float @dx.op.tertiary.f32(i32 46, float 0x3FBC6C7000000000, float %2824, float %2825), !dx.precise !23
  %2827 = call float @dx.op.tertiary.f32(i32 46, float 0xBF81A19D60000000, float %2823, float %2774), !dx.precise !23
  %2828 = call float @dx.op.tertiary.f32(i32 46, float 0xBFBC6C7000000000, float %2824, float %2827), !dx.precise !23
  %2829 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE1EBC6E0000000, float %2823, float %2774), !dx.precise !23
  %2830 = call float @dx.op.tertiary.f32(i32 46, float 0xBFD48527E0000000, float %2824, float %2829), !dx.precise !23
  %2831 = call float @dx.op.unary.f32(i32 7, float %2826), !dx.precise !23
  %2832 = call float @dx.op.unary.f32(i32 7, float %2828), !dx.precise !23
  %2833 = call float @dx.op.unary.f32(i32 7, float %2830), !dx.precise !23
  %2834 = call float @dx.op.unary.f32(i32 23, float %2831), !dx.precise !23
  %2835 = call float @dx.op.unary.f32(i32 23, float %2832), !dx.precise !23
  %2836 = call float @dx.op.unary.f32(i32 23, float %2833), !dx.precise !23
  %2837 = fmul float %2834, 0x3F89F9B580000000
  %2838 = fmul float %2835, 0x3F89F9B580000000
  %2839 = fmul float %2836, 0x3F89F9B580000000
  %2840 = call float @dx.op.unary.f32(i32 21, float %2837), !dx.precise !23
  %2841 = call float @dx.op.unary.f32(i32 21, float %2838), !dx.precise !23
  %2842 = call float @dx.op.unary.f32(i32 21, float %2839), !dx.precise !23
  %2843 = fadd float %2840, -8.359375e-01
  %2844 = fadd float %2841, -8.359375e-01
  %2845 = fadd float %2842, -8.359375e-01
  %2846 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %2843), !dx.precise !23
  %2847 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %2844), !dx.precise !23
  %2848 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %2845), !dx.precise !23
  %2849 = fmul float %2840, 1.868750e+01
  %2850 = fmul float %2841, 1.868750e+01
  %2851 = fmul float %2842, 1.868750e+01
  %2852 = fsub float 0x4032DA0000000000, %2849
  %2853 = fsub float 0x4032DA0000000000, %2850
  %2854 = fsub float 0x4032DA0000000000, %2851
  %2855 = fdiv float %2846, %2852
  %2856 = fdiv float %2847, %2853
  %2857 = fdiv float %2848, %2854
  %2858 = call float @dx.op.unary.f32(i32 23, float %2855), !dx.precise !23
  %2859 = call float @dx.op.unary.f32(i32 23, float %2856), !dx.precise !23
  %2860 = call float @dx.op.unary.f32(i32 23, float %2857), !dx.precise !23
  %2861 = fmul float %2858, 0x40191C0D60000000
  %2862 = fmul float %2859, 0x40191C0D60000000
  %2863 = fmul float %2860, 0x40191C0D60000000
  %2864 = call float @dx.op.unary.f32(i32 21, float %2861), !dx.precise !23
  %2865 = call float @dx.op.unary.f32(i32 21, float %2862), !dx.precise !23
  %2866 = call float @dx.op.unary.f32(i32 21, float %2863), !dx.precise !23
  %2867 = fmul float %2864, 1.000000e+04
  %2868 = fmul float %2865, 1.000000e+04
  %2869 = fmul float %2866, 1.000000e+04
  %2870 = fmul float %2867, 0x400B7E2BA0000000
  %2871 = call float @dx.op.tertiary.f32(i32 46, float 0xC0040D36C0000000, float %2868, float %2870), !dx.precise !23
  %2872 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB1E163C0000000, float %2869, float %2871), !dx.precise !23
  %2873 = fmul float %2867, 0xBFE9529260000000
  %2874 = call float @dx.op.tertiary.f32(i32 46, float 0x3FFFBCD3E0000000, float %2868, float %2873), !dx.precise !23
  %2875 = call float @dx.op.tertiary.f32(i32 46, float 0xBFC89C5520000000, float %2869, float %2874), !dx.precise !23
  %2876 = fmul float %2867, 0xBF9A929C40000000
  %2877 = call float @dx.op.tertiary.f32(i32 46, float 0xBFB95268C0000000, float %2868, float %2876), !dx.precise !23
  %2878 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF1FF7100000000, float %2869, float %2877), !dx.precise !23
  %2879 = fmul float %2872, 0x3FEF325720000000
  %2880 = call float @dx.op.tertiary.f32(i32 46, float 0x3F9411CAC0000000, float %2875, float %2879), !dx.precise !23
  %2881 = call float @dx.op.tertiary.f32(i32 46, float 0x3F768D5800000000, float %2878, float %2880), !dx.precise !23
  %2882 = fmul float %2872, 0x3F61DAC740000000
  %2883 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEFDB6D40000000, float %2875, float %2882), !dx.precise !23
  %2884 = call float @dx.op.tertiary.f32(i32 46, float 0x3F62B7F400000000, float %2878, float %2883), !dx.precise !23
  %2885 = fmul float %2872, 0x3F73A64540000000
  %2886 = call float @dx.op.tertiary.f32(i32 46, float 0x3F991EEBA0000000, float %2875, float %2885), !dx.precise !23
  %2887 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEF0FBC40000000, float %2878, float %2886), !dx.precise !23
  %2888 = fdiv float %2881, 0x4000AAAAA0000000
  %2889 = fdiv float %2884, 0x4000AAAAA0000000
  %2890 = fdiv float %2887, 0x4000AAAAA0000000
  br label %2891
; <label>:2891
  %2892 = phi float [ %2888, %2708 ], [ %2700, %2691 ]
  %2893 = phi float [ %2889, %2708 ], [ %2703, %2691 ]
  %2894 = phi float [ %2890, %2708 ], [ %2706, %2691 ]
  %2895 = fdiv float %2892, 4.800000e+01
  %2896 = fdiv float %2893, 4.800000e+01
  %2897 = fdiv float %2894, 4.800000e+01
  br label %4918
; <label>:2898
  %2899 = fmul float %205, %259
  %2900 = fmul float %206, %259
  %2901 = fmul float %207, %259
  %2902 = icmp eq i32 %36, 4
  %2903 = call float @dx.op.binary.f32(i32 36, float %2899, float %2900), !dx.precise !23
  %2904 = call float @dx.op.binary.f32(i32 36, float %2903, float %2901), !dx.precise !23
  %2905 = call float @dx.op.binary.f32(i32 35, float %2899, float %2900), !dx.precise !23
  %2906 = call float @dx.op.binary.f32(i32 35, float %2905, float %2901), !dx.precise !23
  %2907 = call float @dx.op.binary.f32(i32 35, float %2906, float 0x3DDB7CDFE0000000), !dx.precise !23
  %2908 = call float @dx.op.binary.f32(i32 35, float %2904, float 0x3DDB7CDFE0000000), !dx.precise !23
  %2909 = fsub float %2907, %2908
  %2910 = call float @dx.op.binary.f32(i32 35, float %2906, float 0x3F847AE140000000), !dx.precise !23
  %2911 = fdiv float %2909, %2910
  %2912 = fadd float %2911, 0xBFD99999A0000000
  %2913 = fdiv float %2912, 0x3FC99999A0000000
  %2914 = fmul float %2913, 5.000000e-01
  %2915 = call float @dx.op.unary.f32(i32 6, float %2914), !dx.precise !23
  %2916 = fsub float 1.000000e+00, %2915
  %2917 = call float @dx.op.binary.f32(i32 35, float %2916, float 0.000000e+00), !dx.precise !23
  %2918 = fcmp ogt float %2913, 0.000000e+00
  %2919 = fcmp olt float %2913, 0.000000e+00
  %2920 = zext i1 %2918 to i32
  %2921 = zext i1 %2919 to i32
  %2922 = sub nsw i32 %2920, %2921
  %2923 = sitofp i32 %2922 to float
  %2924 = fmul float %2917, %2917
  %2925 = fsub float 1.000000e+00, %2924
  %2926 = fmul float %2923, %2925
  %2927 = fadd float %2926, 1.000000e+00
  %2928 = fmul float %2927, 5.000000e-01
  %2929 = fmul float %2928, 0x3FA99999A0000000
  %2930 = fsub float %2901, %2900
  %2931 = fmul float %2901, %2930
  %2932 = fsub float %2900, %2899
  %2933 = fmul float %2900, %2932
  %2934 = fadd float %2931, %2933
  %2935 = fsub float %2899, %2901
  %2936 = fmul float %2899, %2935
  %2937 = fadd float %2936, %2934
  %2938 = call float @dx.op.binary.f32(i32 35, float %2937, float 0.000000e+00), !dx.precise !23
  %2939 = call float @dx.op.unary.f32(i32 24, float %2938), !dx.precise !23
  %2940 = fadd float %2901, %2900
  %2941 = fadd float %2899, %2940
  %2942 = fmul float %2939, 1.750000e+00
  %2943 = fadd float %2941, %2942
  %2944 = fdiv float %2943, 3.000000e+00
  %2945 = fcmp ugt float %2944, 0x3FAB4E81C0000000
  br i1 %2945, label %2946, label %2952
; <label>:2946
  %2947 = fcmp ult float %2944, 0x3FC47AE140000000
  br i1 %2947, label %2948, label %2952
; <label>:2948
  %2949 = fdiv float 0x3FB47AE140000000, %2944
  %2950 = fadd float %2949, -5.000000e-01
  %2951 = fmul float %2929, %2950
  br label %2952
; <label>:2952
  %2953 = phi float [ %2951, %2948 ], [ %2929, %2898 ], [ 0.000000e+00, %2946 ]
  %2954 = fmul float %229, %2953
  %2955 = fadd float %2954, 1.000000e+00
  %2956 = fmul float %2899, %2955
  %2957 = fmul float %2900, %2955
  %2958 = fmul float %2901, %2955
  %2959 = fcmp oeq float %2956, %2957
  %2960 = fcmp oeq float %2957, %2958
  %2961 = and i1 %2959, %2960
  br i1 %2961, label %2985, label %2962
; <label>:2962
  %2963 = fmul float %2956, 2.000000e+00
  %2964 = fsub float %2963, %2957
  %2965 = fsub float %2964, %2958
  %2966 = fsub float %2957, %2958
  %2967 = fmul float %2966, 0x3FFBB67AE0000000
  %2968 = fdiv float %2967, %2965
  %2969 = call float @dx.op.unary.f32(i32 17, float %2968), !dx.precise !23
  %2970 = fadd float %2969, 0x400921FB60000000
  %2971 = fadd float %2969, 0xC00921FB60000000
  %2972 = fcmp olt float %2965, 0.000000e+00
  %2973 = fcmp oeq float %2965, 0.000000e+00
  %2974 = fcmp oge float %2967, 0.000000e+00
  %2975 = fcmp olt float %2967, 0.000000e+00
  %2976 = and i1 %2974, %2972
  %2977 = select i1 %2976, float %2970, float %2969
  %2978 = and i1 %2975, %2972
  %2979 = select i1 %2978, float %2971, float %2977
  %2980 = and i1 %2975, %2973
  %2981 = and i1 %2974, %2973
  %2982 = fmul float %2979, 0x404CA5DC00000000
  %2983 = select i1 %2980, float -9.000000e+01, float %2982
  %2984 = select i1 %2981, float 9.000000e+01, float %2983
  br label %2985
; <label>:2985
  %2986 = phi float [ %2984, %2962 ], [ 0.000000e+00, %2952 ]
  %2987 = fcmp olt float %2986, 0.000000e+00
  %2988 = fadd float %2986, 3.600000e+02
  %2989 = select i1 %2987, float %2988, float %2986
  %2990 = call float @dx.op.binary.f32(i32 35, float %2989, float 0.000000e+00), !dx.precise !23
  %2991 = call float @dx.op.binary.f32(i32 36, float %2990, float 3.600000e+02), !dx.precise !23
  %2992 = fcmp olt float %2991, -1.800000e+02
  br i1 %2992, label %2993, label %2995
; <label>:2993
  %2994 = fadd float %2991, 3.600000e+02
  br label %2999
; <label>:2995
  %2996 = fcmp ogt float %2991, 1.800000e+02
  br i1 %2996, label %2997, label %2999
; <label>:2997
  %2998 = fadd float %2991, -3.600000e+02
  br label %2999
; <label>:2999
  %3000 = phi float [ %2994, %2993 ], [ %2998, %2997 ], [ %2991, %2995 ]
  %3001 = fcmp ogt float %3000, -6.750000e+01
  %3002 = fcmp olt float %3000, 6.750000e+01
  %3003 = and i1 %3001, %3002
  br i1 %3003, label %3004, label %3044
; <label>:3004
  %3005 = fadd float %3000, 6.750000e+01
  %3006 = fmul float %3005, 4.000000e+00
  %3007 = fdiv float %3006, 1.350000e+02
  %3008 = fptosi float %3007 to i32
  %3009 = sitofp i32 %3008 to float
  %3010 = fsub float %3007, %3009
  %3011 = fmul float %3010, %3010
  %3012 = fmul float %3010, %3011
  %3013 = icmp eq i32 %3008, 3
  br i1 %3013, label %3014, label %3022
; <label>:3014
  %3015 = fsub float -0.000000e+00, %3012
  %3016 = fdiv float %3015, 6.000000e+00
  %3017 = fmul float %3011, 5.000000e-01
  %3018 = fadd float %3017, %3016
  %3019 = fmul float %3010, 5.000000e-01
  %3020 = fsub float %3018, %3019
  %3021 = fadd float %3020, 0x3FC5555560000000
  br label %3041
; <label>:3022
  %3023 = icmp eq i32 %3008, 2
  br i1 %3023, label %3024, label %3028
; <label>:3024
  %3025 = fmul float %3012, 5.000000e-01
  %3026 = fsub float %3025, %3011
  %3027 = fadd float %3026, 0x3FE5555560000000
  br label %3041
; <label>:3028
  %3029 = icmp eq i32 %3008, 1
  br i1 %3029, label %3030, label %3037
; <label>:3030
  %3031 = fmul float %3012, 5.000000e-01
  %3032 = fmul float %3011, 5.000000e-01
  %3033 = fsub float %3032, %3031
  %3034 = fmul float %3010, 5.000000e-01
  %3035 = fadd float %3034, %3033
  %3036 = fadd float %3035, 0x3FC5555560000000
  br label %3041
; <label>:3037
  %3038 = icmp eq i32 %3008, 0
  %3039 = fdiv float %3012, 6.000000e+00
  %3040 = select i1 %3038, float %3039, float 0.000000e+00
  br label %3041
; <label>:3041
  %3042 = phi float [ %3021, %3014 ], [ %3027, %3024 ], [ %3036, %3030 ], [ %3040, %3037 ]
  %3043 = fmul float %3042, 1.500000e+00
  br label %3044
; <label>:3044
  %3045 = phi float [ %3043, %3041 ], [ 0.000000e+00, %2999 ]
  %3046 = fmul float %2911, %3045
  %3047 = fsub float 0x3F9EB851E0000000, %2956
  %3048 = fmul float %3047, %3046
  %3049 = fmul float %3048, 0x3FC70A3D80000000
  %3050 = fmul float %226, %3049
  %3051 = fadd float %2956, %3050
  %3052 = call float @dx.op.binary.f32(i32 35, float %3051, float 0.000000e+00), !dx.precise !23
  %3053 = call float @dx.op.binary.f32(i32 35, float %2957, float 0.000000e+00), !dx.precise !23
  %3054 = call float @dx.op.binary.f32(i32 35, float %2958, float 0.000000e+00), !dx.precise !23
  %3055 = fmul float %3052, 0x3FF7391880000000
  %3056 = call float @dx.op.tertiary.f32(i32 46, float 0xBFCE45FC00000000, float %3053, float %3055), !dx.precise !23
  %3057 = call float @dx.op.tertiary.f32(i32 46, float 0xBFCB82C780000000, float %3054, float %3056), !dx.precise !23
  %3058 = fmul float %3052, 0xBFB3990600000000
  %3059 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF2D1D640000000, float %3053, float %3058), !dx.precise !23
  %3060 = call float @dx.op.tertiary.f32(i32 46, float 0xBFB9845C60000000, float %3054, float %3059), !dx.precise !23
  %3061 = fmul float %3052, 0x3F81080E80000000
  %3062 = call float @dx.op.tertiary.f32(i32 46, float 0xBF78B57B80000000, float %3053, float %3061), !dx.precise !23
  %3063 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEFED4AC0000000, float %3054, float %3062), !dx.precise !23
  %3064 = call float @dx.op.binary.f32(i32 35, float %3057, float 0.000000e+00), !dx.precise !23
  %3065 = call float @dx.op.binary.f32(i32 35, float %3060, float 0.000000e+00), !dx.precise !23
  %3066 = call float @dx.op.binary.f32(i32 35, float %3063, float 0.000000e+00), !dx.precise !23
  %3067 = call float @dx.op.binary.f32(i32 36, float %3064, float 6.550400e+04), !dx.precise !23
  %3068 = call float @dx.op.binary.f32(i32 36, float %3065, float 6.550400e+04), !dx.precise !23
  %3069 = call float @dx.op.binary.f32(i32 36, float %3066, float 6.550400e+04), !dx.precise !23
  %3070 = fmul float %3067, 0x3FEF1185C0000000
  %3071 = call float @dx.op.tertiary.f32(i32 46, float 0x3F9B9C4460000000, float %3068, float %3070), !dx.precise !23
  %3072 = call float @dx.op.tertiary.f32(i32 46, float 0x3F6197CD40000000, float %3069, float %3071), !dx.precise !23
  %3073 = fmul float %3067, 0x3F864D13A0000000
  %3074 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEF953360000000, float %3068, float %3073), !dx.precise !23
  %3075 = call float @dx.op.tertiary.f32(i32 46, float 0x3F6197CD40000000, float %3069, float %3074), !dx.precise !23
  %3076 = call float @dx.op.tertiary.f32(i32 46, float 0x3F9B9C4460000000, float %3068, float %3073), !dx.precise !23
  %3077 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEEC9EAA0000000, float %3069, float %3076), !dx.precise !23
  br i1 %2902, label %3078, label %3235
; <label>:3078
  %3079 = fcmp ogt float %3072, 0.000000e+00
  %3080 = select i1 %3079, float %3072, float 0x3F10000000000000
  %3081 = call float @dx.op.unary.f32(i32 23, float %3080), !dx.precise !23
  %3082 = fmul float %3081, 0x3FD3441360000000
  %3083 = fcmp ugt float %3082, 0xC0150A6C00000000
  br i1 %3083, label %3084, label %3127
; <label>:3084
  %3085 = fcmp olt float %3082, 0x4012B1FBE0000000
  br i1 %3085, label %3086, label %3127
; <label>:3086
  %3087 = fcmp olt float %3082, 0xBFE7D4CEC0000000
  br i1 %3087, label %3088, label %3092
; <label>:3088
  %3089 = fadd float %3082, 0x40150A6C00000000
  %3090 = fmul float %3089, 3.000000e+00
  %3091 = fdiv float %3090, 0x40120FD220000000
  br label %3096
; <label>:3092
  %3093 = fadd float %3082, 0x3FE7D4CEC0000000
  %3094 = fmul float %3093, 3.000000e+00
  %3095 = fdiv float %3094, 0x4015AC95C0000000
  br label %3096
; <label>:3096
  %3097 = phi float [ %3091, %3088 ], [ %3095, %3092 ]
  %3098 = fptosi float %3097 to i32
  %3099 = sitofp i32 %3098 to float
  %3100 = fsub float %3097, %3099
  %3101 = icmp eq i32 %3098, 0
  br i1 %3087, label %3102, label %3108
; <label>:3102
  br i1 %3101, label %3113, label %3103
; <label>:3103
  %3104 = icmp eq i32 %3098, 1
  %3105 = select i1 %3104, float -4.000000e+00, float 0xC009424EA0000000
  %3106 = select i1 %3104, float 0xC009424EA0000000, float 0xBFDF0E5600000000
  %3107 = select i1 %3104, float 0xBFDF0E5600000000, float 0x3FFD904FE0000000
  br label %3113
; <label>:3108
  br i1 %3101, label %3113, label %3109
; <label>:3109
  %3110 = icmp eq i32 %3098, 1
  %3111 = select i1 %3110, float 0x4000A5F360000000, float 0x400D585180000000
  %3112 = select i1 %3110, float 0x400D585180000000, float 4.000000e+00
  br label %3113
; <label>:3113
  %3114 = phi float [ -4.000000e+00, %3102 ], [ 0xBFE6FE58E0000000, %3108 ], [ %3105, %3103 ], [ %3111, %3109 ]
  %3115 = phi float [ -4.000000e+00, %3102 ], [ 0x4000A5F360000000, %3108 ], [ %3106, %3103 ], [ %3112, %3109 ]
  %3116 = phi float [ 0xC009424EA0000000, %3102 ], [ 0x400D585180000000, %3108 ], [ %3107, %3103 ], [ 4.000000e+00, %3109 ]
  %3117 = fmul float %3114, 5.000000e-01
  %3118 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %3115, float %3117), !dx.precise !23
  %3119 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3116, float %3118), !dx.precise !23
  %3120 = fsub float -0.000000e+00, %3114
  %3121 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %3115, float %3120), !dx.precise !23
  %3122 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3116, float %3121), !dx.precise !23
  %3123 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3115, float %3117), !dx.precise !23
  %3124 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3116, float %3123), !dx.precise !23
  %3125 = fmul float %3100, %3100
  %3126 = call float @dx.op.dot3.f32(i32 55, float %3125, float %3100, float 1.000000e+00, float %3119, float %3122, float %3124), !dx.precise !23
  br label %3127
; <label>:3127
  %3128 = phi float [ %3126, %3113 ], [ -4.000000e+00, %3078 ], [ 4.000000e+00, %3084 ]
  %3129 = fmul float %3128, 0x400A934F00000000
  %3130 = call float @dx.op.unary.f32(i32 21, float %3129), !dx.precise !23
  %3131 = fcmp ogt float %3075, 0.000000e+00
  %3132 = select i1 %3131, float %3075, float 0x3F10000000000000
  %3133 = call float @dx.op.unary.f32(i32 23, float %3132), !dx.precise !23
  %3134 = fmul float %3133, 0x3FD3441360000000
  %3135 = fcmp ugt float %3134, 0xC0150A6C00000000
  br i1 %3135, label %3136, label %3179
; <label>:3136
  %3137 = fcmp olt float %3134, 0x4012B1FBE0000000
  br i1 %3137, label %3138, label %3179
; <label>:3138
  %3139 = fcmp olt float %3134, 0xBFE7D4CEC0000000
  br i1 %3139, label %3140, label %3144
; <label>:3140
  %3141 = fadd float %3134, 0x40150A6C00000000
  %3142 = fmul float %3141, 3.000000e+00
  %3143 = fdiv float %3142, 0x40120FD220000000
  br label %3148
; <label>:3144
  %3145 = fadd float %3134, 0x3FE7D4CEC0000000
  %3146 = fmul float %3145, 3.000000e+00
  %3147 = fdiv float %3146, 0x4015AC95C0000000
  br label %3148
; <label>:3148
  %3149 = phi float [ %3143, %3140 ], [ %3147, %3144 ]
  %3150 = fptosi float %3149 to i32
  %3151 = sitofp i32 %3150 to float
  %3152 = fsub float %3149, %3151
  %3153 = icmp eq i32 %3150, 0
  br i1 %3139, label %3154, label %3160
; <label>:3154
  br i1 %3153, label %3165, label %3155
; <label>:3155
  %3156 = icmp eq i32 %3150, 1
  %3157 = select i1 %3156, float -4.000000e+00, float 0xC009424EA0000000
  %3158 = select i1 %3156, float 0xC009424EA0000000, float 0xBFDF0E5600000000
  %3159 = select i1 %3156, float 0xBFDF0E5600000000, float 0x3FFD904FE0000000
  br label %3165
; <label>:3160
  br i1 %3153, label %3165, label %3161
; <label>:3161
  %3162 = icmp eq i32 %3150, 1
  %3163 = select i1 %3162, float 0x4000A5F360000000, float 0x400D585180000000
  %3164 = select i1 %3162, float 0x400D585180000000, float 4.000000e+00
  br label %3165
; <label>:3165
  %3166 = phi float [ -4.000000e+00, %3154 ], [ 0xBFE6FE58E0000000, %3160 ], [ %3157, %3155 ], [ %3163, %3161 ]
  %3167 = phi float [ -4.000000e+00, %3154 ], [ 0x4000A5F360000000, %3160 ], [ %3158, %3155 ], [ %3164, %3161 ]
  %3168 = phi float [ 0xC009424EA0000000, %3154 ], [ 0x400D585180000000, %3160 ], [ %3159, %3155 ], [ 4.000000e+00, %3161 ]
  %3169 = fmul float %3166, 5.000000e-01
  %3170 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %3167, float %3169), !dx.precise !23
  %3171 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3168, float %3170), !dx.precise !23
  %3172 = fsub float -0.000000e+00, %3166
  %3173 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %3167, float %3172), !dx.precise !23
  %3174 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3168, float %3173), !dx.precise !23
  %3175 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3167, float %3169), !dx.precise !23
  %3176 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3168, float %3175), !dx.precise !23
  %3177 = fmul float %3152, %3152
  %3178 = call float @dx.op.dot3.f32(i32 55, float %3177, float %3152, float 1.000000e+00, float %3171, float %3174, float %3176), !dx.precise !23
  br label %3179
; <label>:3179
  %3180 = phi float [ %3178, %3165 ], [ -4.000000e+00, %3127 ], [ 4.000000e+00, %3136 ]
  %3181 = fmul float %3180, 0x400A934F00000000
  %3182 = call float @dx.op.unary.f32(i32 21, float %3181), !dx.precise !23
  %3183 = fcmp ogt float %3077, 0.000000e+00
  %3184 = select i1 %3183, float %3077, float 0x3F10000000000000
  %3185 = call float @dx.op.unary.f32(i32 23, float %3184), !dx.precise !23
  %3186 = fmul float %3185, 0x3FD3441360000000
  %3187 = fcmp ugt float %3186, 0xC0150A6C00000000
  br i1 %3187, label %3188, label %3231
; <label>:3188
  %3189 = fcmp olt float %3186, 0x4012B1FBE0000000
  br i1 %3189, label %3190, label %3231
; <label>:3190
  %3191 = fcmp olt float %3186, 0xBFE7D4CEC0000000
  br i1 %3191, label %3192, label %3196
; <label>:3192
  %3193 = fadd float %3186, 0x40150A6C00000000
  %3194 = fmul float %3193, 3.000000e+00
  %3195 = fdiv float %3194, 0x40120FD220000000
  br label %3200
; <label>:3196
  %3197 = fadd float %3186, 0x3FE7D4CEC0000000
  %3198 = fmul float %3197, 3.000000e+00
  %3199 = fdiv float %3198, 0x4015AC95C0000000
  br label %3200
; <label>:3200
  %3201 = phi float [ %3195, %3192 ], [ %3199, %3196 ]
  %3202 = fptosi float %3201 to i32
  %3203 = sitofp i32 %3202 to float
  %3204 = fsub float %3201, %3203
  %3205 = icmp eq i32 %3202, 0
  br i1 %3191, label %3206, label %3212
; <label>:3206
  br i1 %3205, label %3217, label %3207
; <label>:3207
  %3208 = icmp eq i32 %3202, 1
  %3209 = select i1 %3208, float -4.000000e+00, float 0xC009424EA0000000
  %3210 = select i1 %3208, float 0xC009424EA0000000, float 0xBFDF0E5600000000
  %3211 = select i1 %3208, float 0xBFDF0E5600000000, float 0x3FFD904FE0000000
  br label %3217
; <label>:3212
  br i1 %3205, label %3217, label %3213
; <label>:3213
  %3214 = icmp eq i32 %3202, 1
  %3215 = select i1 %3214, float 0x4000A5F360000000, float 0x400D585180000000
  %3216 = select i1 %3214, float 0x400D585180000000, float 4.000000e+00
  br label %3217
; <label>:3217
  %3218 = phi float [ -4.000000e+00, %3206 ], [ 0xBFE6FE58E0000000, %3212 ], [ %3209, %3207 ], [ %3215, %3213 ]
  %3219 = phi float [ -4.000000e+00, %3206 ], [ 0x4000A5F360000000, %3212 ], [ %3210, %3207 ], [ %3216, %3213 ]
  %3220 = phi float [ 0xC009424EA0000000, %3206 ], [ 0x400D585180000000, %3212 ], [ %3211, %3207 ], [ 4.000000e+00, %3213 ]
  %3221 = fmul float %3218, 5.000000e-01
  %3222 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %3219, float %3221), !dx.precise !23
  %3223 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3220, float %3222), !dx.precise !23
  %3224 = fsub float -0.000000e+00, %3218
  %3225 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %3219, float %3224), !dx.precise !23
  %3226 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3220, float %3225), !dx.precise !23
  %3227 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3219, float %3221), !dx.precise !23
  %3228 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3220, float %3227), !dx.precise !23
  %3229 = fmul float %3204, %3204
  %3230 = call float @dx.op.dot3.f32(i32 55, float %3229, float %3204, float 1.000000e+00, float %3223, float %3226, float %3228), !dx.precise !23
  br label %3231
; <label>:3231
  %3232 = phi float [ %3230, %3217 ], [ -4.000000e+00, %3179 ], [ 4.000000e+00, %3188 ]
  %3233 = fmul float %3232, 0x400A934F00000000
  %3234 = call float @dx.op.unary.f32(i32 21, float %3233), !dx.precise !23
  br label %3235
; <label>:3235
  %3236 = phi float [ %3130, %3231 ], [ %3072, %3044 ]
  %3237 = phi float [ %3182, %3231 ], [ %3075, %3044 ]
  %3238 = phi float [ %3234, %3231 ], [ %3077, %3044 ]
  br i1 %2902, label %4323, label %3239
; <label>:3239
  %3240 = fdiv float 1.000000e+00, %214
  %3241 = fdiv float 0x3F1A36E2E0000000, %253
  %3242 = call float @dx.op.unary.f32(i32 23, float %3241), !dx.precise !23
  %3243 = fmul float %3240, %3242
  %3244 = call float @dx.op.unary.f32(i32 21, float %3243), !dx.precise !23
  %3245 = fmul float %3244, 4.800000e+01
  %3246 = fsub float 0x3F9CD03140000000, %3245
  %3247 = fdiv float 0x3FA8DEF2E0000000, %3246
  %3248 = fdiv float %256, %253
  %3249 = call float @dx.op.unary.f32(i32 23, float %3248), !dx.precise !23
  %3250 = fmul float %3240, %3249
  %3251 = call float @dx.op.unary.f32(i32 21, float %3250), !dx.precise !23
  %3252 = fmul float %3251, 4.800000e+01
  %3253 = fdiv float %3252, 4.800000e+01
  %3254 = call float @dx.op.unary.f32(i32 23, float %3253), !dx.precise !23
  %3255 = fmul float %3254, 0x3FD3441360000000
  %3256 = fmul float %3255, 1.150000e+01
  %3257 = fdiv float %3256, 0x40028CD160000000
  %3258 = fadd float %3257, 6.500000e+00
  %3259 = fmul float %3253, 0x4047FD70A0000000
  %3260 = fadd float %3259, 0x3F947AE140000000
  %3261 = fdiv float %3260, 0x4013333340000000
  %3262 = call float @dx.op.unary.f32(i32 23, float %3261), !dx.precise !23
  %3263 = fmul float %3262, 0x3FD3441360000000
  %3264 = call float @dx.op.unary.f32(i32 21, float %3258), !dx.precise !23
  %3265 = fmul float %3264, 0x3FC70A3D80000000
  %3266 = fcmp ogt float %3265, 0.000000e+00
  %3267 = select i1 %3266, float %3265, float 0x3F10000000000000
  %3268 = call float @dx.op.unary.f32(i32 23, float %3267), !dx.precise !23
  %3269 = fmul float %3268, 0x3FD3441360000000
  %3270 = fcmp ugt float %3269, 0xC0150A6C00000000
  br i1 %3270, label %3271, label %3314
; <label>:3271
  %3272 = fcmp olt float %3269, 0x4012B1FBE0000000
  br i1 %3272, label %3273, label %3314
; <label>:3273
  %3274 = fcmp olt float %3269, 0xBFE7D4CEC0000000
  br i1 %3274, label %3275, label %3279
; <label>:3275
  %3276 = fadd float %3269, 0x40150A6C00000000
  %3277 = fmul float %3276, 3.000000e+00
  %3278 = fdiv float %3277, 0x40120FD220000000
  br label %3283
; <label>:3279
  %3280 = fadd float %3269, 0x3FE7D4CEC0000000
  %3281 = fmul float %3280, 3.000000e+00
  %3282 = fdiv float %3281, 0x4015AC95C0000000
  br label %3283
; <label>:3283
  %3284 = phi float [ %3278, %3275 ], [ %3282, %3279 ]
  %3285 = fptosi float %3284 to i32
  %3286 = sitofp i32 %3285 to float
  %3287 = fsub float %3284, %3286
  %3288 = icmp eq i32 %3285, 0
  br i1 %3274, label %3289, label %3295
; <label>:3289
  br i1 %3288, label %3300, label %3290
; <label>:3290
  %3291 = icmp eq i32 %3285, 1
  %3292 = select i1 %3291, float -4.000000e+00, float 0xC009424EA0000000
  %3293 = select i1 %3291, float 0xC009424EA0000000, float 0xBFDF0E5600000000
  %3294 = select i1 %3291, float 0xBFDF0E5600000000, float 0x3FFD904FE0000000
  br label %3300
; <label>:3295
  br i1 %3288, label %3300, label %3296
; <label>:3296
  %3297 = icmp eq i32 %3285, 1
  %3298 = select i1 %3297, float 0x4000A5F360000000, float 0x400D585180000000
  %3299 = select i1 %3297, float 0x400D585180000000, float 4.000000e+00
  br label %3300
; <label>:3300
  %3301 = phi float [ -4.000000e+00, %3289 ], [ 0xBFE6FE58E0000000, %3295 ], [ %3292, %3290 ], [ %3298, %3296 ]
  %3302 = phi float [ -4.000000e+00, %3289 ], [ 0x4000A5F360000000, %3295 ], [ %3293, %3290 ], [ %3299, %3296 ]
  %3303 = phi float [ 0xC009424EA0000000, %3289 ], [ 0x400D585180000000, %3295 ], [ %3294, %3290 ], [ 4.000000e+00, %3296 ]
  %3304 = fmul float %3301, 5.000000e-01
  %3305 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %3302, float %3304), !dx.precise !23
  %3306 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3303, float %3305), !dx.precise !23
  %3307 = fsub float -0.000000e+00, %3301
  %3308 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %3302, float %3307), !dx.precise !23
  %3309 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3303, float %3308), !dx.precise !23
  %3310 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3302, float %3304), !dx.precise !23
  %3311 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3303, float %3310), !dx.precise !23
  %3312 = fmul float %3287, %3287
  %3313 = call float @dx.op.dot3.f32(i32 55, float %3312, float %3287, float 1.000000e+00, float %3306, float %3309, float %3311), !dx.precise !23
  br label %3314
; <label>:3314
  %3315 = phi float [ %3313, %3300 ], [ -4.000000e+00, %3239 ], [ 4.000000e+00, %3271 ]
  %3316 = fmul float %3315, 0x400A934F00000000
  %3317 = call float @dx.op.unary.f32(i32 21, float %3316), !dx.precise !23
  %3318 = fdiv float %3317, 0x4013333340000000
  %3319 = call float @dx.op.unary.f32(i32 23, float %3318), !dx.precise !23
  %3320 = fmul float %3319, 0x3FD3441360000000
  %3321 = call float @dx.op.binary.f32(i32 36, float %3258, float 0x40204906E0000000), !dx.precise !23
  %3322 = call float @dx.op.unary.f32(i32 21, float %3321), !dx.precise !23
  %3323 = fmul float %3322, 0x3FC70A3D80000000
  %3324 = fcmp ogt float %3323, 0.000000e+00
  %3325 = select i1 %3324, float %3323, float 0x3F10000000000000
  %3326 = call float @dx.op.unary.f32(i32 23, float %3325), !dx.precise !23
  %3327 = fmul float %3326, 0x3FD3441360000000
  %3328 = fcmp ugt float %3327, 0xC0150A6C00000000
  br i1 %3328, label %3329, label %3372
; <label>:3329
  %3330 = fcmp olt float %3327, 0x4012B1FBE0000000
  br i1 %3330, label %3331, label %3372
; <label>:3331
  %3332 = fcmp olt float %3327, 0xBFE7D4CEC0000000
  br i1 %3332, label %3333, label %3337
; <label>:3333
  %3334 = fadd float %3327, 0x40150A6C00000000
  %3335 = fmul float %3334, 3.000000e+00
  %3336 = fdiv float %3335, 0x40120FD220000000
  br label %3341
; <label>:3337
  %3338 = fadd float %3327, 0x3FE7D4CEC0000000
  %3339 = fmul float %3338, 3.000000e+00
  %3340 = fdiv float %3339, 0x4015AC95C0000000
  br label %3341
; <label>:3341
  %3342 = phi float [ %3336, %3333 ], [ %3340, %3337 ]
  %3343 = fptosi float %3342 to i32
  %3344 = sitofp i32 %3343 to float
  %3345 = fsub float %3342, %3344
  %3346 = icmp eq i32 %3343, 0
  br i1 %3332, label %3347, label %3353
; <label>:3347
  br i1 %3346, label %3358, label %3348
; <label>:3348
  %3349 = icmp eq i32 %3343, 1
  %3350 = select i1 %3349, float -4.000000e+00, float 0xC009424EA0000000
  %3351 = select i1 %3349, float 0xC009424EA0000000, float 0xBFDF0E5600000000
  %3352 = select i1 %3349, float 0xBFDF0E5600000000, float 0x3FFD904FE0000000
  br label %3358
; <label>:3353
  br i1 %3346, label %3358, label %3354
; <label>:3354
  %3355 = icmp eq i32 %3343, 1
  %3356 = select i1 %3355, float 0x4000A5F360000000, float 0x400D585180000000
  %3357 = select i1 %3355, float 0x400D585180000000, float 4.000000e+00
  br label %3358
; <label>:3358
  %3359 = phi float [ -4.000000e+00, %3347 ], [ 0xBFE6FE58E0000000, %3353 ], [ %3350, %3348 ], [ %3356, %3354 ]
  %3360 = phi float [ -4.000000e+00, %3347 ], [ 0x4000A5F360000000, %3353 ], [ %3351, %3348 ], [ %3357, %3354 ]
  %3361 = phi float [ 0xC009424EA0000000, %3347 ], [ 0x400D585180000000, %3353 ], [ %3352, %3348 ], [ 4.000000e+00, %3354 ]
  %3362 = fmul float %3359, 5.000000e-01
  %3363 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %3360, float %3362), !dx.precise !23
  %3364 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3361, float %3363), !dx.precise !23
  %3365 = fsub float -0.000000e+00, %3359
  %3366 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %3360, float %3365), !dx.precise !23
  %3367 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3361, float %3366), !dx.precise !23
  %3368 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3360, float %3362), !dx.precise !23
  %3369 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3361, float %3368), !dx.precise !23
  %3370 = fmul float %3345, %3345
  %3371 = call float @dx.op.dot3.f32(i32 55, float %3370, float %3345, float 1.000000e+00, float %3364, float %3367, float %3369), !dx.precise !23
  br label %3372
; <label>:3372
  %3373 = phi float [ %3371, %3358 ], [ -4.000000e+00, %3314 ], [ 4.000000e+00, %3329 ]
  %3374 = fmul float %3373, 0x400A934F00000000
  %3375 = call float @dx.op.unary.f32(i32 21, float %3374), !dx.precise !23
  %3376 = fdiv float %3375, 0x4013333340000000
  %3377 = call float @dx.op.unary.f32(i32 23, float %3376), !dx.precise !23
  %3378 = fmul float %3377, 0x3FD3441360000000
  %3379 = fcmp olt float %3378, %3320
  br i1 %3379, label %3380, label %3431
; <label>:3380
  %3381 = fdiv float %3320, %3263
  %3382 = fadd float %3381, 0xBFF13B13C0000000
  %3383 = fdiv float %3382, 0x3FF3E8B440000000
  %3384 = call float @dx.op.binary.f32(i32 36, float %3383, float 1.000000e+00), !dx.precise !23
  %3385 = fmul float %3384, 0x3FB6C0CEE0000000
  %3386 = fsub float 0xBFB3B13B20000000, %3385
  %3387 = fmul float %3384, 0x3FB6C0CCE0000000
  %3388 = fadd float %3387, 0x3FB3B13B20000000
  %3389 = fmul float %3384, 0x3FCCA52240000000
  %3390 = fadd float %3389, 0x3FCD89D8C0000000
  %3391 = fmul float %3384, 0x3FD41E3380000000
  %3392 = fadd float %3391, 0x3FD89D8A00000000
  %3393 = fmul float %3384, 0x3FD3332780000000
  %3394 = fadd float %3393, 0x3FE13B13C0000000
  %3395 = fmul float %3384, 0x3FCCCB3180000000
  %3396 = fadd float %3395, 0x3FE62762A0000000
  %3397 = fmul float %3384, 0x3FBE8AC400000000
  %3398 = fadd float %3397, 0x3FEB13B140000000
  %3399 = fmul float %3378, 7.000000e+00
  %3400 = fdiv float %3399, %3320
  %3401 = fptosi float %3400 to i32
  %3402 = icmp eq i32 %3401, 0
  br i1 %3402, label %3415, label %3403
; <label>:3403
  %3404 = icmp eq i32 %3401, 1
  br i1 %3404, label %3415, label %3405
; <label>:3405
  %3406 = icmp eq i32 %3401, 2
  br i1 %3406, label %3415, label %3407
; <label>:3407
  %3408 = icmp eq i32 %3401, 3
  br i1 %3408, label %3415, label %3409
; <label>:3409
  %3410 = icmp eq i32 %3401, 4
  br i1 %3410, label %3415, label %3411
; <label>:3411
  %3412 = icmp eq i32 %3401, 5
  %3413 = select i1 %3412, float %3396, float %3398
  %3414 = select i1 %3412, float %3398, float 1.000000e+00
  br label %3415
; <label>:3415
  %3416 = phi float [ %3386, %3380 ], [ %3388, %3403 ], [ %3390, %3405 ], [ %3392, %3407 ], [ %3394, %3409 ], [ %3413, %3411 ]
  %3417 = phi float [ %3388, %3380 ], [ %3390, %3403 ], [ %3392, %3405 ], [ %3394, %3407 ], [ %3396, %3409 ], [ %3414, %3411 ]
  %3418 = phi float [ %3390, %3380 ], [ %3392, %3403 ], [ %3394, %3405 ], [ %3396, %3407 ], [ %3398, %3409 ], [ 1.000000e+00, %3411 ]
  %3419 = fmul float %3416, 5.000000e-01
  %3420 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %3417, float %3419), !dx.precise !23
  %3421 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3418, float %3420), !dx.precise !23
  %3422 = fsub float -0.000000e+00, %3416
  %3423 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %3417, float %3422), !dx.precise !23
  %3424 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3418, float %3423), !dx.precise !23
  %3425 = fmul float %3421, 2.000000e+00
  %3426 = sitofp i32 %3401 to float
  %3427 = fsub float %3400, %3426
  %3428 = fmul float %3427, %3425
  %3429 = fadd float %3428, %3424
  %3430 = fmul float %3400, %3429
  br label %3431
; <label>:3431
  %3432 = phi float [ %3430, %3415 ], [ 0.000000e+00, %3372 ]
  %3433 = fdiv float %3378, %3263
  %3434 = fmul float %3432, 5.000000e-01
  %3435 = fsub float 7.000000e+00, %3434
  %3436 = fdiv float %3435, 6.500000e+00
  %3437 = call float @dx.op.binary.f32(i32 35, float %3436, float %3432), !dx.precise !23
  %3438 = fsub float %3433, %3437
  %3439 = fsub float 0x400291E400000000, %3437
  %3440 = fdiv float %3438, %3439
  %3441 = call float @dx.op.binary.f32(i32 36, float %3440, float 1.000000e+00), !dx.precise !23
  %3442 = fmul float %3437, -5.000000e-01
  %3443 = fdiv float %3442, 7.000000e+00
  %3444 = fsub float 0xBFC5390500000000, %3443
  %3445 = fmul float %3441, %3444
  %3446 = fadd float %3443, %3445
  %3447 = fmul float %3437, 5.000000e-01
  %3448 = fdiv float %3447, 7.000000e+00
  %3449 = fsub float 0x3FC5390400000000, %3448
  %3450 = fmul float %3441, %3449
  %3451 = fadd float %3448, %3450
  %3452 = fmul float %3437, 1.500000e+00
  %3453 = fdiv float %3452, 7.000000e+00
  %3454 = fsub float 0x3FDD177D80000000, %3453
  %3455 = fmul float %3441, %3454
  %3456 = fadd float %3453, %3455
  %3457 = fmul float %3437, 2.500000e+00
  %3458 = fdiv float %3457, 7.000000e+00
  %3459 = fsub float 0x3FE65DDEC0000000, %3458
  %3460 = fmul float %3441, %3459
  %3461 = fadd float %3458, %3460
  %3462 = fmul float %3437, 3.500000e+00
  %3463 = fdiv float %3462, 7.000000e+00
  %3464 = fsub float 0x3FEAD4A780000000, %3463
  %3465 = fmul float %3441, %3464
  %3466 = fadd float %3463, %3465
  %3467 = fmul float %3437, 4.500000e+00
  %3468 = fdiv float %3467, 7.000000e+00
  %3469 = fsub float 0x3FED5A2F00000000, %3468
  %3470 = fmul float %3441, %3469
  %3471 = fadd float %3468, %3470
  %3472 = fmul float %3437, 5.500000e+00
  %3473 = fdiv float %3472, 7.000000e+00
  %3474 = fsub float 0x3FEEE509C0000000, %3473
  %3475 = fmul float %3441, %3474
  %3476 = fadd float %3473, %3475
  %3477 = fdiv float %3434, 7.000000e+00
  %3478 = fsub float 1.000000e+00, %3477
  %3479 = fadd float %3477, 1.000000e+00
  %3480 = fmul float %3263, %3446
  %3481 = fadd float %3480, 0x3FE5CCBA80000000
  %3482 = fmul float %3263, %3451
  %3483 = fadd float %3482, 0x3FE5CCBA80000000
  %3484 = fmul float %3263, %3456
  %3485 = fadd float %3484, 0x3FE5CCBA80000000
  %3486 = fmul float %3263, %3461
  %3487 = fadd float %3486, 0x3FE5CCBA80000000
  %3488 = fmul float %3263, %3466
  %3489 = fadd float %3488, 0x3FE5CCBA80000000
  %3490 = fmul float %3263, %3471
  %3491 = fadd float %3490, 0x3FE5CCBA80000000
  %3492 = fmul float %3263, %3476
  %3493 = fadd float %3492, 0x3FE5CCBA80000000
  %3494 = fmul float %3263, %3478
  %3495 = fadd float %3494, 0x3FE5CCBA80000000
  %3496 = fmul float %3263, %3479
  %3497 = fadd float %3496, 0x3FE5CCBA80000000
  %3498 = fadd float %3378, 0x3FE5CCBA80000000
  %3499 = fcmp olt float %3236, 0x3F804AAF80000000
  br i1 %3499, label %3500, label %3507
; <label>:3500
  %3501 = fdiv float %3236, 0x3F804AAF80000000
  %3502 = call float @dx.op.unary.f32(i32 23, float %3501), !dx.precise !23
  %3503 = fmul float %3247, %3502
  %3504 = call float @dx.op.unary.f32(i32 21, float %3503), !dx.precise !23
  %3505 = fmul float %3246, %3504
  %3506 = fadd float %3245, %3505
  br label %3638
; <label>:3507
  %3508 = fcmp ogt float %3236, 0.000000e+00
  %3509 = select i1 %3508, float %3236, float 0x3F10000000000000
  %3510 = call float @dx.op.unary.f32(i32 23, float %3509), !dx.precise !23
  %3511 = fmul float %3510, 0x3FD3441360000000
  %3512 = fcmp ugt float %3511, 0xC0150A6C00000000
  br i1 %3512, label %3513, label %3556
; <label>:3513
  %3514 = fcmp olt float %3511, 0x4012B1FBE0000000
  br i1 %3514, label %3515, label %3556
; <label>:3515
  %3516 = fcmp olt float %3511, 0xBFE7D4CEC0000000
  br i1 %3516, label %3517, label %3521
; <label>:3517
  %3518 = fadd float %3511, 0x40150A6C00000000
  %3519 = fmul float %3518, 3.000000e+00
  %3520 = fdiv float %3519, 0x40120FD220000000
  br label %3525
; <label>:3521
  %3522 = fadd float %3511, 0x3FE7D4CEC0000000
  %3523 = fmul float %3522, 3.000000e+00
  %3524 = fdiv float %3523, 0x4015AC95C0000000
  br label %3525
; <label>:3525
  %3526 = phi float [ %3520, %3517 ], [ %3524, %3521 ]
  %3527 = fptosi float %3526 to i32
  %3528 = sitofp i32 %3527 to float
  %3529 = fsub float %3526, %3528
  %3530 = icmp eq i32 %3527, 0
  br i1 %3516, label %3531, label %3537
; <label>:3531
  br i1 %3530, label %3542, label %3532
; <label>:3532
  %3533 = icmp eq i32 %3527, 1
  %3534 = select i1 %3533, float -4.000000e+00, float 0xC009424EA0000000
  %3535 = select i1 %3533, float 0xC009424EA0000000, float 0xBFDF0E5600000000
  %3536 = select i1 %3533, float 0xBFDF0E5600000000, float 0x3FFD904FE0000000
  br label %3542
; <label>:3537
  br i1 %3530, label %3542, label %3538
; <label>:3538
  %3539 = icmp eq i32 %3527, 1
  %3540 = select i1 %3539, float 0x4000A5F360000000, float 0x400D585180000000
  %3541 = select i1 %3539, float 0x400D585180000000, float 4.000000e+00
  br label %3542
; <label>:3542
  %3543 = phi float [ -4.000000e+00, %3531 ], [ 0xBFE6FE58E0000000, %3537 ], [ %3534, %3532 ], [ %3540, %3538 ]
  %3544 = phi float [ -4.000000e+00, %3531 ], [ 0x4000A5F360000000, %3537 ], [ %3535, %3532 ], [ %3541, %3538 ]
  %3545 = phi float [ 0xC009424EA0000000, %3531 ], [ 0x400D585180000000, %3537 ], [ %3536, %3532 ], [ 4.000000e+00, %3538 ]
  %3546 = fmul float %3543, 5.000000e-01
  %3547 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %3544, float %3546), !dx.precise !23
  %3548 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3545, float %3547), !dx.precise !23
  %3549 = fsub float -0.000000e+00, %3543
  %3550 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %3544, float %3549), !dx.precise !23
  %3551 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3545, float %3550), !dx.precise !23
  %3552 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3544, float %3546), !dx.precise !23
  %3553 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3545, float %3552), !dx.precise !23
  %3554 = fmul float %3529, %3529
  %3555 = call float @dx.op.dot3.f32(i32 55, float %3554, float %3529, float 1.000000e+00, float %3548, float %3551, float %3553), !dx.precise !23
  br label %3556
; <label>:3556
  %3557 = phi float [ %3555, %3542 ], [ -4.000000e+00, %3507 ], [ 4.000000e+00, %3513 ]
  %3558 = fmul float %3557, 0x400A934F00000000
  %3559 = call float @dx.op.unary.f32(i32 21, float %3558), !dx.precise !23
  %3560 = fcmp ogt float %3559, 0.000000e+00
  %3561 = select i1 %3560, float %3559, float 0x3F10000000000000
  %3562 = call float @dx.op.unary.f32(i32 23, float %3561), !dx.precise !23
  %3563 = fmul float %3562, 0x3FD3441360000000
  %3564 = fcmp ugt float %3563, 0xC004533280000000
  br i1 %3564, label %3565, label %3632
; <label>:3565
  %3566 = fcmp olt float %3563, %3498
  br i1 %3566, label %3567, label %3626
; <label>:3567
  %3568 = fcmp olt float %3563, 0x3FE5CCBA40000000
  br i1 %3568, label %3569, label %3573
; <label>:3569
  %3570 = fadd float %3563, 0x4004533280000000
  %3571 = fmul float %3570, 7.000000e+00
  %3572 = fdiv float %3571, 0x4009C66100000000
  br label %3578
; <label>:3573
  %3574 = fadd float %3563, 0xBFE5CCBA40000000
  %3575 = fmul float %3574, 7.000000e+00
  %3576 = fadd float %3498, 0xBFE5CCBA40000000
  %3577 = fdiv float %3575, %3576
  br label %3578
; <label>:3578
  %3579 = phi float [ %3572, %3569 ], [ %3577, %3573 ]
  %3580 = fptosi float %3579 to i32
  %3581 = sitofp i32 %3580 to float
  %3582 = fsub float %3579, %3581
  %3583 = icmp eq i32 %3580, 0
  br i1 %3568, label %3584, label %3598
; <label>:3584
  br i1 %3583, label %3612, label %3585
; <label>:3585
  %3586 = icmp eq i32 %3580, 1
  br i1 %3586, label %3612, label %3587
; <label>:3587
  %3588 = icmp eq i32 %3580, 2
  br i1 %3588, label %3612, label %3589
; <label>:3589
  %3590 = icmp eq i32 %3580, 3
  br i1 %3590, label %3612, label %3591
; <label>:3591
  %3592 = icmp eq i32 %3580, 4
  br i1 %3592, label %3612, label %3593
; <label>:3593
  %3594 = icmp eq i32 %3580, 5
  %3595 = select i1 %3594, float 0xBFDCAC0840000000, float 0x3F75379FA0000000
  %3596 = select i1 %3594, float 0x3F75379FA0000000, float 0x3FDCDEF440000000
  %3597 = select i1 %3594, float 0x3FDCDEF440000000, float 0x3FED29FAC0000000
  br label %3612
; <label>:3598
  br i1 %3583, label %3612, label %3599
; <label>:3599
  %3600 = icmp eq i32 %3580, 1
  br i1 %3600, label %3612, label %3601
; <label>:3601
  %3602 = icmp eq i32 %3580, 2
  br i1 %3602, label %3612, label %3603
; <label>:3603
  %3604 = icmp eq i32 %3580, 3
  br i1 %3604, label %3612, label %3605
; <label>:3605
  %3606 = icmp eq i32 %3580, 4
  br i1 %3606, label %3612, label %3607
; <label>:3607
  %3608 = icmp eq i32 %3580, 5
  %3609 = select i1 %3608, float %3491, float %3493
  %3610 = select i1 %3608, float %3493, float %3495
  %3611 = select i1 %3608, float %3495, float %3497
  br label %3612
; <label>:3612
  %3613 = phi float [ 0xBFFB2EFB20000000, %3584 ], [ 0xBFFB2EFB20000000, %3585 ], [ 0xBFF7A57A80000000, %3587 ], [ 0xBFF3AA64C0000000, %3589 ], [ 0xBFEBAC7100000000, %3591 ], [ %3595, %3593 ], [ %3481, %3598 ], [ %3483, %3599 ], [ %3485, %3601 ], [ %3487, %3603 ], [ %3489, %3605 ], [ %3609, %3607 ]
  %3614 = phi float [ 0xBFFB2EFB20000000, %3584 ], [ 0xBFF7A57A80000000, %3585 ], [ 0xBFF3AA64C0000000, %3587 ], [ 0xBFEBAC7100000000, %3589 ], [ 0xBFDCAC0840000000, %3591 ], [ %3596, %3593 ], [ %3483, %3598 ], [ %3485, %3599 ], [ %3487, %3601 ], [ %3489, %3603 ], [ %3491, %3605 ], [ %3610, %3607 ]
  %3615 = phi float [ 0xBFF7A57A80000000, %3584 ], [ 0xBFF3AA64C0000000, %3585 ], [ 0xBFEBAC7100000000, %3587 ], [ 0xBFDCAC0840000000, %3589 ], [ 0x3F75379FA0000000, %3591 ], [ %3597, %3593 ], [ %3485, %3598 ], [ %3487, %3599 ], [ %3489, %3601 ], [ %3491, %3603 ], [ %3493, %3605 ], [ %3611, %3607 ]
  %3616 = fmul float %3613, 5.000000e-01
  %3617 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %3614, float %3616), !dx.precise !23
  %3618 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3615, float %3617), !dx.precise !23
  %3619 = fsub float -0.000000e+00, %3613
  %3620 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %3614, float %3619), !dx.precise !23
  %3621 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3615, float %3620), !dx.precise !23
  %3622 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3614, float %3616), !dx.precise !23
  %3623 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3615, float %3622), !dx.precise !23
  %3624 = fmul float %3582, %3582
  %3625 = call float @dx.op.dot3.f32(i32 55, float %3624, float %3582, float 1.000000e+00, float %3618, float %3621, float %3623), !dx.precise !23
  br label %3632
; <label>:3626
  %3627 = fsub float %3563, %3498
  %3628 = fmul float %3627, 0.000000e+00
  %3629 = fadd float %3495, %3497
  %3630 = fmul float %3629, 5.000000e-01
  %3631 = fadd float %3630, %3628
  br label %3632
; <label>:3632
  %3633 = phi float [ %3625, %3612 ], [ %3631, %3626 ], [ 0xBFFB2EFB20000000, %3556 ]
  %3634 = fmul float %3633, 0x400A934F00000000
  %3635 = call float @dx.op.unary.f32(i32 21, float %3634), !dx.precise !23
  %3636 = fadd float %3635, 0xBF947AE140000000
  %3637 = fmul float %3636, 0x3FF001B520000000
  br label %3638
; <label>:3638
  %3639 = phi float [ %3506, %3500 ], [ %3637, %3632 ]
  %3640 = fcmp olt float %3237, 0x3F804AAF80000000
  br i1 %3640, label %3641, label %3648
; <label>:3641
  %3642 = fdiv float %3237, 0x3F804AAF80000000
  %3643 = call float @dx.op.unary.f32(i32 23, float %3642), !dx.precise !23
  %3644 = fmul float %3247, %3643
  %3645 = call float @dx.op.unary.f32(i32 21, float %3644), !dx.precise !23
  %3646 = fmul float %3246, %3645
  %3647 = fadd float %3245, %3646
  br label %3779
; <label>:3648
  %3649 = fcmp ogt float %3237, 0.000000e+00
  %3650 = select i1 %3649, float %3237, float 0x3F10000000000000
  %3651 = call float @dx.op.unary.f32(i32 23, float %3650), !dx.precise !23
  %3652 = fmul float %3651, 0x3FD3441360000000
  %3653 = fcmp ugt float %3652, 0xC0150A6C00000000
  br i1 %3653, label %3654, label %3697
; <label>:3654
  %3655 = fcmp olt float %3652, 0x4012B1FBE0000000
  br i1 %3655, label %3656, label %3697
; <label>:3656
  %3657 = fcmp olt float %3652, 0xBFE7D4CEC0000000
  br i1 %3657, label %3658, label %3662
; <label>:3658
  %3659 = fadd float %3652, 0x40150A6C00000000
  %3660 = fmul float %3659, 3.000000e+00
  %3661 = fdiv float %3660, 0x40120FD220000000
  br label %3666
; <label>:3662
  %3663 = fadd float %3652, 0x3FE7D4CEC0000000
  %3664 = fmul float %3663, 3.000000e+00
  %3665 = fdiv float %3664, 0x4015AC95C0000000
  br label %3666
; <label>:3666
  %3667 = phi float [ %3661, %3658 ], [ %3665, %3662 ]
  %3668 = fptosi float %3667 to i32
  %3669 = sitofp i32 %3668 to float
  %3670 = fsub float %3667, %3669
  %3671 = icmp eq i32 %3668, 0
  br i1 %3657, label %3672, label %3678
; <label>:3672
  br i1 %3671, label %3683, label %3673
; <label>:3673
  %3674 = icmp eq i32 %3668, 1
  %3675 = select i1 %3674, float -4.000000e+00, float 0xC009424EA0000000
  %3676 = select i1 %3674, float 0xC009424EA0000000, float 0xBFDF0E5600000000
  %3677 = select i1 %3674, float 0xBFDF0E5600000000, float 0x3FFD904FE0000000
  br label %3683
; <label>:3678
  br i1 %3671, label %3683, label %3679
; <label>:3679
  %3680 = icmp eq i32 %3668, 1
  %3681 = select i1 %3680, float 0x4000A5F360000000, float 0x400D585180000000
  %3682 = select i1 %3680, float 0x400D585180000000, float 4.000000e+00
  br label %3683
; <label>:3683
  %3684 = phi float [ -4.000000e+00, %3672 ], [ 0xBFE6FE58E0000000, %3678 ], [ %3675, %3673 ], [ %3681, %3679 ]
  %3685 = phi float [ -4.000000e+00, %3672 ], [ 0x4000A5F360000000, %3678 ], [ %3676, %3673 ], [ %3682, %3679 ]
  %3686 = phi float [ 0xC009424EA0000000, %3672 ], [ 0x400D585180000000, %3678 ], [ %3677, %3673 ], [ 4.000000e+00, %3679 ]
  %3687 = fmul float %3684, 5.000000e-01
  %3688 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %3685, float %3687), !dx.precise !23
  %3689 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3686, float %3688), !dx.precise !23
  %3690 = fsub float -0.000000e+00, %3684
  %3691 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %3685, float %3690), !dx.precise !23
  %3692 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3686, float %3691), !dx.precise !23
  %3693 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3685, float %3687), !dx.precise !23
  %3694 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3686, float %3693), !dx.precise !23
  %3695 = fmul float %3670, %3670
  %3696 = call float @dx.op.dot3.f32(i32 55, float %3695, float %3670, float 1.000000e+00, float %3689, float %3692, float %3694), !dx.precise !23
  br label %3697
; <label>:3697
  %3698 = phi float [ %3696, %3683 ], [ -4.000000e+00, %3648 ], [ 4.000000e+00, %3654 ]
  %3699 = fmul float %3698, 0x400A934F00000000
  %3700 = call float @dx.op.unary.f32(i32 21, float %3699), !dx.precise !23
  %3701 = fcmp ogt float %3700, 0.000000e+00
  %3702 = select i1 %3701, float %3700, float 0x3F10000000000000
  %3703 = call float @dx.op.unary.f32(i32 23, float %3702), !dx.precise !23
  %3704 = fmul float %3703, 0x3FD3441360000000
  %3705 = fcmp ugt float %3704, 0xC004533280000000
  br i1 %3705, label %3706, label %3773
; <label>:3706
  %3707 = fcmp olt float %3704, %3498
  br i1 %3707, label %3708, label %3767
; <label>:3708
  %3709 = fcmp olt float %3704, 0x3FE5CCBA40000000
  br i1 %3709, label %3710, label %3714
; <label>:3710
  %3711 = fadd float %3704, 0x4004533280000000
  %3712 = fmul float %3711, 7.000000e+00
  %3713 = fdiv float %3712, 0x4009C66100000000
  br label %3719
; <label>:3714
  %3715 = fadd float %3704, 0xBFE5CCBA40000000
  %3716 = fmul float %3715, 7.000000e+00
  %3717 = fadd float %3498, 0xBFE5CCBA40000000
  %3718 = fdiv float %3716, %3717
  br label %3719
; <label>:3719
  %3720 = phi float [ %3713, %3710 ], [ %3718, %3714 ]
  %3721 = fptosi float %3720 to i32
  %3722 = sitofp i32 %3721 to float
  %3723 = fsub float %3720, %3722
  %3724 = icmp eq i32 %3721, 0
  br i1 %3709, label %3725, label %3739
; <label>:3725
  br i1 %3724, label %3753, label %3726
; <label>:3726
  %3727 = icmp eq i32 %3721, 1
  br i1 %3727, label %3753, label %3728
; <label>:3728
  %3729 = icmp eq i32 %3721, 2
  br i1 %3729, label %3753, label %3730
; <label>:3730
  %3731 = icmp eq i32 %3721, 3
  br i1 %3731, label %3753, label %3732
; <label>:3732
  %3733 = icmp eq i32 %3721, 4
  br i1 %3733, label %3753, label %3734
; <label>:3734
  %3735 = icmp eq i32 %3721, 5
  %3736 = select i1 %3735, float 0xBFDCAC0840000000, float 0x3F75379FA0000000
  %3737 = select i1 %3735, float 0x3F75379FA0000000, float 0x3FDCDEF440000000
  %3738 = select i1 %3735, float 0x3FDCDEF440000000, float 0x3FED29FAC0000000
  br label %3753
; <label>:3739
  br i1 %3724, label %3753, label %3740
; <label>:3740
  %3741 = icmp eq i32 %3721, 1
  br i1 %3741, label %3753, label %3742
; <label>:3742
  %3743 = icmp eq i32 %3721, 2
  br i1 %3743, label %3753, label %3744
; <label>:3744
  %3745 = icmp eq i32 %3721, 3
  br i1 %3745, label %3753, label %3746
; <label>:3746
  %3747 = icmp eq i32 %3721, 4
  br i1 %3747, label %3753, label %3748
; <label>:3748
  %3749 = icmp eq i32 %3721, 5
  %3750 = select i1 %3749, float %3491, float %3493
  %3751 = select i1 %3749, float %3493, float %3495
  %3752 = select i1 %3749, float %3495, float %3497
  br label %3753
; <label>:3753
  %3754 = phi float [ 0xBFFB2EFB20000000, %3725 ], [ 0xBFFB2EFB20000000, %3726 ], [ 0xBFF7A57A80000000, %3728 ], [ 0xBFF3AA64C0000000, %3730 ], [ 0xBFEBAC7100000000, %3732 ], [ %3736, %3734 ], [ %3481, %3739 ], [ %3483, %3740 ], [ %3485, %3742 ], [ %3487, %3744 ], [ %3489, %3746 ], [ %3750, %3748 ]
  %3755 = phi float [ 0xBFFB2EFB20000000, %3725 ], [ 0xBFF7A57A80000000, %3726 ], [ 0xBFF3AA64C0000000, %3728 ], [ 0xBFEBAC7100000000, %3730 ], [ 0xBFDCAC0840000000, %3732 ], [ %3737, %3734 ], [ %3483, %3739 ], [ %3485, %3740 ], [ %3487, %3742 ], [ %3489, %3744 ], [ %3491, %3746 ], [ %3751, %3748 ]
  %3756 = phi float [ 0xBFF7A57A80000000, %3725 ], [ 0xBFF3AA64C0000000, %3726 ], [ 0xBFEBAC7100000000, %3728 ], [ 0xBFDCAC0840000000, %3730 ], [ 0x3F75379FA0000000, %3732 ], [ %3738, %3734 ], [ %3485, %3739 ], [ %3487, %3740 ], [ %3489, %3742 ], [ %3491, %3744 ], [ %3493, %3746 ], [ %3752, %3748 ]
  %3757 = fmul float %3754, 5.000000e-01
  %3758 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %3755, float %3757), !dx.precise !23
  %3759 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3756, float %3758), !dx.precise !23
  %3760 = fsub float -0.000000e+00, %3754
  %3761 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %3755, float %3760), !dx.precise !23
  %3762 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3756, float %3761), !dx.precise !23
  %3763 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3755, float %3757), !dx.precise !23
  %3764 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3756, float %3763), !dx.precise !23
  %3765 = fmul float %3723, %3723
  %3766 = call float @dx.op.dot3.f32(i32 55, float %3765, float %3723, float 1.000000e+00, float %3759, float %3762, float %3764), !dx.precise !23
  br label %3773
; <label>:3767
  %3768 = fsub float %3704, %3498
  %3769 = fmul float %3768, 0.000000e+00
  %3770 = fadd float %3495, %3497
  %3771 = fmul float %3770, 5.000000e-01
  %3772 = fadd float %3771, %3769
  br label %3773
; <label>:3773
  %3774 = phi float [ %3766, %3753 ], [ %3772, %3767 ], [ 0xBFFB2EFB20000000, %3697 ]
  %3775 = fmul float %3774, 0x400A934F00000000
  %3776 = call float @dx.op.unary.f32(i32 21, float %3775), !dx.precise !23
  %3777 = fadd float %3776, 0xBF947AE140000000
  %3778 = fmul float %3777, 0x3FF001B520000000
  br label %3779
; <label>:3779
  %3780 = phi float [ %3647, %3641 ], [ %3778, %3773 ]
  %3781 = fcmp olt float %3238, 0x3F804AAF80000000
  br i1 %3781, label %3782, label %3789
; <label>:3782
  %3783 = fdiv float %3238, 0x3F804AAF80000000
  %3784 = call float @dx.op.unary.f32(i32 23, float %3783), !dx.precise !23
  %3785 = fmul float %3247, %3784
  %3786 = call float @dx.op.unary.f32(i32 21, float %3785), !dx.precise !23
  %3787 = fmul float %3246, %3786
  %3788 = fadd float %3245, %3787
  br label %3920
; <label>:3789
  %3790 = fcmp ogt float %3238, 0.000000e+00
  %3791 = select i1 %3790, float %3238, float 0x3F10000000000000
  %3792 = call float @dx.op.unary.f32(i32 23, float %3791), !dx.precise !23
  %3793 = fmul float %3792, 0x3FD3441360000000
  %3794 = fcmp ugt float %3793, 0xC0150A6C00000000
  br i1 %3794, label %3795, label %3838
; <label>:3795
  %3796 = fcmp olt float %3793, 0x4012B1FBE0000000
  br i1 %3796, label %3797, label %3838
; <label>:3797
  %3798 = fcmp olt float %3793, 0xBFE7D4CEC0000000
  br i1 %3798, label %3799, label %3803
; <label>:3799
  %3800 = fadd float %3793, 0x40150A6C00000000
  %3801 = fmul float %3800, 3.000000e+00
  %3802 = fdiv float %3801, 0x40120FD220000000
  br label %3807
; <label>:3803
  %3804 = fadd float %3793, 0x3FE7D4CEC0000000
  %3805 = fmul float %3804, 3.000000e+00
  %3806 = fdiv float %3805, 0x4015AC95C0000000
  br label %3807
; <label>:3807
  %3808 = phi float [ %3802, %3799 ], [ %3806, %3803 ]
  %3809 = fptosi float %3808 to i32
  %3810 = sitofp i32 %3809 to float
  %3811 = fsub float %3808, %3810
  %3812 = icmp eq i32 %3809, 0
  br i1 %3798, label %3813, label %3819
; <label>:3813
  br i1 %3812, label %3824, label %3814
; <label>:3814
  %3815 = icmp eq i32 %3809, 1
  %3816 = select i1 %3815, float -4.000000e+00, float 0xC009424EA0000000
  %3817 = select i1 %3815, float 0xC009424EA0000000, float 0xBFDF0E5600000000
  %3818 = select i1 %3815, float 0xBFDF0E5600000000, float 0x3FFD904FE0000000
  br label %3824
; <label>:3819
  br i1 %3812, label %3824, label %3820
; <label>:3820
  %3821 = icmp eq i32 %3809, 1
  %3822 = select i1 %3821, float 0x4000A5F360000000, float 0x400D585180000000
  %3823 = select i1 %3821, float 0x400D585180000000, float 4.000000e+00
  br label %3824
; <label>:3824
  %3825 = phi float [ -4.000000e+00, %3813 ], [ 0xBFE6FE58E0000000, %3819 ], [ %3816, %3814 ], [ %3822, %3820 ]
  %3826 = phi float [ -4.000000e+00, %3813 ], [ 0x4000A5F360000000, %3819 ], [ %3817, %3814 ], [ %3823, %3820 ]
  %3827 = phi float [ 0xC009424EA0000000, %3813 ], [ 0x400D585180000000, %3819 ], [ %3818, %3814 ], [ 4.000000e+00, %3820 ]
  %3828 = fmul float %3825, 5.000000e-01
  %3829 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %3826, float %3828), !dx.precise !23
  %3830 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3827, float %3829), !dx.precise !23
  %3831 = fsub float -0.000000e+00, %3825
  %3832 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %3826, float %3831), !dx.precise !23
  %3833 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3827, float %3832), !dx.precise !23
  %3834 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3826, float %3828), !dx.precise !23
  %3835 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3827, float %3834), !dx.precise !23
  %3836 = fmul float %3811, %3811
  %3837 = call float @dx.op.dot3.f32(i32 55, float %3836, float %3811, float 1.000000e+00, float %3830, float %3833, float %3835), !dx.precise !23
  br label %3838
; <label>:3838
  %3839 = phi float [ %3837, %3824 ], [ -4.000000e+00, %3789 ], [ 4.000000e+00, %3795 ]
  %3840 = fmul float %3839, 0x400A934F00000000
  %3841 = call float @dx.op.unary.f32(i32 21, float %3840), !dx.precise !23
  %3842 = fcmp ogt float %3841, 0.000000e+00
  %3843 = select i1 %3842, float %3841, float 0x3F10000000000000
  %3844 = call float @dx.op.unary.f32(i32 23, float %3843), !dx.precise !23
  %3845 = fmul float %3844, 0x3FD3441360000000
  %3846 = fcmp ugt float %3845, 0xC004533280000000
  br i1 %3846, label %3847, label %3914
; <label>:3847
  %3848 = fcmp olt float %3845, %3498
  br i1 %3848, label %3849, label %3908
; <label>:3849
  %3850 = fcmp olt float %3845, 0x3FE5CCBA40000000
  br i1 %3850, label %3851, label %3855
; <label>:3851
  %3852 = fadd float %3845, 0x4004533280000000
  %3853 = fmul float %3852, 7.000000e+00
  %3854 = fdiv float %3853, 0x4009C66100000000
  br label %3860
; <label>:3855
  %3856 = fadd float %3845, 0xBFE5CCBA40000000
  %3857 = fmul float %3856, 7.000000e+00
  %3858 = fadd float %3498, 0xBFE5CCBA40000000
  %3859 = fdiv float %3857, %3858
  br label %3860
; <label>:3860
  %3861 = phi float [ %3854, %3851 ], [ %3859, %3855 ]
  %3862 = fptosi float %3861 to i32
  %3863 = sitofp i32 %3862 to float
  %3864 = fsub float %3861, %3863
  %3865 = icmp eq i32 %3862, 0
  br i1 %3850, label %3866, label %3880
; <label>:3866
  br i1 %3865, label %3894, label %3867
; <label>:3867
  %3868 = icmp eq i32 %3862, 1
  br i1 %3868, label %3894, label %3869
; <label>:3869
  %3870 = icmp eq i32 %3862, 2
  br i1 %3870, label %3894, label %3871
; <label>:3871
  %3872 = icmp eq i32 %3862, 3
  br i1 %3872, label %3894, label %3873
; <label>:3873
  %3874 = icmp eq i32 %3862, 4
  br i1 %3874, label %3894, label %3875
; <label>:3875
  %3876 = icmp eq i32 %3862, 5
  %3877 = select i1 %3876, float 0xBFDCAC0840000000, float 0x3F75379FA0000000
  %3878 = select i1 %3876, float 0x3F75379FA0000000, float 0x3FDCDEF440000000
  %3879 = select i1 %3876, float 0x3FDCDEF440000000, float 0x3FED29FAC0000000
  br label %3894
; <label>:3880
  br i1 %3865, label %3894, label %3881
; <label>:3881
  %3882 = icmp eq i32 %3862, 1
  br i1 %3882, label %3894, label %3883
; <label>:3883
  %3884 = icmp eq i32 %3862, 2
  br i1 %3884, label %3894, label %3885
; <label>:3885
  %3886 = icmp eq i32 %3862, 3
  br i1 %3886, label %3894, label %3887
; <label>:3887
  %3888 = icmp eq i32 %3862, 4
  br i1 %3888, label %3894, label %3889
; <label>:3889
  %3890 = icmp eq i32 %3862, 5
  %3891 = select i1 %3890, float %3491, float %3493
  %3892 = select i1 %3890, float %3493, float %3495
  %3893 = select i1 %3890, float %3495, float %3497
  br label %3894
; <label>:3894
  %3895 = phi float [ 0xBFFB2EFB20000000, %3866 ], [ 0xBFFB2EFB20000000, %3867 ], [ 0xBFF7A57A80000000, %3869 ], [ 0xBFF3AA64C0000000, %3871 ], [ 0xBFEBAC7100000000, %3873 ], [ %3877, %3875 ], [ %3481, %3880 ], [ %3483, %3881 ], [ %3485, %3883 ], [ %3487, %3885 ], [ %3489, %3887 ], [ %3891, %3889 ]
  %3896 = phi float [ 0xBFFB2EFB20000000, %3866 ], [ 0xBFF7A57A80000000, %3867 ], [ 0xBFF3AA64C0000000, %3869 ], [ 0xBFEBAC7100000000, %3871 ], [ 0xBFDCAC0840000000, %3873 ], [ %3878, %3875 ], [ %3483, %3880 ], [ %3485, %3881 ], [ %3487, %3883 ], [ %3489, %3885 ], [ %3491, %3887 ], [ %3892, %3889 ]
  %3897 = phi float [ 0xBFF7A57A80000000, %3866 ], [ 0xBFF3AA64C0000000, %3867 ], [ 0xBFEBAC7100000000, %3869 ], [ 0xBFDCAC0840000000, %3871 ], [ 0x3F75379FA0000000, %3873 ], [ %3879, %3875 ], [ %3485, %3880 ], [ %3487, %3881 ], [ %3489, %3883 ], [ %3491, %3885 ], [ %3493, %3887 ], [ %3893, %3889 ]
  %3898 = fmul float %3895, 5.000000e-01
  %3899 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %3896, float %3898), !dx.precise !23
  %3900 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3897, float %3899), !dx.precise !23
  %3901 = fsub float -0.000000e+00, %3895
  %3902 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %3896, float %3901), !dx.precise !23
  %3903 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3897, float %3902), !dx.precise !23
  %3904 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3896, float %3898), !dx.precise !23
  %3905 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3897, float %3904), !dx.precise !23
  %3906 = fmul float %3864, %3864
  %3907 = call float @dx.op.dot3.f32(i32 55, float %3906, float %3864, float 1.000000e+00, float %3900, float %3903, float %3905), !dx.precise !23
  br label %3914
; <label>:3908
  %3909 = fsub float %3845, %3498
  %3910 = fmul float %3909, 0.000000e+00
  %3911 = fadd float %3495, %3497
  %3912 = fmul float %3911, 5.000000e-01
  %3913 = fadd float %3912, %3910
  br label %3914
; <label>:3914
  %3915 = phi float [ %3907, %3894 ], [ %3913, %3908 ], [ 0xBFFB2EFB20000000, %3838 ]
  %3916 = fmul float %3915, 0x400A934F00000000
  %3917 = call float @dx.op.unary.f32(i32 21, float %3916), !dx.precise !23
  %3918 = fadd float %3917, 0xBF947AE140000000
  %3919 = fmul float %3918, 0x3FF001B520000000
  br label %3920
; <label>:3920
  %3921 = phi float [ %3788, %3782 ], [ %3919, %3914 ]
  br i1 %220, label %3922, label %4082
; <label>:3922
  %3923 = call float @dx.op.dot3.f32(i32 55, float %3236, float %3237, float %3238, float 0x3FD16C3200000000, float 0x3FE59213E0000000, float 0x3FAB7D3140000000), !dx.precise !23
  %3924 = fcmp olt float %3923, 0x3F804AAF80000000
  br i1 %3924, label %3925, label %3932
; <label>:3925
  %3926 = fdiv float %3923, 0x3F804AAF80000000
  %3927 = call float @dx.op.unary.f32(i32 23, float %3926), !dx.precise !23
  %3928 = fmul float %3247, %3927
  %3929 = call float @dx.op.unary.f32(i32 21, float %3928), !dx.precise !23
  %3930 = fmul float %3246, %3929
  %3931 = fadd float %3245, %3930
  br label %4063
; <label>:3932
  %3933 = fcmp ogt float %3923, 0.000000e+00
  %3934 = select i1 %3933, float %3923, float 0x3F10000000000000
  %3935 = call float @dx.op.unary.f32(i32 23, float %3934), !dx.precise !23
  %3936 = fmul float %3935, 0x3FD3441360000000
  %3937 = fcmp ugt float %3936, 0xC0150A6C00000000
  br i1 %3937, label %3938, label %3981
; <label>:3938
  %3939 = fcmp olt float %3936, 0x4012B1FBE0000000
  br i1 %3939, label %3940, label %3981
; <label>:3940
  %3941 = fcmp olt float %3936, 0xBFE7D4CEC0000000
  br i1 %3941, label %3942, label %3946
; <label>:3942
  %3943 = fadd float %3936, 0x40150A6C00000000
  %3944 = fmul float %3943, 3.000000e+00
  %3945 = fdiv float %3944, 0x40120FD220000000
  br label %3950
; <label>:3946
  %3947 = fadd float %3936, 0x3FE7D4CEC0000000
  %3948 = fmul float %3947, 3.000000e+00
  %3949 = fdiv float %3948, 0x4015AC95C0000000
  br label %3950
; <label>:3950
  %3951 = phi float [ %3945, %3942 ], [ %3949, %3946 ]
  %3952 = fptosi float %3951 to i32
  %3953 = sitofp i32 %3952 to float
  %3954 = fsub float %3951, %3953
  %3955 = icmp eq i32 %3952, 0
  br i1 %3941, label %3956, label %3962
; <label>:3956
  br i1 %3955, label %3967, label %3957
; <label>:3957
  %3958 = icmp eq i32 %3952, 1
  %3959 = select i1 %3958, float -4.000000e+00, float 0xC009424EA0000000
  %3960 = select i1 %3958, float 0xC009424EA0000000, float 0xBFDF0E5600000000
  %3961 = select i1 %3958, float 0xBFDF0E5600000000, float 0x3FFD904FE0000000
  br label %3967
; <label>:3962
  br i1 %3955, label %3967, label %3963
; <label>:3963
  %3964 = icmp eq i32 %3952, 1
  %3965 = select i1 %3964, float 0x4000A5F360000000, float 0x400D585180000000
  %3966 = select i1 %3964, float 0x400D585180000000, float 4.000000e+00
  br label %3967
; <label>:3967
  %3968 = phi float [ -4.000000e+00, %3956 ], [ 0xBFE6FE58E0000000, %3962 ], [ %3959, %3957 ], [ %3965, %3963 ]
  %3969 = phi float [ -4.000000e+00, %3956 ], [ 0x4000A5F360000000, %3962 ], [ %3960, %3957 ], [ %3966, %3963 ]
  %3970 = phi float [ 0xC009424EA0000000, %3956 ], [ 0x400D585180000000, %3962 ], [ %3961, %3957 ], [ 4.000000e+00, %3963 ]
  %3971 = fmul float %3968, 5.000000e-01
  %3972 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %3969, float %3971), !dx.precise !23
  %3973 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3970, float %3972), !dx.precise !23
  %3974 = fsub float -0.000000e+00, %3968
  %3975 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %3969, float %3974), !dx.precise !23
  %3976 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3970, float %3975), !dx.precise !23
  %3977 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %3969, float %3971), !dx.precise !23
  %3978 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %3970, float %3977), !dx.precise !23
  %3979 = fmul float %3954, %3954
  %3980 = call float @dx.op.dot3.f32(i32 55, float %3979, float %3954, float 1.000000e+00, float %3973, float %3976, float %3978), !dx.precise !23
  br label %3981
; <label>:3981
  %3982 = phi float [ %3980, %3967 ], [ -4.000000e+00, %3932 ], [ 4.000000e+00, %3938 ]
  %3983 = fmul float %3982, 0x400A934F00000000
  %3984 = call float @dx.op.unary.f32(i32 21, float %3983), !dx.precise !23
  %3985 = fcmp ogt float %3984, 0.000000e+00
  %3986 = select i1 %3985, float %3984, float 0x3F10000000000000
  %3987 = call float @dx.op.unary.f32(i32 23, float %3986), !dx.precise !23
  %3988 = fmul float %3987, 0x3FD3441360000000
  %3989 = fcmp ugt float %3988, 0xC004533280000000
  br i1 %3989, label %3990, label %4057
; <label>:3990
  %3991 = fcmp olt float %3988, %3498
  br i1 %3991, label %3992, label %4051
; <label>:3992
  %3993 = fcmp olt float %3988, 0x3FE5CCBA40000000
  br i1 %3993, label %3994, label %3998
; <label>:3994
  %3995 = fadd float %3988, 0x4004533280000000
  %3996 = fmul float %3995, 7.000000e+00
  %3997 = fdiv float %3996, 0x4009C66100000000
  br label %4003
; <label>:3998
  %3999 = fadd float %3988, 0xBFE5CCBA40000000
  %4000 = fmul float %3999, 7.000000e+00
  %4001 = fadd float %3498, 0xBFE5CCBA40000000
  %4002 = fdiv float %4000, %4001
  br label %4003
; <label>:4003
  %4004 = phi float [ %3997, %3994 ], [ %4002, %3998 ]
  %4005 = fptosi float %4004 to i32
  %4006 = sitofp i32 %4005 to float
  %4007 = fsub float %4004, %4006
  %4008 = icmp eq i32 %4005, 0
  br i1 %3993, label %4009, label %4023
; <label>:4009
  br i1 %4008, label %4037, label %4010
; <label>:4010
  %4011 = icmp eq i32 %4005, 1
  br i1 %4011, label %4037, label %4012
; <label>:4012
  %4013 = icmp eq i32 %4005, 2
  br i1 %4013, label %4037, label %4014
; <label>:4014
  %4015 = icmp eq i32 %4005, 3
  br i1 %4015, label %4037, label %4016
; <label>:4016
  %4017 = icmp eq i32 %4005, 4
  br i1 %4017, label %4037, label %4018
; <label>:4018
  %4019 = icmp eq i32 %4005, 5
  %4020 = select i1 %4019, float 0xBFDCAC0840000000, float 0x3F75379FA0000000
  %4021 = select i1 %4019, float 0x3F75379FA0000000, float 0x3FDCDEF440000000
  %4022 = select i1 %4019, float 0x3FDCDEF440000000, float 0x3FED29FAC0000000
  br label %4037
; <label>:4023
  br i1 %4008, label %4037, label %4024
; <label>:4024
  %4025 = icmp eq i32 %4005, 1
  br i1 %4025, label %4037, label %4026
; <label>:4026
  %4027 = icmp eq i32 %4005, 2
  br i1 %4027, label %4037, label %4028
; <label>:4028
  %4029 = icmp eq i32 %4005, 3
  br i1 %4029, label %4037, label %4030
; <label>:4030
  %4031 = icmp eq i32 %4005, 4
  br i1 %4031, label %4037, label %4032
; <label>:4032
  %4033 = icmp eq i32 %4005, 5
  %4034 = select i1 %4033, float %3491, float %3493
  %4035 = select i1 %4033, float %3493, float %3495
  %4036 = select i1 %4033, float %3495, float %3497
  br label %4037
; <label>:4037
  %4038 = phi float [ 0xBFFB2EFB20000000, %4009 ], [ 0xBFFB2EFB20000000, %4010 ], [ 0xBFF7A57A80000000, %4012 ], [ 0xBFF3AA64C0000000, %4014 ], [ 0xBFEBAC7100000000, %4016 ], [ %4020, %4018 ], [ %3481, %4023 ], [ %3483, %4024 ], [ %3485, %4026 ], [ %3487, %4028 ], [ %3489, %4030 ], [ %4034, %4032 ]
  %4039 = phi float [ 0xBFFB2EFB20000000, %4009 ], [ 0xBFF7A57A80000000, %4010 ], [ 0xBFF3AA64C0000000, %4012 ], [ 0xBFEBAC7100000000, %4014 ], [ 0xBFDCAC0840000000, %4016 ], [ %4021, %4018 ], [ %3483, %4023 ], [ %3485, %4024 ], [ %3487, %4026 ], [ %3489, %4028 ], [ %3491, %4030 ], [ %4035, %4032 ]
  %4040 = phi float [ 0xBFF7A57A80000000, %4009 ], [ 0xBFF3AA64C0000000, %4010 ], [ 0xBFEBAC7100000000, %4012 ], [ 0xBFDCAC0840000000, %4014 ], [ 0x3F75379FA0000000, %4016 ], [ %4022, %4018 ], [ %3485, %4023 ], [ %3487, %4024 ], [ %3489, %4026 ], [ %3491, %4028 ], [ %3493, %4030 ], [ %4036, %4032 ]
  %4041 = fmul float %4038, 5.000000e-01
  %4042 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %4039, float %4041), !dx.precise !23
  %4043 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %4040, float %4042), !dx.precise !23
  %4044 = fsub float -0.000000e+00, %4038
  %4045 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %4039, float %4044), !dx.precise !23
  %4046 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %4040, float %4045), !dx.precise !23
  %4047 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %4039, float %4041), !dx.precise !23
  %4048 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %4040, float %4047), !dx.precise !23
  %4049 = fmul float %4007, %4007
  %4050 = call float @dx.op.dot3.f32(i32 55, float %4049, float %4007, float 1.000000e+00, float %4043, float %4046, float %4048), !dx.precise !23
  br label %4057
; <label>:4051
  %4052 = fsub float %3988, %3498
  %4053 = fmul float %4052, 0.000000e+00
  %4054 = fadd float %3495, %3497
  %4055 = fmul float %4054, 5.000000e-01
  %4056 = fadd float %4055, %4053
  br label %4057
; <label>:4057
  %4058 = phi float [ %4050, %4037 ], [ %4056, %4051 ], [ 0xBFFB2EFB20000000, %3981 ]
  %4059 = fmul float %4058, 0x400A934F00000000
  %4060 = call float @dx.op.unary.f32(i32 21, float %4059), !dx.precise !23
  %4061 = fadd float %4060, 0xBF947AE140000000
  %4062 = fmul float %4061, 0x3FF001B520000000
  br label %4063
; <label>:4063
  %4064 = phi float [ %3931, %3925 ], [ %4062, %4057 ]
  %4065 = call float @dx.op.binary.f32(i32 35, float %3923, float 0x3E45798EE0000000), !dx.precise !23
  %4066 = fdiv float %4064, %4065
  %4067 = fmul float %3236, %4066
  %4068 = fmul float %3237, %4066
  %4069 = fmul float %3238, %4066
  %4070 = fsub float %4067, %3639
  %4071 = fsub float %4068, %3780
  %4072 = fsub float %4069, %3921
  %4073 = fmul float %223, %4070
  %4074 = fmul float %223, %4071
  %4075 = fmul float %223, %4072
  %4076 = fadd float %3639, %4073
  %4077 = fadd float %3780, %4074
  %4078 = fadd float %3921, %4075
  %4079 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4076), !dx.precise !23
  %4080 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4077), !dx.precise !23
  %4081 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4078), !dx.precise !23
  br label %4082
; <label>:4082
  %4083 = phi float [ %4079, %4063 ], [ %3639, %3920 ]
  %4084 = phi float [ %4080, %4063 ], [ %3780, %3920 ]
  %4085 = phi float [ %4081, %4063 ], [ %3921, %3920 ]
  %4086 = fcmp ogt float %232, 0.000000e+00
  br i1 %4086, label %4087, label %4270
; <label>:4087
  %4088 = fmul float %4083, 0x3FF069C720000000
  %4089 = call float @dx.op.tertiary.f32(i32 46, float 0xBF9488D240000000, float %4084, float %4088), !dx.precise !23
  %4090 = call float @dx.op.tertiary.f32(i32 46, float 0xBF77A40000000000, float %4085, float %4089), !dx.precise !23
  %4091 = fmul float %4083, 0xBF624DE8C0000000
  %4092 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF012C940000000, float %4084, float %4091), !dx.precise !23
  %4093 = call float @dx.op.tertiary.f32(i32 46, float 0xBF6344C000000000, float %4085, float %4092), !dx.precise !23
  %4094 = fmul float %4083, 0xBF7488E120000000
  %4095 = call float @dx.op.tertiary.f32(i32 46, float 0xBF99E5A3E0000000, float %4084, float %4094), !dx.precise !23
  %4096 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF07C1FA0000000, float %4085, float %4095), !dx.precise !23
  %4097 = fmul float %4090, 0x3FDA600000000000
  %4098 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE0C40000000000, float %4093, float %4097), !dx.precise !23
  %4099 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB0600000000000, float %4096, float %4098), !dx.precise !23
  %4100 = fmul float %4090, 0x3FC5580000000000
  %4101 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE70E0000000000, float %4093, float %4100), !dx.precise !23
  %4102 = call float @dx.op.tertiary.f32(i32 46, float 0x3FBCE00000000000, float %4096, float %4101), !dx.precise !23
  %4103 = fmul float %4090, 0x3F98C00000000000
  %4104 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB3500000000000, float %4093, float %4103), !dx.precise !23
  %4105 = call float @dx.op.tertiary.f32(i32 46, float 0x3FECD00000000000, float %4096, float %4104), !dx.precise !23
  %4106 = fmul float %4099, 0x4000AAAAA0000000
  %4107 = fmul float %4102, 0x4000AAAAA0000000
  %4108 = fmul float %4105, 0x4000AAAAA0000000
  %4109 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4106), !dx.precise !23
  %4110 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4107), !dx.precise !23
  %4111 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4108), !dx.precise !23
  %4112 = call float @dx.op.binary.f32(i32 35, float %4109, float 0.000000e+00), !dx.precise !23
  %4113 = call float @dx.op.binary.f32(i32 35, float %4110, float 0.000000e+00), !dx.precise !23
  %4114 = call float @dx.op.binary.f32(i32 35, float %4111, float 0.000000e+00), !dx.precise !23
  %4115 = fmul float %4112, 0x3F1A36E2E0000000
  %4116 = fmul float %4113, 0x3F1A36E2E0000000
  %4117 = fmul float %4114, 0x3F1A36E2E0000000
  %4118 = call float @dx.op.unary.f32(i32 23, float %4115), !dx.precise !23
  %4119 = call float @dx.op.unary.f32(i32 23, float %4116), !dx.precise !23
  %4120 = call float @dx.op.unary.f32(i32 23, float %4117), !dx.precise !23
  %4121 = fmul float %4118, 0x3FC4640000000000
  %4122 = fmul float %4119, 0x3FC4640000000000
  %4123 = fmul float %4120, 0x3FC4640000000000
  %4124 = call float @dx.op.unary.f32(i32 21, float %4121), !dx.precise !23
  %4125 = call float @dx.op.unary.f32(i32 21, float %4122), !dx.precise !23
  %4126 = call float @dx.op.unary.f32(i32 21, float %4123), !dx.precise !23
  %4127 = fmul float %4124, 0x4032DA0000000000
  %4128 = fmul float %4125, 0x4032DA0000000000
  %4129 = fmul float %4126, 0x4032DA0000000000
  %4130 = fadd float %4127, 8.359375e-01
  %4131 = fadd float %4128, 8.359375e-01
  %4132 = fadd float %4129, 8.359375e-01
  %4133 = fmul float %4124, 1.868750e+01
  %4134 = fmul float %4125, 1.868750e+01
  %4135 = fmul float %4126, 1.868750e+01
  %4136 = fadd float %4133, 1.000000e+00
  %4137 = fadd float %4134, 1.000000e+00
  %4138 = fadd float %4135, 1.000000e+00
  %4139 = fdiv float %4130, %4136
  %4140 = fdiv float %4131, %4137
  %4141 = fdiv float %4132, %4138
  %4142 = call float @dx.op.unary.f32(i32 23, float %4139), !dx.precise !23
  %4143 = call float @dx.op.unary.f32(i32 23, float %4140), !dx.precise !23
  %4144 = call float @dx.op.unary.f32(i32 23, float %4141), !dx.precise !23
  %4145 = fmul float %4142, 7.884375e+01
  %4146 = fmul float %4143, 7.884375e+01
  %4147 = fmul float %4144, 7.884375e+01
  %4148 = call float @dx.op.unary.f32(i32 21, float %4145), !dx.precise !23
  %4149 = call float @dx.op.unary.f32(i32 21, float %4146), !dx.precise !23
  %4150 = call float @dx.op.unary.f32(i32 21, float %4147), !dx.precise !23
  %4151 = fmul float %4148, 5.000000e-01
  %4152 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %4149, float %4151), !dx.precise !23
  %4153 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %4150, float %4152), !dx.precise !23
  %4154 = fmul float %4148, 0x3FF9D20000000000
  %4155 = call float @dx.op.tertiary.f32(i32 46, float 0xC00A968000000000, float %4149, float %4154), !dx.precise !23
  %4156 = call float @dx.op.tertiary.f32(i32 46, float 0x3FFB5B0000000000, float %4150, float %4155), !dx.precise !23
  %4157 = fmul float %4148, 0x4011834000000000
  %4158 = call float @dx.op.tertiary.f32(i32 46, float 0xC010FB8000000000, float %4149, float %4157), !dx.precise !23
  %4159 = call float @dx.op.tertiary.f32(i32 46, float 0xBFC0F80000000000, float %4150, float %4158), !dx.precise !23
  %4160 = call float @dx.op.dot3.f32(i32 55, float %4083, float %4084, float %4085, float 0x3FD16C3200000000, float 0x3FE59213E0000000, float 0x3FAB7D3140000000), !dx.precise !23
  %4161 = call float @dx.op.binary.f32(i32 35, float 0x3E45798EE0000000, float %4160), !dx.precise !23
  %4162 = fdiv float %4161, 0x4013333340000000
  %4163 = call float @dx.op.unary.f32(i32 23, float %4162), !dx.precise !23
  %4164 = fsub float %242, %241
  %4165 = fsub float %4163, %241
  %4166 = fdiv float %4165, %4164
  %4167 = call float @dx.op.unary.f32(i32 7, float %4166), !dx.precise !23
  %4168 = fmul float %4167, 2.000000e+00
  %4169 = fsub float 3.000000e+00, %4168
  %4170 = fmul float %4167, %4169
  %4171 = fmul float %4167, %4170
  %4172 = fsub float %247, %246
  %4173 = fsub float %4163, %246
  %4174 = fdiv float %4173, %4172
  %4175 = call float @dx.op.unary.f32(i32 7, float %4174), !dx.precise !23
  %4176 = fmul float %4175, 2.000000e+00
  %4177 = fsub float 3.000000e+00, %4176
  %4178 = fmul float %4175, %4177
  %4179 = fmul float %4175, %4178
  %4180 = fsub float 1.000000e+00, %4179
  %4181 = fmul float %4171, %4180
  %4182 = fmul float %250, 0x3FD32E4120000000
  %4183 = fmul float %4156, %4156
  %4184 = fmul float %4159, %4159
  %4185 = fadd float %4183, %4184
  %4186 = call float @dx.op.unary.f32(i32 24, float %4185), !dx.precise !23
  %4187 = call float @dx.op.binary.f32(i32 35, float %4153, float %4182), !dx.precise !23
  %4188 = call float @dx.op.binary.f32(i32 35, float %4187, float 0x3F1A36E2E0000000), !dx.precise !23
  %4189 = fdiv float %4186, %4188
  %4190 = fsub float %237, %236
  %4191 = fsub float %4189, %236
  %4192 = fdiv float %4191, %4190
  %4193 = call float @dx.op.unary.f32(i32 7, float %4192), !dx.precise !23
  %4194 = fmul float %4193, 2.000000e+00
  %4195 = fsub float 3.000000e+00, %4194
  %4196 = fmul float %4193, %4195
  %4197 = fmul float %4193, %4196
  %4198 = fsub float 1.000000e+00, %4197
  %4199 = fmul float %232, %4181
  %4200 = fmul float %4199, %4198
  %4201 = fadd float %4200, 1.000000e+00
  %4202 = fmul float %4156, %4201
  %4203 = fmul float %4159, %4201
  %4204 = call float @dx.op.tertiary.f32(i32 46, float 0x3F81A19D60000000, float %4202, float %4153), !dx.precise !23
  %4205 = call float @dx.op.tertiary.f32(i32 46, float 0x3FBC6C7000000000, float %4203, float %4204), !dx.precise !23
  %4206 = call float @dx.op.tertiary.f32(i32 46, float 0xBF81A19D60000000, float %4202, float %4153), !dx.precise !23
  %4207 = call float @dx.op.tertiary.f32(i32 46, float 0xBFBC6C7000000000, float %4203, float %4206), !dx.precise !23
  %4208 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE1EBC6E0000000, float %4202, float %4153), !dx.precise !23
  %4209 = call float @dx.op.tertiary.f32(i32 46, float 0xBFD48527E0000000, float %4203, float %4208), !dx.precise !23
  %4210 = call float @dx.op.unary.f32(i32 7, float %4205), !dx.precise !23
  %4211 = call float @dx.op.unary.f32(i32 7, float %4207), !dx.precise !23
  %4212 = call float @dx.op.unary.f32(i32 7, float %4209), !dx.precise !23
  %4213 = call float @dx.op.unary.f32(i32 23, float %4210), !dx.precise !23
  %4214 = call float @dx.op.unary.f32(i32 23, float %4211), !dx.precise !23
  %4215 = call float @dx.op.unary.f32(i32 23, float %4212), !dx.precise !23
  %4216 = fmul float %4213, 0x3F89F9B580000000
  %4217 = fmul float %4214, 0x3F89F9B580000000
  %4218 = fmul float %4215, 0x3F89F9B580000000
  %4219 = call float @dx.op.unary.f32(i32 21, float %4216), !dx.precise !23
  %4220 = call float @dx.op.unary.f32(i32 21, float %4217), !dx.precise !23
  %4221 = call float @dx.op.unary.f32(i32 21, float %4218), !dx.precise !23
  %4222 = fadd float %4219, -8.359375e-01
  %4223 = fadd float %4220, -8.359375e-01
  %4224 = fadd float %4221, -8.359375e-01
  %4225 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4222), !dx.precise !23
  %4226 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4223), !dx.precise !23
  %4227 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4224), !dx.precise !23
  %4228 = fmul float %4219, 1.868750e+01
  %4229 = fmul float %4220, 1.868750e+01
  %4230 = fmul float %4221, 1.868750e+01
  %4231 = fsub float 0x4032DA0000000000, %4228
  %4232 = fsub float 0x4032DA0000000000, %4229
  %4233 = fsub float 0x4032DA0000000000, %4230
  %4234 = fdiv float %4225, %4231
  %4235 = fdiv float %4226, %4232
  %4236 = fdiv float %4227, %4233
  %4237 = call float @dx.op.unary.f32(i32 23, float %4234), !dx.precise !23
  %4238 = call float @dx.op.unary.f32(i32 23, float %4235), !dx.precise !23
  %4239 = call float @dx.op.unary.f32(i32 23, float %4236), !dx.precise !23
  %4240 = fmul float %4237, 0x40191C0D60000000
  %4241 = fmul float %4238, 0x40191C0D60000000
  %4242 = fmul float %4239, 0x40191C0D60000000
  %4243 = call float @dx.op.unary.f32(i32 21, float %4240), !dx.precise !23
  %4244 = call float @dx.op.unary.f32(i32 21, float %4241), !dx.precise !23
  %4245 = call float @dx.op.unary.f32(i32 21, float %4242), !dx.precise !23
  %4246 = fmul float %4243, 1.000000e+04
  %4247 = fmul float %4244, 1.000000e+04
  %4248 = fmul float %4245, 1.000000e+04
  %4249 = fmul float %4246, 0x400B7E2BA0000000
  %4250 = call float @dx.op.tertiary.f32(i32 46, float 0xC0040D36C0000000, float %4247, float %4249), !dx.precise !23
  %4251 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB1E163C0000000, float %4248, float %4250), !dx.precise !23
  %4252 = fmul float %4246, 0xBFE9529260000000
  %4253 = call float @dx.op.tertiary.f32(i32 46, float 0x3FFFBCD3E0000000, float %4247, float %4252), !dx.precise !23
  %4254 = call float @dx.op.tertiary.f32(i32 46, float 0xBFC89C5520000000, float %4248, float %4253), !dx.precise !23
  %4255 = fmul float %4246, 0xBF9A929C40000000
  %4256 = call float @dx.op.tertiary.f32(i32 46, float 0xBFB95268C0000000, float %4247, float %4255), !dx.precise !23
  %4257 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF1FF7100000000, float %4248, float %4256), !dx.precise !23
  %4258 = fmul float %4251, 0x3FEF325720000000
  %4259 = call float @dx.op.tertiary.f32(i32 46, float 0x3F9411CAC0000000, float %4254, float %4258), !dx.precise !23
  %4260 = call float @dx.op.tertiary.f32(i32 46, float 0x3F768D5800000000, float %4257, float %4259), !dx.precise !23
  %4261 = fmul float %4251, 0x3F61DAC740000000
  %4262 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEFDB6D40000000, float %4254, float %4261), !dx.precise !23
  %4263 = call float @dx.op.tertiary.f32(i32 46, float 0x3F62B7F400000000, float %4257, float %4262), !dx.precise !23
  %4264 = fmul float %4251, 0x3F73A64540000000
  %4265 = call float @dx.op.tertiary.f32(i32 46, float 0x3F991EEBA0000000, float %4254, float %4264), !dx.precise !23
  %4266 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEF0FBC40000000, float %4257, float %4265), !dx.precise !23
  %4267 = fdiv float %4260, 0x4000AAAAA0000000
  %4268 = fdiv float %4263, 0x4000AAAAA0000000
  %4269 = fdiv float %4266, 0x4000AAAAA0000000
  br label %4270
; <label>:4270
  %4271 = phi float [ %4267, %4087 ], [ %4083, %4082 ]
  %4272 = phi float [ %4268, %4087 ], [ %4084, %4082 ]
  %4273 = phi float [ %4269, %4087 ], [ %4085, %4082 ]
  %4274 = fdiv float %4271, 4.800000e+01
  %4275 = fdiv float %4272, 4.800000e+01
  %4276 = fdiv float %4273, 4.800000e+01
  %4277 = fmul float %4274, 0x3FE532D320000000
  %4278 = call float @dx.op.tertiary.f32(i32 46, float 0x3FC1270CC0000000, float %4275, float %4277), !dx.precise !23
  %4279 = call float @dx.op.tertiary.f32(i32 46, float 0x3FC3FDF540000000, float %4276, float %4278), !dx.precise !23
  %4280 = fmul float %4274, 0x3FD16C3200000000
  %4281 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE59213E0000000, float %4275, float %4280), !dx.precise !23
  %4282 = call float @dx.op.tertiary.f32(i32 46, float 0x3FAB7D3140000000, float %4276, float %4281), !dx.precise !23
  %4283 = fmul float %4274, 0xBF76D571A0000000
  %4284 = call float @dx.op.tertiary.f32(i32 46, float 0x3F70A1FCE0000000, float %4275, float %4283), !dx.precise !23
  %4285 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF02A5960000000, float %4276, float %4284), !dx.precise !23
  %4286 = fadd float %4279, %4282
  %4287 = fadd float %4286, %4285
  %4288 = fcmp oeq float %4287, 0.000000e+00
  %4289 = select i1 %4288, float 0x3DDB7CDFE0000000, float %4287
  %4290 = fdiv float %4279, %4289
  %4291 = fdiv float %4282, %4289
  %4292 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4282), !dx.precise !23
  %4293 = call float @dx.op.unary.f32(i32 23, float %4292), !dx.precise !23
  %4294 = fmul float %214, %4293
  %4295 = call float @dx.op.unary.f32(i32 21, float %4294), !dx.precise !23
  %4296 = call float @dx.op.binary.f32(i32 35, float %4291, float 0x3DDB7CDFE0000000), !dx.precise !23
  %4297 = fdiv float 1.000000e+00, %4296
  %4298 = fmul float %4290, %4295
  %4299 = fmul float %4298, %4297
  %4300 = fsub float 1.000000e+00, %4290
  %4301 = fsub float %4300, %4291
  %4302 = fmul float %4301, %4295
  %4303 = fmul float %4302, %4297
  %4304 = fmul float %4299, 0x3FFA41A1C0000000
  %4305 = call float @dx.op.tertiary.f32(i32 46, float 0xBFD4C993C0000000, float %4295, float %4304), !dx.precise !23
  %4306 = call float @dx.op.tertiary.f32(i32 46, float 0xBFCE432A20000000, float %4303, float %4305), !dx.precise !23
  %4307 = fmul float %4299, 0xBFE53CB9E0000000
  %4308 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF9D86600000000, float %4295, float %4307), !dx.precise !23
  %4309 = call float @dx.op.tertiary.f32(i32 46, float 0x3F91289380000000, float %4303, float %4308), !dx.precise !23
  %4310 = fmul float %4299, 0x3F8801A600000000
  %4311 = call float @dx.op.tertiary.f32(i32 46, float 0xBF80F76F00000000, float %4295, float %4310), !dx.precise !23
  %4312 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEFA0EE40000000, float %4303, float %4311), !dx.precise !23
  %4313 = call float @dx.op.dot3.f32(i32 55, float %4306, float %4309, float %4312, float 0x3FD16C3200000000, float 0x3FE59213E0000000, float 0x3FAB7D3140000000), !dx.precise !23
  %4314 = fsub float %4306, %4313
  %4315 = fsub float %4309, %4313
  %4316 = fsub float %4312, %4313
  %4317 = fmul float %217, %4314
  %4318 = fmul float %217, %4315
  %4319 = fmul float %217, %4316
  %4320 = fadd float %4313, %4317
  %4321 = fadd float %4313, %4318
  %4322 = fadd float %4313, %4319
  br label %4918
; <label>:4323
  %4324 = fcmp ogt float %3236, 0.000000e+00
  %4325 = select i1 %4324, float %3236, float 0x3F10000000000000
  %4326 = call float @dx.op.unary.f32(i32 23, float %4325), !dx.precise !23
  %4327 = fmul float %4326, 0x3FD3441360000000
  %4328 = fcmp ugt float %4327, 0xC004533280000000
  br i1 %4328, label %4329, label %4393
; <label>:4329
  %4330 = fcmp olt float %4327, 0x4008051280000000
  br i1 %4330, label %4331, label %4389
; <label>:4331
  %4332 = fcmp olt float %4327, 0x3FE5CCBA40000000
  br i1 %4332, label %4333, label %4337
; <label>:4333
  %4334 = fadd float %4327, 0x4004533280000000
  %4335 = fmul float %4334, 7.000000e+00
  %4336 = fdiv float %4335, 0x4009C66100000000
  br label %4341
; <label>:4337
  %4338 = fadd float %4327, 0xBFE5CCBA40000000
  %4339 = fmul float %4338, 7.000000e+00
  %4340 = fdiv float %4339, 0x400291E400000000
  br label %4341
; <label>:4341
  %4342 = phi float [ %4336, %4333 ], [ %4340, %4337 ]
  %4343 = fptosi float %4342 to i32
  %4344 = sitofp i32 %4343 to float
  %4345 = fsub float %4342, %4344
  %4346 = icmp eq i32 %4343, 0
  br i1 %4332, label %4347, label %4361
; <label>:4347
  br i1 %4346, label %4375, label %4348
; <label>:4348
  %4349 = icmp eq i32 %4343, 1
  br i1 %4349, label %4375, label %4350
; <label>:4350
  %4351 = icmp eq i32 %4343, 2
  br i1 %4351, label %4375, label %4352
; <label>:4352
  %4353 = icmp eq i32 %4343, 3
  br i1 %4353, label %4375, label %4354
; <label>:4354
  %4355 = icmp eq i32 %4343, 4
  br i1 %4355, label %4375, label %4356
; <label>:4356
  %4357 = icmp eq i32 %4343, 5
  %4358 = select i1 %4357, float 0xBFDCAC0840000000, float 0x3F75379FA0000000
  %4359 = select i1 %4357, float 0x3F75379FA0000000, float 0x3FDCDEF440000000
  %4360 = select i1 %4357, float 0x3FDCDEF440000000, float 0x3FED29FAC0000000
  br label %4375
; <label>:4361
  br i1 %4346, label %4375, label %4362
; <label>:4362
  %4363 = icmp eq i32 %4343, 1
  br i1 %4363, label %4375, label %4364
; <label>:4364
  %4365 = icmp eq i32 %4343, 2
  br i1 %4365, label %4375, label %4366
; <label>:4366
  %4367 = icmp eq i32 %4343, 3
  br i1 %4367, label %4375, label %4368
; <label>:4368
  %4369 = icmp eq i32 %4343, 4
  br i1 %4369, label %4375, label %4370
; <label>:4370
  %4371 = icmp eq i32 %4343, 5
  %4372 = select i1 %4371, float 0x3FF99374C0000000, float 0x3FFA58E220000000
  %4373 = select i1 %4371, float 0x3FFA58E220000000, float 0x3FFACB3300000000
  %4374 = select i1 %4371, float 0x3FFACB3300000000, float 0x3FFB018780000000
  br label %4375
; <label>:4375
  %4376 = phi float [ 0xBFFB2EFB20000000, %4347 ], [ 0xBFFB2EFB20000000, %4348 ], [ 0xBFF7A57A80000000, %4350 ], [ 0xBFF3AA64C0000000, %4352 ], [ 0xBFEBAC7100000000, %4354 ], [ 0x3FE07E7940000000, %4361 ], [ 0x3FEB1AFB80000000, %4362 ], [ 0x3FF22C3CA0000000, %4364 ], [ 0x3FF6154CA0000000, %4366 ], [ 0x3FF850B100000000, %4368 ], [ %4358, %4356 ], [ %4372, %4370 ]
  %4377 = phi float [ 0xBFFB2EFB20000000, %4347 ], [ 0xBFF7A57A80000000, %4348 ], [ 0xBFF3AA64C0000000, %4350 ], [ 0xBFEBAC7100000000, %4352 ], [ 0xBFDCAC0840000000, %4354 ], [ 0x3FEB1AFB80000000, %4361 ], [ 0x3FF22C3CA0000000, %4362 ], [ 0x3FF6154CA0000000, %4364 ], [ 0x3FF850B100000000, %4366 ], [ 0x3FF99374C0000000, %4368 ], [ %4359, %4356 ], [ %4373, %4370 ]
  %4378 = phi float [ 0xBFF7A57A80000000, %4347 ], [ 0xBFF3AA64C0000000, %4348 ], [ 0xBFEBAC7100000000, %4350 ], [ 0xBFDCAC0840000000, %4352 ], [ 0x3F75379FA0000000, %4354 ], [ 0x3FF22C3CA0000000, %4361 ], [ 0x3FF6154CA0000000, %4362 ], [ 0x3FF850B100000000, %4364 ], [ 0x3FF99374C0000000, %4366 ], [ 0x3FFA58E220000000, %4368 ], [ %4360, %4356 ], [ %4374, %4370 ]
  %4379 = fmul float %4376, 5.000000e-01
  %4380 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %4377, float %4379), !dx.precise !23
  %4381 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %4378, float %4380), !dx.precise !23
  %4382 = fsub float -0.000000e+00, %4376
  %4383 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %4377, float %4382), !dx.precise !23
  %4384 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %4378, float %4383), !dx.precise !23
  %4385 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %4377, float %4379), !dx.precise !23
  %4386 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %4378, float %4385), !dx.precise !23
  %4387 = fmul float %4345, %4345
  %4388 = call float @dx.op.dot3.f32(i32 55, float %4387, float %4345, float 1.000000e+00, float %4381, float %4384, float %4386), !dx.precise !23
  br label %4393
; <label>:4389
  %4390 = fadd float %4327, 0xC008051280000000
  %4391 = fmul float %4390, 0x3FA47AE140000000
  %4392 = fadd float %4391, 0x3FFAE65D40000000
  br label %4393
; <label>:4393
  %4394 = phi float [ %4388, %4375 ], [ %4392, %4389 ], [ 0xBFFB2EFB20000000, %4323 ]
  %4395 = fmul float %4394, 0x400A934F00000000
  %4396 = call float @dx.op.unary.f32(i32 21, float %4395), !dx.precise !23
  %4397 = fcmp ogt float %3237, 0.000000e+00
  %4398 = select i1 %4397, float %3237, float 0x3F10000000000000
  %4399 = call float @dx.op.unary.f32(i32 23, float %4398), !dx.precise !23
  %4400 = fmul float %4399, 0x3FD3441360000000
  %4401 = fcmp ugt float %4400, 0xC004533280000000
  br i1 %4401, label %4402, label %4466
; <label>:4402
  %4403 = fcmp olt float %4400, 0x4008051280000000
  br i1 %4403, label %4404, label %4462
; <label>:4404
  %4405 = fcmp olt float %4400, 0x3FE5CCBA40000000
  br i1 %4405, label %4406, label %4410
; <label>:4406
  %4407 = fadd float %4400, 0x4004533280000000
  %4408 = fmul float %4407, 7.000000e+00
  %4409 = fdiv float %4408, 0x4009C66100000000
  br label %4414
; <label>:4410
  %4411 = fadd float %4400, 0xBFE5CCBA40000000
  %4412 = fmul float %4411, 7.000000e+00
  %4413 = fdiv float %4412, 0x400291E400000000
  br label %4414
; <label>:4414
  %4415 = phi float [ %4409, %4406 ], [ %4413, %4410 ]
  %4416 = fptosi float %4415 to i32
  %4417 = sitofp i32 %4416 to float
  %4418 = fsub float %4415, %4417
  %4419 = icmp eq i32 %4416, 0
  br i1 %4405, label %4420, label %4434
; <label>:4420
  br i1 %4419, label %4448, label %4421
; <label>:4421
  %4422 = icmp eq i32 %4416, 1
  br i1 %4422, label %4448, label %4423
; <label>:4423
  %4424 = icmp eq i32 %4416, 2
  br i1 %4424, label %4448, label %4425
; <label>:4425
  %4426 = icmp eq i32 %4416, 3
  br i1 %4426, label %4448, label %4427
; <label>:4427
  %4428 = icmp eq i32 %4416, 4
  br i1 %4428, label %4448, label %4429
; <label>:4429
  %4430 = icmp eq i32 %4416, 5
  %4431 = select i1 %4430, float 0xBFDCAC0840000000, float 0x3F75379FA0000000
  %4432 = select i1 %4430, float 0x3F75379FA0000000, float 0x3FDCDEF440000000
  %4433 = select i1 %4430, float 0x3FDCDEF440000000, float 0x3FED29FAC0000000
  br label %4448
; <label>:4434
  br i1 %4419, label %4448, label %4435
; <label>:4435
  %4436 = icmp eq i32 %4416, 1
  br i1 %4436, label %4448, label %4437
; <label>:4437
  %4438 = icmp eq i32 %4416, 2
  br i1 %4438, label %4448, label %4439
; <label>:4439
  %4440 = icmp eq i32 %4416, 3
  br i1 %4440, label %4448, label %4441
; <label>:4441
  %4442 = icmp eq i32 %4416, 4
  br i1 %4442, label %4448, label %4443
; <label>:4443
  %4444 = icmp eq i32 %4416, 5
  %4445 = select i1 %4444, float 0x3FF99374C0000000, float 0x3FFA58E220000000
  %4446 = select i1 %4444, float 0x3FFA58E220000000, float 0x3FFACB3300000000
  %4447 = select i1 %4444, float 0x3FFACB3300000000, float 0x3FFB018780000000
  br label %4448
; <label>:4448
  %4449 = phi float [ 0xBFFB2EFB20000000, %4420 ], [ 0xBFFB2EFB20000000, %4421 ], [ 0xBFF7A57A80000000, %4423 ], [ 0xBFF3AA64C0000000, %4425 ], [ 0xBFEBAC7100000000, %4427 ], [ 0x3FE07E7940000000, %4434 ], [ 0x3FEB1AFB80000000, %4435 ], [ 0x3FF22C3CA0000000, %4437 ], [ 0x3FF6154CA0000000, %4439 ], [ 0x3FF850B100000000, %4441 ], [ %4431, %4429 ], [ %4445, %4443 ]
  %4450 = phi float [ 0xBFFB2EFB20000000, %4420 ], [ 0xBFF7A57A80000000, %4421 ], [ 0xBFF3AA64C0000000, %4423 ], [ 0xBFEBAC7100000000, %4425 ], [ 0xBFDCAC0840000000, %4427 ], [ 0x3FEB1AFB80000000, %4434 ], [ 0x3FF22C3CA0000000, %4435 ], [ 0x3FF6154CA0000000, %4437 ], [ 0x3FF850B100000000, %4439 ], [ 0x3FF99374C0000000, %4441 ], [ %4432, %4429 ], [ %4446, %4443 ]
  %4451 = phi float [ 0xBFF7A57A80000000, %4420 ], [ 0xBFF3AA64C0000000, %4421 ], [ 0xBFEBAC7100000000, %4423 ], [ 0xBFDCAC0840000000, %4425 ], [ 0x3F75379FA0000000, %4427 ], [ 0x3FF22C3CA0000000, %4434 ], [ 0x3FF6154CA0000000, %4435 ], [ 0x3FF850B100000000, %4437 ], [ 0x3FF99374C0000000, %4439 ], [ 0x3FFA58E220000000, %4441 ], [ %4433, %4429 ], [ %4447, %4443 ]
  %4452 = fmul float %4449, 5.000000e-01
  %4453 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %4450, float %4452), !dx.precise !23
  %4454 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %4451, float %4453), !dx.precise !23
  %4455 = fsub float -0.000000e+00, %4449
  %4456 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %4450, float %4455), !dx.precise !23
  %4457 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %4451, float %4456), !dx.precise !23
  %4458 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %4450, float %4452), !dx.precise !23
  %4459 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %4451, float %4458), !dx.precise !23
  %4460 = fmul float %4418, %4418
  %4461 = call float @dx.op.dot3.f32(i32 55, float %4460, float %4418, float 1.000000e+00, float %4454, float %4457, float %4459), !dx.precise !23
  br label %4466
; <label>:4462
  %4463 = fadd float %4400, 0xC008051280000000
  %4464 = fmul float %4463, 0x3FA47AE140000000
  %4465 = fadd float %4464, 0x3FFAE65D40000000
  br label %4466
; <label>:4466
  %4467 = phi float [ %4461, %4448 ], [ %4465, %4462 ], [ 0xBFFB2EFB20000000, %4393 ]
  %4468 = fmul float %4467, 0x400A934F00000000
  %4469 = call float @dx.op.unary.f32(i32 21, float %4468), !dx.precise !23
  %4470 = fcmp ogt float %3238, 0.000000e+00
  %4471 = select i1 %4470, float %3238, float 0x3F10000000000000
  %4472 = call float @dx.op.unary.f32(i32 23, float %4471), !dx.precise !23
  %4473 = fmul float %4472, 0x3FD3441360000000
  %4474 = fcmp ugt float %4473, 0xC004533280000000
  br i1 %4474, label %4475, label %4539
; <label>:4475
  %4476 = fcmp olt float %4473, 0x4008051280000000
  br i1 %4476, label %4477, label %4535
; <label>:4477
  %4478 = fcmp olt float %4473, 0x3FE5CCBA40000000
  br i1 %4478, label %4479, label %4483
; <label>:4479
  %4480 = fadd float %4473, 0x4004533280000000
  %4481 = fmul float %4480, 7.000000e+00
  %4482 = fdiv float %4481, 0x4009C66100000000
  br label %4487
; <label>:4483
  %4484 = fadd float %4473, 0xBFE5CCBA40000000
  %4485 = fmul float %4484, 7.000000e+00
  %4486 = fdiv float %4485, 0x400291E400000000
  br label %4487
; <label>:4487
  %4488 = phi float [ %4482, %4479 ], [ %4486, %4483 ]
  %4489 = fptosi float %4488 to i32
  %4490 = sitofp i32 %4489 to float
  %4491 = fsub float %4488, %4490
  %4492 = icmp eq i32 %4489, 0
  br i1 %4478, label %4493, label %4507
; <label>:4493
  br i1 %4492, label %4521, label %4494
; <label>:4494
  %4495 = icmp eq i32 %4489, 1
  br i1 %4495, label %4521, label %4496
; <label>:4496
  %4497 = icmp eq i32 %4489, 2
  br i1 %4497, label %4521, label %4498
; <label>:4498
  %4499 = icmp eq i32 %4489, 3
  br i1 %4499, label %4521, label %4500
; <label>:4500
  %4501 = icmp eq i32 %4489, 4
  br i1 %4501, label %4521, label %4502
; <label>:4502
  %4503 = icmp eq i32 %4489, 5
  %4504 = select i1 %4503, float 0xBFDCAC0840000000, float 0x3F75379FA0000000
  %4505 = select i1 %4503, float 0x3F75379FA0000000, float 0x3FDCDEF440000000
  %4506 = select i1 %4503, float 0x3FDCDEF440000000, float 0x3FED29FAC0000000
  br label %4521
; <label>:4507
  br i1 %4492, label %4521, label %4508
; <label>:4508
  %4509 = icmp eq i32 %4489, 1
  br i1 %4509, label %4521, label %4510
; <label>:4510
  %4511 = icmp eq i32 %4489, 2
  br i1 %4511, label %4521, label %4512
; <label>:4512
  %4513 = icmp eq i32 %4489, 3
  br i1 %4513, label %4521, label %4514
; <label>:4514
  %4515 = icmp eq i32 %4489, 4
  br i1 %4515, label %4521, label %4516
; <label>:4516
  %4517 = icmp eq i32 %4489, 5
  %4518 = select i1 %4517, float 0x3FF99374C0000000, float 0x3FFA58E220000000
  %4519 = select i1 %4517, float 0x3FFA58E220000000, float 0x3FFACB3300000000
  %4520 = select i1 %4517, float 0x3FFACB3300000000, float 0x3FFB018780000000
  br label %4521
; <label>:4521
  %4522 = phi float [ 0xBFFB2EFB20000000, %4493 ], [ 0xBFFB2EFB20000000, %4494 ], [ 0xBFF7A57A80000000, %4496 ], [ 0xBFF3AA64C0000000, %4498 ], [ 0xBFEBAC7100000000, %4500 ], [ 0x3FE07E7940000000, %4507 ], [ 0x3FEB1AFB80000000, %4508 ], [ 0x3FF22C3CA0000000, %4510 ], [ 0x3FF6154CA0000000, %4512 ], [ 0x3FF850B100000000, %4514 ], [ %4504, %4502 ], [ %4518, %4516 ]
  %4523 = phi float [ 0xBFFB2EFB20000000, %4493 ], [ 0xBFF7A57A80000000, %4494 ], [ 0xBFF3AA64C0000000, %4496 ], [ 0xBFEBAC7100000000, %4498 ], [ 0xBFDCAC0840000000, %4500 ], [ 0x3FEB1AFB80000000, %4507 ], [ 0x3FF22C3CA0000000, %4508 ], [ 0x3FF6154CA0000000, %4510 ], [ 0x3FF850B100000000, %4512 ], [ 0x3FF99374C0000000, %4514 ], [ %4505, %4502 ], [ %4519, %4516 ]
  %4524 = phi float [ 0xBFF7A57A80000000, %4493 ], [ 0xBFF3AA64C0000000, %4494 ], [ 0xBFEBAC7100000000, %4496 ], [ 0xBFDCAC0840000000, %4498 ], [ 0x3F75379FA0000000, %4500 ], [ 0x3FF22C3CA0000000, %4507 ], [ 0x3FF6154CA0000000, %4508 ], [ 0x3FF850B100000000, %4510 ], [ 0x3FF99374C0000000, %4512 ], [ 0x3FFA58E220000000, %4514 ], [ %4506, %4502 ], [ %4520, %4516 ]
  %4525 = fmul float %4522, 5.000000e-01
  %4526 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %4523, float %4525), !dx.precise !23
  %4527 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %4524, float %4526), !dx.precise !23
  %4528 = fsub float -0.000000e+00, %4522
  %4529 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %4523, float %4528), !dx.precise !23
  %4530 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %4524, float %4529), !dx.precise !23
  %4531 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %4523, float %4525), !dx.precise !23
  %4532 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %4524, float %4531), !dx.precise !23
  %4533 = fmul float %4491, %4491
  %4534 = call float @dx.op.dot3.f32(i32 55, float %4533, float %4491, float 1.000000e+00, float %4527, float %4530, float %4532), !dx.precise !23
  br label %4539
; <label>:4535
  %4536 = fadd float %4473, 0xC008051280000000
  %4537 = fmul float %4536, 0x3FA47AE140000000
  %4538 = fadd float %4537, 0x3FFAE65D40000000
  br label %4539
; <label>:4539
  %4540 = phi float [ %4534, %4521 ], [ %4538, %4535 ], [ 0xBFFB2EFB20000000, %4466 ]
  %4541 = fmul float %4540, 0x400A934F00000000
  %4542 = call float @dx.op.unary.f32(i32 21, float %4541), !dx.precise !23
  br i1 %220, label %4543, label %4635
; <label>:4543
  %4544 = call float @dx.op.dot3.f32(i32 55, float %3236, float %3237, float %3238, float 0x3FD16C3200000000, float 0x3FE59213E0000000, float 0x3FAB7D3140000000), !dx.precise !23
  %4545 = fcmp ogt float %4544, 0.000000e+00
  %4546 = select i1 %4545, float %4544, float 0x3F10000000000000
  %4547 = call float @dx.op.unary.f32(i32 23, float %4546), !dx.precise !23
  %4548 = fmul float %4547, 0x3FD3441360000000
  %4549 = fcmp ugt float %4548, 0xC004533280000000
  br i1 %4549, label %4550, label %4614
; <label>:4550
  %4551 = fcmp olt float %4548, 0x4008051280000000
  br i1 %4551, label %4552, label %4610
; <label>:4552
  %4553 = fcmp olt float %4548, 0x3FE5CCBA40000000
  br i1 %4553, label %4554, label %4558
; <label>:4554
  %4555 = fadd float %4548, 0x4004533280000000
  %4556 = fmul float %4555, 7.000000e+00
  %4557 = fdiv float %4556, 0x4009C66100000000
  br label %4562
; <label>:4558
  %4559 = fadd float %4548, 0xBFE5CCBA40000000
  %4560 = fmul float %4559, 7.000000e+00
  %4561 = fdiv float %4560, 0x400291E400000000
  br label %4562
; <label>:4562
  %4563 = phi float [ %4557, %4554 ], [ %4561, %4558 ]
  %4564 = fptosi float %4563 to i32
  %4565 = sitofp i32 %4564 to float
  %4566 = fsub float %4563, %4565
  %4567 = icmp eq i32 %4564, 0
  br i1 %4553, label %4568, label %4582
; <label>:4568
  br i1 %4567, label %4596, label %4569
; <label>:4569
  %4570 = icmp eq i32 %4564, 1
  br i1 %4570, label %4596, label %4571
; <label>:4571
  %4572 = icmp eq i32 %4564, 2
  br i1 %4572, label %4596, label %4573
; <label>:4573
  %4574 = icmp eq i32 %4564, 3
  br i1 %4574, label %4596, label %4575
; <label>:4575
  %4576 = icmp eq i32 %4564, 4
  br i1 %4576, label %4596, label %4577
; <label>:4577
  %4578 = icmp eq i32 %4564, 5
  %4579 = select i1 %4578, float 0xBFDCAC0840000000, float 0x3F75379FA0000000
  %4580 = select i1 %4578, float 0x3F75379FA0000000, float 0x3FDCDEF440000000
  %4581 = select i1 %4578, float 0x3FDCDEF440000000, float 0x3FED29FAC0000000
  br label %4596
; <label>:4582
  br i1 %4567, label %4596, label %4583
; <label>:4583
  %4584 = icmp eq i32 %4564, 1
  br i1 %4584, label %4596, label %4585
; <label>:4585
  %4586 = icmp eq i32 %4564, 2
  br i1 %4586, label %4596, label %4587
; <label>:4587
  %4588 = icmp eq i32 %4564, 3
  br i1 %4588, label %4596, label %4589
; <label>:4589
  %4590 = icmp eq i32 %4564, 4
  br i1 %4590, label %4596, label %4591
; <label>:4591
  %4592 = icmp eq i32 %4564, 5
  %4593 = select i1 %4592, float 0x3FF99374C0000000, float 0x3FFA58E220000000
  %4594 = select i1 %4592, float 0x3FFA58E220000000, float 0x3FFACB3300000000
  %4595 = select i1 %4592, float 0x3FFACB3300000000, float 0x3FFB018780000000
  br label %4596
; <label>:4596
  %4597 = phi float [ 0xBFFB2EFB20000000, %4568 ], [ 0xBFFB2EFB20000000, %4569 ], [ 0xBFF7A57A80000000, %4571 ], [ 0xBFF3AA64C0000000, %4573 ], [ 0xBFEBAC7100000000, %4575 ], [ 0x3FE07E7940000000, %4582 ], [ 0x3FEB1AFB80000000, %4583 ], [ 0x3FF22C3CA0000000, %4585 ], [ 0x3FF6154CA0000000, %4587 ], [ 0x3FF850B100000000, %4589 ], [ %4579, %4577 ], [ %4593, %4591 ]
  %4598 = phi float [ 0xBFFB2EFB20000000, %4568 ], [ 0xBFF7A57A80000000, %4569 ], [ 0xBFF3AA64C0000000, %4571 ], [ 0xBFEBAC7100000000, %4573 ], [ 0xBFDCAC0840000000, %4575 ], [ 0x3FEB1AFB80000000, %4582 ], [ 0x3FF22C3CA0000000, %4583 ], [ 0x3FF6154CA0000000, %4585 ], [ 0x3FF850B100000000, %4587 ], [ 0x3FF99374C0000000, %4589 ], [ %4580, %4577 ], [ %4594, %4591 ]
  %4599 = phi float [ 0xBFF7A57A80000000, %4568 ], [ 0xBFF3AA64C0000000, %4569 ], [ 0xBFEBAC7100000000, %4571 ], [ 0xBFDCAC0840000000, %4573 ], [ 0x3F75379FA0000000, %4575 ], [ 0x3FF22C3CA0000000, %4582 ], [ 0x3FF6154CA0000000, %4583 ], [ 0x3FF850B100000000, %4585 ], [ 0x3FF99374C0000000, %4587 ], [ 0x3FFA58E220000000, %4589 ], [ %4581, %4577 ], [ %4595, %4591 ]
  %4600 = fmul float %4597, 5.000000e-01
  %4601 = call float @dx.op.tertiary.f32(i32 46, float -1.000000e+00, float %4598, float %4600), !dx.precise !23
  %4602 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %4599, float %4601), !dx.precise !23
  %4603 = fsub float -0.000000e+00, %4597
  %4604 = call float @dx.op.tertiary.f32(i32 46, float 1.000000e+00, float %4598, float %4603), !dx.precise !23
  %4605 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %4599, float %4604), !dx.precise !23
  %4606 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %4598, float %4600), !dx.precise !23
  %4607 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %4599, float %4606), !dx.precise !23
  %4608 = fmul float %4566, %4566
  %4609 = call float @dx.op.dot3.f32(i32 55, float %4608, float %4566, float 1.000000e+00, float %4602, float %4605, float %4607), !dx.precise !23
  br label %4614
; <label>:4610
  %4611 = fadd float %4548, 0xC008051280000000
  %4612 = fmul float %4611, 0x3FA47AE140000000
  %4613 = fadd float %4612, 0x3FFAE65D40000000
  br label %4614
; <label>:4614
  %4615 = phi float [ %4609, %4596 ], [ %4613, %4610 ], [ 0xBFFB2EFB20000000, %4543 ]
  %4616 = fmul float %4615, 0x400A934F00000000
  %4617 = call float @dx.op.unary.f32(i32 21, float %4616), !dx.precise !23
  %4618 = call float @dx.op.binary.f32(i32 35, float %4544, float 0x3E45798EE0000000), !dx.precise !23
  %4619 = fdiv float %4617, %4618
  %4620 = fmul float %3236, %4619
  %4621 = fmul float %3237, %4619
  %4622 = fmul float %3238, %4619
  %4623 = fsub float %4620, %4396
  %4624 = fsub float %4621, %4469
  %4625 = fsub float %4622, %4542
  %4626 = fmul float %223, %4623
  %4627 = fmul float %223, %4624
  %4628 = fmul float %223, %4625
  %4629 = fadd float %4396, %4626
  %4630 = fadd float %4469, %4627
  %4631 = fadd float %4542, %4628
  %4632 = call float @dx.op.binary.f32(i32 35, float 0x3F947AE140000000, float %4629), !dx.precise !23
  %4633 = call float @dx.op.binary.f32(i32 35, float 0x3F947AE140000000, float %4630), !dx.precise !23
  %4634 = call float @dx.op.binary.f32(i32 35, float 0x3F947AE140000000, float %4631), !dx.precise !23
  br label %4635
; <label>:4635
  %4636 = phi float [ %4632, %4614 ], [ %4396, %4539 ]
  %4637 = phi float [ %4633, %4614 ], [ %4469, %4539 ]
  %4638 = phi float [ %4634, %4614 ], [ %4542, %4539 ]
  %4639 = fcmp ogt float %232, 0.000000e+00
  br i1 %4639, label %4640, label %4823
; <label>:4640
  %4641 = fmul float %4636, 0x3FF069C720000000
  %4642 = call float @dx.op.tertiary.f32(i32 46, float 0xBF9488D240000000, float %4637, float %4641), !dx.precise !23
  %4643 = call float @dx.op.tertiary.f32(i32 46, float 0xBF77A40000000000, float %4638, float %4642), !dx.precise !23
  %4644 = fmul float %4636, 0xBF624DE8C0000000
  %4645 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF012C940000000, float %4637, float %4644), !dx.precise !23
  %4646 = call float @dx.op.tertiary.f32(i32 46, float 0xBF6344C000000000, float %4638, float %4645), !dx.precise !23
  %4647 = fmul float %4636, 0xBF7488E120000000
  %4648 = call float @dx.op.tertiary.f32(i32 46, float 0xBF99E5A3E0000000, float %4637, float %4647), !dx.precise !23
  %4649 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF07C1FA0000000, float %4638, float %4648), !dx.precise !23
  %4650 = fmul float %4643, 0x3FDA600000000000
  %4651 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE0C40000000000, float %4646, float %4650), !dx.precise !23
  %4652 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB0600000000000, float %4649, float %4651), !dx.precise !23
  %4653 = fmul float %4643, 0x3FC5580000000000
  %4654 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE70E0000000000, float %4646, float %4653), !dx.precise !23
  %4655 = call float @dx.op.tertiary.f32(i32 46, float 0x3FBCE00000000000, float %4649, float %4654), !dx.precise !23
  %4656 = fmul float %4643, 0x3F98C00000000000
  %4657 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB3500000000000, float %4646, float %4656), !dx.precise !23
  %4658 = call float @dx.op.tertiary.f32(i32 46, float 0x3FECD00000000000, float %4649, float %4657), !dx.precise !23
  %4659 = fmul float %4652, 0x4000AAAAA0000000
  %4660 = fmul float %4655, 0x4000AAAAA0000000
  %4661 = fmul float %4658, 0x4000AAAAA0000000
  %4662 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4659), !dx.precise !23
  %4663 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4660), !dx.precise !23
  %4664 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4661), !dx.precise !23
  %4665 = call float @dx.op.binary.f32(i32 35, float %4662, float 0.000000e+00), !dx.precise !23
  %4666 = call float @dx.op.binary.f32(i32 35, float %4663, float 0.000000e+00), !dx.precise !23
  %4667 = call float @dx.op.binary.f32(i32 35, float %4664, float 0.000000e+00), !dx.precise !23
  %4668 = fmul float %4665, 0x3F1A36E2E0000000
  %4669 = fmul float %4666, 0x3F1A36E2E0000000
  %4670 = fmul float %4667, 0x3F1A36E2E0000000
  %4671 = call float @dx.op.unary.f32(i32 23, float %4668), !dx.precise !23
  %4672 = call float @dx.op.unary.f32(i32 23, float %4669), !dx.precise !23
  %4673 = call float @dx.op.unary.f32(i32 23, float %4670), !dx.precise !23
  %4674 = fmul float %4671, 0x3FC4640000000000
  %4675 = fmul float %4672, 0x3FC4640000000000
  %4676 = fmul float %4673, 0x3FC4640000000000
  %4677 = call float @dx.op.unary.f32(i32 21, float %4674), !dx.precise !23
  %4678 = call float @dx.op.unary.f32(i32 21, float %4675), !dx.precise !23
  %4679 = call float @dx.op.unary.f32(i32 21, float %4676), !dx.precise !23
  %4680 = fmul float %4677, 0x4032DA0000000000
  %4681 = fmul float %4678, 0x4032DA0000000000
  %4682 = fmul float %4679, 0x4032DA0000000000
  %4683 = fadd float %4680, 8.359375e-01
  %4684 = fadd float %4681, 8.359375e-01
  %4685 = fadd float %4682, 8.359375e-01
  %4686 = fmul float %4677, 1.868750e+01
  %4687 = fmul float %4678, 1.868750e+01
  %4688 = fmul float %4679, 1.868750e+01
  %4689 = fadd float %4686, 1.000000e+00
  %4690 = fadd float %4687, 1.000000e+00
  %4691 = fadd float %4688, 1.000000e+00
  %4692 = fdiv float %4683, %4689
  %4693 = fdiv float %4684, %4690
  %4694 = fdiv float %4685, %4691
  %4695 = call float @dx.op.unary.f32(i32 23, float %4692), !dx.precise !23
  %4696 = call float @dx.op.unary.f32(i32 23, float %4693), !dx.precise !23
  %4697 = call float @dx.op.unary.f32(i32 23, float %4694), !dx.precise !23
  %4698 = fmul float %4695, 7.884375e+01
  %4699 = fmul float %4696, 7.884375e+01
  %4700 = fmul float %4697, 7.884375e+01
  %4701 = call float @dx.op.unary.f32(i32 21, float %4698), !dx.precise !23
  %4702 = call float @dx.op.unary.f32(i32 21, float %4699), !dx.precise !23
  %4703 = call float @dx.op.unary.f32(i32 21, float %4700), !dx.precise !23
  %4704 = fmul float %4701, 5.000000e-01
  %4705 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %4702, float %4704), !dx.precise !23
  %4706 = call float @dx.op.tertiary.f32(i32 46, float 0.000000e+00, float %4703, float %4705), !dx.precise !23
  %4707 = fmul float %4701, 0x3FF9D20000000000
  %4708 = call float @dx.op.tertiary.f32(i32 46, float 0xC00A968000000000, float %4702, float %4707), !dx.precise !23
  %4709 = call float @dx.op.tertiary.f32(i32 46, float 0x3FFB5B0000000000, float %4703, float %4708), !dx.precise !23
  %4710 = fmul float %4701, 0x4011834000000000
  %4711 = call float @dx.op.tertiary.f32(i32 46, float 0xC010FB8000000000, float %4702, float %4710), !dx.precise !23
  %4712 = call float @dx.op.tertiary.f32(i32 46, float 0xBFC0F80000000000, float %4703, float %4711), !dx.precise !23
  %4713 = call float @dx.op.dot3.f32(i32 55, float %4636, float %4637, float %4638, float 0x3FD16C3200000000, float 0x3FE59213E0000000, float 0x3FAB7D3140000000), !dx.precise !23
  %4714 = call float @dx.op.binary.f32(i32 35, float 0x3E45798EE0000000, float %4713), !dx.precise !23
  %4715 = fdiv float %4714, 0x4013333340000000
  %4716 = call float @dx.op.unary.f32(i32 23, float %4715), !dx.precise !23
  %4717 = fsub float %242, %241
  %4718 = fsub float %4716, %241
  %4719 = fdiv float %4718, %4717
  %4720 = call float @dx.op.unary.f32(i32 7, float %4719), !dx.precise !23
  %4721 = fmul float %4720, 2.000000e+00
  %4722 = fsub float 3.000000e+00, %4721
  %4723 = fmul float %4720, %4722
  %4724 = fmul float %4720, %4723
  %4725 = fsub float %247, %246
  %4726 = fsub float %4716, %246
  %4727 = fdiv float %4726, %4725
  %4728 = call float @dx.op.unary.f32(i32 7, float %4727), !dx.precise !23
  %4729 = fmul float %4728, 2.000000e+00
  %4730 = fsub float 3.000000e+00, %4729
  %4731 = fmul float %4728, %4730
  %4732 = fmul float %4728, %4731
  %4733 = fsub float 1.000000e+00, %4732
  %4734 = fmul float %4724, %4733
  %4735 = fmul float %250, 0x3FD32E4120000000
  %4736 = fmul float %4709, %4709
  %4737 = fmul float %4712, %4712
  %4738 = fadd float %4736, %4737
  %4739 = call float @dx.op.unary.f32(i32 24, float %4738), !dx.precise !23
  %4740 = call float @dx.op.binary.f32(i32 35, float %4706, float %4735), !dx.precise !23
  %4741 = call float @dx.op.binary.f32(i32 35, float %4740, float 0x3F1A36E2E0000000), !dx.precise !23
  %4742 = fdiv float %4739, %4741
  %4743 = fsub float %237, %236
  %4744 = fsub float %4742, %236
  %4745 = fdiv float %4744, %4743
  %4746 = call float @dx.op.unary.f32(i32 7, float %4745), !dx.precise !23
  %4747 = fmul float %4746, 2.000000e+00
  %4748 = fsub float 3.000000e+00, %4747
  %4749 = fmul float %4746, %4748
  %4750 = fmul float %4746, %4749
  %4751 = fsub float 1.000000e+00, %4750
  %4752 = fmul float %232, %4734
  %4753 = fmul float %4752, %4751
  %4754 = fadd float %4753, 1.000000e+00
  %4755 = fmul float %4709, %4754
  %4756 = fmul float %4712, %4754
  %4757 = call float @dx.op.tertiary.f32(i32 46, float 0x3F81A19D60000000, float %4755, float %4706), !dx.precise !23
  %4758 = call float @dx.op.tertiary.f32(i32 46, float 0x3FBC6C7000000000, float %4756, float %4757), !dx.precise !23
  %4759 = call float @dx.op.tertiary.f32(i32 46, float 0xBF81A19D60000000, float %4755, float %4706), !dx.precise !23
  %4760 = call float @dx.op.tertiary.f32(i32 46, float 0xBFBC6C7000000000, float %4756, float %4759), !dx.precise !23
  %4761 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE1EBC6E0000000, float %4755, float %4706), !dx.precise !23
  %4762 = call float @dx.op.tertiary.f32(i32 46, float 0xBFD48527E0000000, float %4756, float %4761), !dx.precise !23
  %4763 = call float @dx.op.unary.f32(i32 7, float %4758), !dx.precise !23
  %4764 = call float @dx.op.unary.f32(i32 7, float %4760), !dx.precise !23
  %4765 = call float @dx.op.unary.f32(i32 7, float %4762), !dx.precise !23
  %4766 = call float @dx.op.unary.f32(i32 23, float %4763), !dx.precise !23
  %4767 = call float @dx.op.unary.f32(i32 23, float %4764), !dx.precise !23
  %4768 = call float @dx.op.unary.f32(i32 23, float %4765), !dx.precise !23
  %4769 = fmul float %4766, 0x3F89F9B580000000
  %4770 = fmul float %4767, 0x3F89F9B580000000
  %4771 = fmul float %4768, 0x3F89F9B580000000
  %4772 = call float @dx.op.unary.f32(i32 21, float %4769), !dx.precise !23
  %4773 = call float @dx.op.unary.f32(i32 21, float %4770), !dx.precise !23
  %4774 = call float @dx.op.unary.f32(i32 21, float %4771), !dx.precise !23
  %4775 = fadd float %4772, -8.359375e-01
  %4776 = fadd float %4773, -8.359375e-01
  %4777 = fadd float %4774, -8.359375e-01
  %4778 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4775), !dx.precise !23
  %4779 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4776), !dx.precise !23
  %4780 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4777), !dx.precise !23
  %4781 = fmul float %4772, 1.868750e+01
  %4782 = fmul float %4773, 1.868750e+01
  %4783 = fmul float %4774, 1.868750e+01
  %4784 = fsub float 0x4032DA0000000000, %4781
  %4785 = fsub float 0x4032DA0000000000, %4782
  %4786 = fsub float 0x4032DA0000000000, %4783
  %4787 = fdiv float %4778, %4784
  %4788 = fdiv float %4779, %4785
  %4789 = fdiv float %4780, %4786
  %4790 = call float @dx.op.unary.f32(i32 23, float %4787), !dx.precise !23
  %4791 = call float @dx.op.unary.f32(i32 23, float %4788), !dx.precise !23
  %4792 = call float @dx.op.unary.f32(i32 23, float %4789), !dx.precise !23
  %4793 = fmul float %4790, 0x40191C0D60000000
  %4794 = fmul float %4791, 0x40191C0D60000000
  %4795 = fmul float %4792, 0x40191C0D60000000
  %4796 = call float @dx.op.unary.f32(i32 21, float %4793), !dx.precise !23
  %4797 = call float @dx.op.unary.f32(i32 21, float %4794), !dx.precise !23
  %4798 = call float @dx.op.unary.f32(i32 21, float %4795), !dx.precise !23
  %4799 = fmul float %4796, 1.000000e+04
  %4800 = fmul float %4797, 1.000000e+04
  %4801 = fmul float %4798, 1.000000e+04
  %4802 = fmul float %4799, 0x400B7E2BA0000000
  %4803 = call float @dx.op.tertiary.f32(i32 46, float 0xC0040D36C0000000, float %4800, float %4802), !dx.precise !23
  %4804 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB1E163C0000000, float %4801, float %4803), !dx.precise !23
  %4805 = fmul float %4799, 0xBFE9529260000000
  %4806 = call float @dx.op.tertiary.f32(i32 46, float 0x3FFFBCD3E0000000, float %4800, float %4805), !dx.precise !23
  %4807 = call float @dx.op.tertiary.f32(i32 46, float 0xBFC89C5520000000, float %4801, float %4806), !dx.precise !23
  %4808 = fmul float %4799, 0xBF9A929C40000000
  %4809 = call float @dx.op.tertiary.f32(i32 46, float 0xBFB95268C0000000, float %4800, float %4808), !dx.precise !23
  %4810 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF1FF7100000000, float %4801, float %4809), !dx.precise !23
  %4811 = fmul float %4804, 0x3FEF325720000000
  %4812 = call float @dx.op.tertiary.f32(i32 46, float 0x3F9411CAC0000000, float %4807, float %4811), !dx.precise !23
  %4813 = call float @dx.op.tertiary.f32(i32 46, float 0x3F768D5800000000, float %4810, float %4812), !dx.precise !23
  %4814 = fmul float %4804, 0x3F61DAC740000000
  %4815 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEFDB6D40000000, float %4807, float %4814), !dx.precise !23
  %4816 = call float @dx.op.tertiary.f32(i32 46, float 0x3F62B7F400000000, float %4810, float %4815), !dx.precise !23
  %4817 = fmul float %4804, 0x3F73A64540000000
  %4818 = call float @dx.op.tertiary.f32(i32 46, float 0x3F991EEBA0000000, float %4807, float %4817), !dx.precise !23
  %4819 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEF0FBC40000000, float %4810, float %4818), !dx.precise !23
  %4820 = fdiv float %4813, 0x4000AAAAA0000000
  %4821 = fdiv float %4816, 0x4000AAAAA0000000
  %4822 = fdiv float %4819, 0x4000AAAAA0000000
  br label %4823
; <label>:4823
  %4824 = phi float [ %4820, %4640 ], [ %4636, %4635 ]
  %4825 = phi float [ %4821, %4640 ], [ %4637, %4635 ]
  %4826 = phi float [ %4822, %4640 ], [ %4638, %4635 ]
  %4827 = fadd float %4824, 0xBF947AE140000000
  %4828 = fadd float %4825, 0xBF947AE140000000
  %4829 = fadd float %4826, 0xBF947AE140000000
  %4830 = fdiv float %4827, 0x4047FD70A0000000
  %4831 = fdiv float %4828, 0x4047FD70A0000000
  %4832 = fdiv float %4829, 0x4047FD70A0000000
  %4833 = fmul float %4830, 0x3FE532D320000000
  %4834 = call float @dx.op.tertiary.f32(i32 46, float 0x3FC1270CC0000000, float %4831, float %4833), !dx.precise !23
  %4835 = call float @dx.op.tertiary.f32(i32 46, float 0x3FC3FDF540000000, float %4832, float %4834), !dx.precise !23
  %4836 = fmul float %4830, 0x3FD16C3200000000
  %4837 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE59213E0000000, float %4831, float %4836), !dx.precise !23
  %4838 = call float @dx.op.tertiary.f32(i32 46, float 0x3FAB7D3140000000, float %4832, float %4837), !dx.precise !23
  %4839 = fmul float %4830, 0xBF76D571A0000000
  %4840 = call float @dx.op.tertiary.f32(i32 46, float 0x3F70A1FCE0000000, float %4831, float %4839), !dx.precise !23
  %4841 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF02A5960000000, float %4832, float %4840), !dx.precise !23
  %4842 = fadd float %4835, %4838
  %4843 = fadd float %4842, %4841
  %4844 = fcmp oeq float %4843, 0.000000e+00
  %4845 = select i1 %4844, float 0x3DDB7CDFE0000000, float %4843
  %4846 = fdiv float %4835, %4845
  %4847 = fdiv float %4838, %4845
  %4848 = call float @dx.op.binary.f32(i32 35, float 0.000000e+00, float %4838), !dx.precise !23
  %4849 = call float @dx.op.unary.f32(i32 23, float %4848), !dx.precise !23
  %4850 = fmul float %214, %4849
  %4851 = call float @dx.op.unary.f32(i32 21, float %4850), !dx.precise !23
  %4852 = call float @dx.op.binary.f32(i32 35, float %4847, float 0x3DDB7CDFE0000000), !dx.precise !23
  %4853 = fdiv float 1.000000e+00, %4852
  %4854 = fmul float %4846, %4851
  %4855 = fmul float %4854, %4853
  %4856 = fsub float 1.000000e+00, %4846
  %4857 = fsub float %4856, %4847
  %4858 = fmul float %4857, %4851
  %4859 = fmul float %4858, %4853
  %4860 = fmul float %4855, 0x3FFA41A1C0000000
  %4861 = call float @dx.op.tertiary.f32(i32 46, float 0xBFD4C993C0000000, float %4851, float %4860), !dx.precise !23
  %4862 = call float @dx.op.tertiary.f32(i32 46, float 0xBFCE432A20000000, float %4859, float %4861), !dx.precise !23
  %4863 = fmul float %4855, 0xBFE53CB9E0000000
  %4864 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF9D86600000000, float %4851, float %4863), !dx.precise !23
  %4865 = call float @dx.op.tertiary.f32(i32 46, float 0x3F91289380000000, float %4859, float %4864), !dx.precise !23
  %4866 = fmul float %4855, 0x3F8801A600000000
  %4867 = call float @dx.op.tertiary.f32(i32 46, float 0xBF80F76F00000000, float %4851, float %4866), !dx.precise !23
  %4868 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEFA0EE40000000, float %4859, float %4867), !dx.precise !23
  %4869 = call float @dx.op.dot3.f32(i32 55, float %4862, float %4865, float %4868, float 0x3FD16C3200000000, float 0x3FE59213E0000000, float 0x3FAB7D3140000000), !dx.precise !23
  %4870 = fsub float %4862, %4869
  %4871 = fsub float %4865, %4869
  %4872 = fsub float %4868, %4869
  %4873 = fmul float %217, %4870
  %4874 = fmul float %217, %4871
  %4875 = fmul float %217, %4872
  %4876 = fadd float %4869, %4873
  %4877 = fadd float %4869, %4874
  %4878 = fadd float %4869, %4875
  %4879 = fmul float %4876, 0x3FE532D320000000
  %4880 = call float @dx.op.tertiary.f32(i32 46, float 0x3FC1270CC0000000, float %4877, float %4879), !dx.precise !23
  %4881 = call float @dx.op.tertiary.f32(i32 46, float 0x3FC3FDF540000000, float %4878, float %4880), !dx.precise !23
  %4882 = fmul float %4876, 0x3FD16C3200000000
  %4883 = call float @dx.op.tertiary.f32(i32 46, float 0x3FE59213E0000000, float %4877, float %4882), !dx.precise !23
  %4884 = call float @dx.op.tertiary.f32(i32 46, float 0x3FAB7D3140000000, float %4878, float %4883), !dx.precise !23
  %4885 = fmul float %4876, 0xBF76D571A0000000
  %4886 = call float @dx.op.tertiary.f32(i32 46, float 0x3F70A1FCE0000000, float %4877, float %4885), !dx.precise !23
  %4887 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF02A5960000000, float %4878, float %4886), !dx.precise !23
  %4888 = fmul float %4881, 0x3FEF9756C0000000
  %4889 = call float @dx.op.tertiary.f32(i32 46, float 0xBF790A2F40000000, float %4884, float %4888), !dx.precise !23
  %4890 = call float @dx.op.tertiary.f32(i32 46, float 0x3F90560F00000000, float %4887, float %4889), !dx.precise !23
  %4891 = fmul float %4881, 0xBF7F1F7860000000
  %4892 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF0079FE0000000, float %4884, float %4891), !dx.precise !23
  %4893 = call float @dx.op.tertiary.f32(i32 46, float 0x3F75D4F2A0000000, float %4887, float %4892), !dx.precise !23
  %4894 = fmul float %4881, 0x3F692BA920000000
  %4895 = call float @dx.op.tertiary.f32(i32 46, float 0xBF74DF80C0000000, float %4884, float %4894), !dx.precise !23
  %4896 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF14E9060000000, float %4887, float %4895), !dx.precise !23
  %4897 = fmul float %4890, 0x4009ED81A0000000
  %4898 = call float @dx.op.tertiary.f32(i32 46, float 0xBFF8991F20000000, float %4893, float %4897), !dx.precise !23
  %4899 = call float @dx.op.tertiary.f32(i32 46, float 0xBFDFE93D20000000, float %4896, float %4898), !dx.precise !23
  %4900 = fmul float %4890, 0xBFEF040B40000000
  %4901 = call float @dx.op.tertiary.f32(i32 46, float 0x3FFE03F680000000, float %4893, float %4900), !dx.precise !23
  %4902 = call float @dx.op.tertiary.f32(i32 46, float 0x3FA546B460000000, float %4896, float %4901), !dx.precise !23
  %4903 = fmul float %4890, 0x3FAC7B8BC0000000
  %4904 = call float @dx.op.tertiary.f32(i32 46, float 0xBFCA1BEAC0000000, float %4893, float %4903), !dx.precise !23
  %4905 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF0E95B00000000, float %4896, float %4904), !dx.precise !23
  %4906 = call float @dx.op.unary.f32(i32 7, float %4899), !dx.precise !23
  %4907 = call float @dx.op.unary.f32(i32 7, float %4902), !dx.precise !23
  %4908 = call float @dx.op.unary.f32(i32 7, float %4905), !dx.precise !23
  %4909 = fmul float %4906, 0x3FE39E7E60000000
  %4910 = call float @dx.op.tertiary.f32(i32 46, float 0x3FD5BABF40000000, float %4907, float %4909), !dx.precise !23
  %4911 = call float @dx.op.tertiary.f32(i32 46, float 0x3FA8421D80000000, float %4908, float %4910), !dx.precise !23
  %4912 = fmul float %4906, 0x3FB1F83740000000
  %4913 = call float @dx.op.tertiary.f32(i32 46, float 0x3FED52C560000000, float %4907, float %4912), !dx.precise !23
  %4914 = call float @dx.op.tertiary.f32(i32 46, float 0x3F8B8CF180000000, float %4908, float %4913), !dx.precise !23
  %4915 = fmul float %4906, 0x3F951C4100000000
  %4916 = call float @dx.op.tertiary.f32(i32 46, float 0x3FBC0CC3E0000000, float %4907, float %4915), !dx.precise !23
  %4917 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEBD58560000000, float %4908, float %4916), !dx.precise !23
  br label %4918
; <label>:4918
  %4919 = phi float [ %2071, %2067 ], [ %2895, %2891 ], [ %4911, %4823 ], [ %4320, %4270 ]
  %4920 = phi float [ %2072, %2067 ], [ %2896, %2891 ], [ %4914, %4823 ], [ %4321, %4270 ]
  %4921 = phi float [ %2073, %2067 ], [ %2897, %2891 ], [ %4917, %4823 ], [ %4322, %4270 ]
  %4922 = fmul float %253, %4919
  %4923 = fmul float %253, %4920
  %4924 = fmul float %253, %4921
  %4925 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %4922)
  br i1 %4925, label %4926, label %4928
; <label>:4926
  %4927 = call float @dx.op.binary.f32(i32 35, float %4922, float 0.000000e+00), !dx.precise !23
  br label %4928
; <label>:4928
  %4929 = phi float [ %4927, %4926 ], [ 0.000000e+00, %4918 ]
  %4930 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %4923)
  br i1 %4930, label %4931, label %4933
; <label>:4931
  %4932 = call float @dx.op.binary.f32(i32 35, float %4923, float 0.000000e+00), !dx.precise !23
  br label %4933
; <label>:4933
  %4934 = phi float [ %4932, %4931 ], [ 0.000000e+00, %4928 ]
  %4935 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %4924)
  br i1 %4935, label %4936, label %4938
; <label>:4936
  %4937 = call float @dx.op.binary.f32(i32 35, float %4924, float 0.000000e+00), !dx.precise !23
  br label %4938
; <label>:4938
  %4939 = phi float [ %4937, %4936 ], [ 0.000000e+00, %4933 ]
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 0, float %4929)
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 1, float %4934)
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 2, float %4939)
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 3, float 1.000000e+00)
  ret void
}
