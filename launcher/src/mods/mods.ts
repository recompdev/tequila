// The Mods page: a button for Tequila Mod Tool, which does the mod management,
// one row to install and switch VISE Runner, and a list of the other installed
// mods. The Rust side is src-tauri/src/mods.rs.

import { invoke } from '@tauri-apps/api/core'
import { getLanguage, t } from '../i18n'
import { communityNoticeHtml } from './community.js'
import { otherModsHtml } from './installed.js'
import strings from './strings.json'

interface Package {
  id: string, title: string, version: string, enabled: boolean, manual: boolean, files: Record<string,string>
}
interface Release { id: string, name: string, url: string, version: string, sha256: string }
interface Library {
  hosts: string[], packages: Package[], active: string, safe: boolean, crashed: boolean, releases: Release[],
  missing: Record<string,string[]>, error: string, warnings: Record<string,string[]>, ignored: string[],
  off_inside: string[], deleted: Record<string,string[]>, modified?: Record<string,string[]>,
  gone: string[], broken: string[]
}
/** `mods_overview`: only VISE Runner's package is checked and has its files. */
export interface ModsOverview {
  library?: Library
  allOff: boolean
  envOff: boolean
  gameFolder: string | null
}

interface ChangeReport {
  installed: string[]
  conflicts: string[]
  notes: string[]
}

/** `mod_tool_status`, named as the Rust side sends it. */
interface ToolStatus { found: boolean, path: string, bisect_active: boolean, safe_mode: boolean, pending: boolean }

/** What main.ts lends to this page. */
export interface ModsHost {
  config(): unknown
  /** The Mods page is the one on screen. */
  active?(): boolean
  changed?(value: string): void
  visible(): boolean
  /** Draws the current page again. */
  redraw(): void
  notice(text?: unknown, error?: boolean): void
  esc(value: unknown): string
  formatBytes(bytes: number): string
  icons: Record<'info' | 'chevronUp' | 'chevron' | 'upload' | 'folder' | 'refresh', string>
}

export interface ModsPage {
  summary(): string
  render(): string
  refresh(): Promise<void>
  /** The page was opened: drop old questions and read the state again. */
  opened(): void
  /** Another tequila.exe was chosen. */
  reset(): void
  /** Each returns false when the event is not one of this page's. */
  action(name: string): Promise<boolean>
  click(button: HTMLElement): Promise<boolean>
  change(input: HTMLInputElement | HTMLSelectElement): boolean
}

const VISE = 'vise'
const TOOL_MISSING = 'tequila-modtool.exe was not found. Put it in the tools folder beside the launcher.'

