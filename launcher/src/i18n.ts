// Launcher translations, adapted from VK 0.8.1 (launcher/src/i18n.ts, GPL-3.0).
// The key is the English text itself. VK's catalogs (locales/*.ts) are kept
// as shipped; Tequila-only texts live in locales/tequila/*.ts and win on clashes.
// The launcher renders plain English HTML; translateDom() swaps text nodes and a
// few attributes for their translation, so main.ts does not need t() everywhere.

export type Language =
  | 'auto' | 'en' | 'ar' | 'zh-CN' | 'zh-TW' | 'es' | 'pt-BR' | 'pt-PT' | 'fr'
  | 'de' | 'ru' | 'it' | 'pl' | 'tr' | 'ja' | 'ko' | 'vi'

export const LAUNCHER_LANGUAGES: readonly [Language, string][] = [
  ['auto', 'Follow system language'],
  ['en', 'English'],
  ['ar', 'العربية'],
  ['zh-CN', '简体中文'],
  ['zh-TW', '繁體中文'],
  ['es', 'Español'],
  ['pt-BR', 'Português (Brasil)'],
  ['pt-PT', 'Português (Portugal)'],
  ['fr', 'Français'],
  ['de', 'Deutsch'],
  ['ru', 'Русский'],
  ['it', 'Italiano'],
  ['pl', 'Polski'],
  ['tr', 'Türkçe'],
  ['ja', '日本語'],
  ['ko', '한국어'],
  ['vi', 'Tiếng Việt'],
]

type Locale = Exclude<Language, 'auto'>
type Messages = Readonly<Record<string, string>>

const merge = async (base: Promise<{ default: Messages }>, extra: Promise<{ default: Messages }>): Promise<Messages> => {
  const [a, b] = await Promise.all([base, extra])
  return { ...a.default, ...b.default }
}

// Load only the language the player needs.
const catalogs: Record<Locale, () => Promise<Messages>> = {
  en: async () => ({}),
  'ar': () => merge(import('./locales/ar'), import('./locales/tequila/ar')),
  'zh-CN': () => merge(import('./locales/zh-CN'), import('./locales/tequila/zh-CN')),
  'zh-TW': () => merge(import('./locales/zh-TW'), import('./locales/tequila/zh-TW')),
  'es': () => merge(import('./locales/es'), import('./locales/tequila/es')),
  'pt-BR': () => merge(import('./locales/pt-BR'), import('./locales/tequila/pt-BR')),
  'pt-PT': () => merge(import('./locales/pt-PT'), import('./locales/tequila/pt-PT')),
  'fr': () => merge(import('./locales/fr'), import('./locales/tequila/fr')),
  'de': () => merge(import('./locales/de'), import('./locales/tequila/de')),
  'ru': () => merge(import('./locales/ru'), import('./locales/tequila/ru')),
  'it': () => merge(import('./locales/it'), import('./locales/tequila/it')),
  'pl': () => merge(import('./locales/pl'), import('./locales/tequila/pl')),
  'tr': () => merge(import('./locales/tr'), import('./locales/tequila/tr')),
  'ja': () => merge(import('./locales/ja'), import('./locales/tequila/ja')),
  'ko': () => merge(import('./locales/ko'), import('./locales/tequila/ko')),
  'vi': () => merge(import('./locales/vi'), import('./locales/tequila/vi')),
}

let others = async (_language: string): Promise<Messages> => ({})

/** Words that a part of the launcher keeps in files of its own. The catalogs win on clashes. */
export function alsoFrom(words: typeof others): void {
  others = words
}

const STORAGE_KEY = 'tequila.language'

let language: Locale = 'en'
let preference: Language = 'auto'
let messages: Messages = {}
let patterns: [RegExp, string][] = []
let missCache = new Set<string>()
let request = 0

export function systemLocale(tags: readonly string[]): Locale {
  for (const tag of tags) {
    try {
      const locale = new Intl.Locale(tag.replaceAll('_', '-'))
      const code = locale.language
      if (code === 'zh') return locale.maximize().script === 'Hant' ? 'zh-TW' : 'zh-CN'
      // Plain "pt" is Brazil's; every other country that speaks it writes the European way.
      if (code === 'pt') return locale.maximize().region === 'BR' ? 'pt-BR' : 'pt-PT'
      if (Object.hasOwn(catalogs, code)) return code as Locale
    } catch {
      // Ignore malformed OS language tags.
    }
  }
  return 'en'
}

export function readLanguagePreference(): Language {
  try {
    const value = localStorage.getItem(STORAGE_KEY)
    if (value && LAUNCHER_LANGUAGES.some(([v]) => v === value)) return value as Language
  } catch {
    // storage unavailable
  }
  return 'auto'
}

function escapeRegExp(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
}

