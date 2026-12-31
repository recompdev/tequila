// Tequila's own keys in bindings.ini. Both engines know the same lines (`OWN` in their `mnk.rs`) and the same rules.
// `Screenshot` is the native engine's only.

export const HOTKEYS = ['ToggleNeuralRendering', 'ToggleOnFoot', 'ToggleCursorLock', 'ToggleFirstPerson', 'CycleAutoCenter', 'Screenshot']

/** The keys to show for an action. Without a `Screenshot` line the game takes F12 (or `screenshot` of controls.ini). */
export const boundKeys = (action, keys) => keys[action] ?? (action === 'Screenshot' ? ['F12'] : [])

// The mouse is the game's, F10 the menu's, and what is pressed with Alt is Windows'.
const NEVER = /^(mouse[1-5]|wheel(up|down)|[lr]?alt|f10|0x(0[124-6ef]|12|79|a4|a5))$/i

/** Left and right Shift or Ctrl are the one without a side too. */
const sides = token => {
  const [, side, name] = /^([lr]?)(shift|ctrl)$/i.exec(token) ?? []
  return name ? (side ? [`${side}${name}`] : [`l${name}`, `r${name}`]).map(key => key.toLowerCase()) : [token.toLowerCase()]
}

/** Why a hotkey cannot have this key: it is none it can have, or the game control that has it. */
export function hotkeyProblem(action, token, keys) {
  if (!HOTKEYS.includes(action)) return null
  if (NEVER.test(token)) return 'unusable'
  const wanted = sides(token)
  const has = ([control, tokens]) => !HOTKEYS.includes(control) && tokens.some(key => sides(key).some(side => wanted.includes(side)))
  return Object.entries(keys).some(has) ? 'taken' : null
}
