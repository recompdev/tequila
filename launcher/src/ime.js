// Chinese, Japanese and Korean are typed in steps: the letters stand in the field until the player picks the word. A field that is drawn anew
// meanwhile loses them, and a search for the bare letters finds nothing. So the page hears of a field's text when the word is there, and what
// would draw the page waits as long.

/** @param {EventTarget} root */
export function watchIme(root) {
  let field = null
  let waiting = null
  const composing = () => !!field && field.isConnected !== false
  const idle = () => {
    const draw = waiting
    waiting = null
    draw?.()
  }
  root.addEventListener('compositionstart', event => { field = event.target }, true)
  root.addEventListener('input', event => {
    if (composing() && event.target === field) event.stopImmediatePropagation()
  }, true)
  root.addEventListener('compositionend', event => {
    if (event.target !== field) return
    const done = field
    field = null
    // (The last input event came before this one, and was held back.)
    done.dispatchEvent(new Event('input', { bubbles: true }))
    idle()
  }, true)
  return {
    composing,
    whenIdle(draw) {
      if (composing()) waiting = draw
      else draw()
    },
  }
}
