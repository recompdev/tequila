import type { Hardware } from './types'

type GpuVendor = 'amd' | 'nvidia' | 'intel' | 'other'

/** DXGI reports the vendor independently of the adapter's display name.
 * Keep the name fallback for older hardware reports and unknown IDs.
 * No report yet is different from an unrecognized adapter. */
export function gpuVendor(hardware?: Pick<Hardware, 'vendorId' | 'gpu'>): GpuVendor | undefined {
  switch (hardware?.vendorId) {
    case 0x1002: return 'amd'
    case 0x10de: return 'nvidia'
    case 0x8086: return 'intel'
  }
  const name = hardware?.gpu
  if (!name) return hardware?.vendorId ? 'other' : undefined
  if (/\bamd\b|\bradeon\b/i.test(name)) return 'amd'
  if (/nvidia|geforce|rtx|gtx/i.test(name)) return 'nvidia'
  if (/\bintel\b|\barc\b/i.test(name)) return 'intel'
  return 'other'
}
