// One search over the settings of every tab.
//
// It reads the tabs as they are drawn, so a new setting is found without a word
// about it here: each tab's HTML is put into a page nobody sees, translated like
// the real one, and its rows are read. A setting is found by what it says in the
// player's language and in English, which guides and friends often use.

import { t, translateDom } from './i18n'
import { icons, settingsTabs } from './controls'
import { GLASS } from './look'
import type { SettingsTab } from './types'

/** What counts as one setting on a tab. */
export const SETTING_ROWS = '.setting-row, .share-settings'

interface Host {
  /** A tab's content, all of it. */
  html(tab: SettingsTab): string
  /** More about a row than it shows now: a setting that is off says why instead of what it does. */
  about(key: string): string[]
  /** Go to the row with this number on a tab. */
  go(tab: SettingsTab, row: number): void
}

interface Text {
  plain: string
  /** Without spaces and dashes: "raytracing" is "Ray Tracing" too. */
  flat: string
}

interface Entry {
  tab: SettingsTab
  row: number
  name: string
  about: string
  place: string
  /** One of the raw engine settings, which few look for: after the others. */
  raw: boolean
  names: Text[]
  says: Text
  all: Text
}

/** Without case and accents, so "resolucion" finds "Resolución". */
function fold(text: string): string {
  return text
    .normalize('NFKD')
    .replace(/[\u0300-\u036f\u064b-\u065f]/g, '')
    .normalize('NFC')
    .toLowerCase()
    .replaceAll('ı', 'i')
    .replaceAll('ł', 'l')
    .replaceAll('×', 'x')
    .replace(/\s+/g, ' ')
    .trim()
}

const flatten = (text: string): string => text.replace(/[\s\-‑–_/]+/g, '')

function toText(...parts: string[]): Text {
  const plain = fold(parts.join(' '))
  return { plain, flat: flatten(plain) }
}

function beginsWord(text: string, word: string): boolean {
  for (let at = text.indexOf(word); at >= 0; at = text.indexOf(word, at + 1)) {
    if (at === 0 || !/[\p{L}\p{N}]/u.test(text[at - 1])) return true
  }
  return false
}

/** Short words have to begin a word: "rt" is not in "start". (Two signs are a whole word in Chinese.) */
function has(text: Text, word: string, short = 3): boolean {
  if (word.length <= short && /^[\p{Script=Latin}\p{Script=Cyrillic}\d]+$/u.test(word)) return beginsWord(text.plain, word)
  if (text.plain.includes(word)) return true
  const flat = flatten(word)
  return flat.length >= 4 && text.flat.includes(flat)
}

/** 0 is no match. A name counts more than a description, and that more than a choice. */
function rank(entry: Entry, asked: string, words: string[]): number {
  if (entry.names.some(name => name.plain.startsWith(asked))) return 6
  if (entry.names.some(name => words.every(word => beginsWord(name.plain, word)))) return 5
  if (entry.names.some(name => words.every(word => has(name, word, 2)))) return 4
  if (words.every(word => has(entry.says, word))) return 2
  return words.every(word => has(entry.all, word)) ? 1 : 0
}

const read = (root: Element | null | undefined, what: string): string =>
  [...(root?.querySelectorAll(what) ?? [])].map(node => node.textContent!.replace(/\s+/g, ' ').trim()).join(' ')

function readRow(row: Element): { name: string; about: string; place: string; rest: string } {
  const section = row.closest('.adv-section, .adv-disclosure')
  const group = row.parentElement?.previousElementSibling
  if (row.matches('.share-settings')) {
    const name = read(row, 'strong')
    return { name, about: read(row, '.callout-text').slice(name.length).trim(), place: '', rest: read(row, 'button') }
  }
  return {
    name: read(row, '.setting-label'),
    about: read(row, '.setting-desc'),
    place: read(section, ':scope > .adv-section-title, :scope > summary .card-title'),
    rest: [
      read(row, 'option, .seg-btn, .theme-chip, .ps5-pill, .kb-pad-tag'),
      group?.matches('.adv-group-title') ? group.textContent : '',
    ].join(' '),
  }
}