/** Keys such as "Load {0} earlier" also match the text main.ts rendered with a value in place. */
function compilePatterns(table: Messages): [RegExp, string][] {
  const out: [RegExp, string][] = []
  for (const [source, text] of Object.entries(table)) {
    if (!/\{\d+\}/.test(source)) continue
    const order: number[] = []
    const body = source
      .split(/(\{\d+\})/)
      .map(part => {
        const m = /^\{(\d+)\}$/.exec(part)
        if (!m) return escapeRegExp(part)
        order.push(Number(m[1]))
        return '(.+?)'
      })
      .join('')
    if (!order.length || body === '(.+?)') continue
    const re = new RegExp('^' + body + '$', 's')
    // Rebuild the translation with the captured values in their original slots.
    const template = text.replace(/\{(\d+)\}/g, (_, i) => `{${order.indexOf(Number(i))}}`)
    out.push([re, template])
  }
  // Longest keys first, so "Load {0} earlier" beats "{0} earlier".
  return out.sort((a, b) => b[0].source.length - a[0].source.length)
}

/** Keep the saved preference separate from the language currently displayed. */
export async function setLanguage(value: string): Promise<void> {
  const serial = ++request
  const pref: Language = LAUNCHER_LANGUAGES.some(([v]) => v === value) ? value as Language : 'auto'
  const next = pref === 'auto' ? systemLocale(navigator.languages) : pref as Locale
  const table = { ...await others(next), ...await catalogs[next]() }
  if (serial !== request) return
  try {
    localStorage.setItem(STORAGE_KEY, pref)
  } catch {
    // the choice lasts for this session only
  }
  preference = pref
  messages = table
  patterns = compilePatterns(table)
  missCache = new Set()
  language = next
  document.documentElement.lang = next
  // The Tequila layout is not mirrored for right-to-left; Arabic text still
  // reads correctly inside each element.
  document.documentElement.dir = 'ltr'
  translateDom(document.body)
}

export function getLanguage(): Locale {
  return language
}

export function getLanguagePreference(): Language {
  return preference
}

function fill(template: string, args: readonly string[]): string {
  return template.replace(/\{(\d+)\}/g, (key, index) => {
    const value = args[Number(index)]
    if (value == null) return key
    return language === 'ar' && value !== '' ? '\u2068' + value + '\u2069' : value
  })
}

export function t(source: string, ...args: (string | number)[]): string {
  const text = Object.hasOwn(messages, source) ? messages[source] : source
  return args.length ? fill(text, args.map(String)) : text
}

/** Translate a whole rendered string, or return it unchanged. */
function lookup(source: string): string {
  if (Object.hasOwn(messages, source)) return messages[source]
  if (missCache.has(source)) return source
  for (const [re, template] of patterns) {
    const m = re.exec(source)
    if (m) return fill(template, m.slice(1))
  }
  missCache.add(source)
  return source
}

function translateString(raw: string): string {
  if (language === 'en') return raw
  const start = raw.length - raw.trimStart().length
  const core = raw.trim()
  if (!core || !/\p{L}/u.test(core)) return raw
  const text = lookup(core)
  return text === core ? raw : raw.slice(0, start) + text + raw.slice(start + core.length)
}

// ---------------------------------------------------------------------------
// DOM translation
// ---------------------------------------------------------------------------

const ATTRS = ['title', 'aria-label', 'placeholder'] as const
const SKIP = 'script,style,textarea,code,pre,kbd,[contenteditable],[data-no-i18n],#log-console'

/** English source and the text we last wrote, so app updates are told from ours. */
const textState = new WeakMap<Text, { source: string; written: string }>()
const attrState = new WeakMap<Element, Map<string, { source: string; written: string }>>()

function skipped(node: Node): boolean {
  const el = node instanceof Element ? node : node.parentElement
  return !el || !!el.closest(SKIP)
}

function translateText(node: Text): void {
  const current = node.data
  let state = textState.get(node)
  if (!state || current !== state.written) state = { source: current, written: current }
  const next = translateString(state.source)
  state.written = next
  textState.set(node, state)
  if (next !== current) node.data = next
}

function translateAttrs(el: Element): void {
  let map = attrState.get(el)
  for (const name of ATTRS) {
    const current = el.getAttribute(name)
    if (current == null) continue
    map ??= new Map()
    let state = map.get(name)
    if (!state || current !== state.written) state = { source: current, written: current }
    const next = translateString(state.source)
    state.written = next
    map.set(name, state)
    if (next !== current) el.setAttribute(name, next)
  }
  if (map) attrState.set(el, map)
}

export function translateDom(root: Node | null): void {
  if (!root) return
  if (root instanceof Text) {
    if (!skipped(root)) translateText(root)
    return
  }
  if (!(root instanceof Element) || skipped(root)) return
  translateAttrs(root)
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT, {
    acceptNode: node =>
      node instanceof Element && node.matches(SKIP) ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT,
  })
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    if (node instanceof Text) translateText(node)
    else translateAttrs(node as Element)
  }
}

let observer: MutationObserver | undefined

/** Translate everything the launcher renders from now on. */
export function watchDom(): void {
  if (observer) return
  observer = new MutationObserver(records => {
    for (const record of records) {
      if (record.type === 'childList') record.addedNodes.forEach(translateDom)
      else if (record.type === 'characterData') translateDom(record.target)
      else if (record.type === 'attributes' && record.target instanceof Element && !skipped(record.target)) {
        translateAttrs(record.target)
      }
    }
  })
  observer.observe(document.body, {
    subtree: true,
    childList: true,
    characterData: true,
    attributes: true,
    attributeFilter: [...ATTRS],
  })
}
