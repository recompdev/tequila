/** Each size: what has to be free for it, what it is called, and how long it takes. (Full is called what the setting calls it. Measured, all of the
 *  game's textures take about 88 GB.) */
const SIZES: Record<string, { bytes: number; label: string; minutes: [number, number] }> = {
  '8gb': { bytes: 8 * 1024 ** 3, label: '8 GB', minutes: [2, 5] },
  '16gb': { bytes: 16 * 1024 ** 3, label: '16 GB', minutes: [3, 10] },
  '32gb': { bytes: 32 * 1024 ** 3, label: '32 GB', minutes: [5, 15] },
  full: { bytes: 98e9, label: '~90 GB', minutes: [30, 60] },
}

export interface PrebuildPlace {
  /** The size of the cache (`gdeflateCacheMode`). */
  size: string
  /** Where the cache lies. */
  folder: string
  /** Free bytes on its drive, and what the cache has there already. Unknown: undefined. */
  free?: number
  have?: number
}

const ALL = 'Converts every streamed texture now, so they all load from the cache the first time you see them.'
const SOME =
  'Fills the cache up to its size now, starting with the textures seen everywhere: effects, interface, vehicles, weapons and people. While you play, textures of the places you visit replace those not used for longest.'

/** Whether the drive has less room than the rest of the cache needs, about. */
export function tooSmall({ size, free, have }: PrebuildPlace): boolean {
  return free !== undefined && free + (have ?? 0) < SIZES[size].bytes
}

/** Asks before the cache is filled. Escape is Cancel. `written` writes a number of bytes. */
export function askBeforePrebuild(place: PrebuildPlace, written: (bytes: number) => string): Promise<boolean> {
  const { label, minutes } = SIZES[place.size]
  const dialog = document.createElement('dialog')
  dialog.className = 'ask-dialog'
  dialog.tabIndex = -1
  dialog.setAttribute('aria-labelledby', 'prebuild-title')
  dialog.setAttribute('aria-describedby', 'prebuild-what prebuild-optional prebuild-facts prebuild-stop')
  dialog.innerHTML = `
    <h2 id="prebuild-title">Pre-build the Fast-Stream Cache?</h2>
    <p id="prebuild-what">${place.size === 'full' ? ALL : SOME}</p>
    <p id="prebuild-optional">This is optional: you can also just press Play, and the cache fills while you play.</p>
    <dl class="ask-facts" id="prebuild-facts">
      <dt>Destination folder</dt><dd data-no-i18n data-fact="folder"></dd>
      <dt>Cache size</dt><dd data-no-i18n>${label}</dd>
      <dt>Free space</dt><dd data-no-i18n data-fact="free"></dd>
      <dt>Estimated time</dt><dd>About ${minutes[0]} to ${minutes[1]} minutes, less with a fast processor and NVMe SSD</dd>
    </dl>
    <p id="prebuild-stop">You can cancel at any time. What is made is kept, and the next pre-build resumes there.</p>
    <p class="ask-warn" data-fact="small" hidden>This drive may be too small for the whole cache. The pre-build does not start without enough room, and stops before the drive is full.</p>
    <div class="ask-buttons">
      <button type="button" class="btn ghost" data-answer="cancel">Cancel</button>
      <button type="button" class="btn primary" data-answer="start">Start Pre-build</button>
    </div>`
  // (As text: a folder can have any name.)
  const fact = (name: string) => dialog.querySelector<HTMLElement>(`[data-fact="${name}"]`)!
  fact('folder').textContent = place.folder
  fact('free').textContent = place.free === undefined ? '—' : written(place.free)
  fact('small').hidden = !tooSmall(place)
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
      resolve(dialog.returnValue === 'start')
    })
    dialog.showModal()
    // The focus is in the popup, but on no button: an Enter still held must not answer.
    dialog.focus()
  })
}