export function createSettingsSearch(host: Host) {
  let entries: Entry[] | null = null
  let hits: Entry[] = []
  let at = 0

  const box = () => document.getElementById('settings-search-box')
  const field = () => document.getElementById('settings-search') as HTMLInputElement | null
  const list = () => document.getElementById('settings-search-list')

  function readTab(tab: SettingsTab, label: string): Entry[] {
    // (Nothing in a <template> runs, loads or is found by its id.)
    const page = document.createElement('template')
    page.innerHTML = `<div>${host.html(tab)}</div>`
    const root = page.content.firstElementChild!
    const rows = [...root.querySelectorAll<HTMLElement>(SETTING_ROWS)]
    const english = rows.map(readRow)
    translateDom(root)
    return rows.map((row, i) => {
      const [here, source] = [readRow(row), english[i]]
      const key = row.dataset.rowKey ?? row.dataset.pathRow ?? ''
      const more = host.about(key)
      const place = [t(label), here.place].filter(Boolean).join(' › ')
      const says = [here.name, source.name, here.about, source.about, ...more, ...more.map(text => t(text)), place, label, source.place]
      return {
        tab,
        row: i,
        name: here.name,
        about: here.about,
        place,
        raw: !!row.closest('#advanced-disclosure'),
        names: [toText(here.name), toText(source.name)],
        says: toText(...says),
        all: toText(...says, key, here.rest, source.rest),
      }
    })
  }

  function find(text: string): Entry[] {
    const asked = fold(text)
    const words = asked.split(' ').filter(Boolean)
    if (!words.length) return []
    entries ??= settingsTabs.filter(tab => GLASS || tab.id !== 'launcher').flatMap(({ id, label }) => readTab(id, label))
    return entries
      .map(entry => ({ entry, score: rank(entry, asked, words) }))
      .filter(({ score }) => score > 0)
      .map(({ entry, score }) => ({ entry, score: entry.raw ? score - 1.5 : score }))
      .sort((a, b) => b.score - a.score)
      .map(({ entry }) => entry)
  }

  function stand(on: number, scroll = true): void {
    const rows = list()?.querySelectorAll<HTMLElement>('.search-hit')
    if (!rows?.length) return
    at = (on + rows.length) % rows.length
    rows.forEach((row, i) => {
      row.classList.toggle('is-at', i === at)
      row.setAttribute('aria-selected', String(i === at))
    })
    field()?.setAttribute('aria-activedescendant', rows[at].id)
    if (scroll) rows[at].scrollIntoView({ block: 'nearest' })
  }

  function close(): void {
    const panel = list()
    entries = null
    hits = []
    if (!panel || panel.hidden) return
    panel.hidden = true
    panel.replaceChildren()
    field()?.setAttribute('aria-expanded', 'false')
    field()?.removeAttribute('aria-activedescendant')
  }

  function update(): void {
    const [input, panel] = [field(), list()]
    if (!input || !panel) return
    const text = input.value.trim()
    box()?.classList.toggle('has-text', !!input.value)
    if (!text) return close()
    hits = find(text)
    const span = (cls: string, words: string) => {
      const node = document.createElement('span')
      node.className = cls
      node.textContent = words
      return node
    }
    panel.replaceChildren(
      ...hits.map((hit, i) => {
        const row = document.createElement('div')
        row.className = 'search-hit'
        row.id = `settings-search-hit-${i}`
        row.dataset.hit = String(i)
        row.setAttribute('role', 'option')
        row.append(span('search-hit-name', hit.name), span('search-hit-place', hit.place))
        if (hit.about) row.append(span('search-hit-about', hit.about))
        return row
      }),
    )
    if (!hits.length) {
      const none = span('search-none', t('No settings match “{0}”.', text))
      none.setAttribute('role', 'status')
      panel.append(none)
    }
    panel.setAttribute('aria-label', t('Search settings'))
    panel.hidden = false
    // As far down as the window goes; the rest of the list scrolls.
    panel.style.maxHeight = `${Math.max(180, Math.min(440, innerHeight - input.getBoundingClientRect().bottom - 24))}px`
    panel.scrollTop = 0
    input.setAttribute('aria-expanded', 'true')
    input.removeAttribute('aria-activedescendant')
    stand(0, false)
  }

  function choose(on: number): void {
    const hit = hits[on]
    if (!hit) return
    close()
    host.go(hit.tab, hit.row)
  }

  function clear(): void {
    const input = field()
    if (!input) return
    input.value = ''
    update()
    input.focus()
  }

  return {
    render: (): string => `
      <div class="search-wrap settings-search" id="settings-search-box">
        <span class="search-icon">${icons.search}</span>
        <input type="text" class="input" id="settings-search" role="combobox" aria-label="Search settings"
          aria-expanded="false" aria-controls="settings-search-list" aria-autocomplete="list" aria-keyshortcuts="Control+K"
          placeholder="Search settings" autocomplete="off" spellcheck="false">
        <kbd class="search-key" aria-hidden="true">Ctrl K</kbd>
        <button type="button" class="search-clear" data-search-clear aria-label="Clear search">${icons.close}</button>
        <div class="search-hits" id="settings-search-list" role="listbox" data-no-i18n hidden></div>
      </div>`,

    /** The settings were drawn again: what was read from them may be old. */
    stale(): void {
      entries = null
    },

    focus(): void {
      field()?.focus()
      field()?.select()
    },

    wire(app: HTMLElement): void {
      const inside = (target: EventTarget | null): target is Element =>
        target instanceof Element && !!box()?.contains(target)
      const hitAt = (target: EventTarget | null) =>
        target instanceof Element ? target.closest<HTMLElement>('.search-hit') : null

      app.addEventListener('input', event => {
        if (event.target === field()) update()
      })
      // The text stays after a jump: a click on it brings its list back.
      app.addEventListener('focusin', event => {
        if (event.target === field()) update()
        else if (!inside(event.target)) close()
      })
      app.addEventListener('pointerdown', event => {
        if (!inside(event.target)) close()
      })
      app.addEventListener('mousedown', event => {
        if (event.target instanceof Element && event.target.closest('#settings-search-list')) event.preventDefault()
      })
      app.addEventListener('mousemove', event => {
        const row = hitAt(event.target)
        if (row && Number(row.dataset.hit) !== at) stand(Number(row.dataset.hit), false)
      }, { passive: true })
      app.addEventListener('click', event => {
        const row = hitAt(event.target)
        if (row) choose(Number(row.dataset.hit))
        else if (event.target instanceof Element && event.target.closest('[data-search-clear]')) clear()
        else if (event.target === field() && list()?.hidden) update()
      })
      app.addEventListener('keydown', event => {
        // (Enter also ends a word in Japanese, Chinese and Korean.)
        if (event.target !== field() || event.isComposing) return
        const shown = !list()?.hidden
        if (event.key === 'ArrowDown') shown ? stand(at + 1) : update()
        else if (event.key === 'ArrowUp' && shown) stand(at - 1)
        else if (event.key === 'Enter') shown ? choose(at) : update()
        else if (event.key === 'Escape') shown ? close() : clear()
        else return
        event.preventDefault()
      })
    },
  }
}
