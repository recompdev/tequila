export declare const HOTKEYS: readonly string[]
export declare function hotkeyProblem(action: string, token: string, keys: Record<string, string[]>): 'unusable' | 'taken' | null
export declare function boundKeys(action: string, keys: Record<string, string[]>): string[]
