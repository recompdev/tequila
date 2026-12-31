import type { UpdateInfo } from './types'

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

export function hasReleaseNotes(info: UpdateInfo | null | undefined): boolean
export function safeReleaseUrl(raw: string | null | undefined, allowHttp?: boolean): string | null
export function parseInline(text: string): InlineRun[]
export function parseReleaseNotes(raw: string): ParsedReleaseNotes
