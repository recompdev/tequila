; dxc 1.10(5607-b6a4228f)(1.10.2611.19) | -T ps_6_0 -E main -HV 2021 -O3 -Gis
; src-fnv1a64: 9bc3c5065ba31959
; LarpHdrConfig                     cbuffer      NA          NA     CB0   cb13,space50     1
define void @main() {
  %1 = call %dx.types.Handle @dx.op.createHandle(i32 57, i8 2, i32 0, i32 13, i1 false)
  %2 = call i32 @dx.op.loadInput.i32(i32 4, i32 3, i32 0, i8 0, i32 undef)
  %3 = call float @dx.op.loadInput.f32(i32 4, i32 2, i32 0, i8 0, i32 undef), !dx.precise !21
  %4 = call float @dx.op.loadInput.f32(i32 4, i32 1, i32 0, i8 0, i32 undef), !dx.precise !21
  %5 = call float @dx.op.loadInput.f32(i32 4, i32 1, i32 0, i8 1, i32 undef), !dx.precise !21
  %6 = call float @dx.op.loadInput.f32(i32 4, i32 1, i32 0, i8 2, i32 undef), !dx.precise !21
  %7 = call float @dx.op.loadInput.f32(i32 4, i32 0, i32 0, i8 0, i32 undef), !dx.precise !21
  %8 = call float @dx.op.loadInput.f32(i32 4, i32 0, i32 0, i8 1, i32 undef), !dx.precise !21
  %9 = call float @dx.op.loadInput.f32(i32 4, i32 0, i32 0, i8 2, i32 undef), !dx.precise !21
  %10 = call %dx.types.CBufRet.f32 @dx.op.cbufferLoadLegacy.f32(i32 59, %dx.types.Handle %1, i32 0)
  %11 = extractvalue %dx.types.CBufRet.f32 %10, 2
  %12 = call float @dx.op.binary.f32(i32 35, float %11, float 4.000000e+01), !dx.precise !21
  %13 = call float @dx.op.binary.f32(i32 36, float %12, float 1.000000e+03), !dx.precise !21
  %14 = fmul float %4, 0x3FFB47E380000000
  %15 = call float @dx.op.tertiary.f32(i32 46, float 0xBFE3E5B8A0000000, float %5, float %14), !dx.precise !21
  %16 = call float @dx.op.tertiary.f32(i32 46, float 0xBFB5507420000000, float %6, float %15), !dx.precise !21
  %17 = fmul float %4, 0xBFC0AC3E00000000
  %18 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF240BC80000000, float %5, float %17), !dx.precise !21
  %19 = call float @dx.op.tertiary.f32(i32 46, float 0xBF859A5B60000000, float %6, float %18), !dx.precise !21
  %20 = fmul float %4, 0xBF98945600000000
  %21 = call float @dx.op.tertiary.f32(i32 46, float 0xBFC0820E20000000, float %5, float %20), !dx.precise !21
  %22 = call float @dx.op.tertiary.f32(i32 46, float 0x3FF2729320000000, float %6, float %21), !dx.precise !21
  %23 = fdiv float %16, %13
  %24 = fdiv float %19, %13
  %25 = fdiv float %22, %13
  %26 = call float @dx.op.unary.f32(i32 6, float %23), !dx.precise !21
  %27 = fcmp ogt float %26, 0.000000e+00
  br i1 %27, label %28, label %37
; <label>:28
  %29 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %23)
  br i1 %29, label %30, label %37
; <label>:30
  %31 = call float @dx.op.unary.f32(i32 23, float %26), !dx.precise !21
  %32 = fmul float %31, 0x3FDAAAAAA0000000
  %33 = call float @dx.op.unary.f32(i32 21, float %32), !dx.precise !21
  %34 = fcmp olt float %23, 0.000000e+00
  %35 = fsub float -0.000000e+00, %33
  %36 = select i1 %34, float %35, float %33
  br label %37
; <label>:37
  %38 = phi float [ %36, %30 ], [ 0.000000e+00, %28 ], [ 0.000000e+00, %0 ]
  %39 = call float @dx.op.unary.f32(i32 6, float %24), !dx.precise !21
  %40 = fcmp ogt float %39, 0.000000e+00
  br i1 %40, label %41, label %50
; <label>:41
  %42 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %24)
  br i1 %42, label %43, label %50
; <label>:43
  %44 = call float @dx.op.unary.f32(i32 23, float %39), !dx.precise !21
  %45 = fmul float %44, 0x3FDAAAAAA0000000
  %46 = call float @dx.op.unary.f32(i32 21, float %45), !dx.precise !21
  %47 = fcmp olt float %24, 0.000000e+00
  %48 = fsub float -0.000000e+00, %46
  %49 = select i1 %47, float %48, float %46
  br label %50
; <label>:50
  %51 = phi float [ %49, %43 ], [ 0.000000e+00, %41 ], [ 0.000000e+00, %37 ]
  %52 = call float @dx.op.unary.f32(i32 6, float %25), !dx.precise !21
  %53 = fcmp ogt float %52, 0.000000e+00
  br i1 %53, label %54, label %63
; <label>:54
  %55 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %25)
  br i1 %55, label %56, label %63
; <label>:56
  %57 = call float @dx.op.unary.f32(i32 23, float %52), !dx.precise !21
  %58 = fmul float %57, 0x3FDAAAAAA0000000
  %59 = call float @dx.op.unary.f32(i32 21, float %58), !dx.precise !21
  %60 = fcmp olt float %25, 0.000000e+00
  %61 = fsub float -0.000000e+00, %59
  %62 = select i1 %60, float %61, float %59
  br label %63
; <label>:63
  %64 = phi float [ %62, %56 ], [ 0.000000e+00, %54 ], [ 0.000000e+00, %50 ]
  %65 = icmp ult i32 %2, 14
  br i1 %65, label %66, label %311
; <label>:66
  %67 = icmp ult i32 %2, 7
  br i1 %67, label %68, label %144
; <label>:68
  %69 = icmp ult i32 %2, 4
  br i1 %69, label %70, label %85
; <label>:70
  %71 = icmp ult i32 %2, 2
  br i1 %71, label %788, label %72
; <label>:72
  %73 = icmp eq i32 %2, 2
  br i1 %73, label %74, label %78
; <label>:74
  %75 = call float @dx.op.binary.f32(i32 36, float %7, float %38), !dx.precise !21
  %76 = call float @dx.op.binary.f32(i32 36, float %8, float %51), !dx.precise !21
  %77 = call float @dx.op.binary.f32(i32 36, float %9, float %64), !dx.precise !21
  br label %788
; <label>:78
  %79 = call float @dx.op.binary.f32(i32 35, float %7, float 0.000000e+00), !dx.precise !21
  %80 = call float @dx.op.binary.f32(i32 35, float %8, float 0.000000e+00), !dx.precise !21
  %81 = call float @dx.op.binary.f32(i32 35, float %9, float 0.000000e+00), !dx.precise !21
  %82 = fmul float %38, %79
  %83 = fmul float %51, %80
  %84 = fmul float %64, %81
  br label %788
; <label>:85
  %86 = icmp eq i32 %2, 4
  br i1 %86, label %87, label %118
