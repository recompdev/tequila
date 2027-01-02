import type { MaxRtLoss } from './max-rt.js'

export type MaxRtAnswer = 'force' | 'play' | 'cancel'

const TEXTS: Record<MaxRtLoss, [title: string, why: string]> = {
  off: [
    'Max Ray Tracing will stay off',
    'You turned Max Ray Tracing on, but the game will start without it: it gets too little graphics memory. More than 10 GB are needed.',
  ],
}

/** Asks before the game starts. Escape is Cancel; `never`: the player does not want to be asked again. */
export function askAboutMaxRt(loss: MaxRtLoss): Promise<{ answer: MaxRtAnswer; never: boolean }> {
  const [title, why] = TEXTS[loss]
  const dialog = document.createElement('dialog')
  dialog.className = 'ask-dialog'
  dialog.tabIndex = -1
  dialog.setAttribute('aria-labelledby', 'max-rt-title')
  dialog.setAttribute('aria-describedby', 'max-rt-why max-rt-force')
  dialog.innerHTML = `
    <h2 id="max-rt-title">${title}</h2>
    <p id="max-rt-why">${why}</p>
    <p id="max-rt-force">You can force it on. That sets Ray Reconstruction to Force on. It can overfill the graphics memory and cause stutter.</p>
    <label class="ask-never"><input type="checkbox"><span>Don't show this again</span></label>
    <div class="ask-buttons">
      <button type="button" class="btn ghost" data-answer="cancel">Cancel</button>
      <button type="button" class="btn" data-answer="play">Play anyway</button>
      <button type="button" class="btn primary" data-answer="force">Force on and play</button>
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
      const answer = (dialog.returnValue || 'cancel') as MaxRtAnswer
      const never = answer !== 'cancel' && dialog.querySelector('input')!.checked
      dialog.remove()
      resolve({ answer, never })
    })
    dialog.showModal()
    // The focus is in the popup, but on no button: an Enter still held from Play must not answer.
    dialog.focus()
  })
}
