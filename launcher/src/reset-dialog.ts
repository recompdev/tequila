/** Asks before every setting goes back to its default. Escape is Cancel. */
export function askBeforeReset(): Promise<boolean> {
  const dialog = document.createElement('dialog')
  dialog.className = 'ask-dialog'
  dialog.tabIndex = -1
  dialog.setAttribute('aria-labelledby', 'reset-all-title')
  dialog.setAttribute('aria-describedby', 'reset-all-what reset-all-undo')
  dialog.innerHTML = `
    <h2 id="reset-all-title">Reset all settings?</h2>
    <p id="reset-all-what">Graphics, upscaling, sound and advanced options go back to their defaults. Keybinds, folders and mods stay as they are.</p>
    <p id="reset-all-undo">Your current settings are saved first; Undo reset brings them back.</p>
    <div class="ask-buttons">
      <button type="button" class="btn ghost" data-answer="cancel">Cancel</button>
      <button type="button" class="btn primary" data-answer="reset">Reset all</button>
    </div>`
  document.body.append(dialog)
  return new Promise(resolve => {
    dialog.addEventListener('click', event => {
      const button = (event.target as Element).closest<HTMLElement>('[data-answer]')
      if (button) dialog.close(button.dataset.answer)
    })
    // The page behind has keys of its own; the dialog closes itself on Escape.
    dialog.addEventListener('keydown', event => event.stopPropagation())
    dialog.addEventListener('close', () => {
      dialog.remove()
      resolve(dialog.returnValue === 'reset')
    })
    dialog.showModal()
    // The focus is in the popup, but on no button: an Enter still held must not answer.
    dialog.focus()
  })
}