; <label>:87
  %88 = call float @dx.op.unary.f32(i32 7, float %38), !dx.precise !21
  %89 = call float @dx.op.unary.f32(i32 7, float %51), !dx.precise !21
  %90 = call float @dx.op.unary.f32(i32 7, float %64), !dx.precise !21
  %91 = call float @dx.op.unary.f32(i32 7, float %7), !dx.precise !21
  %92 = call float @dx.op.unary.f32(i32 7, float %8), !dx.precise !21
  %93 = call float @dx.op.unary.f32(i32 7, float %9), !dx.precise !21
  %94 = fsub float 1.000000e+00, %88
  %95 = fsub float 1.000000e+00, %89
  %96 = fsub float 1.000000e+00, %90
  %97 = call float @dx.op.binary.f32(i32 35, float %91, float 0x3EB0C6F7A0000000), !dx.precise !21
  %98 = call float @dx.op.binary.f32(i32 35, float %92, float 0x3EB0C6F7A0000000), !dx.precise !21
  %99 = call float @dx.op.binary.f32(i32 35, float %93, float 0x3EB0C6F7A0000000), !dx.precise !21
  %100 = fdiv float 1.000000e+00, %97
  %101 = fdiv float 1.000000e+00, %98
  %102 = fdiv float 1.000000e+00, %99
  %103 = fmul float %94, %100
  %104 = fmul float %95, %101
  %105 = fmul float %96, %102
  %106 = fsub float 1.000000e+00, %103
  %107 = fsub float 1.000000e+00, %104
  %108 = fsub float 1.000000e+00, %105
  %109 = call float @dx.op.unary.f32(i32 7, float %106), !dx.precise !21
  %110 = call float @dx.op.unary.f32(i32 7, float %107), !dx.precise !21
  %111 = call float @dx.op.unary.f32(i32 7, float %108), !dx.precise !21
  %112 = fsub float %38, %88
  %113 = fsub float %51, %89
  %114 = fsub float %64, %90
  %115 = fadd float %112, %109
  %116 = fadd float %113, %110
  %117 = fadd float %114, %111
  br label %788
; <label>:118
  %119 = icmp eq i32 %2, 5
  br i1 %119, label %120, label %133
; <label>:120
  %121 = fadd float %7, %38
  %122 = fadd float %8, %51
  %123 = fadd float %9, %64
  %124 = fadd float %121, -1.000000e+00
  %125 = fadd float %122, -1.000000e+00
  %126 = fadd float %123, -1.000000e+00
  %127 = call float @dx.op.binary.f32(i32 36, float %38, float 0.000000e+00), !dx.precise !21
  %128 = call float @dx.op.binary.f32(i32 36, float %51, float 0.000000e+00), !dx.precise !21
  %129 = call float @dx.op.binary.f32(i32 36, float %64, float 0.000000e+00), !dx.precise !21
  %130 = call float @dx.op.binary.f32(i32 35, float %127, float %124), !dx.precise !21
  %131 = call float @dx.op.binary.f32(i32 35, float %128, float %125), !dx.precise !21
  %132 = call float @dx.op.binary.f32(i32 35, float %129, float %126), !dx.precise !21
  br label %788
; <label>:133
  %134 = fmul float %8, 0x3FE6E2EB20000000
  %135 = call float @dx.op.tertiary.f32(i32 46, float 0x3FCB367A00000000, float %7, float %134), !dx.precise !21
  %136 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB27BB300000000, float %9, float %135), !dx.precise !21
  %137 = fmul float %51, 0x3FE6E2EB20000000
  %138 = call float @dx.op.tertiary.f32(i32 46, float 0x3FCB367A00000000, float %38, float %137), !dx.precise !21
  %139 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB27BB300000000, float %64, float %138), !dx.precise !21
  %140 = fcmp olt float %136, %139
  %141 = select i1 %140, float %7, float %38
  %142 = select i1 %140, float %8, float %51
  %143 = select i1 %140, float %9, float %64
  br label %788
; <label>:144
  %145 = icmp ult i32 %2, 11
  br i1 %145, label %146, label %219
; <label>:146
  %147 = icmp eq i32 %2, 7
  br i1 %147, label %148, label %152
; <label>:148
  %149 = call float @dx.op.binary.f32(i32 35, float %7, float %38), !dx.precise !21
  %150 = call float @dx.op.binary.f32(i32 35, float %8, float %51), !dx.precise !21
  %151 = call float @dx.op.binary.f32(i32 35, float %9, float %64), !dx.precise !21
  br label %788
; <label>:152
  %153 = icmp eq i32 %2, 8
  br i1 %153, label %154, label %182
; <label>:154
  %155 = call float @dx.op.unary.f32(i32 7, float %38), !dx.precise !21
  %156 = call float @dx.op.unary.f32(i32 7, float %51), !dx.precise !21
  %157 = call float @dx.op.unary.f32(i32 7, float %64), !dx.precise !21
  %158 = call float @dx.op.unary.f32(i32 7, float %7), !dx.precise !21
  %159 = call float @dx.op.unary.f32(i32 7, float %8), !dx.precise !21
  %160 = call float @dx.op.unary.f32(i32 7, float %9), !dx.precise !21
  %161 = fsub float 1.000000e+00, %155
  %162 = fsub float 1.000000e+00, %156
  %163 = fsub float 1.000000e+00, %157
  %164 = fsub float 1.000000e+00, %158
  %165 = fsub float 1.000000e+00, %159
  %166 = fsub float 1.000000e+00, %160
  %167 = fmul float %161, %164
  %168 = fmul float %162, %165
  %169 = fmul float %163, %166
  %170 = fsub float 1.000000e+00, %167
  %171 = fsub float 1.000000e+00, %168
  %172 = fsub float 1.000000e+00, %169
  %173 = call float @dx.op.unary.f32(i32 7, float %170), !dx.precise !21
  %174 = call float @dx.op.unary.f32(i32 7, float %171), !dx.precise !21
  %175 = call float @dx.op.unary.f32(i32 7, float %172), !dx.precise !21
  %176 = fsub float %38, %155
  %177 = fsub float %51, %156
  %178 = fsub float %64, %157
  %179 = fadd float %176, %173
  %180 = fadd float %177, %174
  %181 = fadd float %178, %175
  br label %788
; <label>:182
  %183 = icmp eq i32 %2, 9
  br i1 %183, label %184, label %212
; <label>:184
  %185 = call float @dx.op.unary.f32(i32 7, float %38), !dx.precise !21
  %186 = call float @dx.op.unary.f32(i32 7, float %51), !dx.precise !21
  %187 = call float @dx.op.unary.f32(i32 7, float %64), !dx.precise !21
  %188 = call float @dx.op.unary.f32(i32 7, float %7), !dx.precise !21
  %189 = call float @dx.op.unary.f32(i32 7, float %8), !dx.precise !21
  %190 = call float @dx.op.unary.f32(i32 7, float %9), !dx.precise !21
  %191 = fsub float 1.000000e+00, %188
  %192 = fsub float 1.000000e+00, %189
  %193 = fsub float 1.000000e+00, %190
  %194 = call float @dx.op.binary.f32(i32 35, float %191, float 0x3EB0C6F7A0000000), !dx.precise !21
  %195 = call float @dx.op.binary.f32(i32 35, float %192, float 0x3EB0C6F7A0000000), !dx.precise !21
  %196 = call float @dx.op.binary.f32(i32 35, float %193, float 0x3EB0C6F7A0000000), !dx.precise !21
  %197 = fdiv float 1.000000e+00, %194
  %198 = fdiv float 1.000000e+00, %195
  %199 = fdiv float 1.000000e+00, %196
  %200 = fmul float %185, %197
  %201 = fmul float %186, %198
  %202 = fmul float %187, %199
  %203 = call float @dx.op.unary.f32(i32 7, float %200), !dx.precise !21
  %204 = call float @dx.op.unary.f32(i32 7, float %201), !dx.precise !21
  %205 = call float @dx.op.unary.f32(i32 7, float %202), !dx.precise !21
  %206 = fsub float %38, %185
  %207 = fsub float %51, %186
  %208 = fsub float %64, %187
  %209 = fadd float %206, %203
  %210 = fadd float %207, %204
  %211 = fadd float %208, %205
  br label %788
; <label>:212
  %213 = call float @dx.op.binary.f32(i32 35, float %7, float 0.000000e+00), !dx.precise !21
  %214 = call float @dx.op.binary.f32(i32 35, float %8, float 0.000000e+00), !dx.precise !21
  %215 = call float @dx.op.binary.f32(i32 35, float %9, float 0.000000e+00), !dx.precise !21
  %216 = fadd float %38, %213
  %217 = fadd float %51, %214
  %218 = fadd float %64, %215
  br label %788
