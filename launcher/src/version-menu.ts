import { invoke } from '@tauri-apps/api/core'
import { icons } from './controls'
import { t } from './i18n'
import type { ReleaseEntry, ReleaseList } from './types'
import { markedCandidate, rowForKey, versionRows } from './version-list.js'
import type { VersionRow } from './version-list.js'

/** Where the versions are the last known ones, in the menu and in the settings. */
export const STALE_VERSIONS = 'Newer versions could not be looked up. These are the versions this launcher knows.'

/** Goes into the header, beside the version. The menu is inside, so that Tab goes from the arrow to it and on. */
export const versionMenuHtml = `
  <div class="ver-menu" id="ver-menu">
    <button type="button" class="ver-menu-btn" id="ver-menu-btn" aria-haspopup="menu" aria-expanded="false" aria-controls="ver-menu-panel">
      ${icons.chevron}<span class="ver-menu-mark" id="ver-menu-mark" aria-hidden="true" data-no-i18n hidden>1</span>
    </button>
    <div class="ver-menu-panel" id="ver-menu-panel" hidden></div>
  </div>`

export interface VersionMenuHost {
  installed: () => string
  allowDevUpdates: () => boolean
  /** An update is being installed. */
  locked: () => boolean
  pick: (entry: ReleaseEntry) => void
  /** To the section in the settings that lists every release. */
  showAll: () => void
  /** A list has come. */
  listed: (list: ReleaseList) => void
}

export interface VersionMenu {
  /** Once, when the header is in the page. */
  mount: () => void
  draw: () => void
  /** Brings the list up to date in the background. Fails in silence. */
  look: () => Promise<void>
}