export function createModsPage(host: ModsHost): ModsPage {
  const { esc, icons } = host

  let list: ModsOverview | undefined
  let tool: ToolStatus | undefined
  let failed: string | undefined
  let busy = false
  let request = 0
  /** The player was asked to agree to the VISE Runner download. */
  let confirming = false
  let working = ''
  let notes: string[] = []

  function summary(): string {
    if (tool?.bisect_active) return 'Bisect running'
    if (tool?.pending) return 'Recovery needed'
    const lib = list?.library
    if (!lib) return ''
    if (lib.error) return 'Library error'
    if (lib.crashed) return 'Last launch failed \u00b7 Recovery'
    if (lib.safe) return 'Safe mode \u00b7 Mods off'
    if (list?.allOff || list?.envOff || lib.active === 'Vanilla') return 'Mods off'
    return (lib.active || 'Current setup') + ' \u00b7 ' + lib.packages.filter(p => p.enabled).length + ' enabled'
  }

  const redraw = () => {
    host.changed?.(summary())
    if (host.visible()) host.redraw()
  }
  /** Nothing may change now. */
  const blocked = () => busy || !!host.active?.() || !!list?.gameFolder || !!tool?.bisect_active
  const locked = () => blocked() || !list
  const selected = () => list?.library?.packages.find(p => p.id === VISE)

  const button = (action: string, label: string, off: boolean, style = 'ghost') =>
    `<button type="button" class="btn sm ${style}" data-action="${action}" ${off ? 'disabled' : ''}>${label}</button>`

  /** `body` and `actions` are HTML. */
  const callout = (body: string, actions = '') => `
    <div class="callout" role="note">
      <div class="callout-body">
        <span class="callout-icon">${icons.info}</span>
        <div class="callout-text">${body}</div>
      </div>
      ${actions ? `<div class="callout-actions">${actions}</div>` : ''}
    </div>`
  const note = (text: string, actions = '') => callout(`<span>${esc(text)}</span>`, actions)

  function notices(): string {
    const lib = list?.library
    // Play leaves Safe mode and Vanilla aside while a bisect decides what loads.
    const bisect = !!tool?.bisect_active
    const safe = !bisect && !!(lib?.safe || tool?.safe_mode)
    const vanilla = !bisect && lib?.active === 'Vanilla'
    const off = blocked()
    let html = ''
    const recovery = () => button('mods-recover', 'Recover', off)
      + (tool?.pending ? button('mods-discard', 'Discard recovery', off) : '')
    if (lib?.error) html += note(lib.error, recovery())
    else if (tool?.pending) html += note('An earlier mod change did not finish. Recover it or discard recovery to keep your files.', recovery())
    if (bisect) html += note('A bisect is running in Tequila Mod Tool. Finish or stop it before changing mods here.')
    if (tool && !tool.found) html += note(TOOL_MISSING)
    if (failed) html += note(failed)
    if (host.active?.()) html += note('Close the game before changing files.')
    if (list?.gameFolder) html += callout(`<strong>${strings.readOnlyTitle}</strong> <span>${strings.readOnlyText}</span>`)
    if (list?.envOff) html += callout(`<strong>${strings.envOffTitle}</strong> <span>${strings.envOffText}</span>`)
    if (list?.allOff) html += note('Mod loading is off. Your selection is saved.', button('mods-all-on', 'Enable mods', off))
    if (safe) html += note('Safe mode is on. Mods will not load when you play.', button('mods-safe-off', 'Leave safe mode', off))
    else if (vanilla) html += note('Mod loading is off. Your selection is saved.', button('mods-custom', 'Use Custom', off))
    if (lib?.crashed) html += note('Last launch exited with an error. Review the log or try Safe mode.')
    if (busy) html += note(working || 'Applying changes\u2026')
    if (notes.length) {
      html += callout(
        `<strong>${strings.notesTitle}</strong><ul class="mods-notes">${notes.map(line => `<li>${esc(line)}</li>`).join('')}</ul>`,
        button('mods-notes-dismiss', strings.dismiss, false),
      )
    }
    return html
  }

  /** What is switched on does not load at the next start. */
  const isPaused = (lib: Library) =>
    !!list?.allOff || !!list?.envOff || (!tool?.bisect_active && (lib.safe || lib.active === 'Vanilla'))

  function viseRow(): string {
    const lib = list?.library
    if (!lib) {
      return `<div class="empty-state">${esc(failed ?? (list ? 'VISE Runner is not available for this installation.' : strings.reading))}</div>`
    }
    const p = selected()
    const release = lib.releases.find(r => r.id === VISE)
    // A loader the library did not install has an unknown version, so it may be old.
    const external = !p && lib.hosts.includes(VISE)
    const update = !!p && !!release && p.version !== release.version
    const lock = locked()
    const paused = isPaused(lib)
    const lost = (lib.deleted[VISE] ?? []).map(f => f.split('/').pop())
    const changed = (lib.modified?.[VISE] ?? []).map(f => f.split('/').pop())
    const missing = p ? lib.missing[VISE] ?? [] : []

    const state = external ? 'On disk'
      : !p ? 'Not installed'
      : !p.enabled ? 'Disabled'
      : paused ? 'Paused'
      : lost.length ? strings.filesDeleted
      : changed.length ? strings.filesModified
      : missing.length ? 'Missing files'
      : lib.off_inside.includes(VISE) ? strings.internallyDisabled
      : 'Enabled'
    const dot = state === 'Enabled' ? 'ok' : !p?.enabled || paused ? 'hollow' : 'warn'
    const why = lost.length ? t(strings.filesDeletedDetail, [...new Set(lost)].join(', '))
      : changed.length ? t(strings.filesModifiedDetail, [...new Set(changed)].join(', '))
      : missing.length ? t('Needs {0}', missing.join(', '))
      : p && !p.enabled && lib.broken.includes(VISE) ? t(strings.filesDeletedOff)
      : ''
    const warnings = (lib.warnings[VISE] ?? []).filter(w => !lib.ignored.includes(w))
    const version = p ? (p.manual ? t('Manual') : p.version) : external ? '' : release?.version ?? ''

    const tools = (p && lost.length ? button('mods-vise-repair', strings.repair, lock) : '')
      + (p && changed.length ? button('mods-vise-sync', strings.acceptChanges, lock) : '')
      + (release && (!p || update) ? button('mods-vise-install', p ? 'Update' : 'Install', lock || confirming, 'primary') : '')
      + (p ? `<label class="switch"><input type="checkbox" data-vtoggle="${VISE}" aria-label="Enable VISE Runner" ${p.enabled ? 'checked' : ''} ${lock ? 'disabled' : ''}><span class="switch-track"></span></label>` : '')

    return `
    <article class="runtime-row">
      <div class="runtime-info">
        <div class="runtime-title-line">
          <span class="dot ${dot}"></span>
          <h2 class="runtime-title" data-no-i18n>VISE Runner</h2>
          ${version ? `<span class="runtime-folder-tag">${esc(version)}</span>` : ''}
          <span class="readiness-pill"><span>${esc(state)}</span></span>
        </div>
        <p class="runtime-detail">Runs VISE mods and Luau scripts. While it is on, some of Tequila\u2019s CPU optimizations are off.</p>
        ${why ? `<p class="mods-problem">${esc(why)}</p>` : ''}
        ${warnings.map(w => `<p class="mods-problem">${esc(w)}</p>`).join('')}
      </div>
      <div class="runtime-actions">${tools}</div>
    </article>`
  }

  function confirmNote(): string {
    const release = list?.library?.releases.find(r => r.id === VISE)
    if (!confirming || !release) return ''
    return note(
      `Install ${release.name} ${release.version} from ${new URL(release.url).hostname}? The archive is checked against SHA-256. Plugins run with the game.`,
      button('mods-vise-cancel', strings.cancel, false) + button('mods-vise-confirm', 'Install', locked(), 'primary'),
    )
  }

  function render(): string {
    return `
    <div class="runtimes-stack mods-page" aria-busy="${busy}">
      <div class="mods-actions">
        <button type="button" class="btn primary" data-action="mods-tool-open" title="${esc(tool?.found ? tool.path : TOOL_MISSING)}" ${tool?.found ? '' : 'disabled'}>Open Mod Tool</button>
        <button type="button" class="btn" data-action="mods-folder" ${list ? '' : 'disabled'}>${icons.folder}<span>${strings.openFolder}</span></button>
        <button type="button" class="btn" data-action="mods-refresh" ${busy ? 'disabled' : ''}>${icons.refresh}<span>${strings.refresh}</span></button>
      </div>
      ${notices()}
      <section class="card" aria-label="VISE Runner">${viseRow()}</section>
      ${confirmNote()}
      ${list?.library ? otherModsHtml(list.library.packages, VISE, isPaused(list.library), esc) : ''}
      <p class="mods-trust">Install trusted mods only. Native plugins run with the game and can access your PC.</p>
      ${communityNoticeHtml(getLanguage())}
    </div>`
  }

  /** `onlyChanged` skips the redraw when nothing differs. */
  async function refresh(onlyChanged = false): Promise<void> {
    const before = onlyChanged ? JSON.stringify([list, tool, failed]) : ''
    const mine = ++request
    const config = host.config()
    const [status, mods] = await Promise.allSettled([
      invoke<ToolStatus>('mod_tool_status', { config }),
      invoke<ModsOverview>('mods_overview', { config }),
    ])
    if (mine !== request) return
    tool = status.status === 'fulfilled' ? status.value : undefined
    list = mods.status === 'fulfilled' ? mods.value : undefined
    failed = mods.status === 'rejected' ? String(mods.reason) : undefined
    if (onlyChanged && before === JSON.stringify([list, tool, failed])) return
    redraw()
  }

  /** Runs one command that changes the folder. Undefined after a failure. */
  async function run<T>(command: string, args: Record<string, unknown>): Promise<T | undefined> {
    if (busy) {
      host.notice(strings.busy, true)
      return undefined
    }
    busy = true
    redraw()
    let result: T | undefined
    try {
      result = await invoke<T>(command, { config: host.config(), ...args })
    } catch (error) {
      host.notice(error, true)
    }
    busy = false
    working = ''
    // The tool status changes with a recovery, so both are read again.
    await refresh()
    return result
  }

  /** Runs one `manage_library` operation. */
  async function manage(op: string, id = '', value = ''): Promise<void> {
    confirming = false
    notes = []
    working = op === 'install' ? 'Downloading and checking the release\u2026' : 'Applying changes\u2026'
    const result = await run<ChangeReport>('manage_library', { op, id, value, sources: [], overwrite: false })
    if (!result) return
    notes = result.notes
    redraw()
  }

  /** The mod tool may have switched the package already, and `toggle` only flips. */
  async function setVise(enabled: boolean): Promise<void> {
    if (busy) {
      host.notice(strings.busy, true)
      redraw()
      return
    }
    busy = true
    await refresh()
    busy = false
    const current = selected()
    if (!locked() && current && current.enabled !== enabled) await manage('toggle', VISE)
    else redraw()
  }

  /** Takes mods whose files were all deleted by hand out of the list. Reading the
   *  list changes nothing, so this is a change of its own. */
  async function tidy(): Promise<void> {
    if (!locked() && list?.library?.gone.length) await manage('tidy')
  }

  // The mod tool switches mods and runs bisects, so look again on return.
  window.addEventListener('focus', () => {
    if (host.visible() && !busy) void refresh(true)
  })

  return {
    summary,
    render,
    refresh: () => refresh(),
    opened() {
      confirming = false
      notes = []
      void refresh().then(tidy)
    },
    reset() {
      confirming = false
      notes = []
      list = undefined
      tool = undefined
      failed = undefined
      request++
      if (host.visible()) void refresh()
    },
    async action(name) {
      switch (name) {
        case 'mods-tool-open':
          try {
            await invoke('open_mod_tool', { config: host.config() })
          } catch (error) {
            host.notice(error, true)
          }
          return true
        case 'mods-folder':
          try {
            await invoke('open_mods_folder', { config: host.config() })
          } catch (error) {
            host.notice(error, true)
          }
          return true
        case 'mods-refresh':
          await refresh()
          await tidy()
          return true
        case 'mods-vise-install':
          confirming = true
          redraw()
          document.querySelector<HTMLElement>('[data-action="mods-vise-cancel"]')?.focus()
          return true
        case 'mods-vise-cancel':
          confirming = false
          redraw()
          return true
        case 'mods-vise-confirm':
          if (confirming) await manage('install', VISE)
          return true
        case 'mods-vise-repair':
          await manage('repair', VISE)
          return true
        case 'mods-vise-sync':
          await manage('sync', VISE)
          return true
        case 'mods-recover':
          await manage('recover')
          return true
        case 'mods-discard':
          await manage('discard_journal')
          return true
        case 'mods-safe-off':
          await manage('safe_off')
          return true
        case 'mods-custom':
          await manage('preset', 'Custom')
          return true
        case 'mods-all-on':
          await run('set_mods_off', { off: false })
          return true
        case 'mods-notes-dismiss':
          notes = []
          redraw()
          return true
        default:
          return false
      }
    },
    async click() {
      return false
    },
    change(input) {
      if (input.dataset.vtoggle !== VISE) return false
      void setVise((input as HTMLInputElement).checked)
      return true
    },
  }
}
