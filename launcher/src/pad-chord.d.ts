export declare const PAD_BUTTONS: readonly string[]
export declare function parseChord(text: string): string[]
export declare function toggleChordButton(text: string, button: string): string
export declare function chordProblem(text: string): 'empty' | 'single' | null
export declare function heldButtons(pads: readonly (Gamepad | null)[]): string[]
export declare function createChordCapture(): (held: readonly string[]) => string | null
