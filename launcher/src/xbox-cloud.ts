// PC Setup, Xbox cloud saves: what the story's slots hold on Xbox and here, and copying them either way.
// The work and its checks are in src-tauri/src/xbox_cloud; here the player sees both sides and says what goes where.

import { invoke } from '@tauri-apps/api/core'
import { icons } from './controls'
import { getLanguage, t } from './i18n'

interface Side {
  title: string
  time: number
  percent: number | null
  hash: string
  problem: string | null
}

type State = 'same' | 'xboxNewer' | 'pcNewer' | 'both' | 'onlyXbox' | 'onlyPc' | 'unreadable'
type To = 'pc' | 'xbox'

interface Slot {
  slot: string
  state: State
  xbox: Side | null
  pc: Side | null
}

interface Overview {
  gamertag: string
  account: string
  slots: Slot[]
  /** What else the game keeps on Xbox. */
  others: string[]
  sent: number | null
}

interface Host {
  dataDir(): string
  esc(value: unknown): string
  /** The game or something else that must not be disturbed runs. */
  blocked(): boolean
  render(): void
  /** After this PC's saves changed. */
  changed(): void
}

const STATES: Record<State, [dot: string, text: string]> = {
  same: ['ok', 'Same on both'],
  xboxNewer: ['warn', 'Newer on Xbox'],
  pcNewer: ['warn', 'Newer on this PC'],
  both: ['danger', 'Different on both: choose which one stays'],
  onlyXbox: ['warn', 'Only on Xbox'],
  onlyPc: ['hollow', 'Only on this PC: save once in this slot on the Xbox to send it there'],
  unreadable: ['danger', 'Cannot be copied'],
}

const SUGGESTED: Partial<Record<State, To>> = { xboxNewer: 'pc', onlyXbox: 'pc', pcNewer: 'xbox' }

/** Escape is Cancel, and the focus is on no button, so that an Enter still held answers nothing. */
function ask(title: string, lines: string[], yes: string): Promise<boolean> {
  const dialog = document.createElement('dialog')
  dialog.className = 'ask-dialog'
  dialog.tabIndex = -1
  dialog.setAttribute('aria-labelledby', 'xbox-ask-title')
  dialog.innerHTML = `
    <h2 id="xbox-ask-title">${title}</h2>
    ${lines.map(line => `<p>${line}</p>`).join('')}
    <div class="ask-buttons">
      <button type="button" class="btn ghost" data-answer="cancel">Cancel</button>
      <button type="button" class="btn primary" data-answer="yes">${yes}</button>
    </div>`
  document.body.append(dialog)
  return new Promise(resolve => {
    dialog.addEventListener('click', event => {
      const button = (event.target as Element).closest<HTMLElement>('[data-answer]')
      if (button) dialog.close(button.dataset.answer)
    })
    dialog.addEventListener('keydown', event => event.stopPropagation())
    dialog.addEventListener('close', () => {
      dialog.remove()
      resolve(dialog.returnValue === 'yes')
    })
    dialog.showModal()
    dialog.focus()
  })
}