; <label>:219
  %220 = icmp eq i32 %2, 11
  br i1 %220, label %221, label %232
; <label>:221
  %222 = fmul float %8, 0x3FE6E2EB20000000
  %223 = call float @dx.op.tertiary.f32(i32 46, float 0x3FCB367A00000000, float %7, float %222), !dx.precise !21
  %224 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB27BB300000000, float %9, float %223), !dx.precise !21
  %225 = fmul float %51, 0x3FE6E2EB20000000
  %226 = call float @dx.op.tertiary.f32(i32 46, float 0x3FCB367A00000000, float %38, float %225), !dx.precise !21
  %227 = call float @dx.op.tertiary.f32(i32 46, float 0x3FB27BB300000000, float %64, float %226), !dx.precise !21
  %228 = fcmp ogt float %224, %227
  %229 = select i1 %228, float %7, float %38
  %230 = select i1 %228, float %8, float %51
  %231 = select i1 %228, float %9, float %64
  br label %788
; <label>:232
  %233 = icmp eq i32 %2, 12
  %234 = call float @dx.op.unary.f32(i32 7, float %38), !dx.precise !21
  %235 = call float @dx.op.unary.f32(i32 7, float %51), !dx.precise !21
  %236 = call float @dx.op.unary.f32(i32 7, float %64), !dx.precise !21
  %237 = call float @dx.op.unary.f32(i32 7, float %7), !dx.precise !21
  %238 = call float @dx.op.unary.f32(i32 7, float %8), !dx.precise !21
  %239 = call float @dx.op.unary.f32(i32 7, float %9), !dx.precise !21
  %240 = fmul float %237, 2.000000e+00
  %241 = fmul float %238, 2.000000e+00
  %242 = fmul float %239, 2.000000e+00
  %243 = fsub float 1.000000e+00, %237
  %244 = fsub float 1.000000e+00, %238
  %245 = fsub float 1.000000e+00, %239
  %246 = fsub float %38, %234
  %247 = fsub float %51, %235
  %248 = fsub float %64, %236
  br i1 %233, label %249, label %274
; <label>:249
  %250 = fmul float %234, %240
  %251 = fmul float %235, %241
  %252 = fmul float %236, %242
  %253 = fsub float 1.000000e+00, %234
  %254 = fsub float 1.000000e+00, %235
  %255 = fsub float 1.000000e+00, %236
  %256 = fmul float %243, -2.000000e+00
  %257 = fmul float %244, -2.000000e+00
  %258 = fmul float %245, -2.000000e+00
  %259 = call float @dx.op.tertiary.f32(i32 46, float %256, float %253, float 1.000000e+00), !dx.precise !21
  %260 = call float @dx.op.tertiary.f32(i32 46, float %257, float %254, float 1.000000e+00), !dx.precise !21
  %261 = call float @dx.op.tertiary.f32(i32 46, float %258, float %255, float 1.000000e+00), !dx.precise !21
  %262 = fcmp olt float %234, 5.000000e-01
  %263 = fcmp olt float %235, 5.000000e-01
  %264 = fcmp olt float %236, 5.000000e-01
  %265 = select i1 %262, float %250, float %259
  %266 = select i1 %263, float %251, float %260
  %267 = select i1 %264, float %252, float %261
  %268 = call float @dx.op.unary.f32(i32 7, float %265), !dx.precise !21
  %269 = call float @dx.op.unary.f32(i32 7, float %266), !dx.precise !21
  %270 = call float @dx.op.unary.f32(i32 7, float %267), !dx.precise !21
  %271 = fadd float %246, %268
  %272 = fadd float %247, %269
  %273 = fadd float %248, %270
  br label %788
; <label>:274
  %275 = call float @dx.op.tertiary.f32(i32 46, float -2.000000e+00, float %237, float 1.000000e+00), !dx.precise !21
  %276 = call float @dx.op.tertiary.f32(i32 46, float -2.000000e+00, float %238, float 1.000000e+00), !dx.precise !21
  %277 = call float @dx.op.tertiary.f32(i32 46, float -2.000000e+00, float %239, float 1.000000e+00), !dx.precise !21
  %278 = call float @dx.op.tertiary.f32(i32 46, float %234, float %275, float %240), !dx.precise !21
  %279 = call float @dx.op.tertiary.f32(i32 46, float %235, float %276, float %241), !dx.precise !21
  %280 = call float @dx.op.tertiary.f32(i32 46, float %236, float %277, float %242), !dx.precise !21
  %281 = fmul float %234, %278
  %282 = fmul float %235, %279
  %283 = fmul float %236, %280
  %284 = fmul float %234, 2.000000e+00
  %285 = fmul float %235, 2.000000e+00
  %286 = fmul float %236, 2.000000e+00
  %287 = fmul float %284, %243
  %288 = fmul float %285, %244
  %289 = fmul float %286, %245
  %290 = call float @dx.op.tertiary.f32(i32 46, float 2.000000e+00, float %237, float -1.000000e+00), !dx.precise !21
  %291 = call float @dx.op.tertiary.f32(i32 46, float 2.000000e+00, float %238, float -1.000000e+00), !dx.precise !21
  %292 = call float @dx.op.tertiary.f32(i32 46, float 2.000000e+00, float %239, float -1.000000e+00), !dx.precise !21
  %293 = call float @dx.op.unary.f32(i32 24, float %234), !dx.precise !21
  %294 = call float @dx.op.unary.f32(i32 24, float %235), !dx.precise !21
  %295 = call float @dx.op.unary.f32(i32 24, float %236), !dx.precise !21
  %296 = call float @dx.op.tertiary.f32(i32 46, float %293, float %290, float %287), !dx.precise !21
  %297 = call float @dx.op.tertiary.f32(i32 46, float %294, float %291, float %288), !dx.precise !21
  %298 = call float @dx.op.tertiary.f32(i32 46, float %295, float %292, float %289), !dx.precise !21
  %299 = fcmp olt float %237, 5.000000e-01
  %300 = fcmp olt float %238, 5.000000e-01
  %301 = fcmp olt float %239, 5.000000e-01
  %302 = select i1 %299, float %281, float %296
  %303 = select i1 %300, float %282, float %297
  %304 = select i1 %301, float %283, float %298
  %305 = call float @dx.op.unary.f32(i32 7, float %302), !dx.precise !21
  %306 = call float @dx.op.unary.f32(i32 7, float %303), !dx.precise !21
  %307 = call float @dx.op.unary.f32(i32 7, float %304), !dx.precise !21
  %308 = fadd float %246, %305
  %309 = fadd float %247, %306
  %310 = fadd float %248, %307
  br label %788
; <label>:311
  %312 = icmp ult i32 %2, 21
  br i1 %312, label %313, label %494
; <label>:313
  %314 = icmp ult i32 %2, 17
  br i1 %314, label %315, label %424
; <label>:315
  %316 = icmp eq i32 %2, 14
  br i1 %316, label %317, label %357
