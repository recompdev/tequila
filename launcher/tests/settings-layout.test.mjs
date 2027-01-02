import assert from 'node:assert/strict'
import fs from 'node:fs'
import { test } from 'node:test'
import { pathFields, dualsenseFields, gameTabLaunchFields, launchFields, settingsTabs, soundTabFields } from '../src/controls.ts'
import { externalFields, externalUsed } from '../src/external-settings.ts'
import { tooSmall } from '../src/fast-stream-dialog.ts'
import { foldSection, sectionKeys, settingsLayout, tabKeys } from '../src/settings-layout.js'

const homes = [...Object.keys(settingsLayout).flatMap(tabKeys), ...soundTabFields, ...gameTabLaunchFields, ...dualsenseFields]

test('the game renderer is fixed and only Native controls are offered', () => {
  const keys = new Set([...homes, ...launchFields.map(f => f.key), ...pathFields.map(f => f.key)])
  for (const key of ['engine', 'prepareMode', 'lazyPipelines', 'texturePolicy', 'quadPrewarm', 'rainBarriers', 'shaderReplace', 'rr_mode']) {
    assert.ok(!keys.has(key), key)
  }
  for (const key of ['preload_workers', 'fastStreamDir', 'amdFoliageFix', 'fastStartup', 'audio_device']) assert.ok(keys.has(key), key)
})

test('every setting has one home', () => {
  assert.deepEqual(homes.filter((key, at) => homes.indexOf(key) !== at), [])
  const tabs = new Set(settingsTabs.map(tab => tab.id))
  assert.deepEqual(Object.keys(settingsLayout).filter(id => !tabs.has(id)), [])
})

test('no launch option lost its place', () => {
  // The trophies have a page of their own; these two are drawn by the Controls tab itself.
  const elsewhere = ['trophies', 'trophySize', 'trophyPlace', 'trophyVolume', 'keyboardMouse', 'padMenu']
  assert.deepEqual(launchFields.map(f => f.key).filter(key => !homes.includes(key)).sort(), elsewhere.sort())
})

test('no row of settings.ini lost its place', () => {
  // (The launcher's own rows, and the title's, which settings.rs takes from Classic's source.)
  const rust = ['../src-tauri/src/settings.rs', '../../crates/larp-game/src/settings.rs']
    .map(file => fs.readFileSync(new URL(file, import.meta.url), 'utf8')).join('\n')
  const known = key => rust.includes(`"${key}"`)
  for (const key of ['fsr_version', 'cutscene_gate', 'menu_key', 'panel_corner', 'darkening_strength']) assert.ok(homes.includes(key) && known(key), key)
  const launch = new Set([...launchFields.map(f => f.key), 'aspectRatio', 'fgMaker', 'fastStreamDir', 'fastStreamCache'])
  assert.deepEqual(Object.keys(settingsLayout).flatMap(tabKeys).filter(key => !launch.has(key) && !known(key)), [])
})

test('what a choice makes useless is folded away, never left out', () => {
  for (const section of Object.values(settingsLayout).flat()) {
    const { shown, more, idle } = foldSection(section, key => key.length % 2 === 0)
    assert.deepEqual([...shown, ...more, ...idle, ...(section.owns ?? [])].sort(), sectionKeys(section).sort())
  }
})

