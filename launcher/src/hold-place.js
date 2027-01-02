// The page is often drawn anew after a click. What was clicked then stays under the pointer and keeps the keyboard:
// it is found again by what names it, and the page is scrolled by as much as it moved.

/** What finds an element again after its page was drawn anew, or '' when nothing names it. */
export function nameOf(element, escape) {
  if (element.id) return `#${escape(element.id)}`
  const data = Object.entries(element.dataset ?? {})
  if (data.length) {
    return element.localName + data.map(([key, value]) =>
      `[data-${key.replace(/[A-Z]/g, c => `-${c.toLowerCase()}`)}="${escape(value)}"]`).join('')
  }
  const fold = element.localName === 'summary' && element.parentElement?.dataset?.fold
  return fold ? `details[data-fold="${escape(fold)}"] > summary` : ''
}

/** How far to scroll so that what was at `before` is there again, and how much room that needs below the page. */
export function scrollFor({ before, after, scroll, most }) {
  const wanted = Math.max(0, scroll + after - before)
  return { scroll: wanted, room: Math.max(0, Math.ceil(wanted - most)) }
}
