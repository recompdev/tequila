// The Trophies page: all 54, how far the player is, and the sound of an unlock.
// The Rust side is src-tauri/src/trophies.rs; the names are those the game's own
// notice has, in the languages there are (names.json, from native/locales).

import { invoke } from '@tauri-apps/api/core'
import trophyArt from '../assets/trophy.png'
import goldArt from '../assets/trophy-gold.png'
import trophySound from '../assets/trophy.wav?url'
import { getLanguage, t } from '../i18n'
import catalog from './names.json'
import strings from './strings.json'

interface Trophy {
  id: number
  percent: number
  unlockedAt: number | null
}

interface Trophies {
  recorded: boolean
  trophies: Trophy[]
}

export interface TrophiesHost {
  config(): unknown
  /** The game writes them down. */
  recording(): boolean
  visible(): boolean
  redraw(): void
  notice(text?: unknown, error?: boolean): void
  esc(value: unknown): string
  /** The row of one of the launcher's options. */
  row(key: string): string
  /** The notice as the player wants it. */
  look(): { trophySize: string; trophyPlace: string; trophyVolume: string }
  places: [string, string][]
  icons: Record<'info' | 'chevron', string>
}

export interface TrophiesPage {
  summary(): string
  refresh(): Promise<void>
  render(): string
  opened(): void
  reset(): void
  /** False when the action is not one of this page's. */
  action(name: string): Promise<boolean>
  click(button: HTMLElement): void
  /** One of the options shown here has another value now. */
  changed(key: string): void
}

type Filter = 'all' | 'unlocked' | 'locked'

/** The game does not say how these are come by. */
const SECRET = [46, 47, 48, 49]
/** How loud the game plays it (`LARP_ACHIEVEMENT_VOLUME`; as in src-tauri/src/config.rs). */
const VOLUMES: Record<string, number> = { off: 0, low: 0.25, normal: 0.5, high: 0.85 }

const names = catalog.names as unknown as Record<string, [string, string][]>
const worth = catalog.worth
const total = worth.reduce((sum, points) => sum + points, 0)

const fill = (text: string, ...values: (string | number)[]): string =>
  text.replace(/\{(\d)\}/g, (key, index) => String(values[Number(index)] ?? key))

function nameOf(id: number): [string, string] {
  const language = getLanguage()
  const list = names[language] ?? (language === 'pt-PT' ? names['pt-BR'] : names.en)
  return list[id - 1]
}

