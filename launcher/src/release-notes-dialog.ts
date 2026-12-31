import { parseReleaseNotes, safeReleaseUrl } from './release-notes.js'
import type { InlineRun, ReleaseNoteBlock } from './release-notes.js'
import type { UpdateInfo } from './types'

let activeDialog: HTMLDialogElement | null = null

function appendRuns(parent: HTMLElement, runs: readonly InlineRun[]): void {
  for (const run of runs) {
    if (run.type === 'text') {
      parent.append(document.createTextNode(run.text))
      continue
    }
    const tag = run.type === 'link' ? 'span' : run.type
    const el = document.createElement(tag)
    if (run.type === 'link') {
      el.className = 'release-notes-link'
      el.textContent = run.text === run.url ? run.url : `${run.text} (${run.url})`
    } else {
      el.textContent = run.text
    }
    parent.append(el)
  }
}

function renderBlock(block: ReleaseNoteBlock): HTMLElement {
  switch (block.type) {
    case 'heading': {
      const el = document.createElement(block.level === 3 ? 'h3' : 'h4')
      appendRuns(el, block.runs)
      return el
    }
    case 'paragraph': {
      const el = document.createElement('p')
      appendRuns(el, block.runs)
      return el
    }
    case 'list': {
      const list = document.createElement(block.ordered ? 'ol' : 'ul')
      for (const itemRuns of block.items) {
        const li = document.createElement('li')
        appendRuns(li, itemRuns)
        list.append(li)
      }
      return list
    }
    case 'code': {
      const pre = document.createElement('pre')
      const code = document.createElement('code')
      code.textContent = block.text
      pre.append(code)
      return pre
    }
    case 'hr':
      return document.createElement('hr')
  }
}

function canFocus(el: HTMLElement | null | undefined): el is HTMLElement {
  return Boolean(el && el.isConnected && el.getClientRects().length > 0 && !el.matches(':disabled'))
}

function restoreFocus(opener?: HTMLElement | null): void {
  const candidates = [
    opener,
    document.getElementById('rail-notes-btn'),
    document.getElementById('rail-update-btn'),
    document.querySelector<HTMLElement>('.top-tab[aria-selected="true"]'),
  ]
  for (const el of candidates) {
    if (canFocus(el)) {
      el.focus()
      return
    }
  }
}

/** Close the release notes dialog if open (for example when an update starts installing). */
export function closeReleaseNotes(): void {
  if (activeDialog?.open) activeDialog.close()
}

/** Show a read-only modal dialog for the release notes already fetched by check_update. */
export function openReleaseNotes(info: UpdateInfo, opener?: HTMLElement | null, onOpenRollback?: () => void): void {
  if (activeDialog?.isConnected && activeDialog.open) {
    activeDialog.focus()
    return
  }
  if (activeDialog) {
    activeDialog.remove()
    activeDialog = null
  }

  const versionLabel = info.latestVersion ? `v${info.latestVersion}` : info.releaseName || ''
  const releaseUrl = safeReleaseUrl(info.releaseUrl)
  const parsed = parseReleaseNotes(info.notes)

  const dialog = document.createElement('dialog')
  dialog.className = 'ask-dialog release-notes-dialog'
  dialog.tabIndex = -1
  dialog.setAttribute('aria-labelledby', 'release-notes-title')

  const head = document.createElement('div')
  head.className = 'release-notes-head'
  const title = document.createElement('h2')
  title.id = 'release-notes-title'
  title.textContent = 'Patch notes'
  head.append(title)
  if (versionLabel) {
    const badge = document.createElement('span')
    badge.className = 'release-notes-ver'
    badge.setAttribute('data-no-i18n', '')
    badge.textContent = versionLabel
    head.append(badge)
  }

  const body = document.createElement('div')
  body.className = 'release-notes-body'
  body.tabIndex = 0
  body.setAttribute('aria-label', 'Patch notes content')

  if (parsed.blocks.length === 0) {
    const empty = document.createElement('p')
    empty.className = 'release-notes-empty'
    empty.textContent = 'Release notes are not available for this build.'
    body.append(empty)
  } else {
    const content = document.createElement('div')
    content.setAttribute('data-no-i18n', '')
    for (const block of parsed.blocks) content.append(renderBlock(block))
    body.append(content)
  }

  if (parsed.truncated) {
    const note = document.createElement('p')
    note.className = 'release-notes-truncated'
    note.textContent = 'Release notes were shortened to keep the launcher responsive.'
    body.append(note)
  }

  const foot = document.createElement('div')
  foot.className = 'release-notes-foot'
  if (releaseUrl) {
    const urlEl = document.createElement('span')
    urlEl.className = 'release-notes-url'
    urlEl.setAttribute('data-no-i18n', '')
    urlEl.textContent = releaseUrl
    urlEl.title = releaseUrl
    foot.append(urlEl)
  }

  if (onOpenRollback) {
    const rollbackBtn = document.createElement('button')
    rollbackBtn.type = 'button'
    rollbackBtn.className = 'btn sm ghost'
    rollbackBtn.textContent = 'Switch / Rollback version…'
    rollbackBtn.addEventListener('click', () => {
      dialog.close()
      onOpenRollback()
    })
    foot.append(rollbackBtn)
  }

  const closeBtn = document.createElement('button')
  closeBtn.type = 'button'
  closeBtn.className = 'btn primary'
  closeBtn.textContent = 'Close'
  closeBtn.addEventListener('click', () => dialog.close())
  foot.append(closeBtn)

  dialog.append(head, body, foot)
  dialog.addEventListener('keydown', event => event.stopPropagation())
  dialog.addEventListener('close', () => {
    const wasActive = activeDialog === dialog
    if (wasActive) activeDialog = null
    dialog.remove()
    if (wasActive) restoreFocus(opener)
  })

  activeDialog = dialog
  document.body.append(dialog)
  try {
    dialog.showModal()
  } catch {
    if (activeDialog === dialog) activeDialog = null
    dialog.remove()
    return
  }
  closeBtn.focus()
}
