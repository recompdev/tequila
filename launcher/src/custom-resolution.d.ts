export const CUSTOM_RES_BOUNDS: Readonly<{
  minWidth: number
  maxWidth: number
  minHeight: number
  maxHeight: number
}>

export function parseCustomResolution(
  wRaw: string,
  hRaw: string,
): { value: string } | { error: string }
