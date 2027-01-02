export const MAX_NOTES_CHARS: number
export const MAX_BLOCKS: number
export const MAX_INLINE_RUNS: number

export type InlineRun =
  | { type: 'text'; text: string }
  | { type: 'strong'; text: string }
  | { type: 'em'; text: string }
  | { type: 'code'; text: string }
  | { type: 'link'; text: string; url: string }

export type ReleaseNoteBlock =
  | { type: 'heading'; level: 3 | 4; runs: InlineRun[] }
  | { type: 'paragraph'; runs: InlineRun[] }
  | { type: 'list'; ordered: boolean; items: InlineRun[][] }
  | { type: 'code'; text: string }
  | { type: 'hr' }

export interface ParsedReleaseNotes {
  blocks: ReleaseNoteBlock[]
  truncated: boolean
}

/** Where a release's files lie (src-tauri/src/updater.rs). */
export interface ReleaseFiles {
  tag: string
  assetUrl: string
  checksumsUrl: string
  source: string
}

/** src-tauri/src/release_notes.rs */
export interface ReleaseNote {
  version: string
  date: string
  title: string
  body: string
  url: string
  candidate: boolean
  isCurrent: boolean
  isNewer: boolean
  isNew: boolean
  /** Null: this launcher cannot change to it. */
  files: ReleaseFiles | null
  isTooOld: boolean
}

export type NoteTag = 'Installed' | 'Available' | 'New' | 'Experimental'

export function isGithubPage(url: string): boolean
export function noteTags(note: Pick<ReleaseNote, 'candidate' | 'isCurrent' | 'isNewer' | 'isNew'>): NoteTag[]
export function pickNote(notes: readonly ReleaseNote[], wanted: string, shown: string): string
export function noteForKey(key: string, index: number, count: number): number
export function safeReleaseUrl(raw: string | null | undefined, allowHttp?: boolean): string | null
export function parseInline(text: string): InlineRun[]
export function parseReleaseNotes(raw: string): ParsedReleaseNotes
