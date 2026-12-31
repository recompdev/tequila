/**
 * Light and glass of the interface.
 *
 * The lamp: a soft light follows the pointer. Every lit surface gets the place of
 * the lamp in its own coordinates (`--lx`, `--ly`).
 *
 * The glass: one polished piece glides under the current tab, and one under the
 * chosen option of every segmented control. The page is often rebuilt from
 * scratch, so the last place of each piece is remembered: it glides from there
 * instead of appearing. Only transforms move, nothing is laid out again.
 *
 * Nothing runs while nothing moves, and nothing at all behind a game: with
 * `data-game-running="true"` on <html> the frame in flight is cancelled, the
 * pointer is no longer followed and the page is no longer watched. The style
 * sheet then marks the chosen options by itself, until the game has ended.
 */

/** Surfaces the lamp can light: the glass sheets (same list as in tequila-ui.css). */
const LIT = [
  '.quick-card', '.v-play-strip', '.card', '.shader-drawer', '.onboarding-card', '.console-surface', '.runtimes-header-bar', '.notice',
  '.update-banner', '.callout', '.kb-toolbar', '.settings-content > .flat-rows', '.settings-content > .adv-section',
  '.v-list', '.v-preview', '.v-note',
].join(', ')
/** How far the light reaches, in pixels (the gradients of tequila-ui.css). */
const REACH = 460
/** Milliseconds the light takes to cover most of the way to the pointer. */
const LAG = 85

interface Place {
  x: number
  w: number
}

const root = document.documentElement
const calm = window.matchMedia('(prefers-reduced-motion: reduce)')

let installed = false
let asleep = true

/* ------------------------------------------------------------------- lamp */

const lamp = { x: 0, y: 0, toX: 0, toY: 0, frame: 0, last: 0 }
/** Surfaces that show some light now; the others are not touched. */
const lit = new Set<HTMLElement>()

function follow(event: PointerEvent): void {
  lamp.toX = event.clientX
  lamp.toY = event.clientY
  burn()
}

/** The pointer left the window: the light goes back above the page. */
function away(): void {
  lamp.toX = window.innerWidth / 2
  lamp.toY = -REACH
  burn()
}

function burn(): void {
  if (asleep || lamp.frame) return
  lamp.last = performance.now()
  lamp.frame = window.requestAnimationFrame(glide)
}

function glide(now: number): void {
  lamp.frame = 0
  if (asleep) return
  const share = 1 - Math.exp(-Math.min(50, Math.max(4, now - lamp.last)) / LAG)
  lamp.last = now
  lamp.x += (lamp.toX - lamp.x) * share
  lamp.y += (lamp.toY - lamp.y) * share
  const there = Math.abs(lamp.toX - lamp.x) + Math.abs(lamp.toY - lamp.y) < 0.5
  if (there) {
    lamp.x = lamp.toX
    lamp.y = lamp.toY
  }
  shine()
  if (!there) lamp.frame = window.requestAnimationFrame(glide)
}

function shine(): void {
  // Measure everything first, then write: one layout at most.
  const surfaces = [...document.querySelectorAll<HTMLElement>(LIT)]
  const boxes = surfaces.map(surface => surface.getBoundingClientRect())
  surfaces.forEach((surface, i) => {
    const box = boxes[i]
    const dx = Math.max(box.left - lamp.x, 0, lamp.x - box.right)
    const dy = Math.max(box.top - lamp.y, 0, lamp.y - box.bottom)
    const near = box.width > 0 && Math.hypot(dx, dy) < REACH
    if (near) lit.add(surface)
    else if (!lit.delete(surface)) return
    surface.style.setProperty('--lx', near ? `${(lamp.x - box.left).toFixed(1)}px` : '')
    surface.style.setProperty('--ly', near ? `${(lamp.y - box.top).toFixed(1)}px` : '')
  })
  for (const surface of lit) if (!surface.isConnected) lit.delete(surface)
}

/* ------------------------------------------------------------------ glass */

const memory = new Map<string, Place>()
const sizes = new ResizeObserver(() => schedule(false))
let syncFrame = 0
let gliding = true

/** Name of a control that stays the same when the page is rebuilt. */
function nameOf(group: HTMLElement, index: number): string {
  const label = group.getAttribute('aria-label')?.trim()
  if (!label) return `group ${index}`
  const first = group.querySelector<HTMLElement>('.seg-btn')
  return `${label}|${first?.dataset.segKind ?? first?.dataset.uiScale ?? ''}|${first?.dataset.segKey ?? ''}`
}

function pieceIn(box: HTMLElement, name: string): HTMLElement {
  const found = box.querySelector<HTMLElement>(`:scope > .${name}`)
  if (found) return found
  const piece = document.createElement('span')
  piece.className = name
  piece.setAttribute('aria-hidden', 'true')
  box.prepend(piece)
  return piece
}