; <label>:317
  %318 = call float @dx.op.unary.f32(i32 7, float %38), !dx.precise !21
  %319 = call float @dx.op.unary.f32(i32 7, float %51), !dx.precise !21
  %320 = call float @dx.op.unary.f32(i32 7, float %64), !dx.precise !21
  %321 = call float @dx.op.unary.f32(i32 7, float %7), !dx.precise !21
  %322 = call float @dx.op.unary.f32(i32 7, float %8), !dx.precise !21
  %323 = call float @dx.op.unary.f32(i32 7, float %9), !dx.precise !21
  %324 = fmul float %321, 2.000000e+00
  %325 = fmul float %322, 2.000000e+00
  %326 = fmul float %323, 2.000000e+00
  %327 = fmul float %318, %324
  %328 = fmul float %319, %325
  %329 = fmul float %320, %326
  %330 = fsub float 1.000000e+00, %318
  %331 = fsub float 1.000000e+00, %319
  %332 = fsub float 1.000000e+00, %320
  %333 = fsub float 1.000000e+00, %321
  %334 = fsub float 1.000000e+00, %322
  %335 = fsub float 1.000000e+00, %323
  %336 = fmul float %333, -2.000000e+00
  %337 = fmul float %334, -2.000000e+00
  %338 = fmul float %335, -2.000000e+00
  %339 = call float @dx.op.tertiary.f32(i32 46, float %336, float %330, float 1.000000e+00), !dx.precise !21
  %340 = call float @dx.op.tertiary.f32(i32 46, float %337, float %331, float 1.000000e+00), !dx.precise !21
  %341 = call float @dx.op.tertiary.f32(i32 46, float %338, float %332, float 1.000000e+00), !dx.precise !21
  %342 = fcmp olt float %321, 5.000000e-01
  %343 = fcmp olt float %322, 5.000000e-01
  %344 = fcmp olt float %323, 5.000000e-01
  %345 = select i1 %342, float %327, float %339
  %346 = select i1 %343, float %328, float %340
  %347 = select i1 %344, float %329, float %341
  %348 = call float @dx.op.unary.f32(i32 7, float %345), !dx.precise !21
  %349 = call float @dx.op.unary.f32(i32 7, float %346), !dx.precise !21
  %350 = call float @dx.op.unary.f32(i32 7, float %347), !dx.precise !21
  %351 = fsub float %38, %318
  %352 = fsub float %51, %319
  %353 = fsub float %64, %320
  %354 = fadd float %351, %348
  %355 = fadd float %352, %349
  %356 = fadd float %353, %350
  br label %788
; <label>:357
  %358 = icmp eq i32 %2, 15
  br i1 %358, label %359, label %411
; <label>:359
  %360 = call float @dx.op.unary.f32(i32 7, float %38), !dx.precise !21
  %361 = call float @dx.op.unary.f32(i32 7, float %51), !dx.precise !21
  %362 = call float @dx.op.unary.f32(i32 7, float %64), !dx.precise !21
  %363 = call float @dx.op.unary.f32(i32 7, float %7), !dx.precise !21
  %364 = call float @dx.op.unary.f32(i32 7, float %8), !dx.precise !21
  %365 = call float @dx.op.unary.f32(i32 7, float %9), !dx.precise !21
  %366 = fadd float %363, %363
  %367 = fadd float %364, %364
  %368 = fadd float %365, %365
  %369 = call float @dx.op.binary.f32(i32 35, float %366, float 0x3EB0C6F7A0000000), !dx.precise !21
  %370 = call float @dx.op.binary.f32(i32 35, float %367, float 0x3EB0C6F7A0000000), !dx.precise !21
  %371 = call float @dx.op.binary.f32(i32 35, float %368, float 0x3EB0C6F7A0000000), !dx.precise !21
  %372 = fdiv float 1.000000e+00, %369
  %373 = fdiv float 1.000000e+00, %370
  %374 = fdiv float 1.000000e+00, %371
  %375 = fsub float 1.000000e+00, %360
  %376 = fsub float 1.000000e+00, %361
  %377 = fsub float 1.000000e+00, %362
  %378 = fsub float -0.000000e+00, %375
  %379 = fsub float -0.000000e+00, %376
  %380 = fsub float -0.000000e+00, %377
  %381 = call float @dx.op.tertiary.f32(i32 46, float %378, float %372, float 1.000000e+00), !dx.precise !21
  %382 = call float @dx.op.tertiary.f32(i32 46, float %379, float %373, float 1.000000e+00), !dx.precise !21
  %383 = call float @dx.op.tertiary.f32(i32 46, float %380, float %374, float 1.000000e+00), !dx.precise !21
  %384 = call float @dx.op.tertiary.f32(i32 46, float -2.000000e+00, float %363, float 2.000000e+00), !dx.precise !21
  %385 = call float @dx.op.tertiary.f32(i32 46, float -2.000000e+00, float %364, float 2.000000e+00), !dx.precise !21
  %386 = call float @dx.op.tertiary.f32(i32 46, float -2.000000e+00, float %365, float 2.000000e+00), !dx.precise !21
  %387 = call float @dx.op.binary.f32(i32 35, float %384, float 0x3EB0C6F7A0000000), !dx.precise !21
  %388 = call float @dx.op.binary.f32(i32 35, float %385, float 0x3EB0C6F7A0000000), !dx.precise !21
  %389 = call float @dx.op.binary.f32(i32 35, float %386, float 0x3EB0C6F7A0000000), !dx.precise !21
  %390 = fdiv float 1.000000e+00, %387
  %391 = fdiv float 1.000000e+00, %388
  %392 = fdiv float 1.000000e+00, %389
  %393 = fmul float %360, %390
  %394 = fmul float %361, %391
  %395 = fmul float %362, %392
  %396 = fcmp olt float %363, 5.000000e-01
  %397 = fcmp olt float %364, 5.000000e-01
  %398 = fcmp olt float %365, 5.000000e-01
  %399 = select i1 %396, float %381, float %393
  %400 = select i1 %397, float %382, float %394
  %401 = select i1 %398, float %383, float %395
  %402 = call float @dx.op.unary.f32(i32 7, float %399), !dx.precise !21
  %403 = call float @dx.op.unary.f32(i32 7, float %400), !dx.precise !21
  %404 = call float @dx.op.unary.f32(i32 7, float %401), !dx.precise !21
  %405 = fsub float %38, %360
  %406 = fsub float %51, %361
  %407 = fsub float %64, %362
  %408 = fadd float %405, %402
  %409 = fadd float %406, %403
  %410 = fadd float %407, %404
  br label %788
; <label>:411
  %412 = call float @dx.op.tertiary.f32(i32 46, float 2.000000e+00, float %7, float -1.000000e+00), !dx.precise !21
  %413 = call float @dx.op.tertiary.f32(i32 46, float 2.000000e+00, float %8, float -1.000000e+00), !dx.precise !21
  %414 = call float @dx.op.tertiary.f32(i32 46, float 2.000000e+00, float %9, float -1.000000e+00), !dx.precise !21
  %415 = fadd float %38, %412
  %416 = fadd float %51, %413
  %417 = fadd float %64, %414
  %418 = call float @dx.op.binary.f32(i32 36, float %38, float 0.000000e+00), !dx.precise !21
  %419 = call float @dx.op.binary.f32(i32 36, float %51, float 0.000000e+00), !dx.precise !21
  %420 = call float @dx.op.binary.f32(i32 36, float %64, float 0.000000e+00), !dx.precise !21
  %421 = call float @dx.op.binary.f32(i32 35, float %418, float %415), !dx.precise !21
  %422 = call float @dx.op.binary.f32(i32 35, float %419, float %416), !dx.precise !21
  %423 = call float @dx.op.binary.f32(i32 35, float %420, float %417), !dx.precise !21
  br label %788
; <label>:424
  %425 = icmp eq i32 %2, 17
  br i1 %425, label %426, label %445
; <label>:426
  %427 = call float @dx.op.tertiary.f32(i32 46, float 2.000000e+00, float %7, float -1.000000e+00), !dx.precise !21
  %428 = call float @dx.op.tertiary.f32(i32 46, float 2.000000e+00, float %8, float -1.000000e+00), !dx.precise !21
  %429 = call float @dx.op.tertiary.f32(i32 46, float 2.000000e+00, float %9, float -1.000000e+00), !dx.precise !21
  %430 = call float @dx.op.binary.f32(i32 35, float %427, float %38), !dx.precise !21
  %431 = call float @dx.op.binary.f32(i32 35, float %428, float %51), !dx.precise !21
  %432 = call float @dx.op.binary.f32(i32 35, float %429, float %64), !dx.precise !21
  %433 = fadd float %7, %7
  %434 = fadd float %8, %8
  %435 = fadd float %9, %9
  %436 = call float @dx.op.binary.f32(i32 36, float %433, float %38), !dx.precise !21
  %437 = call float @dx.op.binary.f32(i32 36, float %434, float %51), !dx.precise !21
  %438 = call float @dx.op.binary.f32(i32 36, float %435, float %64), !dx.precise !21
  %439 = fcmp olt float %7, 5.000000e-01
  %440 = fcmp olt float %8, 5.000000e-01
  %441 = fcmp olt float %9, 5.000000e-01
  %442 = select i1 %439, float %436, float %430
  %443 = select i1 %440, float %437, float %431
  %444 = select i1 %441, float %438, float %432
  br label %788
