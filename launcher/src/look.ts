import { invoke } from '@tauri-apps/api/core'

/** How the launcher looks. It is about the launcher alone: no game profile holds it. */
export const LOOKS: [string, string][] = [['classic', 'Classic'], ['liquid-glass', 'Liquid Glass']]
const KEY = 'tequila.launcherUi'
const CHANGED = 'tequila.lookChanged'

function read(storage: () => Storage, key: string): string | null {
  try {
    return storage().getItem(key)
  } catch {
    return null
  }
}

/** Liquid Glass until Classic is chosen. Stays the same until the page is loaded again. */
export const look = read(() => localStorage, KEY) === 'classic' ? 'classic' : 'liquid-glass'
export const GLASS = look === 'liquid-glass'

/** Once, before the page is made. The window has round corners in Liquid Glass and its own frame in Classic. */
export function wearLook(glassCss: string): void {
  document.documentElement.dataset.look = look
  if (GLASS) {
    const style = document.createElement('style')
    style.textContent = glassCss
    document.head.append(style)
  }
  void invoke('launcher_look', { classic: !GLASS }).catch(error => console.warn('Look', error))
}

/** For the next load of the page, which gets `kept` from the one before. */
export function chooseLook(next: string, kept: unknown): void {
  localStorage.setItem(KEY, next)
  try {
    sessionStorage.setItem(CHANGED, JSON.stringify(kept))
  } catch {
    // Too much for the storage: the look changes all the same.
  }
}

/** What the page before this one left when the look was changed, once. */
export function keptFromOtherLook<T>(): T | null {
  const kept = read(() => sessionStorage, CHANGED)
  if (kept === null) return null
  sessionStorage.removeItem(CHANGED)
  return JSON.parse(kept) as T
}
