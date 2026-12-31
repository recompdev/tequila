import assert from 'node:assert/strict'
import fs from 'node:fs'
import { test } from 'node:test'
import vm from 'node:vm'
import ts from 'typescript'

const source = fs.readFileSync(new URL('../src/main.ts', import.meta.url), 'utf8')
const main = ts.createSourceFile('main.ts', source, ts.ScriptTarget.Latest, true)
const render = main.statements.find(s => ts.isFunctionDeclaration(s) && s.name?.text === 'renderGyroSettings')
assert.ok(render)
const js = ts.transpileModule(render.getText(main), { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText

function markup(settings) {
  const context = { icons: { chevron: '' }, settingValue: key => settings[key] ?? 'default' }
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
