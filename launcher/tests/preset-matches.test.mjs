import assert from 'node:assert/strict'
import test from 'node:test'
import { presetMatches } from '../src/preset.js'

const pro = {
  upscaler: 'dlss', upscaler_mode: 'quality', ray_reconstruction: 'on', beer_rr: 'off', shadow_quality: 'high',
  frame_generation: '2x', frame_rate: '60', reflex: 'on', motion_blur: 'on',
}
// (As PS5_PRO_RT in settings.rs: it adds rows and changes some of PS5 Pro's.)
const proRt = { ...pro, rt_directional_shadows: 'high', shadow_quality: 'low' }

test('PS5 Pro stays chosen with another upscaler mode and the player’s own options', () => {
  assert.ok(presetMatches(pro, pro))
  for (const upscaler_mode of ['balanced', 'performance', 'native', 'default', undefined]) {
    assert.ok(presetMatches({ ...pro, upscaler_mode }, pro), String(upscaler_mode))
  }
  assert.ok(presetMatches({ ...pro, frame_generation: 'off', frame_rate: '120', reflex: 'boost', motion_blur: 'off' }, pro))
  assert.ok(presetMatches({ ...pro, ray_reconstruction: 'force on' }, pro))
  assert.ok(presetMatches({ ...pro, beer_rr: undefined }, pro))
  assert.ok(presetMatches({ ...pro, beer_rr: 'default', crowd_density: 'low' }, pro))
})

test('A change of the picture’s quality unselects it', () => {
  for (const change of [{ shadow_quality: 'low' }, { ray_reconstruction: 'off' }, { beer_rr: 'on' }, { upscaler: 'fsr' }, { shadow_quality: undefined }]) {
    assert.ok(!presetMatches({ ...pro, ...change }, pro), JSON.stringify(change))
  }
})

test('PS5 Pro and PS5 Pro RT are never both chosen', () => {
  assert.ok(presetMatches(proRt, proRt) && !presetMatches(proRt, pro))
  assert.ok(presetMatches(pro, pro) && !presetMatches(pro, proRt))
})

test('Without a preset, or one of nothing but the player’s own, none is chosen', () => {
  for (const none of [null, undefined, {}, { upscaler_mode: 'quality', frame_rate: '60' }]) assert.ok(!presetMatches(pro, none))
  assert.ok(!presetMatches({}, pro) && !presetMatches(undefined, pro))
})
