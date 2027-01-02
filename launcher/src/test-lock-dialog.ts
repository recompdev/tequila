export type TestLockAnswer = 'open' | 'versions' | 'cancel'

/** Asks for the password of a closed test before the game starts. Escape is Cancel. `unlock`: whether it is the right one. */
export function askForTestPassword(unlock: (password: string) => Promise<boolean>): Promise<TestLockAnswer> {
  const dialog = document.createElement('dialog')
  dialog.className = 'ask-dialog'
  dialog.setAttribute('aria-labelledby', 'test-lock-title')
  dialog.setAttribute('aria-describedby', 'test-lock-why test-lock-back')
  dialog.innerHTML = `
    <form>
      <h2 id="test-lock-title">This is a closed test</h2>
      <p id="test-lock-why">Only the testers have the password for this version. We do not need more testers, so please do not ask for it or report bugs from this version.</p>
      <p id="test-lock-back">No password? Go back to a released version. Your saves, settings and mods are kept.</p>
      <input type="password" class="input test-lock-input" aria-label="Password" placeholder="Password" autocomplete="off" spellcheck="false">
      <p class="test-lock-wrong" role="alert"></p>
      <div class="ask-buttons">
        <button type="button" class="btn ghost" data-answer="cancel">Cancel</button>
        <button type="button" class="btn" data-answer="versions">Go back to a released version</button>
        <button type="submit" class="btn primary">Unlock and play</button>
      </div>
    </form>`
  const input = dialog.querySelector('input')!
  const wrong = dialog.querySelector<HTMLElement>('.test-lock-wrong')!
  const submit = dialog.querySelector<HTMLButtonElement>('[type="submit"]')!
  document.body.append(dialog)
  return new Promise(resolve => {
    dialog.addEventListener('click', event => {
      const button = (event.target as Element).closest<HTMLElement>('[data-answer]')
      if (button) dialog.close(button.dataset.answer)
    })
    dialog.querySelector('form')!.addEventListener('submit', async event => {
      event.preventDefault()
      // (Empty: an Enter still held from Play.)
      if (submit.disabled || !input.value.trim()) return
      submit.disabled = true
      wrong.textContent = ''
      try {
        if (await unlock(input.value)) return dialog.close('open')
        wrong.textContent = 'That is not the password.'
      } catch (error) {
        wrong.textContent = String(error)
      }
      submit.disabled = false
      input.select()
    })
    // The page behind has keys of its own; the dialog closes itself on Escape.
    dialog.addEventListener('keydown', event => event.stopPropagation())
    dialog.addEventListener('close', () => {
      dialog.remove()
      resolve((dialog.returnValue || 'cancel') as TestLockAnswer)
    })
    dialog.showModal()
    input.focus()
  })
}
