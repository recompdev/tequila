import assert from 'node:assert/strict'
import { test } from 'node:test'
import { gpuVendor } from '../src/gpu-vendor.ts'

test('Radeon stays AMD even without a usable adapter name', () => {
  for (const gpu of [null, '', 'Graphics Device', 'AMD Radeon Graphics', 'AMD Radeon RX 7600S']) {
    assert.equal(gpuVendor({ vendorId: 0x1002, gpu }), 'amd')
  }
})

test('a known DXGI vendor takes precedence over name heuristics', () => {
  assert.equal(gpuVendor({ vendorId: 0x1002, gpu: 'GeForce RTX' }), 'amd')
  assert.equal(gpuVendor({ vendorId: 0x10de, gpu: 'Graphics Device' }), 'nvidia')
  assert.equal(gpuVendor({ vendorId: 0x8086, gpu: '' }), 'intel')
})

test('name matching still works without a known ID', () => {
  for (const vendorId of [null, 0, 0xffff]) {
    assert.equal(gpuVendor({ vendorId, gpu: 'Radeon 780M' }), 'amd')
    assert.equal(gpuVendor({ vendorId, gpu: 'GeForce RTX 4050' }), 'nvidia')
    assert.equal(gpuVendor({ vendorId, gpu: 'Intel Arc B580' }), 'intel')
  }
})

test('distinguishes missing hardware from an unrecognized adapter', () => {
  assert.equal(gpuVendor(), undefined)
  assert.equal(gpuVendor({ vendorId: null, gpu: null }), undefined)
  assert.equal(gpuVendor({ vendorId: 0, gpu: '' }), undefined)
  assert.equal(gpuVendor({ vendorId: null, gpu: 'Generic GPU' }), 'other')
  assert.equal(gpuVendor({ vendorId: 0x1234, gpu: null }), 'other')
})
