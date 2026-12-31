import assert from 'node:assert/strict'
import fs from 'node:fs'
import path from 'node:path'
import test from 'node:test'
import { fileURLToPath, pathToFileURL } from 'node:url'
import ts from 'typescript'
import { communityNotice, communityNoticeHtml } from '../src/mods/community.js'

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
const read = file => fs.readFileSync(path.join(ROOT, file), 'utf8')

/** The real i18n.ts, with a page that has nothing on it to translate. */
let copies = 0
async function i18n(system) {
  globalThis.document = { documentElement: {} }
  const saved = new Map()
  globalThis.localStorage = { getItem: key => saved.get(key) ?? null, setItem: (key, value) => saved.set(key, value) }
  Object.defineProperty(globalThis, 'navigator', { value: { languages: system }, configurable: true })
  const source = read('src/i18n.ts').replace(/import\('(\.\/locales\/[^']+)'\)/g, (_, file) => `import('${pathToFileURL(path.join(ROOT, 'src', file + '.ts')).href}')`)
  const { outputText } = ts.transpileModule(source, { compilerOptions: { module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ES2022 } })
  return import(`data:text/javascript,${encodeURIComponent(outputText)}//${copies++}`)
}

const OTHERS = ['en', 'ar', 'es', 'pt-BR', 'pt-PT', 'fr', 'de', 'ru', 'it', 'pl', 'tr', 'ja', 'ko', 'vi']

test('both kinds of Chinese have the line, each in its own characters', () => {
  assert.match(communityNoticeHtml('zh-CN').replace(/<[^>]+>/g, ''), /^下载模组遇到困难？可以前往 Vre\+ 中文玩家社区。第三方网站$/)
  assert.match(communityNoticeHtml('zh-TW').replace(/<[^>]+>/g, ''), /^下載模組遇到困難？可以前往 Vre\+ 中文玩家社群。第三方網站$/)
})

test('no other language has any of it', () => {
  for (const language of [...OTHERS, 'auto', '', 'zh', 'constructor', undefined]) {
    assert.equal(communityNotice(language), null, String(language))
    assert.equal(communityNoticeHtml(language), '', String(language))
  }
  // The address stands in the launcher's fixed list alone, and every language there is was looked at above.
  assert.deepEqual([...read('src/i18n.ts').matchAll(/^  '?([\w-]+)'?: (?:async )?\(\) =>/gm)].map(m => m[1]).filter(l => !l.startsWith('zh')).sort(), [...OTHERS].sort())
})

test('the line follows the language in use, also the system’s and a change of it', async () => {
  const shown = page => communityNoticeHtml(page.getLanguage()) !== ''
  for (const [system, pref, there] of [
    [['zh-CN'], 'auto', true], [['zh-Hans-SG'], 'auto', true], [['zh-TW'], 'auto', true], [['zh-HK', 'en'], 'auto', true],
    [['en-US', 'zh-CN'], 'auto', false], [['ja'], 'auto', false],
    [['zh-CN'], 'en', false], [['zh-TW'], 'ja', false], [['en-US'], 'zh-CN', true], [['de'], 'zh-TW', true],
  ]) {
    const page = await i18n(system)
    await page.setLanguage(pref)
    assert.equal(shown(page), there, `${system} / ${pref}`)
  }
  const page = await i18n(['en-US'])
  const seen = []
  for (const pref of ['en', 'zh-CN', 'zh-TW', 'fr', 'auto', 'zh-CN']) {
    await page.setLanguage(pref)
    seen.push(communityNotice(page.getLanguage())?.name ?? null)
  }
  assert.deepEqual(seen, [null, 'Vre+ 中文玩家社区', 'Vre+ 中文玩家社群', null, null, 'Vre+ 中文玩家社区'])
})

test('it opens nothing by itself: a button for one of the fixed links', () => {
  const html = communityNoticeHtml('zh-CN')
  assert.match(html, /<button type="button"[^>]* data-action="open-link" data-link="vre-zh">/)
  assert.doesNotMatch(html, /https?:|<a |<img|<iframe|src=/)
  assert.match(read('src-tauri/src/main.rs'), /\("vre-zh", "https:\/\/[^"]+\/"\)/)
  assert.match(read('src/main.ts'), /setLanguage\(target\.value\)\.then\(\(\) => \{\s*shareLanguage\(\)[^}]*if \(tab === 'Mods'\)/)
})
