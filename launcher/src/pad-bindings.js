// What a controller's buttons do in Native (`bind_<button>` in settings.ini's `[controller]`).

/** The game's own buttons, which another button can stand for (`pad:<button>`). */
export const GAME_BUTTONS = ['a', 'b', 'x', 'y', 'lb', 'rb', 'lt', 'rt', 'ls', 'rs', 'view', 'menu', 'up', 'down', 'left', 'right']

/** The game's buttons that no button of the controller gives any more. `bound`: the buttons that do something else, and what. */
export function lostButtons(bound) {
  const given = new Set(Object.values(bound))
  return GAME_BUTTONS.filter(button => bound[button] && !given.has(`pad:${button}`))
}

/** What the list of a button offers besides the fixed actions: its macro or trainer option now, the macros that are written, the game's other buttons. */
export function moreActions(button, now, macros) {
  const written = macros.map(n => `macro_${n}`)
  const own = now && /^(macro_|trainer:)/.test(now) && !written.includes(now) ? [now] : []
  return [...own, ...written, ...GAME_BUTTONS.filter(other => other !== button || now === `pad:${button}`).map(other => `pad:${other}`)]
}
