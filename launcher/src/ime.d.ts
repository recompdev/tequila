export interface Ime {
  /** Text is being composed in a field that is still there. */
  composing(): boolean
  /** Runs `draw` now, or once behind the composition that a new page would break off. */
  whenIdle(draw: () => void): void
}
export function watchIme(root: EventTarget): Ime