export function createVersionMenu(host: VersionMenuHost): VersionMenu {
  let releases: ReleaseEntry[] | null = null
  let stale = false
  let loading: Promise<void> | null = null
  let failed = false
  let open = false

  const byId = <T extends HTMLElement>(id: string) => document.getElementById(id) as T | null
  const button = () => byId<HTMLButtonElement>('ver-menu-btn')
  const panel = () => byId<HTMLDivElement>('ver-menu-panel')
  const items = () => [...(panel()?.querySelectorAll<HTMLElement>('[role="menuitem"]') ?? [])]

  /** `again`: "Try again" was pressed. Else GitHub is only asked if it was not lately. */
  function load(again = false): Promise<void> {
    loading ??= invoke<ReleaseList>('list_releases', { forMenu: true, again })
      .then(
        list => {
          releases = list.releases
          stale = !list.complete
          failed = false
          host.listed(list)
        },
        error => {
          console.warn('Versions', error)
          failed = true
        },
      )
      .finally(() => {
        loading = null
        draw()
      })
    return loading
  }

  function rowElement(row: VersionRow): HTMLButtonElement {
    const item = document.createElement('button')
    item.type = 'button'
    item.className = `ver-row is-${row.kind}`
    item.dataset.key = row.entry?.tag ?? row.kind
    item.setAttribute('role', 'menuitem')
    item.tabIndex = -1
    const part = (name: string, text: string) => {
      const span = document.createElement('span')
      span.className = name
      span.textContent = text
      // (Spaces between the parts, for a screen reader.)
      item.append(span, ' ')
    }
    part('ver-row-name', `v${row.version}`)
    if (row.candidate) part('ver-row-rc', t('Experimental'))
    part('ver-row-date', row.entry?.publishedAt.slice(0, 10) ?? '')
    part('ver-row-do', row.kind === 'installed' ? t('Installed') : row.kind === 'newer' ? t('Install') : t('Go back'))
    if (row.kind === 'installed') {
      item.setAttribute('aria-disabled', 'true')
      item.setAttribute('aria-current', 'true')
    } else {
      item.addEventListener('click', () => {
        close(true)
        if (row.entry) host.pick(row.entry)
      })
    }
    return item
  }

  function drawPanel(): void {
    const box = panel()
    if (!box) return
    box.hidden = !open
    if (!open) {
      box.replaceChildren()
      return
    }
    const hadFocus = box.contains(document.activeElement)
    const focused = (document.activeElement as HTMLElement | null)?.dataset.key
    const rows = versionRows(releases, host.installed())

    const menu = document.createElement('div')
    menu.className = 'ver-rows'
    menu.tabIndex = -1
    menu.setAttribute('role', 'menu')
    menu.setAttribute('aria-label', t('Versions'))
    menu.append(...rows.map(rowElement))

    const notes = document.createElement('div')
    notes.className = 'ver-notes'
    notes.id = 'ver-notes'
    menu.setAttribute('aria-describedby', notes.id)
    const note = (text: string, role?: string) => {
      const p = document.createElement('p')
      p.textContent = text
      if (role) p.setAttribute('role', role)
      notes.append(p)
    }
    const tryAgain = () => {
      const again = document.createElement('button')
      again.type = 'button'
      again.className = 'ver-row is-again'
      again.dataset.key = 'again'
      again.setAttribute('role', 'menuitem')
      again.tabIndex = -1
      again.textContent = t('Try again')
      again.addEventListener('click', () => {
        void load(true)
        drawPanel()
      })
      menu.append(again)
    }
    if (!releases && loading) {
      note(t('Loading…'), 'status')
    } else if (!releases && failed) {
      note(t('The other versions could not be loaded. Try again in a few minutes.'), 'alert')
      tryAgain()
    } else {
      const all = document.createElement('button')
      all.type = 'button'
      all.className = 'ver-row is-all'
      all.dataset.key = 'all'
      all.setAttribute('role', 'menuitem')
      all.tabIndex = -1
      all.textContent = t('All versions')
      all.addEventListener('click', () => {
        close(false)
        host.showAll()
      })
      menu.append(all)
      if (stale && loading) {
        note(t('Loading…'), 'status')
      } else if (stale) {
        note(t(STALE_VERSIONS), 'status')
        tryAgain()
      }
      if (rows.some(row => row.candidate)) note(t('Experimental: a test version (RC), not a finished release. It can have bugs or crash.'))
      note(t('Your saves, settings and mods stay. The shaders may have to be prepared again, which can take a long time.'))
    }
    // (A panel of its own language: t() has done it.)
    box.dataset.noI18n = ''
    box.replaceChildren(menu, notes)
    if (hadFocus) (items().find(item => item.dataset.key === focused) ?? items()[0] ?? menu).focus()
  }

  function draw(): void {
    const trigger = button()
    if (!trigger) return
    if (host.locked()) open = false
    trigger.disabled = host.locked()
    trigger.setAttribute('aria-expanded', String(open))
    const candidate = markedCandidate(releases, host.allowDevUpdates())
    const mark = byId('ver-menu-mark')
    if (mark) mark.hidden = !candidate
    const label = candidate
      ? t('Choose a version. The experimental version v{0} is new.', candidate.version)
      : t('Choose a version')
    trigger.setAttribute('aria-label', label)
    trigger.title = label
    drawPanel()
  }

  function show(): void {
    open = true
    void load()
    draw()
    items()[0]?.focus()
  }

  function close(giveFocusBack: boolean): void {
    if (!open) return
    open = false
    if (giveFocusBack) button()?.focus()
    draw()
  }

  function mount(): void {
    const root = byId('ver-menu')
    if (!root) return
    button()?.addEventListener('click', () => (open ? close(true) : show()))
    root.addEventListener('keydown', event => {
      if (!open) {
        if (event.key !== 'ArrowDown') return
        event.preventDefault()
        show()
        return
      }
      if (event.key === 'Escape') {
        event.preventDefault()
        event.stopPropagation()
        close(true)
        return
      }
      if (event.key === 'Tab') {
        // Back to the arrow first: the key then goes on from there.
        close(true)
        return
      }
      const list = items()
      const next = rowForKey(event.key, list.indexOf(document.activeElement as HTMLElement), list.length)
      if (next < 0) return
      event.preventDefault()
      list[next].focus()
    })
    document.addEventListener(
      'pointerdown',
      event => {
        if (open && !root.contains(event.target as Node)) close(false)
      },
      true,
    )
    draw()
  }

  return {
    mount,
    draw,
    look: () => load(),
  }
}
