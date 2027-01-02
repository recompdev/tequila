export interface InstalledMod {
  id: string
  title: string
  version: string
  enabled: boolean
  manual: boolean
}

export function otherMods<T extends InstalledMod>(packages: T[], own: string): T[]
export function otherModsHtml(packages: InstalledMod[], own: string, paused: boolean, esc: (value: unknown) => string): string