; <label>:445
  %446 = icmp eq i32 %2, 18
  br i1 %446, label %447, label %460
; <label>:447
  %448 = call float @dx.op.tertiary.f32(i32 46, float 2.000000e+00, float %7, float -1.000000e+00), !dx.precise !21
  %449 = call float @dx.op.tertiary.f32(i32 46, float 2.000000e+00, float %8, float -1.000000e+00), !dx.precise !21
  %450 = call float @dx.op.tertiary.f32(i32 46, float 2.000000e+00, float %9, float -1.000000e+00), !dx.precise !21
  %451 = fadd float %38, %448
  %452 = fadd float %51, %449
  %453 = fadd float %64, %450
  %454 = fcmp olt float %451, 5.000000e-01
  %455 = fcmp olt float %452, 5.000000e-01
  %456 = fcmp olt float %453, 5.000000e-01
  %457 = select i1 %454, float 0.000000e+00, float 1.000000e+00
  %458 = select i1 %455, float 0.000000e+00, float 1.000000e+00
  %459 = select i1 %456, float 0.000000e+00, float 1.000000e+00
  br label %788
; <label>:460
  %461 = icmp eq i32 %2, 19
  br i1 %461, label %462, label %469
; <label>:462
  %463 = fsub float %7, %38
  %464 = fsub float %8, %51
  %465 = fsub float %9, %64
  %466 = call float @dx.op.unary.f32(i32 6, float %463), !dx.precise !21
  %467 = call float @dx.op.unary.f32(i32 6, float %464), !dx.precise !21
  %468 = call float @dx.op.unary.f32(i32 6, float %465), !dx.precise !21
  br label %788
; <label>:469
  %470 = call float @dx.op.unary.f32(i32 7, float %38), !dx.precise !21
  %471 = call float @dx.op.unary.f32(i32 7, float %51), !dx.precise !21
  %472 = call float @dx.op.unary.f32(i32 7, float %64), !dx.precise !21
  %473 = call float @dx.op.unary.f32(i32 7, float %7), !dx.precise !21
  %474 = call float @dx.op.unary.f32(i32 7, float %8), !dx.precise !21
  %475 = call float @dx.op.unary.f32(i32 7, float %9), !dx.precise !21
  %476 = fadd float %470, %473
  %477 = fadd float %471, %474
  %478 = fadd float %472, %475
  %479 = fmul float %473, -2.000000e+00
  %480 = fmul float %474, -2.000000e+00
  %481 = fmul float %475, -2.000000e+00
  %482 = call float @dx.op.tertiary.f32(i32 46, float %479, float %470, float %476), !dx.precise !21
  %483 = call float @dx.op.tertiary.f32(i32 46, float %480, float %471, float %477), !dx.precise !21
  %484 = call float @dx.op.tertiary.f32(i32 46, float %481, float %472, float %478), !dx.precise !21
  %485 = call float @dx.op.unary.f32(i32 7, float %482), !dx.precise !21
  %486 = call float @dx.op.unary.f32(i32 7, float %483), !dx.precise !21
  %487 = call float @dx.op.unary.f32(i32 7, float %484), !dx.precise !21
  %488 = fsub float %38, %470
  %489 = fsub float %51, %471
  %490 = fsub float %64, %472
  %491 = fadd float %488, %485
  %492 = fadd float %489, %486
  %493 = fadd float %490, %487
  br label %788
; <label>:494
  %495 = icmp ult i32 %2, 23
  br i1 %495, label %496, label %539
; <label>:496
  %497 = icmp eq i32 %2, 21
  br i1 %497, label %498, label %508
; <label>:498
  %499 = fsub float %38, %7
  %500 = fsub float %51, %8
  %501 = fsub float %64, %9
  %502 = call float @dx.op.binary.f32(i32 36, float %38, float 0.000000e+00), !dx.precise !21
  %503 = call float @dx.op.binary.f32(i32 36, float %51, float 0.000000e+00), !dx.precise !21
  %504 = call float @dx.op.binary.f32(i32 36, float %64, float 0.000000e+00), !dx.precise !21
  %505 = call float @dx.op.binary.f32(i32 35, float %502, float %499), !dx.precise !21
  %506 = call float @dx.op.binary.f32(i32 35, float %503, float %500), !dx.precise !21
  %507 = call float @dx.op.binary.f32(i32 35, float %504, float %501), !dx.precise !21
  br label %788
; <label>:508
  %509 = call float @dx.op.unary.f32(i32 7, float %38), !dx.precise !21
  %510 = call float @dx.op.unary.f32(i32 7, float %51), !dx.precise !21
  %511 = call float @dx.op.unary.f32(i32 7, float %64), !dx.precise !21
  %512 = call float @dx.op.unary.f32(i32 7, float %7), !dx.precise !21
  %513 = call float @dx.op.unary.f32(i32 7, float %8), !dx.precise !21
  %514 = call float @dx.op.unary.f32(i32 7, float %9), !dx.precise !21
  %515 = call float @dx.op.binary.f32(i32 35, float %512, float 0x3EB0C6F7A0000000), !dx.precise !21
  %516 = call float @dx.op.binary.f32(i32 35, float %513, float 0x3EB0C6F7A0000000), !dx.precise !21
  %517 = call float @dx.op.binary.f32(i32 35, float %514, float 0x3EB0C6F7A0000000), !dx.precise !21
  %518 = fdiv float 1.000000e+00, %515
  %519 = fdiv float 1.000000e+00, %516
  %520 = fdiv float 1.000000e+00, %517
  %521 = fmul float %509, %518
  %522 = fmul float %510, %519
  %523 = fmul float %511, %520
  %524 = fcmp ogt float %512, 0.000000e+00
  %525 = fcmp ogt float %513, 0.000000e+00
  %526 = fcmp ogt float %514, 0.000000e+00
  %527 = select i1 %524, float %521, float 0.000000e+00
  %528 = select i1 %525, float %522, float 0.000000e+00
  %529 = select i1 %526, float %523, float 0.000000e+00
  %530 = call float @dx.op.unary.f32(i32 7, float %527), !dx.precise !21
  %531 = call float @dx.op.unary.f32(i32 7, float %528), !dx.precise !21
  %532 = call float @dx.op.unary.f32(i32 7, float %529), !dx.precise !21
  %533 = fsub float %38, %509
  %534 = fsub float %51, %510
  %535 = fsub float %64, %511
  %536 = fadd float %533, %530
  %537 = fadd float %534, %531
  %538 = fadd float %535, %532
  br label %788
; <label>:539
  %540 = call float @dx.op.unary.f32(i32 7, float %38), !dx.precise !21
  %541 = call float @dx.op.unary.f32(i32 7, float %51), !dx.precise !21
  %542 = call float @dx.op.unary.f32(i32 7, float %64), !dx.precise !21
  %543 = call float @dx.op.unary.f32(i32 7, float %7), !dx.precise !21
  %544 = call float @dx.op.unary.f32(i32 7, float %8), !dx.precise !21
  %545 = call float @dx.op.unary.f32(i32 7, float %9), !dx.precise !21
  %546 = call float @dx.op.binary.f32(i32 36, float %544, float %545), !dx.precise !21
  %547 = call float @dx.op.binary.f32(i32 36, float %543, float %546), !dx.precise !21
  %548 = call float @dx.op.binary.f32(i32 35, float %544, float %545), !dx.precise !21
  %549 = call float @dx.op.binary.f32(i32 35, float %543, float %548), !dx.precise !21
  %550 = fsub float %549, %547
  %551 = fcmp une float %550, 0.000000e+00
  br i1 %551, label %552, label %593
