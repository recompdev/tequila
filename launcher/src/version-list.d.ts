import type { ReleaseEntry } from './types'

export interface VersionRow {
  kind: 'newer' | 'installed' | 'earlier'
  entry: ReleaseEntry | null
  version: string
  candidate: boolean
}

export const EARLIER_VERSIONS: number
export function versionRows(releases: readonly ReleaseEntry[] | null, installed: string): VersionRow[]
export function markedCandidate(releases: readonly ReleaseEntry[] | null, allowDevUpdates: boolean): ReleaseEntry | null
export function rowForKey(key: string, index: number, count: number): number
