import type { SettingsTab } from './types'

export interface LayoutSection {
  title: string
  keys: string[]
  owns?: string[]
  more?: string[]
}

export const settingsLayout: Partial<Record<SettingsTab, LayoutSection[]>>
export function sectionKeys(section: LayoutSection): string[]
export function tabKeys(tab: SettingsTab): string[]
export function foldSection(
  section: LayoutSection,
  isIdle: (key: string) => boolean,
): { shown: string[]; more: string[]; idle: string[] }