; <label>:552
  %553 = fsub float %543, %544
  %554 = fsub float %544, %545
  %555 = fcmp oeq float %553, 0.000000e+00
  br i1 %555, label %556, label %559
; <label>:556
  %557 = fcmp olt float %554, 0.000000e+00
  %558 = select i1 %557, float -5.000000e-01, float 5.000000e-01
  br label %588
; <label>:559
  %560 = fdiv float %554, %553
  %561 = call float @dx.op.unary.f32(i32 6, float %560), !dx.precise !21
  %562 = fcmp ogt float %561, 1.000000e+00
  %563 = fdiv float 1.000000e+00, %561
  %564 = select i1 %562, float %563, float %561
  %565 = fmul float %564, %564
  %566 = call float @dx.op.tertiary.f32(i32 46, float %565, float 0x3F9555CBE0000000, float 0xBFB5CB46C0000000), !dx.precise !21
  %567 = call float @dx.op.tertiary.f32(i32 46, float %566, float %565, float 0x3FC70EDC40000000), !dx.precise !21
  %568 = call float @dx.op.tertiary.f32(i32 46, float %567, float %565, float 0xBFD523A080000000), !dx.precise !21
  %569 = call float @dx.op.tertiary.f32(i32 46, float %568, float %565, float 0x3FEFFEE700000000), !dx.precise !21
  br i1 %562, label %570, label %573
; <label>:570
  %571 = fsub float -0.000000e+00, %564
  %572 = call float @dx.op.tertiary.f32(i32 46, float %571, float %569, float 0x3FF921FB60000000), !dx.precise !21
  br label %575
; <label>:573
  %574 = fmul float %564, %569
  br label %575
; <label>:575
  %576 = phi float [ %572, %570 ], [ %574, %573 ]
  %577 = fcmp olt float %560, 0.000000e+00
  %578 = fsub float -0.000000e+00, %576
  %579 = select i1 %577, float %578, float %576
  %580 = fcmp olt float %553, 0.000000e+00
  br i1 %580, label %581, label %585
; <label>:581
  %582 = fcmp oge float %554, 0.000000e+00
  %583 = select i1 %582, float 0x400921FB60000000, float 0xC00921FB60000000
  %584 = fadd float %583, %579
  br label %585
; <label>:585
  %586 = phi float [ %584, %581 ], [ %579, %575 ]
  %587 = fmul float %586, 0x3FD45F3060000000
  br label %588
; <label>:588
  %589 = phi float [ %558, %556 ], [ %587, %585 ]
  %590 = call float @dx.op.binary.f32(i32 35, float %549, float 0x3EB0C6F7A0000000), !dx.precise !21
  %591 = fdiv float %547, %590
  %592 = fmul float %591, 0x3FA628E860000000
  br label %593
; <label>:593
  %594 = phi float [ %589, %588 ], [ 0.000000e+00, %539 ]
  %595 = phi float [ %592, %588 ], [ 0x3FA628E860000000, %539 ]
  %596 = call float @dx.op.unary.f32(i32 21, float %595), !dx.precise !21
  %597 = fsub float -0.000000e+00, %594
  %598 = call float @dx.op.unary.f32(i32 22, float %597), !dx.precise !21
  %599 = call float @dx.op.unary.f32(i32 22, float %594), !dx.precise !21
  %600 = call float @dx.op.binary.f32(i32 36, float %599, float %598), !dx.precise !21
  %601 = fmul float %600, 0xBFC5555560000000
  %602 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %594, float %601), !dx.precise !21
  %603 = call float @dx.op.unary.f32(i32 22, float %602), !dx.precise !21
  %604 = fcmp oge float %603, 1.000000e+00
  %605 = select i1 %604, float 0x3FEFFFFFE0000000, float %603
  %606 = fsub float -0.000000e+00, %547
  %607 = fadd float %547, %549
  %608 = call float @dx.op.tertiary.f32(i32 46, float %596, float %607, float %606), !dx.precise !21
  %609 = fmul float %608, 0x3FEE29AE20000000
  %610 = fmul float %550, %596
  %611 = call float @dx.op.binary.f32(i32 36, float %541, float %542), !dx.precise !21
  %612 = call float @dx.op.binary.f32(i32 36, float %540, float %611), !dx.precise !21
  %613 = call float @dx.op.binary.f32(i32 35, float %541, float %542), !dx.precise !21
  %614 = call float @dx.op.binary.f32(i32 35, float %540, float %613), !dx.precise !21
  %615 = fsub float %614, %612
  %616 = fcmp une float %615, 0.000000e+00
  br i1 %616, label %617, label %658
; <label>:617
  %618 = fsub float %540, %541
  %619 = fsub float %541, %542
  %620 = fcmp oeq float %618, 0.000000e+00
  br i1 %620, label %621, label %624
; <label>:621
  %622 = fcmp olt float %619, 0.000000e+00
  %623 = select i1 %622, float -5.000000e-01, float 5.000000e-01
  br label %653
; <label>:624
  %625 = fdiv float %619, %618
  %626 = call float @dx.op.unary.f32(i32 6, float %625), !dx.precise !21
  %627 = fcmp ogt float %626, 1.000000e+00
  %628 = fdiv float 1.000000e+00, %626
  %629 = select i1 %627, float %628, float %626
  %630 = fmul float %629, %629
  %631 = call float @dx.op.tertiary.f32(i32 46, float %630, float 0x3F9555CBE0000000, float 0xBFB5CB46C0000000), !dx.precise !21
  %632 = call float @dx.op.tertiary.f32(i32 46, float %631, float %630, float 0x3FC70EDC40000000), !dx.precise !21
  %633 = call float @dx.op.tertiary.f32(i32 46, float %632, float %630, float 0xBFD523A080000000), !dx.precise !21
  %634 = call float @dx.op.tertiary.f32(i32 46, float %633, float %630, float 0x3FEFFEE700000000), !dx.precise !21
  br i1 %627, label %635, label %638
; <label>:635
  %636 = fsub float -0.000000e+00, %629
  %637 = call float @dx.op.tertiary.f32(i32 46, float %636, float %634, float 0x3FF921FB60000000), !dx.precise !21
  br label %640
; <label>:638
  %639 = fmul float %629, %634
  br label %640
; <label>:640
  %641 = phi float [ %637, %635 ], [ %639, %638 ]
  %642 = fcmp olt float %625, 0.000000e+00
  %643 = fsub float -0.000000e+00, %641
  %644 = select i1 %642, float %643, float %641
  %645 = fcmp olt float %618, 0.000000e+00
  br i1 %645, label %646, label %650
; <label>:646
  %647 = fcmp oge float %619, 0.000000e+00
  %648 = select i1 %647, float 0x400921FB60000000, float 0xC00921FB60000000
  %649 = fadd float %648, %644
  br label %650
; <label>:650
  %651 = phi float [ %649, %646 ], [ %644, %640 ]
  %652 = fmul float %651, 0x3FD45F3060000000
  br label %653
; <label>:653
  %654 = phi float [ %623, %621 ], [ %652, %650 ]
  %655 = call float @dx.op.binary.f32(i32 35, float %614, float 0x3EB0C6F7A0000000), !dx.precise !21
  %656 = fdiv float %612, %655
  %657 = fmul float %656, 0x3FA628E860000000
  br label %658