/** Where the target is inside its box; null when there is none, or not on screen. */
function placeOf(box: HTMLElement, target: HTMLElement | null): Place | null {
  if (!target) return null
  const outer = box.getBoundingClientRect()
  const inner = target.getBoundingClientRect()
  return outer.width && inner.width ? { x: inner.left - outer.left + box.scrollLeft, w: inner.width } : null
}

/** Where a piece is seen right now, in the middle of a glide or not. */
function seenAt(piece: HTMLElement): Place | null {
  const width = parseFloat(piece.style.width)
  if (!width || !piece.classList.contains('is-on')) return null
  const now = new DOMMatrixReadOnly(getComputedStyle(piece).transform)
  return { x: now.m41, w: width * now.m11 }
}

function put(piece: HTMLElement, from: Place | null, to: Place | null): void {
  piece.classList.remove('is-moving')
  piece.classList.toggle('is-on', !!to)
  if (!to) return
  piece.style.width = `${to.w}px`
  if (from && Math.abs(from.x - to.x) + Math.abs(from.w - to.w) > 1) {
    piece.style.transform = `translateX(${from.x}px) scaleX(${from.w / to.w})`
    void piece.offsetWidth
    piece.classList.add('is-moving')
  }
  piece.style.transform = `translateX(${to.x}px)`
}

/** Puts every piece of glass under its chosen option. */
export function syncLiquidGlass(): void {
  if (asleep) return
  const glide = gliding && !calm.matches
  gliding = true
  const boxes: [box: HTMLElement, piece: HTMLElement, target: HTMLElement | null, name: string][] = []
  const tabs = document.querySelector<HTMLElement>('.top-tabs')
  if (tabs) boxes.push([tabs, pieceIn(tabs, 'top-tab-glass'), tabs.querySelector('.top-tab[aria-selected="true"]'), 'tabs'])
  document.querySelectorAll<HTMLElement>('.teq-shell .segmented').forEach((group, index) => {
    boxes.push([group, pieceIn(group, 'seg-glass-thumb'), group.querySelector('.seg-btn[aria-pressed="true"]'), nameOf(group, index)])
    group.classList.add('has-glass-thumb')
  })
  // Measure everything first, then write.
  const moves = boxes.map(([box, piece, target, name]) => {
    const to = placeOf(box, target)
    return { piece, name, to, from: glide ? seenAt(piece) ?? memory.get(name) ?? null : null }
  })
  for (const { piece, name, to, from } of moves) {
    const before = memory.get(name)
    const same = before && to && Math.abs(before.x - to.x) + Math.abs(before.w - to.w) < 0.1
    if (same && piece.classList.contains('is-on')) continue
    put(piece, from, to)
    if (to) memory.set(name, to)
  }
  for (const [box, , target] of boxes) {
    sizes.observe(box)
    if (target) sizes.observe(target)
  }
  // Surfaces that were just rebuilt get their light back.
  if (lit.size) shine()
}

function schedule(glide: boolean): void {
  if (asleep) return
  gliding &&= glide
  syncFrame ||= window.requestAnimationFrame(() => {
    syncFrame = 0
    syncLiquidGlass()
  })
}

const resized = (): void => schedule(false)

/** Lines added to the log and other texts do not move any glass. */
const GLASS = `.segmented, .top-tabs, ${LIT}`
const page = new MutationObserver(records => {
  const matters = records.some(record => record.type === 'attributes'
    || [...record.addedNodes].some(node => node instanceof Element && (node.matches(GLASS) || node.querySelector(GLASS))))
  if (matters) schedule(true)
})

/* --------------------------------------------------------------- on / off */

function wake(): void {
  if (!asleep) return
  asleep = false
  page.observe(document.body, {
    childList: true,
    subtree: true,
    attributes: true,
    attributeFilter: ['aria-pressed', 'aria-selected', 'data-tab', 'data-dense'],
  })
  window.addEventListener('resize', resized, { passive: true })
  if (!calm.matches) {
    window.addEventListener('pointermove', follow, { passive: true })
    root.addEventListener('pointerleave', away)
  }
  schedule(false)
}

function sleep(): void {
  if (asleep) return
  asleep = true
  window.cancelAnimationFrame(lamp.frame)
  window.cancelAnimationFrame(syncFrame)
  lamp.frame = 0
  syncFrame = 0
  page.disconnect()
  sizes.disconnect()
  window.removeEventListener('resize', resized)
  window.removeEventListener('pointermove', follow)
  root.removeEventListener('pointerleave', away)
}

function matchGame(): void {
  if (root.dataset.gameRunning === 'true') sleep()
  else wake()
}

export function initLiquidGlass(): void {
  if (installed) return schedule(true)
  installed = true
  lamp.x = lamp.toX = window.innerWidth / 2
  lamp.y = lamp.toY = -REACH
  new MutationObserver(matchGame).observe(root, { attributes: true, attributeFilter: ['data-game-running'] })
  calm.addEventListener('change', () => {
    sleep()
    matchGame()
  })
  void document.fonts?.ready.then(() => schedule(false))
  matchGame()
}
