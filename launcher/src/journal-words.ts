// The words of the journal's section in the launcher's other languages. In files of their own, so that nobody has to merge them with those of the rest.

import { alsoFrom } from './i18n'

const words = import.meta.glob<{ default: Readonly<Record<string, string>> }>('./locales/journal/*.ts')

alsoFrom(async language => (await words[`./locales/journal/${language}.ts`]?.())?.default ?? {})