; <label>:658
  %659 = phi float [ %654, %653 ], [ 0.000000e+00, %593 ]
  %660 = phi float [ %657, %653 ], [ 0x3FA628E860000000, %593 ]
  %661 = call float @dx.op.unary.f32(i32 21, float %660), !dx.precise !21
  %662 = fsub float -0.000000e+00, %659
  %663 = call float @dx.op.unary.f32(i32 22, float %662), !dx.precise !21
  %664 = call float @dx.op.unary.f32(i32 22, float %659), !dx.precise !21
  %665 = call float @dx.op.binary.f32(i32 36, float %664, float %663), !dx.precise !21
  %666 = fmul float %665, 0xBFC5555560000000
  %667 = call float @dx.op.tertiary.f32(i32 46, float 5.000000e-01, float %659, float %666), !dx.precise !21
  %668 = call float @dx.op.unary.f32(i32 22, float %667), !dx.precise !21
  %669 = fcmp oge float %668, 1.000000e+00
  %670 = select i1 %669, float 0x3FEFFFFFE0000000, float %668
  %671 = fsub float -0.000000e+00, %612
  %672 = fadd float %612, %614
  %673 = call float @dx.op.tertiary.f32(i32 46, float %661, float %672, float %671), !dx.precise !21
  %674 = fmul float %673, 0x3FEE29AE20000000
  %675 = fmul float %615, %661
  %676 = icmp ult i32 %2, 25
  br i1 %676, label %677, label %681
; <label>:677
  %678 = icmp eq i32 %2, 23
  %679 = select i1 %678, float %605, float %670
  %680 = select i1 %678, float %675, float %610
  br label %686
; <label>:681
  %682 = icmp eq i32 %2, 25
  %683 = select i1 %682, float %605, float %670
  %684 = select i1 %682, float %610, float %675
  %685 = select i1 %682, float %674, float %609
  br label %686
; <label>:686
  %687 = phi float [ %679, %677 ], [ %683, %681 ]
  %688 = phi float [ %680, %677 ], [ %684, %681 ]
  %689 = phi float [ %674, %677 ], [ %685, %681 ]
  %690 = fcmp oeq float %689, 0.000000e+00
  br i1 %690, label %775, label %691
; <label>:691
  %692 = fmul float %689, 0x3FF0F97BC0000000
  %693 = fmul float %687, -2.000000e+00
  %694 = call float @dx.op.unary.f32(i32 22, float %693), !dx.precise !21
  %695 = fmul float %694, 1.250000e-01
  %696 = fmul float %687, 2.000000e+00
  %697 = call float @dx.op.unary.f32(i32 22, float %696), !dx.precise !21
  %698 = fmul float %697, 2.500000e-01
  %699 = call float @dx.op.binary.f32(i32 36, float %698, float %695), !dx.precise !21
  %700 = fadd float %687, %699
  %701 = call float @dx.op.unary.f32(i32 29, float %700), !dx.precise !21
  %702 = fsub float %700, %701
  %703 = call float @dx.op.unary.f32(i32 26, float %702), !dx.precise !21
  %704 = fsub float %702, %703
  %705 = fmul float %704, 0x401921FB60000000
  %706 = call float @dx.op.unary.f32(i32 6, float %704), !dx.precise !21
  %707 = fcmp oeq float %706, 5.000000e-01
  br i1 %707, label %710, label %708
; <label>:708
  %709 = call float @dx.op.unary.f32(i32 13, float %705), !dx.precise !21
  br label %710
; <label>:710
  %711 = phi float [ %709, %708 ], [ 0.000000e+00, %691 ]
  %712 = fcmp oeq float %706, 2.500000e-01
  br i1 %712, label %715, label %713
; <label>:713
  %714 = call float @dx.op.unary.f32(i32 12, float %705), !dx.precise !21
  br label %715
; <label>:715
  %716 = phi float [ %714, %713 ], [ 0.000000e+00, %710 ]
  %717 = call float @dx.op.binary.f32(i32 35, float %692, float 0x3EB0C6F7A0000000), !dx.precise !21
  %718 = fdiv float 1.000000e+00, %717
  %719 = fsub float -0.000000e+00, %688
  %720 = call float @dx.op.tertiary.f32(i32 46, float %719, float %718, float 1.000000e+00), !dx.precise !21
  %721 = fmul float %720, 0x3FA628E860000000
  %722 = call float @dx.op.unary.f32(i32 21, float %721), !dx.precise !21
  %723 = call float @dx.op.unary.f32(i32 6, float %716), !dx.precise !21
  %724 = fcmp olt float %723, 0x3EB0C6F7A0000000
  %725 = fcmp olt float %716, 0.000000e+00
  %726 = select i1 %725, float 0xBEB0C6F7A0000000, float 0x3EB0C6F7A0000000
  %727 = select i1 %724, float %726, float %716
  %728 = fdiv float %711, %727
  %729 = call float @dx.op.unary.f32(i32 6, float %728), !dx.precise !21
  %730 = fcmp olt float %729, 0x3EB0C6F7A0000000
  %731 = fcmp olt float %728, 0.000000e+00
  %732 = select i1 %731, float 0xBEB0C6F7A0000000, float 0x3EB0C6F7A0000000
  %733 = select i1 %730, float %732, float %728
  %734 = fmul float %687, 6.000000e+00
  %735 = fcmp ugt float %734, 1.000000e+00
  br i1 %735, label %739, label %736
; <label>:736
  %737 = fadd float %728, 1.000000e+00
  %738 = fdiv float %728, %737
  br label %761
; <label>:739
  %740 = fcmp ugt float %734, 2.000000e+00
  br i1 %740, label %745, label %741
; <label>:741
  %742 = fadd float %728, 1.000000e+00
  %743 = fdiv float 1.000000e+00, %733
  %744 = fmul float %742, %743
  br label %761
; <label>:745
  %746 = fcmp ugt float %734, 3.000000e+00
  br i1 %746, label %749, label %747
; <label>:747
  %748 = fadd float %728, 1.000000e+00
  br label %761
; <label>:749
  %750 = fcmp ugt float %734, 4.000000e+00
  br i1 %750, label %754, label %751
; <label>:751
  %752 = fadd float %728, 1.000000e+00
  %753 = fdiv float 1.000000e+00, %752
  br label %761
; <label>:754
  %755 = fcmp ugt float %734, 5.000000e+00
  br i1 %755, label %759, label %756
; <label>:756
  %757 = fsub float -0.000000e+00, %733
  %758 = fdiv float 1.000000e+00, %757
  br label %761
; <label>:759
  %760 = fsub float -0.000000e+00, %728
  br label %761
; <label>:761
  %762 = phi float [ 1.000000e+00, %736 ], [ %744, %741 ], [ 0.000000e+00, %747 ], [ 0.000000e+00, %751 ], [ %758, %756 ], [ 1.000000e+00, %759 ]
  %763 = phi float [ %738, %736 ], [ 1.000000e+00, %741 ], [ 1.000000e+00, %747 ], [ %753, %751 ], [ 0.000000e+00, %756 ], [ 0.000000e+00, %759 ]
  %764 = phi float [ 0.000000e+00, %736 ], [ 0.000000e+00, %741 ], [ %748, %747 ], [ 1.000000e+00, %751 ], [ 1.000000e+00, %756 ], [ %760, %759 ]
  %765 = fsub float %692, %688
  %766 = call float @dx.op.tertiary.f32(i32 46, float 2.000000e+00, float %722, float -1.000000e+00), !dx.precise !21
  %767 = call float @dx.op.binary.f32(i32 35, float %766, float 0x3EB0C6F7A0000000), !dx.precise !21
  %768 = fdiv float 1.000000e+00, %767
  %769 = fmul float %765, %768
  %770 = fdiv float 1.000000e+00, %722
  %771 = fmul float %688, %770
  %772 = call float @dx.op.tertiary.f32(i32 46, float %762, float %771, float %769), !dx.precise !21
  %773 = call float @dx.op.tertiary.f32(i32 46, float %763, float %771, float %769), !dx.precise !21
  %774 = call float @dx.op.tertiary.f32(i32 46, float %764, float %771, float %769), !dx.precise !21
  br label %775
