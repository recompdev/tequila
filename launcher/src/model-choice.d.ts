export const MODEL_PAIRS: { readonly dlss_preset: 'dlssPreset'; readonly rr_preset: 'rrPreset' }
export function modelNow(at: { option: string; setting: string }): { value: string; from: 'option' | 'setting' }
export function modelChange(value: string, to: { inFile: string[] }): { option: string; setting?: string }