test("the tools' own settings are the same on both sides", () => {
  const rust = fs.readFileSync(new URL('../src-tauri/src/external.rs', import.meta.url), 'utf8')
  const kept = new Map([...rust.matchAll(/^    (?:opti|mfg)\("([^"]+)", Kind::(\w+)(?:\((?:([\d.]+), ([\d.]+)|&\[([^\]]*)\])\))?\)/gm)].map(m => [m[1], m]))
  for (const field of externalFields) {
    const other = kept.get(field.id)
    assert.ok(other, field.id)
    const kind = { Flag: 'switch', Dynamic: 'choice' }[other[2]] ?? other[2].toLowerCase()
    assert.equal(kind, field.kind, field.id)
    if (other[2] === 'Choice') assert.deepEqual(other[5].split(', ').map(word => JSON.parse(word)), field.choices.map(([value]) => value), field.id)
    if (field.kind === 'number') assert.deepEqual([Number(other[3]), Number(other[4])], [field.min, field.max], field.id)
    kept.delete(field.id)
  }
  // These have a control of another kind: the multiplier, and two notes with a button that undoes what is in the way.
  assert.deepEqual([...kept.keys()].sort(), ['mfg.xemfgFrames', 'opti.DLSS.RenderPresetOverride', 'opti.Menu.OverlayMenu'])
})

test("the tools' settings are shown only where the tool uses them", () => {
  const shown = (tool, card) => externalFields.filter(f => f.tool === tool && f.tab === 'framegen' && externalUsed(f, card)).map(f => f.id.replace(/^\w+\./, ''))
  const rtx40 = { nvidia: true, rtx50: false, maker: 'xemfg', values: {} }
  const has = (list, ...ids) => assert.deepEqual(ids.map(id => list.includes(id)), ids.map(() => true), list.join())
  const hasNot = (list, ...ids) => assert.deepEqual(ids.map(id => list.includes(id)), ids.map(() => false), list.join())

  // OptiScaler: its override of the game's DLSS is for RTX 50 with Streamline, its own output for the others. One left on in the file changes nothing.
  hasNot(shown('optiscaler', { ...rtx40, maker: 'optiscaler', values: { 'opti.DLSSG.OverrideForceDMFG': 'on' } }), 'DLSSG.OverrideForceDMFG', 'DLSSG.ForceDMFG', 'DLSSG.FramerateTargetDMFG')
  hasNot(shown('optiscaler', { nvidia: true, rtx50: true, streamline: false, maker: 'optiscaler', values: { 'opti.DLSSG.OverrideForceDMFG': 'on' } }), 'DLSSG.OverrideForceDMFG', 'DLSSG.FramerateTargetDMFG')
  has(shown('optiscaler', { nvidia: true, rtx50: true, maker: 'optiscaler', values: { 'opti.DLSSG.OverrideForceDMFG': 'on' } }), 'DLSSG.OverrideForceDMFG', 'DLSSG.FramerateTargetDMFG')
  has(shown('optiscaler', { nvidia: false, rtx50: false, maker: 'optiscaler', values: { 'opti.DLSSG.ForceDMFG': 'on' } }), 'DLSSG.ForceDMFG', 'DLSSG.FramerateTargetDMFG')

  // XeMFG behind the game's Streamline has a fixed count and no limit; with the swap chain its own it has both.
  const values = { 'mfg.xemfgDynamic': 'on' }
  hasNot(shown('mfg', { ...rtx40, values }), 'xemfgDynamic', 'xemfgTargetFps', 'xemfgRounding', 'latencyPacing', 'reflexFrameLimitFps', 'mode')
  has(shown('mfg', { ...rtx40, values }), 'xemfgStreamline', 'xemfgBlockHudless')
  has(shown('mfg', { ...rtx40, values: { ...values, 'mfg.xemfgStreamline': '2' } }), 'xemfgDynamic', 'xemfgTargetFps', 'xemfgRounding', 'latencyPacing', 'reflexFrameLimitFps')
  has(shown('mfg', { nvidia: false, rtx50: false, maker: 'xemfg', values }), 'xemfgDynamic', 'xemfgTargetFps', 'reflexFrameLimitFps')

  // With DLSS: no manual limit beside the dynamic multiplier.
  has(shown('mfg', { ...rtx40, maker: 'dlss' }), 'mode', 'dlssgPreset', 'reflexFrameLimitFps')
  hasNot(shown('mfg', { ...rtx40, maker: 'dlss', values: { 'mfg.mode': 'on' } }), 'reflexFrameLimitFps', 'xemfgBlockHudless')
})

test("dlssg-to-xefg's settings and the dynamic multiplier go with the inputs and outputs that use them", () => {
  const shown = (output, input) => externalFields.filter(f => f.tool === 'optiscaler' && externalUsed(f, { nvidia: true, rtx50: true, maker: 'optiscaler', input, output, values: {} })).map(f => f.id)
  const has = (output, input = 'nvngx') => [shown(output, input).some(id => id.includes('dlssg-to-xefg')), shown(output, input).includes('opti.DLSSG.OverrideForceDMFG')]
  assert.deepEqual(['xess', 'dlss', 'fsr'].map(output => has(output)), [[true, true], [false, true], [false, false]])
  for (const input of ['streamline', 'upscaler']) assert.deepEqual(has('xess', input), [false, false])
})

test('the inputs and outputs are the same on both sides', () => {
  const rust = fs.readFileSync(new URL('../src-tauri/src/optiscaler_xefg.rs', import.meta.url), 'utf8')
  for (const key of ['optiscalerFgInput', 'optiscalerFgOutput']) {
    const field = launchFields.find(f => f.key === key)
    assert.equal(field.choices.length, 3)
    for (const [name, label] of field.choices) assert.ok(rust.includes(`=> "${name}",`) && rust.includes(`=> "${label}",`), name)
    assert.ok(settingsLayout.framegen[0].keys.includes(key), 'shown, not only owned')
  }
})

const source = file => fs.readFileSync(new URL(file, import.meta.url), 'utf8')

test('the Fast-Stream Cache has a button that fills it before play, unless it is off', () => {
  const main = source('../src/main.ts')
  assert.match(main, /function mayPrebuild\(\): boolean \{\s*return config\.launch\.gdeflateCacheMode !== 'off'\s*\}/)
  // Beside Play, in Settings, and before the start itself.
  assert.match(main, /prebuildBtn\.hidden = !mayPrebuild\(\)/)
  assert.match(main, /id="hero-fast-stream-prebuild"[^>]* hidden>/)
  assert.match(main, /\$\{mayPrebuild\(\) \? `<button[^`]*data-action="prebuild-fast-stream-ask"/)
  assert.match(main, /if \(go && mayPrebuild\(\)\) await launchProcess\('prebuildFastStream'\)/)
  assert.equal(main.match(/data-action="prebuild-fast-stream-ask" title/g).length, 2)
})

test('a drive is too small where the rest of the Fast-Stream Cache has no room', () => {
  const sizes = ['8gb', '16gb', '32gb', 'full']
  const small = (size, free, have) => tooSmall({ size, folder: 'D:/cache', free, have })
  assert.equal(small('full'), false)
  assert.deepEqual(sizes.map(size => small(size, 20e9)), [false, false, true, true])
  assert.deepEqual(sizes.map(size => small(size, 5e9)), [true, true, true, true])
  assert.equal(small('full', 20e9, 190e9), false)
  assert.equal(small('full', 2e12, 0), false)
})

test('every language has what the pre-build says', () => {
  // The program's own texts, with its values as {0}, {1}, …
  const native = source('../../native/crates/tequila-pc/src/render/gdeflate_prebuild.rs')
  const numbered = text => { let n = 0; return text.replace(/\{[^}]*\}/g, () => `{${n++}}`) }
  const said = [...native.matchAll(/"(?:title|about|stepLine|doingLine)": (?:format!\()?"([^"]+)"/g)].map(m => numbered(m[1]))
  assert.equal(said.length, 4)
  const dialog = source('../src/fast-stream-dialog.ts')
  const shown = [...dialog.matchAll(/>([A-Z][^<>$`]{5,})</g)].map(m => m[1]).filter(text => text !== 'Cancel')
  shown.push(...[...dialog.matchAll(/^const (?:ALL|SOME) =\s*'([^']+)'/gm)].map(m => m[1]))
  assert.ok(shown.length >= 9, shown.join('\n'))
  const counts = ['{0} %, {1} GB written', '{0} %, {1} GB written, about a minute left', '{0} %, {1} GB written, about {2} min left']
  const keys = [...said, ...shown, ...counts, 'About {0} to {1} minutes, less with a fast processor and NVMe SSD', 'Turn on Native Mode and the Fast-Stream Cache to pre-build it.', 'Pre-build Cache', 'Pre-build Fast-Stream Cache finished', 'Pre-build Fast-Stream Cache stopped: {0}']
  const files = fs.readdirSync(new URL('../src/locales/tequila/', import.meta.url))
  assert.equal(files.length, 16)
  const slots = text => (text.match(/\{\d+\}/g) ?? []).sort()
  for (const file of files) {
    const text = source(`../src/locales/tequila/${file}`)
    for (const key of keys) {
      const line = text.split(/\r?\n/).find(line => line.startsWith(`  ${JSON.stringify(key)}: `))
      assert.ok(line, `${file}: ${key}`)
      if (file.endsWith('.ts')) assert.deepEqual(slots(line.slice(JSON.stringify(key).length + 4)), slots(key), `${file}: ${key}`)
    }
  }
})
