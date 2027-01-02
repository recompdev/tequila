// The Marketplace page: the player adds sources, looks through their mods,
// installs them and keeps them up to date. There is no source here and none is
// suggested, but for one the Rust side puts in once where the launcher is in
// Chinese. The Rust side is src-tauri/src/marketplace.rs.
//
// All browsing goes through what the launcher keeps of the sources, so it asks
// no site and is instant; reading a source again happens beside it. The grid
// and the panel are drawn apart from the page, and what a download says goes
// into the elements that are there: neither a field one writes in nor a picture
// is drawn anew because of it.

import { convertFileSrc, invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { open } from '@tauri-apps/plugin-dialog'
import { getLanguage, t } from '../i18n'
import strings from './strings.json'
import type {
  BrowseResult, DefaultSourcesReport, Facet, Format, InstalledMod, InstallReport, MarketplaceMod, ModDetail, ModFile, ModUpdate, ProbeResult,
  Progress, Source, Stage, UpdateCheck,
} from './types'

/** What main.ts lends to this page. */
export interface MarketHost {
  config(): unknown
  visible(): boolean
  /** Draws the current page again. */
  redraw(): void
  /** The number on the tab may be another one now. */
  badge(): void
  notice(text?: unknown, error?: boolean): void
  esc(value: unknown): string
  formatBytes(bytes: number): string
  icons: Record<
    'search' | 'close' | 'refresh' | 'download' | 'folder' | 'info' | 'check' | 'mods' | 'chevron' | 'settings' | 'market',
    string
  >
}

export interface MarketPage {
  render(): string
  opened(): void
  /** The launcher is in another language now. */
  languageChanged(): void
  /** Another tab was chosen. */
  left(): void
  /** Another tequila.exe was chosen. */
  reset(): void
  /** Looks for updates of what is installed, if anything is. */
  start(): Promise<void>
  /** How many mods have an update. */
  updates(): number
  click(button: HTMLElement): Promise<void>
  /** Each returns false when the event is not one of this page's. */
  change(input: HTMLInputElement | HTMLSelectElement): boolean
  input(input: HTMLInputElement): boolean
}

type View = 'browse' | 'installed' | 'updates'
type Sort = 'newest' | 'downloads' | 'name' | 'installed' | 'updates'

/** The panel of one mod. */
interface ModPanel {
  kind: 'mod'
  key: string
  detail?: ModDetail
  failed?: string
  picture: number
  /** The file chosen among several. */
  file?: string
  /** "Uninstall" was pressed once. */
  asking: boolean
}

/** The panel of the sources, with what is being filled in. */
interface SourcePanel {
  kind: 'sources'
  /** The source that is changed; without it, a new one. */
  id?: string
  url: string
  name: string
  format: Format | ''
  busy?: 'test' | 'save'
  tested?: ProbeResult
  failed?: string
  /** "Remove" was pressed once. */
  asking?: string
}

interface Attempt {
  fileId?: string
  path?: string
}

/** A question before an install, or what to know after it. */
interface Answer extends Attempt {
  report: InstallReport
}

const SORTS: [Sort, string][] = [
  ['newest', strings.sortNewest],
  ['downloads', strings.sortDownloads],
  ['name', strings.sortName],
  ['installed', strings.sortInstalled],
  ['updates', strings.sortUpdates],
]
const FORMATS: Record<Format, string> = {
  catalog: strings.formatCatalog,
  github: strings.formatGithub,
  wordpress: strings.formatWordpress,
  feed: strings.formatFeed,
  html: strings.formatHtml,
}
const ARCHIVES = ['zip', '7z', 'rar', 'asi', 'dll', 'luau', 'lua']
const TYPING_PAUSE = 120
/** How often a source is asked to go on by itself, a few lists each time. What a very long one has left is behind a button. */
const MOST_ROUNDS = 14

const fill = (text: string, ...values: (string | number)[]): string =>
  text.replace(/\{(\d)\}/g, (key, index) => String(values[Number(index)] ?? key))

export function createMarketPage(host: MarketHost): MarketPage {
  const { esc, icons } = host

  let view: View = 'browse'
  let query = ''
  let source: string | undefined
  let category = ''
  let tag = ''
  let sort: Sort = 'newest'

  let result: BrowseResult | undefined
  let page = 1
  let failed: string | undefined
  let request = 0
  let typing: number | undefined
  /** Sources that are read right now. */
  const syncing = new Set<string>()

  let installed = new Map<string, InstalledMod>()
  /** There is no such list, e.g. no tequila.exe yet. */
  let installedFailed = false
  let updates = new Map<string, ModUpdate>()
  let installedRequest = 0
  /** Mods seen so far, so that an installed one has its card. */
  const known = new Map<string, MarketplaceMod>()

  const rollingBack = new Set<string>()
  const jobs = new Map<string, Progress>()
  const answers = new Map<string, Answer>()
  /** Why the last change of a mod failed, and what to try again. */
  const failures = new Map<string, { text: string; attempt?: Attempt }>()
  /** Cancelled while the mod's page was still being read. */
  const stopped = new Set<string>()

  let panel: ModPanel | SourcePanel | undefined
  /** What had the keyboard before the panel opened. */
  let from: Element | null = null
  let addingDefaults = false

  const sources = (): Source[] => result?.sources ?? []
  const sourceOf = (key: string) => sources().find(own => own.id === key.split('-')[0])
  const sourceName = (key: string) => sourceOf(key)?.name ?? installed.get(key)?.sourceName ?? ''
  const titleOf = (key: string) => known.get(key)?.title ?? installed.get(key)?.title ?? key
  const modPanel = (key?: string) => panel?.kind === 'mod' && (!key || panel.key === key) ? panel : undefined
  const count = (value: number) => new Intl.NumberFormat(getLanguage(), { notation: 'compact' }).format(value)
  const day = (iso: string) => {
    const [year, month, date] = iso.split('-').map(Number)
    return new Date(year, month - 1, date)
      .toLocaleDateString(getLanguage(), { day: 'numeric', month: 'short', year: 'numeric' })
  }
  const time = (seconds: number) => new Date(seconds * 1000)
    .toLocaleString(getLanguage(), { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' })

  // ---------------------------------------------------------------- the page --

  function render(): string {
    if (result && !sources().length && !installed.size) return `<div class="market-page">${welcome()}</div>`
    const views: [View, string, number | undefined][] = [
      ['browse', strings.browse, undefined],
      ['installed', strings.installed, installed.size],
      ['updates', strings.updates, updates.size],
    ]
    return `
    <div class="market-page">
      <section class="card market-bar">
        <div class="market-row">
          <div class="search-wrap market-search">
            <span class="search-icon">${icons.search}</span>
            <input type="text" class="input" id="market-search" value="${esc(query)}" placeholder="${strings.search}" aria-label="${strings.search}" autocomplete="off" spellcheck="false">
            <button type="button" class="search-clear" data-market="clear" title="${strings.clearSearch}" aria-label="${strings.clearSearch}" ${query ? '' : 'hidden'}>${icons.close}</button>
          </div>
          <div class="segmented market-views" role="group" aria-label="${strings.show}">
            ${views.map(([id, label, number]) => `<button type="button" class="seg-btn" data-market="view" data-value="${id}" aria-pressed="${view === id}"><span>${label}</span>${number ? `<span data-no-i18n>${number}</span>` : ''}</button>`).join('')}
          </div>
          <button type="button" class="btn sm" data-market="sources">${icons.settings}<span>${strings.manageSources}</span></button>
          <button type="button" class="btn sm icon-only market-refresh" data-market="refresh" title="${strings.refresh}" aria-label="${strings.refresh}" ${syncing.size ? 'disabled' : ''}>${icons.refresh}</button>
        </div>
        <div class="market-row">
          <div class="market-pills" role="group" aria-label="${strings.sources}">
            <button type="button" class="market-pill" data-market="source" data-value="" aria-pressed="${!source}">${strings.allSources}</button>
            ${sources().filter(own => own.enabled).map(sourcePill).join('')}
          </div>
          <div class="market-picks">
            ${facet('market-category', strings.category, strings.allCategories, result?.categories ?? [], category)}
            ${facet('market-tag', strings.tag, strings.allTags, result?.tags ?? [], tag)}
            ${pick('market-sort', strings.sort, SORTS.filter(([id]) => id !== 'downloads' || result?.hasDownloads || sort === id).map(([id, label]) => `<option value="${id}" ${sort === id ? 'selected' : ''}>${label}</option>`).join(''))}
          </div>
        </div>
      </section>
      ${sourceNotes()}
      <div class="market-list" aria-live="polite" aria-busy="${syncing.size > 0}">${list()}</div>
    </div>`
  }

  /** What a new launcher shows: no source, and how to add one. */
  const welcome = () => `
    <section class="card market-welcome">
      <span class="market-welcome-icon">${icons.market}</span>
      <h2>${strings.noSourcesTitle}</h2>
      <p>${strings.noSourcesText}</p>
      <div class="market-buttons market-welcome-actions">
        <button type="button" class="btn primary" data-market="add-defaults" ${addingDefaults ? 'disabled' : ''}>${addingDefaults ? strings.addingDefaults : strings.addDefaults}</button>
        <button type="button" class="btn" data-market="add" ${addingDefaults ? 'disabled' : ''}>${strings.addSource}</button>
      </div>
      <p class="setting-desc">${strings.noSourcesFormats}</p>
      <p class="setting-desc">${strings.sourceRules}</p>
    </section>`

  const pick = (id: string, label: string, options: string) =>
    `<div class="select-wrap market-pick"><select class="select-native" id="${id}" aria-label="${label}">${options}</select><span class="select-chevron">${icons.chevron}</span></div>`

  function facet(id: string, label: string, all: string, facets: Facet[], chosen: string): string {
    if (!facets.length && !chosen) return ''
    const names = facets.some(own => own.name === chosen) || !chosen ? facets : [{ name: chosen, count: 0 }, ...facets]
    return pick(id, label, `<option value="">${all}</option>${names.map(own =>
      `<option value="${esc(own.name)}" ${own.name === chosen ? 'selected' : ''} data-no-i18n>${esc(own.name)} (${own.count})</option>`).join('')}`)
  }

  function dotOf(own: Source): string {
    if (syncing.has(own.id)) return 'live'
    if (!own.enabled || own.status === 'never') return 'hollow'
    return own.status === 'ok' ? 'ok' : 'warn'
  }

  const sourcePill = (own: Source) =>
    `<button type="button" class="market-pill" data-market="source" data-value="${esc(own.id)}" aria-pressed="${source === own.id}" title="${esc(own.message ?? own.url)}"><span class="dot ${dotOf(own)}"></span><span data-no-i18n>${esc(own.name)}</span></button>`

  /** Why a source has nothing new. */
  function sourceNotes(): string {
    if (view !== 'browse') return ''
    return sources()
      .filter(own => own.enabled && own.message && (!source || source === own.id))
      .map(own => note(
        `<strong data-no-i18n>${esc(own.name)}</strong> <span>${esc(own.message)}</span>`,
        `<button type="button" class="btn sm ghost" data-market="sync" data-value="${esc(own.id)}">${strings.retry}</button>`,
      ))
      .join('')
  }

  /** `body` and `actions` are HTML. */
  const note = (body: string, actions = '') => `
    <div class="callout" role="note"><div class="callout-body"><span class="callout-icon">${icons.info}</span><div class="callout-text">${body}</div></div>${actions ? `<div class="callout-actions">${actions}</div>` : ''}</div>`

  /** A mod whose source is gone has a card all the same. */
  function cardOf(own: InstalledMod): MarketplaceMod {
    return known.get(own.key) ?? {
      key: own.key,
      title: own.title,
      summary: '',
      author: own.author,
      version: own.version,
      updatedAt: null,
      downloads: null,
      rating: null,
      fileSizeBytes: null,
      categories: [],
      tags: [],
      license: null,
      pageUrl: null,
      pictures: 0,
      pictureOnPage: false,
      adult: false,
    }
  }

  function shown(): MarketplaceMod[] {
    if (view === 'browse') return result?.mods ?? []
    const words = query.toLowerCase().split(/\s+/).filter(Boolean)
    const has = (names: string[], wanted: string) => !wanted || names.some(name => name.toLowerCase() === wanted.toLowerCase())
    return [...installed.values()]
      .filter(own => view === 'installed' || updates.has(own.key))
      .map(cardOf)
      .filter(mod => (!source || mod.key.startsWith(source + '-')) && has(mod.categories, category) && has(mod.tags, tag))
      .filter(mod => words.every(word => `${mod.title} ${mod.author} ${mod.summary}`.toLowerCase().includes(word)))
      .sort((a, b) => a.title.localeCompare(b.title))
  }

  /** Sources of what is shown that have more to read. */
  const unread = () => sources().filter(own => own.enabled && own.hasMore && (!source || own.id === source))

  function list(): string {
    const cards = shown()
    const empty = (text: string) => `<div class="empty-state">${text}</div>`
    const filtered = !!(query.trim() || source || category || tag)
    if (view !== 'browse') {
      if (installedFailed) return empty(strings.needsExe)
      if (cards.length) return `<div class="market-grid">${cards.map(card).join('')}</div>`
      if (filtered) return empty(strings.nothingHere)
      return empty(view === 'installed' ? strings.noneInstalled : strings.noUpdates)
    }
    if (failed) return empty(esc(failed))
    if (result && !sources().length) return welcome()
    if (result && !sources().some(own => own.enabled)) return empty(strings.allOff)
    if (!cards.length && (!result || (syncing.size && !filtered))) {
      return `<div class="market-grid" aria-label="${strings.loading}">${'<div class="market-card is-empty" aria-hidden="true"><span class="market-thumb"></span></div>'.repeat(8)}</div>`
    }
    const more = result?.hasMore
      ? `<button type="button" class="btn sm" data-market="more">${strings.loadMore}</button>`
      : unread().length
        ? `<button type="button" class="btn sm" data-market="read-more" ${syncing.size ? 'disabled' : ''}>${syncing.size ? strings.syncing : strings.readMore}</button>`
        : ''
    const foot = `<div class="market-foot"><span>${fill(strings.total, (result?.total ?? 0).toLocaleString(getLanguage()))}</span>${more}</div>`
    if (!cards.length) return empty(filtered ? strings.nothingFound : strings.nothingHere) + (more ? foot : '')
    return `<div class="market-grid">${cards.map(card).join('')}</div>${foot}`
  }

  /** `t` is the small one. */
  const pictureUrl = (key: string, number: number | 't') => esc(convertFileSrc(`${key}-${number}`, 'market-img'))

  function thumbnail(mod: MarketplaceMod): string {
    if (mod.adult) return `<span class="market-thumb is-adult"><b data-no-i18n>${strings.adult}</b><small>${strings.adultText}</small></span>`
    // (What stands behind the picture shows when it does not come.)
    const image = mod.pictures || mod.pictureOnPage ? `<img src="${pictureUrl(mod.key, 't')}" alt="" loading="lazy" decoding="async" draggable="false">` : ''
    return `<span class="market-thumb">${icons.mods}${image}</span>`
  }

  function card(mod: MarketplaceMod): string {
    const facts = [
      mod.version ? `<span title="${strings.version}" data-no-i18n>${esc(mod.version)}</span>` : '',
      mod.downloads ? `<span title="${strings.downloads}">${icons.download}${count(mod.downloads)}</span>` : '',
      mod.fileSizeBytes ? `<span title="${strings.size}">${host.formatBytes(mod.fileSizeBytes)}</span>` : '',
      mod.updatedAt ? `<span title="${strings.updated}">${esc(day(mod.updatedAt))}</span>` : '',
    ].filter(Boolean)
    const tags = [sourceName(mod.key), ...mod.categories.slice(0, 2), ...mod.tags.slice(0, 2)].filter(Boolean)
    return `
    <article class="market-card" data-card="${esc(mod.key)}">
      ${thumbnail(mod)}
      <div class="market-card-text">
        <h3><button type="button" class="market-title" data-market="open" data-key="${esc(mod.key)}" title="${esc(mod.title)}" data-no-i18n>${esc(mod.title)}</button></h3>
        ${mod.author ? `<p class="market-by" data-no-i18n>${esc(mod.author)}</p>` : ''}
        <p class="market-tags" data-no-i18n>${tags.map(name => `<span class="market-tag">${esc(name)}</span>`).join('')}</p>
        <div class="market-card-foot">
          <p class="market-facts">${facts.join('')}</p>
          <div class="market-do" data-do="${esc(mod.key)}">${cardAction(mod.key)}</div>
        </div>
      </div>
    </article>`
  }

  /** The button of a card, or how far its install is. */
  function cardAction(key: string): string {
    const job = jobs.get(key)
    if (job) return progressLine(job)
    const own = installed.get(key)
    if (own && updates.has(key)) return `<button type="button" class="btn sm primary" data-market="install" data-key="${esc(key)}">${strings.update}</button>`
    if (own) return `<button type="button" class="market-badge${own.enabled ? '' : ' is-off'}" data-market="open" data-key="${esc(key)}">${own.enabled ? icons.check : ''}<span>${own.enabled ? strings.installed : strings.off}</span></button>`
    return `<button type="button" class="btn sm" data-market="install" data-key="${esc(key)}" aria-label="${esc(fill(strings.installNamed, titleOf(key)))}">${strings.install}</button>`
  }

  /** With the speed where there is room for it: in the panel. */
  function progressLine(job: Progress, speed = false): string {
    const { text, part } = progressOf(job, speed)
    return `<span class="market-going"><span class="market-stage">${text}</span><span class="market-track${part === undefined ? ' is-open' : ''}"><i style="width:${part === undefined ? 100 : part}%"></i></span></span>`
  }

  function progressOf(job: Progress, withSpeed: boolean): { text: string; part?: number } {
    if (job.stage === 'downloading') {
      const part = job.totalBytes ? Math.min(100, Math.floor((job.downloadedBytes / job.totalBytes) * 100)) : undefined
      const speed = withSpeed && job.speedBps ? `<span data-no-i18n>(${host.formatBytes(job.speedBps)}/s)</span>` : ''
      return { text: `<span>${strings.downloading}</span> <span data-no-i18n>${part === undefined ? host.formatBytes(job.downloadedBytes) : `${part}%`}</span> ${speed}`, part }
    }
    const names: Partial<Record<Stage, string>> = {
      waiting: strings.waiting,
      extracting: strings.extracting,
      installing: strings.installing,
    }
    return { text: `<span>${names[job.stage] ?? strings.resolving}</span>` }
  }

  // -------------------------------------------------------- drawing in place --

  const part = <T extends HTMLElement>(selector: string) => document.querySelector<T>(selector)

  function drawList(): void {
    const box = host.visible() ? part('.market-list') : null
    if (box) box.innerHTML = list()
  }

  /** The whole page, with the place in the search field kept. */
  function redraw(): void {
    if (!host.visible()) return
    const field = part<HTMLInputElement>('#market-search')
    const at = field && document.activeElement === field ? field.selectionStart : undefined
    host.redraw()
    // (While a word is composed there the page waits, and the field is still the same.)
    if (at === undefined || field?.isConnected) return
    const next = part<HTMLInputElement>('#market-search')
    next?.focus()
    if (at !== null) next?.setSelectionRange(at, at)
  }

  /** What one mod's install says, on its card and in its panel. */
  function drawMod(key: string): void {
    for (const box of document.querySelectorAll<HTMLElement>('[data-do]')) {
      if (box.dataset.do === key) box.innerHTML = cardAction(key)
    }
    if (modPanel(key)) drawActions()
  }

  // --------------------------------------------------------------- the panel --

  function frame(): HTMLElement {
    const there = document.getElementById('market-panel')
    if (there) return there
    const root = document.createElement('div')
    root.id = 'market-panel'
    root.innerHTML = `
      <div class="drawer-backdrop"></div>
      <aside class="market-drawer" role="dialog" aria-modal="true" aria-labelledby="market-panel-title" tabindex="-1"></aside>`
    root.querySelector('.drawer-backdrop')!.addEventListener('click', closePanel)
    root.addEventListener('submit', event => {
      event.preventDefault()
      void saveSource()
    })
    document.getElementById('app')!.append(root)
    return root
  }

  const drawer = () => frame().querySelector<HTMLElement>('.market-drawer')!

  function showPanel(next: ModPanel | SourcePanel, focus?: string): void {
    if (!panel) from = document.activeElement
    panel = next
    drawPanel(true)
    const root = frame()
    requestAnimationFrame(() => {
      root.querySelector('.drawer-backdrop')!.classList.add('open')
      drawer().classList.add('open')
      const target = focus ? drawer().querySelector<HTMLElement>(focus) : null
      ;(target ?? drawer()).focus({ preventScroll: true })
    })
  }

  function openMod(key: string): void {
    showPanel({ kind: 'mod', key, picture: 0, asking: false })
    void readDetail(key, false).catch(() => undefined)
  }

  function openSources(id?: string): void {
    const own = sources().find(own => own.id === id)
    showPanel(
      { kind: 'sources', id: own?.id, url: own?.url ?? '', name: own?.name ?? '', format: own?.format ?? '' },
      own || !sources().length ? '#market-url' : undefined,
    )
  }

  function closePanel(): void {
    if (!panel) return
    panel = undefined
    frame().querySelector('.drawer-backdrop')!.classList.remove('open')
    drawer().classList.remove('open')
    if (from instanceof HTMLElement && from.isConnected) from.focus({ preventScroll: true })
  }

  function drawPanel(fromTop = false): void {
    if (!panel) return
    const box = drawer()
    const scrolled = fromTop ? 0 : box.querySelector('.drawer-body')?.scrollTop ?? 0
    const held = box.contains(document.activeElement) ? (document.activeElement as HTMLElement).id : ''
    const [title, body] = panel.kind === 'mod' ? modBody(panel) : [strings.manageSources, sourcesBody(panel)]
    box.innerHTML = `
      <header class="drawer-head">
        <h2 class="drawer-head-title" id="market-panel-title" ${panel.kind === 'mod' ? 'data-no-i18n' : ''}>${esc(title)}</h2>
        <button type="button" class="btn sm icon-only ghost" data-market="close" title="${strings.close}" aria-label="${strings.close}">${icons.close}</button>
      </header>
      <div class="drawer-body">${body}</div>`
    box.querySelector('.drawer-body')!.scrollTop = scrolled
    if (held) document.getElementById(held)?.focus({ preventScroll: true })
  }

  // ------------------------------------------------------- the sources' panel --

  function sourcesBody(own: SourcePanel): string {
    const busy = own.busy || addingDefaults ? 'disabled' : ''
    const tested = own.tested && `
      <div class="market-tested" role="status">
        <strong>${icons.check}<span>${fill(own.tested.hasMore ? strings.foundMore : strings.found, own.tested.count)}</span></strong>
        <small><span>${FORMATS[own.tested.format]}</span> · <span data-no-i18n>${esc(own.tested.name)}</span></small>
        <ul data-no-i18n>${own.tested.sample.map(title => `<li>${esc(title)}</li>`).join('')}</ul>
      </div>`
    const save = own.id
      ? own.busy === 'save' ? strings.saving : strings.save
      : own.busy === 'save' ? strings.adding : strings.add
    return `
      <form class="market-form" novalidate>
        <h3 class="section-title">${own.id ? strings.editSource : strings.addSource}</h3>
        <label class="market-field"><span>${strings.url}</span>
          <input type="text" inputmode="url" class="input" id="market-url" data-market-field="url" value="${esc(own.url)}" placeholder="https://" autocomplete="off" spellcheck="false" ${busy}></label>
        <div class="market-fields">
          <label class="market-field"><span>${strings.name}</span>
            <input type="text" class="input" id="market-name" data-market-field="name" value="${esc(own.name)}" placeholder="${strings.namePlaceholder}" maxlength="60" autocomplete="off" spellcheck="false" ${busy}></label>
          <label class="market-field"><span>${strings.format}</span>
            <span class="select-wrap"><select class="select-native" id="market-format" data-market-field="format" ${busy}>
              <option value="">${strings.formatAuto}</option>
              ${(Object.keys(FORMATS) as Format[]).map(id => `<option value="${id}" ${own.format === id ? 'selected' : ''}>${FORMATS[id]}</option>`).join('')}
            </select><span class="select-chevron">${icons.chevron}</span></span></label>
        </div>
        ${own.failed ? note(`<span>${esc(own.failed)}</span>`) : ''}
        ${tested ?? ''}
        <div class="market-buttons">
          <button type="submit" class="btn primary" ${busy}>${save}</button>
          <button type="button" class="btn" data-market="test" ${busy}>${own.busy === 'test' ? strings.testing : strings.test}</button>
          ${!own.id ? `<button type="button" class="btn" data-market="add-defaults" ${busy}>${addingDefaults ? strings.addingDefaults : strings.addDefaults}</button>` : ''}
          ${own.id ? `<button type="button" class="btn ghost" data-market="sources">${strings.cancel}</button>` : ''}
        </div>
        <p class="setting-desc"><span>${strings.noSourcesFormats}</span> <span>${strings.robotsHint}</span></p>
      </form>
      <section>
        <h3 class="section-title">${strings.yourSources}</h3>
        <div class="market-sources">${sources().map(row => sourceRow(row, own.asking === row.id)).join('') || `<p class="setting-desc">${strings.noneYet}</p>`}</div>
      </section>
      <p class="market-trust">${icons.info}<span>${strings.sourceRules}</span></p>`
  }

  function sourceRow(own: Source, asking: boolean): string {
    const id = esc(own.id)
    const reading = syncing.has(own.id)
    const facts = reading
      ? `<span>${strings.syncing}</span>`
      : [
          `<span>${FORMATS[own.format]}</span>`,
          own.syncedAt ? `<span>${fill(strings.known, own.count.toLocaleString(getLanguage()))}</span>` : `<span>${strings.never}</span>`,
          own.syncedAt ? `<span>${esc(fill(strings.readAt, time(own.syncedAt)))}</span>` : '',
        ].filter(Boolean).join('')
    return `
      <article class="market-source">
        <div class="market-source-head">
          <span class="dot ${dotOf(own)}"></span>
          <div class="market-source-text"><strong data-no-i18n>${esc(own.name)}</strong><small data-no-i18n title="${esc(own.url)}">${esc(own.url)}</small></div>
          <label class="switch"><input type="checkbox" data-market-source="${id}" aria-label="${esc(fill(strings.enableNamed, own.name))}" ${own.enabled ? 'checked' : ''}><span class="switch-track"></span></label>
        </div>
        <p class="market-facts">${facts}</p>
        ${own.message && !reading ? `<p class="mods-problem">${esc(own.message)}</p>` : ''}
        <div class="market-buttons">
          <button type="button" class="btn sm" data-market="sync" data-value="${id}" ${reading ? 'disabled' : ''}>${icons.refresh}<span>${strings.sync}</span></button>
          <button type="button" class="btn sm" data-market="edit" data-value="${id}">${strings.edit}</button>
          <button type="button" class="btn sm danger" data-market="remove" data-value="${id}">${asking ? strings.removeSure : strings.remove}</button>
        </div>
      </article>`
  }

  const drawSources = () => {
    if (panel?.kind === 'sources') drawPanel()
  }

  async function testSource(): Promise<void> {
    if (panel?.kind !== 'sources' || panel.busy) return
    const own = panel
    Object.assign(own, { busy: 'test', failed: undefined, tested: undefined })
    drawSources()
    try {
      own.tested = await invoke<ProbeResult>('marketplace_probe_source', { url: own.url, name: own.name, format: own.format || null })
    } catch (error) {
      own.failed = String(error)
    }
    own.busy = undefined
    if (panel === own) drawSources()
  }

  async function addDefaultSources(): Promise<void> {
    if (addingDefaults || (panel?.kind === 'sources' && panel.busy)) return
    const hadSources = sources().length > 0
    addingDefaults = true
    if (panel?.kind === 'sources') panel.failed = undefined
    redraw()
    drawSources()
    try {
      const report = await invoke<DefaultSourcesReport>('marketplace_add_default_sources')
      addingDefaults = false
      if (report.added.length > 0) {
        host.notice(
          report.added.length === 1
            ? strings.defaultsAddedOne
            : fill(strings.defaultsAdded, report.added.length),
        )
        view = 'browse'
        page = 1
        await browse()
        if (panel?.kind === 'sources') {
          if (!hadSources) closePanel()
          else drawPanel(true)
        }
        for (const saved of report.added) {
          if (saved.hasMore) void sync(saved.id, true)
        }
      } else if (report.errors.length > 0) {
        const message = fill(strings.defaultsFailed, report.errors.join(' · '))
        if (panel?.kind === 'sources') panel.failed = message
        else host.notice(message, true)
      } else {
        host.notice(strings.defaultsAlready)
      }
    } catch (error) {
      addingDefaults = false
      const message = String(error)
      if (panel?.kind === 'sources') panel.failed = message
      else host.notice(message, true)
    }
    redraw()
    drawSources()
  }

  async function saveSource(): Promise<void> {
    if (panel?.kind !== 'sources' || panel.busy) return
    const own = panel
    Object.assign(own, { busy: 'save', failed: undefined })
    drawSources()
    const values = { url: own.url, name: own.name, format: own.format || null }
    try {
      const saved = own.id
        ? await invoke<Source>('marketplace_edit_source', { id: own.id, ...values })
        : await invoke<Source>('marketplace_add_source', values)
      if (!own.id) host.notice(fill(strings.added, saved.name))
      view = 'browse'
      page = 1
      await browse()
      if (panel === own) {
        panel = { kind: 'sources', url: '', name: '', format: '' }
        // (After the first source the mods are what one wants to see.)
        if (!own.id && sources().length === 1) closePanel()
        else drawPanel(true)
      }
      // (Only its first list was read so far.)
      if (saved.hasMore) void sync(saved.id, true)
    } catch (error) {
      own.busy = undefined
      own.failed = String(error)
      if (panel === own) drawSources()
    }
  }

  // -------------------------------------------------------- the panel of a mod --

  /** Fetches what a mod's page tells; the panel shows it if it is still open on that mod. */
  async function readDetail(key: string, refresh: boolean): Promise<ModDetail> {
    try {
      const detail = await invoke<ModDetail>('marketplace_mod_detail', { key, refresh })
      known.set(key, detail)
      const own = modPanel(key)
      if (own) {
        own.detail = detail
        own.failed = undefined
        drawPanel()
      }
      return detail
    } catch (error) {
      const own = modPanel(key)
      if (own && !own.detail) {
        own.failed = String(error)
        drawPanel()
      }
      throw error
    }
  }

  function modBody(own: ModPanel): [string, string] {
    const { key, detail } = own
    const have = installed.get(key)
    const mod = detail ?? known.get(key) ?? (have && cardOf(have))
    if (!mod) return ['', '']
    const facts = ([
      [strings.author, mod.author],
      [strings.version, mod.version],
      [strings.updated, mod.updatedAt && day(mod.updatedAt)],
      [strings.size, mod.fileSizeBytes && host.formatBytes(mod.fileSizeBytes)],
      [strings.downloads, mod.downloads && mod.downloads.toLocaleString(getLanguage())],
      [strings.rating, mod.rating !== null && `${Math.round(mod.rating * 10) / 10} / 10`],
      [strings.license, mod.license],
      [strings.requires, detail?.requirements.join(', ')],
      [strings.source, sourceName(key)],
    ] as [string, unknown][]).filter(([, value]) => !!value)
    // (Without its source an installed mod is only what is written down here.)
    const missing = own.failed && !(have && !sourceOf(key)) ? esc(own.failed) : own.failed ? '' : strings.loadingMod
    return [mod.title, `
        <div class="market-gallery">${gallery(mod, own.picture)}</div>
        <div class="market-actions">${actions(own)}</div>
        <dl class="market-meta">${facts.map(([name, value]) => `<div><dt>${name}</dt><dd data-no-i18n>${esc(value)}</dd></div>`).join('')}</dl>
        ${detail ? about(detail) : missing && `<div class="empty-state">${missing}</div>`}
        ${have ? `<section><h3 class="section-title">${strings.installedFiles}</h3><ul class="market-paths" data-no-i18n>${have.files.map(file => `<li>${esc(file)}</li>`).join('')}</ul></section>` : ''}
        ${mod.pageUrl ? `<p class="market-credit"><button type="button" class="link-btn" data-market="page" data-key="${esc(key)}" title="${esc(mod.pageUrl)}">${strings.openPage}</button></p>` : ''}`]
  }

  function about(detail: ModDetail): string {
    const history = detail.history.map(({ version, date, notesHtml }) =>
      `<h4>${esc([version, date && day(date)].filter(Boolean).join(' · '))}</h4>${notesHtml}`).join('')
    return `
      ${detail.descriptionHtml ? `<section><h3 class="section-title">${strings.description}</h3><div class="market-text" data-no-i18n>${detail.descriptionHtml}</div></section>` : ''}
      ${history ? `<section><h3 class="section-title">${strings.history}</h3><div class="market-text" data-no-i18n>${history}</div></section>` : ''}`
  }

  function gallery(mod: MarketplaceMod, picture: number): string {
    if (mod.adult || !mod.pictures) return thumbnail(mod)
    const at = Math.min(picture, mod.pictures - 1)
    const image = (number: number, lazy = false) =>
      `<img src="${pictureUrl(mod.key, number)}" alt="" ${lazy ? 'loading="lazy" ' : ''}decoding="async" draggable="false">`
    const strip = mod.pictures < 2 ? '' : `
      <div class="market-shots">${Array.from({ length: mod.pictures }, (_, index) => `<button type="button" data-market="picture" data-value="${index}" aria-pressed="${index === at}" aria-label="${fill(strings.picture, index + 1)}">${image(index, true)}</button>`).join('')}</div>`
    return `<span class="market-thumb is-large">${icons.mods}${image(at)}</span>${strip}`
  }

  function drawActions(): void {
    const own = modPanel()
    const box = part('#market-panel .market-actions')
    if (own && box) box.innerHTML = actions(own)
  }

  const latestOf = (detail: ModDetail) => detail.files.filter(file => file.latest)

  function fileRow(file: ModFile, chosen: string | undefined, several: boolean): string {
    const name = [file.version, file.variant].filter(Boolean).join(' · ') || file.name || strings.files
    const facts = [file.name, file.date && day(file.date), file.sizeBytes && host.formatBytes(file.sizeBytes)]
    const line = `
      <span class="market-file-text"><strong data-no-i18n>${esc(name)}</strong><small data-no-i18n>${esc(facts.filter(Boolean).join(' · '))}</small></span>
      ${file.sha256
        ? `<small class="market-ok" title="SHA-256 ${esc(file.sha256)}">${icons.check}<span>${strings.verified}</span></small>`
        : `<small>${strings.unverified}</small>`}`
    if (!several) return `<div class="market-file">${line}</div>`
    return `<label class="market-file"><input type="radio" name="market-file" value="${esc(file.id)}" ${file.id === chosen ? 'checked' : ''}>${line}</label>`
  }

  /** What an install asked, said or could not do. */
  function answerNotes(key: string): string {
    const button = (market: string, label: string, look = 'ghost') =>
      `<button type="button" class="btn sm ${look}" data-market="${market}" data-key="${esc(key)}">${label}</button>`
    let html = ''
    const failure = failures.get(key)
    if (failure) {
      html += note(
        `<strong>${strings.failed}</strong> <span>${esc(failure.text)}</span>`,
        (failure.attempt ? button('retry', strings.retry, 'primary') : '') + button('dismiss', strings.dismiss),
      )
    }
    const report = answers.get(key)?.report
    if (report?.candidate) {
      html += note(
        `<strong>${esc(fill(strings.candidate, report.candidate.name))}</strong><br><small data-no-i18n>SHA-256 ${esc(report.candidate.sha256)}</small>`,
        button('take', strings.candidateYes, 'primary') + button('dismiss', strings.cancel),
      )
    } else if (report?.conflicts.length) {
      const rows = report.conflicts.map(({ path, owner }) =>
        `<li data-no-i18n>${esc(owner ? fill(t(strings.conflictOwner), path, owner) : path)}</li>`)
      html += note(
        `<strong>${strings.conflictTitle}</strong><ul class="mods-notes">${rows.join('')}</ul><span>${report.modManager ? strings.libraryConflictText : strings.conflictText}</span>`,
        button('replace', strings.replace, 'primary') + button('dismiss', strings.cancel),
      )
    } else if (report?.notes.length) {
      html += note(
        `<strong>${strings.notesTitle}</strong><ul class="mods-notes">${report.notes.map(line => `<li>${esc(line)}</li>`).join('')}</ul>`,
        button('dismiss', strings.dismiss),
      )
    }
    return html
  }

  /** Everything that can be done with the mod of the panel. */
  function actions(own: ModPanel): string {
    const { key, detail } = own
    const have = installed.get(key)
    const update = updates.get(key)
    const job = jobs.get(key)
    let html = answerNotes(key)

    if (job) {
      const waiting = job.stage === 'waiting'
      return `${html}<div class="market-job">
        ${progressLine(job, true)}
        ${waiting ? `<p class="setting-desc">${strings.waitingHint}</p>` : ''}
        <div class="market-buttons">
          ${waiting ? `<button type="button" class="btn sm" data-market="page" data-key="${esc(key)}">${strings.openPageAgain}</button>
          <button type="button" class="btn sm" data-market="choose" data-key="${esc(key)}">${icons.folder}<span>${strings.chooseFile}</span></button>` : ''}
          <button type="button" class="btn sm ghost" data-market="cancel" data-key="${esc(key)}">${strings.cancel}</button>
        </div>
      </div>`
    }

    if (have?.managed) {
      const button = update ? `<button type="button" class="btn sm primary" data-market="install" data-key="${esc(key)}">${esc(fill(strings.updateTo, update.version ?? ''))}</button>` : ''
      const rollback = have.rollbackPackageId
        ? `<button type="button" class="btn sm" data-market="rollback" data-key="${esc(key)}" ${rollingBack.has(key) ? 'disabled' : ''}>${strings.rollBack}</button>` : ''
      return html + `<div class="market-own"><span>${esc(have.version ?? '')} · Mod Manager</span><div class="market-buttons">${button}${rollback}</div></div>`
    }
    if (have) {
      html += `
      <div class="market-own">
        <label class="market-enabled"><span class="switch"><input type="checkbox" data-market-toggle="${esc(key)}" ${have.enabled ? 'checked' : ''}><span class="switch-track"></span></span><span>${strings.enabled}</span></label>
        <span class="market-facts" data-no-i18n>${esc([have.version, have.variant].filter(Boolean).join(' · '))}</span>
        <div class="market-buttons">
          ${update ? `<button type="button" class="btn sm primary" data-market="install" data-key="${esc(key)}">${update.version ? esc(fill(strings.updateTo, update.version)) : strings.update}</button>` : ''}
          <button type="button" class="btn sm" data-market="folder" data-key="${esc(key)}">${icons.folder}<span>${strings.openFolder}</span></button>
          <button type="button" class="btn sm danger" data-market="uninstall" data-key="${esc(key)}">${own.asking ? strings.uninstallSure : strings.uninstall}</button>
        </div>
      </div>`
    }
    if (!detail) return html
    const files = latestOf(detail)
    if (!files.length) return html + note(`<span>${strings.noFiles}</span>`)
    const chosen = detail.files.find(file => file.id === own.file) ?? (files.length === 1 ? files[0] : undefined)
    const older = detail.files.filter(file => !file.latest)
    const several = detail.files.length > 1
    const hint = !chosen ? ''
      : chosen.delivery.kind === 'page' ? fill(strings.pageHint, sourceName(key))
        : chosen.sha256 ? strings.directHint : strings.directUnverified
    const body = `
      <div class="market-files" role="${several ? 'radiogroup' : 'group'}" aria-label="${strings.files}">
        ${files.map(file => fileRow(file, chosen?.id, several)).join('')}
        ${older.length ? `<details ${older.includes(chosen!) ? 'open' : ''}><summary>${strings.older}</summary>${older.map(file => fileRow(file, chosen?.id, several)).join('')}</details>` : ''}
      </div>
      ${hint ? `<p class="setting-desc">${esc(hint)}</p>` : ''}
      <div class="market-buttons"><button type="button" class="btn ${have ? 'sm' : 'primary'}" data-market="install-file" data-key="${esc(key)}" ${chosen ? '' : 'disabled'}>${icons.download}<span>${strings.install}</span></button></div>`
    // (An installed mod has its Update button; its other files are one unfolding away.)
    if (have) return `${html}<details class="market-more" ${own.file ? 'open' : ''}><summary>${strings.files}</summary>${body}</details>`
    return `${html}${body}<p class="market-trust">${icons.info}<span>${strings.trust}</span></p>`
  }

  // ----------------------------------------------------------------- reading --

  /** Looks through what is kept. Draws only what has changed. */
  async function browse(): Promise<void> {
    const mine = ++request
    const first = sort === 'installed' ? [...installed.keys()] : sort === 'updates' ? [...updates.keys()] : []
    let next: BrowseResult
    try {
      next = await invoke<BrowseResult>('marketplace_browse', {
        query: {
          query: query.trim(),
          source: source ?? null,
          category: category || null,
          tag: tag || null,
          sort: sort === 'installed' || sort === 'updates' ? 'first' : sort,
          first,
          page,
        },
      })
    } catch (error) {
      if (mine !== request) return
      failed = String(error)
      redraw()
      return
    }
    if (mine !== request) return
    const same = !failed && JSON.stringify(next) === JSON.stringify(result)
    failed = undefined
    result = next
    for (const mod of next.mods) known.set(mod.key, mod)
    if (source && !next.sources.some(own => own.id === source && own.enabled)) {
      source = undefined
      await browse()
      return
    }
    if (!same) redraw()
    drawSources()
  }

  async function sync(id: string, more = false): Promise<void> {
    if (syncing.has(id)) return
    syncing.add(id)
    redraw()
    drawSources()
    try {
      let own = await invoke<Source>('marketplace_sync_source', { id, more })
      // What was read is shown at once, and the reading goes on to the last list.
      for (let round = 1; own.hasMore && own.status === 'ok' && round < MOST_ROUNDS; round++) {
        await browse()
        if (!sources().some(now => now.id === id && now.enabled && now.url === own.url)) break
        own = await invoke<Source>('marketplace_sync_source', { id, more: true })
      }
    } catch (error) {
      host.notice(error, true)
    }
    syncing.delete(id)
    await browse()
    // (Also when nothing is new: it is no longer being read.)
    redraw()
    drawSources()
  }

  const syncAll = (wanted: Source[], more = false) => Promise.all(wanted.map(own => sync(own.id, more)))

  function setInstalled(list: InstalledMod[]): void {
    installed = new Map(list.map(own => [own.key, own]))
    installedFailed = false
    updates = new Map([...updates].filter(([key]) => installed.has(key)))
    host.badge()
  }

  async function readInstalled(): Promise<void> {
    const mine = ++installedRequest
    try {
      const list = await invoke<InstalledMod[]>('marketplace_list_installed', { config: host.config() })
      if (mine !== installedRequest) return
      setInstalled(list)
    } catch {
      if (mine !== installedRequest) return
      setInstalled([])
      installedFailed = true
    }
  }

  async function checkUpdates(report: boolean): Promise<void> {
    if (!installed.size) return
    const check = await invoke<UpdateCheck>('marketplace_check_updates', { config: host.config() })
    updates = new Map(check.updates.filter(({ key }) => installed.has(key)).map(update => [update.key, update]))
    host.badge()
    if (report && check.failed.length) host.notice(fill(strings.failedChecks, check.failed.join(', ')), true)
  }

  // -------------------------------------------------------------- installing --

  /** Said where the player looks: in the mod's panel, or on the page. */
  function fail(key: string, error: unknown, attempt?: Attempt): void {
    if (modPanel(key)) failures.set(key, { text: String(error), attempt })
    else host.notice(error, true)
  }

  /** Installs a file of a mod, or without its id the one there is. Several are a question for the player. */
  async function install(key: string, attempt: Attempt = {}, overwrite = false): Promise<void> {
    if (jobs.has(key)) return
    if (installedFailed) {
      host.notice(strings.needsExe, true)
      return
    }
    answers.delete(key)
    failures.delete(key)
    stopped.delete(key)
    jobs.set(key, { modKey: key, stage: 'resolving', downloadedBytes: 0, totalBytes: null, speedBps: 0 })
    drawMod(key)
    let report: InstallReport | undefined
    try {
      const detail = modPanel(key)?.detail ?? await readDetail(key, false)
      if (stopped.has(key)) throw 'Cancelled'
      const latest = latestOf(detail)
      const file = attempt.fileId ? detail.files.find(own => own.id === attempt.fileId) : latest.length === 1 ? latest[0] : undefined
      if (!file && !attempt.fileId) {
        jobs.delete(key)
        drawMod(key)
        if (!modPanel(key)) openMod(key)
        return
      }
      // (The player has something to do for this one: the panel says what.)
      if (file?.delivery.kind === 'page' && !attempt.path && !modPanel(key)) openMod(key)
      report = await invoke<InstallReport>('marketplace_install', {
        config: host.config(), key, fileId: file?.id ?? attempt.fileId, path: attempt.path ?? null, overwrite,
      })
    } catch (error) {
      if (String(error) !== 'Cancelled') fail(key, error, attempt)
      else if (!modPanel(key)) host.notice(strings.cancelled)
    }
    jobs.delete(key)
    if (report) {
      if (report.candidate || report.conflicts.length || report.notes.length) answers.set(key, { ...attempt, report })
      if (report.installed) {
        updates.delete(key)
        host.notice(fill(strings.done, report.installed.title))
      } else if (!modPanel(key)) {
        openMod(key)
      }
    }
    await readInstalled()
    if (report?.installed) redraw()
    afterChange(key)
  }

  function afterChange(key: string): void {
    drawMod(key)
    if (modPanel(key)) drawPanel()
    if (view !== 'browse') drawList()
  }

  async function choose(key: string): Promise<void> {
    const own = modPanel(key)
    const path = await open({
      title: t(strings.chooseTitle),
      multiple: false,
      directory: false,
      filters: [{ name: t(strings.chooseFilter), extensions: ARCHIVES }],
    })
    if (typeof path !== 'string') return
    const fileId = own?.file ?? (own?.detail && latestOf(own.detail)[0]?.id)
    // The search for the download ends first; there is one install of a mod at a time.
    if (jobs.has(key)) {
      await invoke('marketplace_cancel_download', { key })
      while (jobs.has(key)) await new Promise(done => window.setTimeout(done, 50))
    }
    await install(key, { fileId, path })
  }

  /** Runs one command that changes the folder and gives the new list. */
  async function change(command: string, key: string, args: Record<string, unknown> = {}): Promise<boolean> {
    let done = true
    failures.delete(key)
    try {
      installedRequest++
      setInstalled(await invoke<InstalledMod[]>(command, { config: host.config(), key, ...args }))
    } catch (error) {
      fail(key, error)
      await readInstalled()
      done = false
    }
    afterChange(key)
    return done
  }

  void listen<Progress>('marketplace:download-progress', ({ payload }) => {
    // (The end is the command's own answer.)
    if (!jobs.has(payload.modKey) || ['done', 'error', 'cancelled'].includes(payload.stage)) return
    const before = jobs.get(payload.modKey)!
    jobs.set(payload.modKey, payload)
    if (payload.stage !== before.stage || payload.stage !== 'downloading') {
      drawMod(payload.modKey)
      return
    }
    const boxes = [...document.querySelectorAll<HTMLElement>('[data-do]')].filter(box => box.dataset.do === payload.modKey)
    const panelBox = modPanel(payload.modKey) ? drawer() : undefined
    if (panelBox) boxes.push(panelBox)
    for (const box of boxes) {
      const { text, part } = progressOf(payload, box === panelBox)
      const [stage, bar] = [box.querySelector('.market-stage'), box.querySelector<HTMLElement>('.market-track i')]
      if (stage) stage.innerHTML = text
      if (bar && part !== undefined) bar.style.width = `${part}%`
    }
  }).catch(error => console.warn('No progress of downloads', error))

  // A picture that does not come leaves the mark behind it. (Such an event does not bubble.)
  document.addEventListener('error', event => {
    const image = event.target
    if (image instanceof HTMLImageElement && image.closest('.market-thumb, .market-shots')) image.remove()
  }, true)

  document.addEventListener('keydown', event => {
    // (A list that is open over the panel takes the key first.)
    if (!panel || event.defaultPrevented) return
    if (event.key === 'Escape') {
      event.preventDefault()
      closePanel()
    } else if (event.key === 'Tab') {
      // The keyboard stays in the panel, which covers the page.
      const all = [...drawer().querySelectorAll<HTMLElement>('button:not(:disabled), input:not(:disabled), select:not(:disabled), summary')]
        .filter(element => element.offsetParent)
      const [first, last] = [all[0], all[all.length - 1]]
      const at = document.activeElement
      if (event.shiftKey ? at === first || at === drawer() : at === last) {
        event.preventDefault()
        ;(event.shiftKey ? last : first)?.focus()
      }
    }
  })

  let telling: Promise<unknown> = Promise.resolve()

  /** Says which language the launcher is in, one after the other and before anything is read. Whether the sources may be others now. */
  function tellLanguage(): Promise<boolean> {
    const told = telling.then(() => invoke<boolean>('marketplace_use_language', { language: getLanguage() }))
    telling = told.catch(() => undefined)
    // (What is wrong with the sources is said where they are read.)
    return told.catch(() => false)
  }

  async function readAll(): Promise<void> {
    // (The Mods page may have switched or removed some.)
    await Promise.all([browse(), readInstalled()])
    redraw()
    await syncAll(sources().filter(own => own.stale))
    await checkUpdates(false).catch(() => undefined)
    redraw()
  }

  /** Another choice of what is shown starts at its beginning. */
  function show(): Promise<void> {
    page = 1
    return browse()
  }

  return {
    render,
    updates: () => updates.size,
    opened() {
      void tellLanguage().then(readAll)
    },
    languageChanged() {
      void tellLanguage().then(async changed => {
        if (!changed) return
        closePanel()
        updates.clear()
        if (host.visible()) await readAll()
        else await browse()
        await checkUpdates(false)
        redraw()
      }).catch(() => undefined)
    },
    left: closePanel,
    reset() {
      updates.clear()
      answers.clear()
      void tellLanguage().then(readInstalled).then(async () => {
        await checkUpdates(false).catch(() => undefined)
        redraw()
      })
    },
    async start() {
      await tellLanguage()
      await readInstalled()
      await checkUpdates(false)
      redraw()
    },
    async click(button) {
      const { market, value = '', key = '' } = button.dataset
      switch (market) {
        case 'view':
          view = value as View
          redraw()
          break
        case 'source':
          source = value || undefined
          await show()
          redraw()
          break
        case 'clear':
          query = ''
          await show()
          redraw()
          part('#market-search')?.focus()
          break
        case 'refresh':
          await syncAll(sources().filter(own => own.enabled))
          await readInstalled()
          await checkUpdates(true)
          redraw()
          break
        case 'more':
          page++
          await browse()
          break
        case 'read-more':
          page++
          await syncAll(unread(), true)
          break
        case 'add':
        case 'sources':
          openSources()
          break
        case 'add-defaults':
          await addDefaultSources()
          break
        case 'edit':
          openSources(value)
          break
        case 'test':
          await testSource()
          break
        case 'sync':
          await sync(value)
          break
        case 'remove': {
          if (panel?.kind !== 'sources') break
          if (panel.asking !== value) {
            panel.asking = value
            drawSources()
            break
          }
          const name = sources().find(own => own.id === value)?.name ?? ''
          panel = { kind: 'sources', url: '', name: '', format: '' }
          await invoke('marketplace_remove_source', { id: value })
          host.notice(fill(strings.sourceGone, name))
          await show()
          break
        }
        case 'open':
          openMod(key)
          break
        case 'close':
          closePanel()
          break
        case 'picture': {
          const own = modPanel()
          const mod = own && (own.detail ?? known.get(own.key))
          if (!own || !mod) break
          own.picture = Number(value)
          const box = part('#market-panel .market-gallery')
          const at = box?.querySelector('.market-shots')?.scrollLeft ?? 0
          if (box) box.innerHTML = gallery(mod, own.picture)
          const strip = box?.querySelector('.market-shots')
          if (strip) strip.scrollLeft = at
          box?.querySelector<HTMLElement>('[aria-pressed="true"]')?.focus({ preventScroll: true })
          break
        }
        case 'install':
          await install(key, { fileId: updates.get(key)?.fileId })
          break
        case 'install-file': {
          const own = modPanel(key)
          await install(key, { fileId: own?.file ?? (own?.detail && latestOf(own.detail)[0]?.id) })
          break
        }
        case 'retry':
          await install(key, failures.get(key)?.attempt)
          break
        case 'take':
        case 'replace': {
          const answer = answers.get(key)
          if (!answer) break
          const path = answer.report.candidate?.path ?? answer.path
          await install(key, { fileId: answer.report.fileId, path }, market === 'replace')
          break
        }
        case 'dismiss':
          answers.delete(key)
          failures.delete(key)
          drawMod(key)
          break
        case 'cancel':
          if (!await invoke<boolean>('marketplace_cancel_download', { key })) stopped.add(key)
          break
        case 'choose':
          await choose(key)
          break
        case 'page':
          await invoke('marketplace_open_page', { key })
          break
        case 'rollback': {
          const id = installed.get(key)?.rollbackPackageId
          if (!id || !modPanel(key) || rollingBack.has(key) || jobs.has(key)) break
          rollingBack.add(key)
          drawActions()
          try {
            await invoke('manage_library', { config: host.config(), op: 'rollback', id, value: '', sources: [], overwrite: false })
            answers.delete(key)
            failures.delete(key)
            await readInstalled()
            await checkUpdates(false)
          } catch (error) {
            fail(key, error)
          } finally {
            rollingBack.delete(key)
            redraw()
            afterChange(key)
          }
          break
        }
        case 'folder':
          await invoke('marketplace_open_folder', { config: host.config(), key })
          break
        case 'uninstall': {
          const own = modPanel(key)
          if (own && !own.asking) {
            own.asking = true
            drawActions()
            part('#market-panel [data-market="uninstall"]')?.focus()
            break
          }
          const title = titleOf(key)
          if (own) own.asking = false
          answers.delete(key)
          if (await change('marketplace_uninstall', key)) host.notice(fill(strings.gone, title))
          break
        }
      }
    },
    change(input) {
      const { marketToggle, marketSource, marketField } = input.dataset
      if (input.id === 'market-sort') {
        sort = input.value as Sort
        void show()
      } else if (input.id === 'market-category') {
        category = input.value
        void show().then(redraw)
      } else if (input.id === 'market-tag') {
        tag = input.value
        void show().then(redraw)
      } else if (input.name === 'market-file') {
        const own = modPanel()
        if (own) own.file = input.value
        drawActions()
        part<HTMLInputElement>('#market-panel input[name="market-file"]:checked')?.focus()
      } else if (marketToggle) {
        void change('marketplace_toggle_mod', marketToggle, { enabled: (input as HTMLInputElement).checked })
      } else if (marketSource) {
        const enabled = (input as HTMLInputElement).checked
        void invoke('marketplace_enable_source', { id: marketSource, enabled })
          .catch(error => host.notice(error, true))
          .then(show)
          .then(() => enabled ? syncAll(sources().filter(own => own.id === marketSource && own.stale)) : undefined)
      } else if (marketField === 'format' && panel?.kind === 'sources') {
        panel.format = input.value as Format | ''
      } else {
        return !!marketField
      }
      return true
    },
    input(input) {
      const field = input.dataset.marketField
      if (field && panel?.kind === 'sources') {
        if (field === 'url') panel.url = input.value
        else if (field === 'name') panel.name = input.value
        return true
      }
      if (input.id !== 'market-search') return false
      query = input.value
      part('.market-search .search-clear')?.toggleAttribute('hidden', !query)
      window.clearTimeout(typing)
      if (view !== 'browse') drawList()
      else typing = window.setTimeout(() => void show(), TYPING_PAUSE)
      return true
    },
  }
}
