// The Release notes page: what each version brought, newest first.
// The notes come from src-tauri/src/release_notes.rs, first those built into the launcher and then, once for a
// while, with what GitHub has. They are texts from the internet: everything is made with createElement and textContent.

import { invoke } from '@tauri-apps/api/core'
import { icons } from './controls'
import { isGithubPage, noteForKey, noteTags, parseReleaseNotes, pickNote } from './release-notes.js'
import type { InlineRun, ReleaseFiles, ReleaseNote, ReleaseNoteBlock } from './release-notes.js'

interface ReleaseNotes {
  notes: ReleaseNote[]
  complete: boolean
}

export interface ReleaseNotesHost {
  /** The version whose notes were last seen, null when there is none yet. */
  seen(): string | null
  notice(text?: unknown, error?: boolean): void
  /** Asks the player, and then changes to that release. Ends without a change if it did not go. */
  switchTo(release: ReleaseFiles & Pick<ReleaseNote, 'version' | 'isCurrent' | 'isNewer' | 'candidate'>): Promise<void>
  /** False where another launcher installs the versions: then the page only tells of them. */
  switches(): boolean
  /** To the section in the settings where another version can be installed. */
  showVersions(): void
}

export interface ReleaseNotesPage {
  /** The page. It stays the same element, and what is drawn in it changes. */
  element(): HTMLElement
  /** The page is shown: with the notes of `version`, or of the installed one. */
  opened(version?: string): void
  /** Whether this launcher brought notes that were not seen yet. Asks nothing of the internet. */
  hasNew(): Promise<boolean>
}

/** An answer that is here sooner needs no word that it is waited for. */
const SOON_MS = 150

function make<K extends keyof HTMLElementTagNameMap>(tag: K, className = '', text = ''): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag)
  if (className) el.className = className
  if (text) el.textContent = text
  return el
}

