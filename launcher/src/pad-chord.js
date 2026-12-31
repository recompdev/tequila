// The combination of controller buttons that opens Tequila's menu (`launch.padMenuChord`).

// In the order it is written. The launcher (config.rs) and the game know the same names.
export const PAD_BUTTONS = ['A', 'B', 'X', 'Y', 'LB', 'RB', 'LT', 'RT', 'LS', 'RS', 'View', 'Menu', 'Up', 'Down', 'Left', 'Right']

// Where the Gamepad API's "standard" mapping has each of them.
const STANDARD = ['A', 'B', 'X', 'Y', 'LB', 'RB', 'LT', 'RT', 'View', 'Menu', 'LS', 'RS', 'Up', 'Down', 'Left', 'Right']

const ordered = names => PAD_BUTTONS.filter(name => names.has(name))

/** The buttons of a written combination; what is not a button is left out. */
export function parseChord(text) {
  const asked = new Set(text.split('+').map(name => name.trim().toLowerCase()))
  return PAD_BUTTONS.filter(name => asked.has(name.toLowerCase()))
}

export function toggleChordButton(text, button) {
  const held = new Set(parseChord(text))
  if (!held.delete(button)) held.add(button)
  return ordered(held).join('+')
}

/** What is wrong with a combination: `empty`, `single` (the game loses that button) or nothing. */
export function chordProblem(text) {
  const buttons = parseChord(text)
  if (!buttons.length) return 'empty'
  // A trigger stays the game's, so alone it opens the menu at every shot or brake: as much of a clash.
  return buttons.length === 1 ? 'single' : null
}

/** What all connected controllers hold now. */
export function heldButtons(pads) {
  const held = new Set()
  for (const pad of pads) {
    if (!pad || pad.mapping !== 'standard') continue
    pad.buttons.forEach((button, at) => {
      if (STANDARD[at] && (button.pressed || button.value > 0.5)) held.add(STANDARD[at])
    })
  }
  return ordered(held)
}

/**
 * Press buttons, then let go: every button held on the way is in the combination.
 * What is held as it begins does not count. Each call takes one reading and answers with the combination once it is made.
 */
export function createChordCapture() {
  let released = false
  const seen = new Set()
  return held => {
    if (!released) {
      released = !held.length
      return null
    }
    for (const name of held) seen.add(name)
    return !held.length && seen.size ? ordered(seen).join('+') : null
  }
}