export function createXboxCloud(host: Host) {
  const { esc } = host
  let found: Overview | null = null
  let choices: Record<string, To | ''> = {}
  let busy: '' | 'check' | 'copy' | 'undo' = ''
  let result = ''
  let failed = false

  const when = (seconds: number) => new Date(seconds * 1000).toLocaleString(getLanguage())
  const chosen = () => (found?.slots ?? []).filter(s => choices[s.slot])

  // Each part of a message is a text of its own, for the translation.
  const message = (text: string) => text.split(/(?<=[.:]) /).map(part => `<span>${esc(part)}</span>`).join(' ')

  function side(name: string, value: Side | null): string {
    if (!value) return ''
    if (value.problem) return `<p class="runtime-detail"><span>${name}</span>: <span>${esc(value.problem)}</span></p>`
    const percent = value.percent === null ? '' : ` · ${value.percent.toFixed(1)}%`
    return `<p class="runtime-detail"><span>${name}</span>: <span data-no-i18n>${esc(value.title)}${percent} · ${esc(when(value.time))}</span></p>`
  }

  /** When no row is from Xbox: what is listed are this PC's saves alone, and that has to be said. */
  function nothing(): string {
    if (!found || found.slots.some(s => s.xbox)) return ''
    const lines = [`Xbox has no GTA VI story saves for ${found.gamertag}.`]
    if (found.slots.length) lines.push('What is listed here is only on this PC.')
    lines.push('Check that you play with this account on the console. There, load your story while online, save once, close GTA VI and wait a minute. Then press Check Xbox again.')
    if (found.others.length) lines.push(`Other files of the game on Xbox: ${found.others.map(name => name.split(',')[0]).join(', ')}`)
    return `<p class="setting-desc xbox-cloud-note" role="status"><span class="dot warn"></span> ${lines.map(line => `<span>${esc(line)}</span>`).join(' ')}</p>`
  }

  function row(slot: Slot): string {
    const number = Number(slot.slot.slice(4))
    const name = number === 15 ? 'Autosave' : `Save ${number + 1}`
    const [dot, text] = STATES[slot.state]
    const both = slot.xbox && slot.pc
    const options: [To | '', string][] = [['', 'Leave as it is'], ['pc', 'Copy to this PC']]
    if (both) options.push(['xbox', 'Copy to Xbox'])
    const choice = !slot.xbox || slot.state === 'same' || slot.state === 'unreadable'
      ? ''
      : `<div class="select-wrap">
          <select class="select-native" data-xbox-slot="${esc(slot.slot)}" aria-label="${name}"${busy ? ' disabled' : ''}>
            ${options.map(([value, label]) => `<option value="${value}"${(choices[slot.slot] ?? '') === value ? ' selected' : ''}>${label}</option>`).join('')}
          </select>
          <span class="select-chevron">${icons.chevron}</span>
        </div>`
    return `
      <article class="runtime-row">
        <div class="runtime-info">
          <div class="runtime-title-line">
            <span class="dot ${dot}"></span>
            <h2 class="runtime-title">${name}</h2>
            <span class="runtime-tag">${text}</span>
          </div>
          ${side('Xbox', slot.xbox)}
          ${side('This PC', slot.pc)}
        </div>
        <div class="runtime-actions">${choice}</div>
      </article>`
  }

  function render(): string {
    if (!host.dataDir()) return ''
    const count = chosen().length
    const blocked = host.blocked()
    const list = busy === 'check'
      ? '<div class="empty-state">Reading your saves from Xbox. This can take a minute…</div>'
      : !found
        ? '<div class="empty-state">Sign in to the Xbox app on this PC with the account you play GTA VI on. On the console, save, close GTA VI and wait a moment. Then press Check Xbox.</div>'
        : found.slots.length
          ? found.slots.map(row).join('')
          : '<div class="empty-state">No story saves on Xbox or on this PC.</div>'
    return `
      <section class="runtimes-header-bar" id="xbox-cloud-section">
        <div class="runtimes-summary">
          <div class="runtimes-summary-top">
            <span class="card-title">Xbox cloud saves</span>
            <span class="readiness-pill">Experimental</span>
            ${found ? `<span class="readiness-pill" data-no-i18n>${esc(found.gamertag)}</span>` : ''}
          </div>
          <div class="runtimes-dir"><span class="runtimes-dir-text">Play the same story on your Xbox and on this PC. Whatever is replaced is backed up first.</span></div>
        </div>
        <div class="runtimes-top-actions">
          ${found?.sent && !busy ? `<button type="button" class="btn sm" data-action="xbox-undo"${blocked ? ' disabled' : ''}>${icons.refresh}<span>Undo last send</span></button>` : ''}
          <button type="button" class="btn sm" data-action="xbox-check"${busy ? ' disabled' : ''}>${icons.refresh}<span>${busy === 'check' ? 'Checking…' : 'Check Xbox'}</span></button>
          ${found ? `<button type="button" class="btn primary" data-action="xbox-copy"${!count || busy || blocked ? ' disabled' : ''}>${icons.check}<span>${busy === 'copy' || busy === 'undo' ? 'Copying…' : count ? `Synchronize (${count})` : 'Synchronize'}</span></button>` : ''}
        </div>
      </section>
      <section class="card" aria-label="Xbox cloud saves">
        ${result ? `<p class="setting-desc xbox-cloud-note" role="status"><span class="dot ${failed ? 'danger' : 'ok'}"></span> ${message(result)}</p>` : ''}
        ${blocked && found ? '<p class="setting-desc xbox-cloud-note">Close the game to synchronize.</p>' : ''}
        ${busy === 'check' ? '' : nothing()}
        ${list}
        <p class="setting-desc xbox-cloud-note"><span data-no-i18n>Based on Save Garage by NotHGM (https://github.com/NotHGM/save-garage)</span> · <span>This is a modified version of it, not the official one.</span></p>
      </section>`
  }

  async function check(): Promise<void> {
    busy = 'check'
    host.render()
    try {
      found = await invoke<Overview>('xbox_cloud_check', { dataDir: host.dataDir() })
      choices = Object.fromEntries(found.slots.map(s => [s.slot, SUGGESTED[s.state] ?? '']))
    } catch (error) {
      // What was shown before may not be so any more.
      found = null
      failed = true
      result = result ? `${result} ${String(error)}` : String(error)
    } finally {
      busy = ''
      host.render()
    }
  }

  async function run(kind: 'copy' | 'undo', command: string, args: Record<string, unknown>): Promise<void> {
    busy = kind
    result = ''
    host.render()
    try {
      result = await invoke<string>(command, { dataDir: host.dataDir(), account: found?.account, ...args })
      failed = false
    } catch (error) {
      result = String(error)
      failed = true
    }
    host.changed()
    await check()
  }

  async function copy(): Promise<void> {
    if (!found || busy) return
    const wanted = chosen()
    if (!wanted.length) return
    const sends = wanted.filter(s => choices[s.slot] === 'xbox').length
    if (sends && !(await ask('Replace saves on your Xbox?', [
      `Saves that will be replaced on Xbox: ${sends}.`,
      'Save and close GTA VI on the console first. If it runs there, Xbox closes it and you lose what you have not saved.',
      'Microsoft does not support replacing cloud saves this way. TEQUILA keeps a copy of what is on Xbox now, and Undo last send puts it back.',
    ], 'Replace on Xbox'))) return
    await run('copy', 'xbox_cloud_copy', {
      choices: wanted.map(s => ({ slot: s.slot, to: choices[s.slot], xbox: s.xbox!.hash, pc: s.pc?.hash ?? null })),
    })
  }

  async function undo(): Promise<void> {
    if (!found?.sent || busy) return
    if (!(await ask('Undo last send?', [
      esc(t('This puts back what Xbox had before {0}. If you have played on the console since then, that progress is replaced.', when(found.sent))),
      'Save and close GTA VI on the console first.',
    ], 'Put back on Xbox'))) return
    await run('undo', 'xbox_cloud_undo', {})
  }

  return {
    render,
    /** Another data folder: what was found belongs to the last one. */
    reset(): void {
      if (busy) return
      found = null
      result = ''
    },
    change(target: HTMLInputElement | HTMLSelectElement): boolean {
      const slot = target.dataset.xboxSlot
      if (slot === undefined) return false
      choices[slot] = target.value as To | ''
      host.render()
      return true
    },
    async action(name: string): Promise<boolean> {
      if (name === 'xbox-check') {
        if (!busy) {
          result = ''
          failed = false
          await check()
        }
      } else if (name === 'xbox-copy') await copy()
      else if (name === 'xbox-undo') await undo()
      else return false
      return true
    },
  }
}
