import assert from 'node:assert/strict'
import fs from 'node:fs'
import { test } from 'node:test'
import vm from 'node:vm'
import ts from 'typescript'

const source = fs.readFileSync(new URL('../src/main.ts', import.meta.url), 'utf8')
const main = ts.createSourceFile('main.ts', source, ts.ScriptTarget.Latest, true)
const render = main.statements.find(s => ts.isFunctionDeclaration(s) && s.name?.text === 'renderGyroSettings')
assert.ok(render)
const range = main.statements.find(s => ts.isFunctionDeclaration(s) && s.name?.text === 'rangeHtml')
assert.ok(range)
const js = ts.transpileModule(range.getText(main) + '\n' + render.getText(main), { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText

function markup(settings, GLASS = false) {
  const context = { GLASS, icons: { chevron: '' }, settingValue: key => settings[key] ?? 'default' }
  return vm.runInNewContext(js + '\nrenderGyroSettings()', context)
}

test('gyro options are hidden entirely when default or explicitly off', () => {
  for (const settings of [{}, { gyro_activation: 'off', gyro_sensitivity_x: '8.2' }]) {
    const html = markup(settings)
    assert.match(html, /data-setting="gyro_activation"/)
    assert.match(html, /value="off" selected/)
    assert.doesNotMatch(html, /gyro_space|gyro_sensitivity_x|gyro_sensitivity_y|gyro_deadzone|gyro_tightening|gyro_touch_pause/)
  }
})

test('all three active modes keep the same six motion spaces and sensitivity steps', () => {
  for (const mode of ['always', 'aiming', 'on_foot']) {
    const html = markup({ gyro_activation: mode, gyro_space: 'laser_pointer', gyro_sensitivity_x: '2.1', gyro_sensitivity_y: '3.2', gyro_deadzone: '0.75', gyro_tightening: '1.25' })
    assert.match(html, new RegExp('value="' + mode + '" selected'))
    for (const space of ['player', 'world', 'local_yaw', 'local_roll', 'local_yaw_roll', 'laser_pointer']) assert.ok(html.includes('value="' + space + '"'))
    assert.match(html, /value="laser_pointer" selected/)
    assert.match(html, /data-gyro-num="gyro_sensitivity_x" min="0" max="10" step="0.1" value="2.1"/)
    assert.match(html, /data-gyro-num="gyro_sensitivity_y" min="0" max="10" step="0.1" value="3.2"/)
    assert.match(html, /value="0.75" selected/)
    assert.match(html, /value="1.25" selected/)
  }
})

test('both launcher looks use their own sensitivity slider appearance without changing ranges', () => {
  const settings = { gyro_activation: 'always', gyro_sensitivity_x: '2.1', gyro_sensitivity_y: '3.2' }
  const glass = markup(settings, true)
  const classic = markup(settings, false)
  assert.match(glass, /class="rangeTrack" style="--p:21%"/)
  assert.doesNotMatch(classic, /class="rangeTrack"/)
  assert.match(classic, /style="--fill:21%"/)
  for (const html of [glass, classic]) {
    assert.match(html, /data-gyro-range="gyro_sensitivity_x" min="0" max="10" step="0.1" value="2.1"/)
    assert.match(html, /data-gyro-range="gyro_sensitivity_y" min="0" max="10" step="0.1" value="3.2"/)
  }
})

test('gyro settings are routed through the shared keyboard and controller page even without bindings', () => {
  const keybinds = main.statements.find(s => ts.isFunctionDeclaration(s) && s.name?.text === 'renderKeybindsTab')
  assert.ok(keybinds)
  const text = keybinds.getText(main)
  assert.match(text, /\$\{renderGyroSettings\(\)\}[\s\S]*if \(bindingsLoading && !bindingsState\)/)
  assert.equal([...text.matchAll(/renderGyroSettings\(\)/g)].length, 1)
  assert.match(source, /if \(id === 'keybinds'\) return renderKeybindsTab\(\)/)
})