export function createReleaseNotesPage(host: ReleaseNotesHost): ReleaseNotesPage {
  let notes: ReleaseNote[] = []
  let selected = ''
  /** Asked for before the list had it: an update that only GitHub knows of. */
  let wanted = ''
  let state: 'idle' | 'loading' | 'failed' = 'idle'
  /** As it was when the page was first opened: what was new then stays marked until the launcher ends. */
  let seenBefore: string | null | undefined

  const root = make('div', 'notes-page')
  const side = make('div', 'card notes-side')
  const list = make('div', 'notes-list')
  list.setAttribute('role', 'tablist')
  list.setAttribute('aria-orientation', 'vertical')
  list.setAttribute('aria-label', 'Versions')
  const status = make('div', 'notes-status')
  status.setAttribute('role', 'status')
  const sheet = make('article', 'card notes-sheet')
  sheet.id = 'notes-sheet'
  sheet.setAttribute('role', 'tabpanel')
  sheet.tabIndex = 0
  const others = make('button', 'btn sm ghost notes-others', 'Switch / Rollback version…')
  others.type = 'button'
  others.addEventListener('click', () => host.showVersions())
  side.append(list, status)
  if (host.switches()) side.append(others)
  root.append(side, sheet)

  function openLink(address: string): void {
    invoke('open_release_link', { address }).catch(error => host.notice(error, true))
  }

  function appendRuns(parent: HTMLElement, runs: readonly InlineRun[]): void {
    for (const run of runs) {
      if (run.type === 'text') {
        parent.append(run.text)
      } else if (run.type !== 'link') {
        parent.append(make(run.type, '', run.text))
      } else if (isGithubPage(run.url)) {
        const link = make('button', 'notes-link', run.text)
        link.type = 'button'
        link.title = run.url
        link.setAttribute('role', 'link')
        link.addEventListener('click', () => openLink(run.url))
        parent.append(link)
      } else {
        // Other places are named and not opened.
        parent.append(run.text === run.url ? run.url : `${run.text} (${run.url})`)
      }
    }
  }

  function renderBlock(block: ReleaseNoteBlock): HTMLElement {
    switch (block.type) {
      case 'heading': {
        const el = make(block.level === 3 ? 'h3' : 'h4')
        appendRuns(el, block.runs)
        return el
      }
      case 'paragraph': {
        const el = make('p')
        appendRuns(el, block.runs)
        return el
      }
      case 'list': {
        const el = make(block.ordered ? 'ol' : 'ul')
        for (const runs of block.items) {
          const item = make('li')
          appendRuns(item, runs)
          el.append(item)
        }
        return el
      }
      case 'code': {
        const el = make('pre')
        el.append(make('code', '', block.text))
        return el
      }
      case 'hr':
        return make('hr')
    }
  }

  function tagsOf(note: ReleaseNote): HTMLElement {
    const box = make('span', 'notes-tags')
    for (const tag of noteTags(note)) {
      box.append(' ', make('span', `notes-tag is-${tag.toLowerCase()}`, tag))
    }
    return box
  }

  function versionName(version: string): HTMLElement {
    const name = make('span', 'notes-version', `v${version}`)
    name.dataset.noI18n = ''
    return name
  }

  function drawList(): void {
    const hadFocus = list.contains(document.activeElement)
    list.replaceChildren(
      ...notes.map(note => {
        const item = make('button', 'notes-item')
        item.type = 'button'
        item.id = `notes-item-${note.version}`
        item.setAttribute('role', 'tab')
        item.setAttribute('aria-controls', sheet.id)
        item.append(versionName(note.version), ' ', make('span', 'notes-date', note.date), tagsOf(note))
        item.addEventListener('click', () => select(note.version))
        return item
      }),
    )
    markSelected()
    if (hadFocus) itemOf(selected)?.focus()
  }

  const itemOf = (version: string) => list.children[notes.findIndex(n => n.version === version)] as HTMLElement | undefined

  function markSelected(): void {
    for (const [i, item] of ([...list.children] as HTMLElement[]).entries()) {
      const own = notes[i].version === selected
      item.setAttribute('aria-selected', String(own))
      item.tabIndex = own ? 0 : -1
    }
  }

  function drawSheet(): void {
    const note = notes.find(n => n.version === selected)
    sheet.replaceChildren()
    if (!note) return
    sheet.setAttribute('aria-labelledby', `notes-item-${note.version}`)

    const head = make('header', 'notes-head')
    const name = make('h2')
    name.append(versionName(note.version))
    head.append(name, tagsOf(note), make('span', 'notes-date', note.date))
    const actions = make('div', 'notes-actions')
    if (isGithubPage(note.url)) {
      const open = make('button', 'btn sm ghost', 'Open on GitHub')
      open.type = 'button'
      open.title = note.url
      open.addEventListener('click', () => openLink(note.url))
      actions.append(open)
    }
    const { files, version, isCurrent, isNewer, candidate } = note
    if (files && host.switches()) {
      const change = make('button', 'btn sm primary', isNewer ? 'Update to this version' : 'Go back to this version')
      change.type = 'button'
      change.addEventListener('click', async () => {
        change.disabled = true
        await host.switchTo({ ...files, version, isCurrent, isNewer, candidate })
        change.disabled = false
      })
      actions.append(change)
    }
    head.append(actions)
    sheet.append(head)
    if (note.isTooOld) sheet.append(make('p', 'notes-remark', 'This version is too old to change to from here.'))

    // (A candidate without a page may only not be known yet, and so may this build.)
    if (!note.url && !note.candidate && !note.isCurrent) {
      sheet.append(make('p', 'notes-remark', 'This version was not released on its own. Its changes are in the next one.'))
    }

    // The notes are written in English, whatever the launcher's language is.
    const body = make('div', 'notes-body')
    body.dataset.noI18n = ''
    body.lang = 'en'
    if (note.title) body.append(make('p', 'notes-title', note.title))
    const { blocks, truncated } = parseReleaseNotes(note.body)
    body.append(...blocks.map(renderBlock))
    sheet.append(body)
    if (!blocks.length) sheet.append(make('p', 'notes-remark', 'See this version on GitHub.'))
    if (truncated) sheet.append(make('p', 'notes-remark', 'These notes were shortened. The rest is on GitHub.'))
  }

  function drawStatus(): void {
    status.hidden = state === 'idle'
    status.replaceChildren()
    if (state === 'loading') {
      status.append(make('p', '', 'Looking for newer versions…'))
    } else if (state === 'failed') {
      const again = make('button', 'btn sm ghost')
      again.type = 'button'
      again.innerHTML = icons.refresh
      again.append(make('span', '', 'Try again'))
      again.addEventListener('click', () => void loadOnline(true))
      status.append(make('p', '', 'Newer versions could not be looked up. These are the notes this launcher has already.'), again)
    }
  }

  function select(version: string): void {
    wanted = ''
    if (selected === version) return
    selected = version
    markSelected()
    drawSheet()
    sheet.scrollTop = 0
    // From far down in the notes before to the top of these.
    if (sheet.getBoundingClientRect().top < side.getBoundingClientRect().top) sheet.scrollIntoView({ block: 'start' })
  }

  function show(found: ReleaseNote[]): void {
    const before = notes.find(n => n.version === selected)
    notes = found
    selected = pickNote(notes, wanted, selected)
    if (selected === wanted) wanted = ''
    drawList()
    const now = notes.find(n => n.version === selected)
    if (before?.version !== now?.version || before?.body !== now?.body || before?.url !== now?.url) drawSheet()
  }

  /** `again`: "Try again" was pressed. Else GitHub is only asked if it was not lately (notes_cache.rs). */
  async function loadOnline(again: boolean): Promise<void> {
    if (state === 'loading') return
    state = 'loading'
    const waiting = window.setTimeout(drawStatus, again ? 0 : SOON_MS)
    try {
      const found = await invoke<ReleaseNotes>('release_notes', { online: true, again, seen: seenBefore })
      show(found.notes)
      state = found.complete ? 'idle' : 'failed'
    } catch (error) {
      console.warn('Release notes', error)
      state = 'failed'
    }
    window.clearTimeout(waiting)
    drawStatus()
  }

  async function open(version: string): Promise<void> {
    if (seenBefore === undefined) seenBefore = host.seen()
    if (version) {
      wanted = version
      if (notes.length) show(notes)
      itemOf(selected)?.scrollIntoView({ block: 'nearest' })
    }
    if (!notes.length) {
      try {
        show((await invoke<ReleaseNotes>('release_notes', { online: false, again: false, seen: seenBefore })).notes)
      } catch (error) {
        host.notice(error, true)
      }
    }
    await loadOnline(false)
  }

  list.addEventListener('keydown', event => {
    const next = noteForKey(event.key, notes.findIndex(n => n.version === selected), notes.length)
    if (next < 0) return
    event.preventDefault()
    select(notes[next].version)
    itemOf(selected)?.focus()
  })

  drawStatus()
  return {
    element: () => root,
    opened: version => void open(version ?? ''),
    hasNew: async () =>
      (await invoke<ReleaseNotes>('release_notes', { online: false, again: false, seen: host.seen() })).notes.some(n => n.isNew),
  }
}
