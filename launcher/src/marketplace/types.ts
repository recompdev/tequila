// What src-tauri/src/marketplace/types.rs sends and reads.

export type Format = 'catalog' | 'github' | 'wordpress' | 'feed' | 'html'

/** A source the player added. */
export interface Source {
  id: string
  url: string
  name: string
  enabled: boolean
  format: Format
  status: 'never' | 'ok' | 'challenge' | 'robots' | 'rateLimited' | 'error'
  message: string | null
  /** In seconds since 1970. */
  syncedAt: number | null
  count: number
  /** It has more lists that were not read yet. */
  hasMore: boolean
  /** It is time to read it again. */
  stale: boolean
  /** It is not asked before this, in seconds since 1970. */
  retryAt: number | null
}

export interface ProbeResult {
  url: string
  name: string
  format: Format
  count: number
  hasMore: boolean
  sample: string[]
}

export interface DefaultSourcesReport {
  added: Source[]
  skipped: number
  errors: string[]
}

export interface MarketplaceMod {
  /** `<source>-<mod>` */
  key: string
  title: string
  summary: string
  author: string
  version: string | null
  /** `YYYY-MM-DD` */
  updatedAt: string | null
  downloads: number | null
  /** Of ten. */
  rating: number | null
  fileSizeBytes: number | null
  categories: string[]
  tags: string[]
  license: string | null
  pageUrl: string | null
  /** How many there are; `market-img:` has them. */
  pictures: number
  /** The list gave none; the small one may come from the mod's own page. */
  pictureOnPage: boolean
  adult: boolean
}

export interface ModFile {
  id: string
  /** Empty when the page does not tell it. */
  name: string
  version: string | null
  variant: string
  date: string | null
  sizeBytes: number | null
  sha256: string | null
  delivery: { kind: 'direct' | 'page'; url: string }
  /** The newest of its variant. */
  latest: boolean
}

export interface ModDetail extends MarketplaceMod {
  sourceName: string
  /** Sanitized by the Rust side: text tags without attributes. */
  descriptionHtml: string
  files: ModFile[]
  history: { version: string; date: string | null; notesHtml: string }[]
  requirements: string[]
}

export interface Facet {
  name: string
  count: number
}

export interface BrowseResult {
  mods: MarketplaceMod[]
  total: number
  hasMore: boolean
  categories: Facet[]
  tags: Facet[]
  /** Some of them come with a count of downloads. */
  hasDownloads: boolean
  sources: Source[]
}

export type Stage =
  | 'resolving' | 'waiting' | 'downloading' | 'extracting' | 'installing' | 'done' | 'error' | 'cancelled'

export interface Progress {
  modKey: string
  stage: Stage
  downloadedBytes: number
  totalBytes: number | null
  speedBps: number
}

export interface InstalledMod {
  key: string
  sourceName: string
  title: string
  author: string
  version: string | null
  variant: string
  enabled: boolean
  files: string[]
}

/** With `conflicts` or a `candidate` nothing was installed: the player has to agree first. */
export interface InstallReport {
  installed: InstalledMod | null
  conflicts: { path: string; owner: string | null }[]
  /** A file that came to Downloads and may be the mod. */
  candidate: { path: string; name: string; sha256: string } | null
  notes: string[]
  fileId: string
}

export interface ModUpdate {
  key: string
  version: string | null
  fileId: string
}

export interface UpdateCheck {
  updates: ModUpdate[]
  /** Titles of the mods whose page could not be read. */
  failed: string[]
}