; <label>:775
  %776 = phi float [ %772, %761 ], [ 0.000000e+00, %686 ]
  %777 = phi float [ %773, %761 ], [ 0.000000e+00, %686 ]
  %778 = phi float [ %774, %761 ], [ 0.000000e+00, %686 ]
  %779 = call float @dx.op.unary.f32(i32 7, float %776), !dx.precise !21
  %780 = call float @dx.op.unary.f32(i32 7, float %777), !dx.precise !21
  %781 = call float @dx.op.unary.f32(i32 7, float %778), !dx.precise !21
  %782 = fsub float %38, %540
  %783 = fsub float %51, %541
  %784 = fsub float %64, %542
  %785 = fadd float %782, %779
  %786 = fadd float %783, %780
  %787 = fadd float %784, %781
  br label %788
; <label>:788
  %789 = phi float [ %75, %74 ], [ %82, %78 ], [ %115, %87 ], [ %130, %120 ], [ %141, %133 ], [ %149, %148 ], [ %179, %154 ], [ %209, %184 ], [ %216, %212 ], [ %229, %221 ], [ %271, %249 ], [ %308, %274 ], [ %354, %317 ], [ %408, %359 ], [ %421, %411 ], [ %442, %426 ], [ %457, %447 ], [ %466, %462 ], [ %491, %469 ], [ %505, %498 ], [ %536, %508 ], [ %785, %775 ], [ %7, %70 ]
  %790 = phi float [ %76, %74 ], [ %83, %78 ], [ %116, %87 ], [ %131, %120 ], [ %142, %133 ], [ %150, %148 ], [ %180, %154 ], [ %210, %184 ], [ %217, %212 ], [ %230, %221 ], [ %272, %249 ], [ %309, %274 ], [ %355, %317 ], [ %409, %359 ], [ %422, %411 ], [ %443, %426 ], [ %458, %447 ], [ %467, %462 ], [ %492, %469 ], [ %506, %498 ], [ %537, %508 ], [ %786, %775 ], [ %8, %70 ]
  %791 = phi float [ %77, %74 ], [ %84, %78 ], [ %117, %87 ], [ %132, %120 ], [ %143, %133 ], [ %151, %148 ], [ %181, %154 ], [ %211, %184 ], [ %218, %212 ], [ %231, %221 ], [ %273, %249 ], [ %310, %274 ], [ %356, %317 ], [ %410, %359 ], [ %423, %411 ], [ %444, %426 ], [ %459, %447 ], [ %468, %462 ], [ %493, %469 ], [ %507, %498 ], [ %538, %508 ], [ %787, %775 ], [ %9, %70 ]
  %792 = fsub float %789, %38
  %793 = fsub float %790, %51
  %794 = fsub float %791, %64
  %795 = call float @dx.op.tertiary.f32(i32 46, float %792, float %3, float %38), !dx.precise !21
  %796 = call float @dx.op.tertiary.f32(i32 46, float %793, float %3, float %51), !dx.precise !21
  %797 = call float @dx.op.tertiary.f32(i32 46, float %794, float %3, float %64), !dx.precise !21
  %798 = extractvalue %dx.types.CBufRet.f32 %10, 0
  %799 = call float @dx.op.unary.f32(i32 26, float %798), !dx.precise !21
  %800 = fptosi float %799 to i32
  %801 = icmp eq i32 %800, 4
  br i1 %801, label %802, label %806
; <label>:802
  %803 = call float @dx.op.unary.f32(i32 7, float %795), !dx.precise !21
  %804 = call float @dx.op.unary.f32(i32 7, float %796), !dx.precise !21
  %805 = call float @dx.op.unary.f32(i32 7, float %797), !dx.precise !21
  br label %806
; <label>:806
  %807 = phi float [ %803, %802 ], [ %795, %788 ]
  %808 = phi float [ %804, %802 ], [ %796, %788 ]
  %809 = phi float [ %805, %802 ], [ %797, %788 ]
  %810 = call float @dx.op.unary.f32(i32 6, float %807), !dx.precise !21
  %811 = fcmp ogt float %810, 0.000000e+00
  br i1 %811, label %812, label %821
; <label>:812
  %813 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %807)
  br i1 %813, label %814, label %821
; <label>:814
  %815 = call float @dx.op.unary.f32(i32 23, float %810), !dx.precise !21
  %816 = fmul float %815, 0x4003333340000000
  %817 = call float @dx.op.unary.f32(i32 21, float %816), !dx.precise !21
  %818 = fcmp olt float %807, 0.000000e+00
  %819 = fsub float -0.000000e+00, %817
  %820 = select i1 %818, float %819, float %817
  br label %821
; <label>:821
  %822 = phi float [ %820, %814 ], [ 0.000000e+00, %812 ], [ 0.000000e+00, %806 ]
  %823 = call float @dx.op.unary.f32(i32 6, float %808), !dx.precise !21
  %824 = fcmp ogt float %823, 0.000000e+00
  br i1 %824, label %825, label %834
; <label>:825
  %826 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %808)
  br i1 %826, label %827, label %834
; <label>:827
  %828 = call float @dx.op.unary.f32(i32 23, float %823), !dx.precise !21
  %829 = fmul float %828, 0x4003333340000000
  %830 = call float @dx.op.unary.f32(i32 21, float %829), !dx.precise !21
  %831 = fcmp olt float %808, 0.000000e+00
  %832 = fsub float -0.000000e+00, %830
  %833 = select i1 %831, float %832, float %830
  br label %834
; <label>:834
  %835 = phi float [ %833, %827 ], [ 0.000000e+00, %825 ], [ 0.000000e+00, %821 ]
  %836 = call float @dx.op.unary.f32(i32 6, float %809), !dx.precise !21
  %837 = fcmp ogt float %836, 0.000000e+00
  br i1 %837, label %838, label %847
; <label>:838
  %839 = call i1 @dx.op.isSpecialFloat.f32(i32 10, float %809)
  br i1 %839, label %840, label %847
; <label>:840
  %841 = call float @dx.op.unary.f32(i32 23, float %836), !dx.precise !21
  %842 = fmul float %841, 0x4003333340000000
  %843 = call float @dx.op.unary.f32(i32 21, float %842), !dx.precise !21
  %844 = fcmp olt float %809, 0.000000e+00
  %845 = fsub float -0.000000e+00, %843
  %846 = select i1 %844, float %845, float %843
  br label %847
; <label>:847
  %848 = phi float [ %846, %840 ], [ 0.000000e+00, %838 ], [ 0.000000e+00, %834 ]
  %849 = fmul float %13, %822
  %850 = fmul float %13, %835
  %851 = fmul float %13, %848
  %852 = fmul float %849, 0x3FE39E7E60000000
  %853 = call float @dx.op.tertiary.f32(i32 46, float 0x3FD5BABF40000000, float %850, float %852), !dx.precise !21
  %854 = call float @dx.op.tertiary.f32(i32 46, float 0x3FA8421D80000000, float %851, float %853), !dx.precise !21
  %855 = fmul float %849, 0x3FB1F83740000000
  %856 = call float @dx.op.tertiary.f32(i32 46, float 0x3FED52C560000000, float %850, float %855), !dx.precise !21
  %857 = call float @dx.op.tertiary.f32(i32 46, float 0x3F8B8CF180000000, float %851, float %856), !dx.precise !21
  %858 = fmul float %849, 0x3F951C4100000000
  %859 = call float @dx.op.tertiary.f32(i32 46, float 0x3FBC0CC3E0000000, float %850, float %858), !dx.precise !21
  %860 = call float @dx.op.tertiary.f32(i32 46, float 0x3FEBD58560000000, float %851, float %859), !dx.precise !21
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 0, float %854)
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 1, float %857)
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 2, float %860)
  call void @dx.op.storeOutput.f32(i32 5, i32 0, i32 0, i8 3, float 1.000000e+00)
  ret void
}
