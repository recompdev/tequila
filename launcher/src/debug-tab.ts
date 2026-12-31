// Settings › Debug: the game's LARP_* and TEQUILA_* variables, without a command window.
//
// What is in the field is given to every start (`debug_vars.rs` reads it). The list below it is
// `debug-variables.json`, made from the source by `scripts/debug-variables.py`.

import { invoke } from '@tauri-apps/api/core'
import { icons, type LaunchOptions } from './controls'
import { t } from './i18n'

interface Variable {
  name: string
  in: 'native' | 'classic' | 'native+classic'
  about?: string
  /** A value the source names for it. */
  value?: string
}

interface Read {
  active: [string, string][]
  problems: { line: number; text: string; why: string }[]
}

interface Host {
  launch(): LaunchOptions
  save(label: string): void
}

const MOST = 60
const ENGINES = { native: 'Native', classic: 'Classic', 'native+classic': 'Native + Classic' }

export function createDebugTab(host: Host) {
  let list: Variable[] | undefined
  let query = ''
  let read: Read = { active: [], problems: [] }
  let request = 0
  let timer: number | undefined

  const el = <T extends HTMLElement>(id: string) => document.getElementById(id) as T | null
  const esc = (text: string) => text.replace(/[&<>"]/g, c => `&#${c.charCodeAt(0)};`)

  function render(): string {
    return `
      <div class="flat-rows">
        <div class="setting-row debug-row">
          <div class="setting-info">
            <div class="setting-label-row"><span class="setting-label">Debug Variables</span></div>
            <p class="setting-desc">For testing: paste here what a developer or a guide tells you to type into a command window, one variable to a line. They count for every start until you remove them. Leave this empty if nobody asked you for one.</p>
          </div>
          <div class="setting-control-cell">
            <button type="button" class="btn sm" data-action="debug-clear">${icons.close}<span>Clear all</span></button>
          </div>
          <textarea class="input debug-text" id="debug-vars" rows="6" spellcheck="false" autocomplete="off"
            placeholder="LARP_RR_WATER=0" aria-label="Debug Variables" aria-describedby="debug-status">${esc(host.launch().debugVars)}</textarea>
          <div class="debug-status" id="debug-status" role="status"></div>
        </div>
      </div>
      <div class="adv-search-row">
        <div class="search-wrap">
          <span class="search-icon">${icons.search}</span>
          <input type="text" class="input" id="debug-search" value="${esc(query)}" placeholder="Find a variable…"
            autocomplete="off" spellcheck="false" aria-label="Find a variable">
        </div>
      </div>
      <div class="flat-rows debug-list" id="debug-list" data-no-i18n></div>`
  }

  /** After the tab was drawn. */
  function drawn(): void {
    drawStatus()
    drawList()
    void check()
    if (!list) {
      void import('./debug-variables.json').then(file => {
        list = file.default as Variable[]
        drawList()
      })
    }
  }

  function drawStatus(): void {
    const status = el('debug-status')
    if (!status) return
    const { active, problems } = read
    status.innerHTML = [
      active.length ? `<p class="debug-on"><span>Active from the next start:</span> <code data-no-i18n>${active.map(([name, value]) => esc(`${name}=${value}`)).join(', ')}</code></p>` : '',
      ...problems.map(p => `<p class="debug-off"><code data-no-i18n>${esc(p.text)}</code> <span>${esc(p.why)}</span></p>`),
    ].join('')
    el('debug-vars')?.setAttribute('aria-invalid', String(problems.length > 0))
  }

  function drawList(): void {
    const box = el('debug-list')
    if (!box || !list) return
    const words = query.toLowerCase().replace(/=.*$/, '').trim().split(/\s+/).filter(Boolean)
    const found = list.filter(v => {
      const hay = `${v.name} ${v.about ?? ''} ${ENGINES[v.in]} ${t(ENGINES[v.in])}`.toLowerCase()
      return words.every(word => hay.includes(word))
    })
    // What has the words in its name goes first.
    const named = (v: Variable) => words.every(word => v.name.toLowerCase().includes(word))
    if (words.length) found.sort((a, b) => Number(named(b)) - Number(named(a)))
    const rows = found.slice(0, MOST).map(
      v => `
        <div class="debug-var">
          <div class="debug-var-info">
            <div class="debug-var-head">
              <code>${v.name}</code>
              <span class="debug-engine" data-engine="${v.in}">${esc(t(ENGINES[v.in]))}</span>
            </div>
            <p class="setting-desc">${esc(v.about ?? t('No description in the source.'))}</p>
          </div>
          <button type="button" class="btn sm" data-action="debug-add" data-debug-name="${v.name}" aria-label="${esc(t('Add {0}', v.name))}">${esc(t('Add'))}</button>
        </div>`,
    )
    const more = found.length - rows.length
    box.innerHTML = rows.join('') + (more > 0 ? `<p class="debug-more">${esc(t('{0} more: search to find them.', more))}</p>` : '') || `<div class="empty-state">${esc(t('No variable matches.'))}</div>`
  }

  async function check(): Promise<void> {
    const mine = ++request
    const answer = await invoke<Read>('read_debug_vars', { text: host.launch().debugVars }).catch(() => undefined)
    if (!answer || mine !== request) return
    read = answer
    drawStatus()
  }

  function change(text: string, wait: number): void {
    host.launch().debugVars = text
    window.clearTimeout(timer)
    timer = window.setTimeout(() => {
      host.save('Debug variables')
      void check()
    }, wait)
  }

  /** Whether the input was this tab's. */
  function input(target: HTMLElement): boolean {
    if (target.id === 'debug-vars') change((target as HTMLTextAreaElement).value, 350)
    else if (target.id === 'debug-search') {
      query = (target as HTMLInputElement).value
      drawList()
    } else return false
    return true
  }

  function put(text: string): void {
    const field = el<HTMLTextAreaElement>('debug-vars')
    if (field) field.value = text
    change(text, 0)
  }

  /** The variable goes on a line of its own, with the caret behind it for the value. */
  function add(name: string): void {
    const known = list?.find(v => v.name === name)
    const before = host.launch().debugVars.trimEnd()
    put(`${before}${before ? '\n' : ''}${name}=${known?.value ?? ''}`)
    const field = el<HTMLTextAreaElement>('debug-vars')
    field?.focus()
    field?.setSelectionRange(field.value.length, field.value.length)
    field?.scrollIntoView({ block: 'center' })
  }

  return { render, drawn, input, add, clear: () => put('') }
}