export function createTrophiesPage(host: TrophiesHost): TrophiesPage {
  const { esc, icons } = host
  let state: Trophies | undefined
  let failed: string | undefined
  let filter: Filter = 'all'
  let request = 0
  /** The part to customize the notice is unfolded. */
  let unfolded = false
  let sound: HTMLAudioElement | undefined

  const volume = () => VOLUMES[host.look().trophyVolume] ?? VOLUMES.normal
  const redraw = () => {
    if (host.visible()) host.redraw()
  }

  function card(id: number, trophy: Trophy | undefined): string {
    const percent = trophy?.percent ?? 0
    const got = percent >= 100
    const hidden = SECRET.includes(id) && !got
    const [name, about] = hidden ? [t(strings.secret), t(strings.secretText)] : nameOf(id)
    const points = worth[id - 1]
    let foot = ''
    if (got) {
      const day = trophy?.unlockedAt && new Date(trophy.unlockedAt * 1000)
        .toLocaleDateString(getLanguage(), { day: 'numeric', month: 'long', year: 'numeric' })
      foot = `<p class="trophy-when">${esc(day ? fill(t(strings.on), day) : t(strings.before))}</p>`
    } else if (percent > 0) {
      foot = `<div class="trophy-far"><i style="width:${percent}%"></i></div><span class="trophy-percent">${percent} %</span>`
    }
    return `
      <article class="trophy ${got ? 'is-got' : 'is-locked'}${points >= 50 ? ' is-worth-most' : ''}${got && points >= 50 ? ' is-gold' : ''}" data-no-i18n>
        <span class="trophy-art"><img src="${points >= 50 ? goldArt : trophyArt}" alt="" draggable="false"></span>
        <div class="trophy-text">
          <h3>${esc(name)}</h3>
          <p>${esc(about)}</p>
          ${foot ? `<div class="trophy-foot">${foot}</div>` : ''}
        </div>
        <span class="trophy-points">${points}<small>G</small></span>
      </article>`
  }

  /** A screen with the notice on it, as large as in the game, that takes the click for another place. */
  function look(): string {
    const { trophySize, trophyPlace } = host.look()
    const spots = host.places.map(([place, label]) =>
      `<button type="button" class="trophies-spot" data-place="${place}" data-seg-kind="option" data-seg-key="trophyPlace" data-seg-value="${place}" aria-pressed="${place === trophyPlace}" aria-label="${label}" title="${label}"></button>`)
    return `
        <div class="trophies-fold${unfolded ? ' is-open' : ''}" id="trophies-look"${unfolded ? '' : ' inert'}><div class="trophies-look">
          <div class="trophies-screen" data-size="${esc(trophySize)}" role="group" aria-label="${strings.place}">
            ${spots.join('')}
            <span class="trophies-mini" data-place="${esc(trophyPlace)}"><img src="${trophyArt}" alt="" draggable="false"><i></i></span>
          </div>
          <div class="trophies-looks">
            <p class="setting-desc">${strings.placeHint}</p>
            <div class="flat-rows">
              ${host.row('trophySize')}
              ${host.row('trophyVolume')}
            </div>
          </div>
        </div></div>`
  }

  /** The notice on the little screen comes as it does in the game. */
  function play(): void {
    const mini = document.querySelector<HTMLElement>('.trophies-mini')
    if (!mini) return
    mini.classList.remove('is-coming')
    void mini.offsetWidth
    mini.classList.add('is-coming')
  }

  function note(): [string, string] | undefined {
    if (failed) return [strings.unavailable, failed]
    if (!state || state.recorded) return undefined
    return host.recording() ? [strings.waitTitle, strings.waitText] : [strings.offTitle, strings.offText]
  }

  function render(): string {
    const of = new Map(state?.trophies.map(trophy => [trophy.id, trophy]))
    const percent = (id: number) => of.get(id)?.percent ?? 0
    const ids = worth.map((_, i) => i + 1)
    const got = ids.filter(id => percent(id) >= 100)
    const points = got.reduce((sum, id) => sum + worth[id - 1], 0)
    const shown = ids
      .filter(id => filter === 'all' || (filter === 'unlocked') === percent(id) >= 100)
      // What was unlocked last comes first, then what is nearest to it.
      .sort((a, b) => percent(b) - percent(a) || (of.get(b)?.unlockedAt ?? 0) - (of.get(a)?.unlockedAt ?? 0) || a - b)
    const said = note()
    const choice = (value: Filter, label: string, count: number) =>
      `<button type="button" class="seg-btn" data-trophy-filter="${value}" aria-pressed="${filter === value}"><span>${label}</span><span data-no-i18n>${count}</span></button>`

    return `
    <div class="trophies-page">
      <section class="card trophies-head">
        <span class="trophies-cup"><img src="${trophyArt}" alt="" draggable="false"></span>
        <div class="trophies-sum">
          <div class="trophies-figures" data-no-i18n>
            <strong>${got.length}<small>/ ${ids.length}</small></strong>
            <span class="trophies-points">${points}<small>/ ${total} G</small></span>
          </div>
          <div class="trophies-bar" role="progressbar" aria-valuemin="0" aria-valuemax="${ids.length}" aria-valuenow="${got.length}" aria-label="${esc(fill(t(strings.count), got.length, ids.length))}"><i style="width:${(points / total) * 100}%"></i></div>
        </div>
        <div class="trophies-sound">
          ${host.recording() ? `<button type="button" class="btn sm trophies-more" data-action="trophies-more" aria-expanded="${unfolded}" aria-controls="trophies-look"><span>${strings.customize}</span>${icons.chevron}</button>` : ''}
        </div>
        <div class="flat-rows trophies-switch">${host.row('trophies')}</div>
        ${host.recording() ? look() : ''}
      </section>
      ${said ? `<div class="callout" role="note"><div class="callout-body"><span class="callout-icon">${icons.info}</span><p class="callout-text"><strong>${esc(said[0])}</strong> <span>${esc(said[1])}</span></p></div></div>` : ''}
      <div class="trophies-filter"><div class="segmented" role="group" aria-label="${strings.filter}">
        ${choice('all', strings.all, ids.length)}${choice('unlocked', strings.unlocked, got.length)}${choice('locked', strings.locked, ids.length - got.length)}
      </div></div>
      <section class="trophies-grid" aria-label="${strings.title}">${shown.map(id => card(id, of.get(id))).join('')}</section>
      ${shown.length ? '' : `<div class="empty-state">${strings.none}</div>`}
    </div>`
  }

  async function refresh(): Promise<void> {
    const mine = ++request
    try {
      const next = await invoke<Trophies>('list_trophies', { config: host.config() })
      if (mine !== request) return
      state = next
      failed = undefined
    } catch (error) {
      if (mine !== request) return
      state = undefined
      failed = String(error)
    }
    redraw()
  }

  function listen(): void {
    sound?.pause()
    sound = undefined
    if (!volume()) return
    sound = new Audio(trophySound)
    sound.volume = volume()
    void sound.play().catch(error => host.notice(error, true))
  }

  return {
    render,
    summary(){return state ? state.trophies.filter(t=>t.percent>=100).length+" of "+worth.length+" unlocked" : "View progress"},
    refresh,
    opened() {
      void refresh()
    },
    reset() {
      state = undefined
      failed = undefined
      request++
      if (host.visible()) void refresh()
    },
    async action(name) {
      if (name !== 'trophies-more') return false
      // (Not painted anew: it unfolds.)
      unfolded = !unfolded
      document.querySelector('.trophies-more')?.setAttribute('aria-expanded', String(unfolded))
      const fold = document.querySelector<HTMLElement>('.trophies-fold')
      fold?.classList.toggle('is-open', unfolded)
      fold?.toggleAttribute('inert', !unfolded)
      return true
    },
    click(button) {
      filter = button.dataset.trophyFilter as Filter
      redraw()
    },
    changed(key) {
      const held = document.activeElement instanceof HTMLElement ? document.activeElement.dataset : undefined
      const again = held?.segKey && `[data-seg-key="${held.segKey}"][data-seg-value="${held.segValue}"]`
      redraw()
      if (again) document.querySelector<HTMLElement>(again)?.focus({ preventScroll: true })
      if (key === 'trophies') return
      play()
      if (key === 'trophyVolume') listen()
    },
  }
}
