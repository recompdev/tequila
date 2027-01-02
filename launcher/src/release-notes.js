/**
 * Pure Markdown parser and validation helpers for GitHub Release patch notes.
 * Returns structured data only (never HTML) so the page renders via
 * createElement + textContent with zero innerHTML and zero runtime deps.
 */

export const MAX_NOTES_CHARS = 65_536
export const MAX_BLOCKS = 1_000
export const MAX_INLINE_RUNS = 2_000

const UNSAFE_URL_CHARS = /[\s<>'"\p{Cc}\p{Cf}]/u

/** Whether an address may be a link in the notes (release_notes.rs has the last word). */
export function isGithubPage(url) {
  return /^https:\/\/github\.com\//i.test(url) && safeReleaseUrl(url) !== null
}

/** The marks of a version in the list. "Experimental": a release candidate, as elsewhere in the launcher. */
export function noteTags(note) {
  return [
    note.isCurrent && 'Installed',
    note.isNewer && 'Available',
    note.isNew && 'New',
    note.candidate && 'Experimental',
  ].filter(Boolean)
}

/**
 * The version to show: the one asked for, else the one that is shown already, else the installed one, else the newest
 * that is not newer than it (a build of one's own is not in the list).
 */
export function pickNote(notes, wanted, shown) {
  const has = version => Boolean(version) && notes.some(n => n.version === version)
  if (has(wanted)) return wanted
  if (has(shown)) return shown
  return (notes.find(n => n.isCurrent) ?? notes.find(n => !n.isNewer) ?? notes[0])?.version ?? ''
}

/** The row an arrow key, Home or End goes to, or -1 for another key. */
export function noteForKey(key, index, count) {
  if (!count) return -1
  if (key === 'ArrowDown') return Math.min(index + 1, count - 1)
  if (key === 'ArrowUp') return Math.max(index - 1, 0)
  if (key === 'Home') return 0
  if (key === 'End') return count - 1
  return -1
}

/** Validate a URL for inert text display; rejects unsafe schemes, creds, and control/bidi chars. */
export function safeReleaseUrl(raw, allowHttp = false) {
  if (typeof raw !== 'string') return null
  const trimmed = raw.trim()
  const prefixOk = allowHttp ? /^https?:\/\/[^/?#\\@]/i.test(trimmed) : /^https:\/\/[^/?#\\@]/i.test(trimmed)
  if (!prefixOk || UNSAFE_URL_CHARS.test(trimmed) || /^https?:\/\/[^/?#]*[@\\]/i.test(trimmed)) {
    return null
  }
  try {
    const parsed = new URL(trimmed)
    const schemeOk = parsed.protocol === 'https:' || (allowHttp && parsed.protocol === 'http:')
    if (!schemeOk || !parsed.hostname || parsed.username || parsed.password) return null
    return trimmed
  } catch {
    return null
  }
}

function isHorizontalRule(trimmed) {
  if (trimmed.length < 3) return false
  const ch = trimmed[0]
  if (ch !== '-' && ch !== '*' && ch !== '_') return false
  let count = 0
  for (let i = 0; i < trimmed.length; i++) {
    if (trimmed[i] === ch) count++
    else if (trimmed[i] !== ' ' && trimmed[i] !== '\t') return false
  }
  return count >= 3
}

function fenceTicks(trimmed) {
  let n = 0
  while (n < trimmed.length && trimmed[n] === '`') n++
  return n >= 3 && !trimmed.slice(n).includes('`') ? n : 0
}

function isFenceLine(trimmed) {
  return fenceTicks(trimmed) >= 3
}

function parseHeading(line) {
  let i = 0
  while (i < line.length && i < 6 && line[i] === '#') i++
  if (i === 0 || i >= line.length || (line[i] !== ' ' && line[i] !== '\t')) return null
  const text = line.slice(i).trim()
  return text ? { level: i <= 2 ? 3 : 4, text } : null
}

function parseUnorderedItem(line) {
  let i = 0
  while (i < line.length && i < 3 && line[i] === ' ') i++
  const ch = line[i]
  if ((ch !== '-' && ch !== '*' && ch !== '+') || (line[i + 1] !== ' ' && line[i + 1] !== '\t')) {
    return null
  }
  return line.slice(i + 2).trim()
}

function parseOrderedItem(line) {
  let i = 0
  while (i < line.length && i < 3 && line[i] === ' ') i++
  const start = i
  while (i < line.length && i - start < 6 && line[i] >= '0' && line[i] <= '9') i++
  if (i === start || (line[i] !== '.' && line[i] !== ')')) return null
  if (line[i + 1] !== ' ' && line[i + 1] !== '\t') return null
  return line.slice(i + 2).trim()
}

function isTableSeparator(line) {
  const trimmed = line.trim()
  if (!trimmed.includes('-') || !trimmed.includes('|')) return false
  if (/[^|\-:\s]/.test(trimmed)) return false
  const cells = trimmed.replace(/^\|/, '').replace(/\|$/, '').split('|')
  return cells.length >= 2 && cells.every(c => /^:?-+:?$/.test(c.trim()))
}

function isPipeRow(line) {
  const trimmed = line.trim()
  return trimmed.length > 0 && trimmed.includes('|')
}

function isBlockStart(line, nextLine) {
  const trimmed = line.trim()
  return (
    !trimmed ||
    isFenceLine(trimmed) ||
    parseHeading(line) !== null ||
    isHorizontalRule(trimmed) ||
    parseUnorderedItem(line) !== null ||
    parseOrderedItem(line) !== null ||
    (nextLine !== undefined && isPipeRow(line) && isTableSeparator(nextLine))
  )
}

function findClosingParen(text, start) {
  let depth = 1
  for (let p = start; p < text.length; p++) {
    const c = text[p]
    if (c === '(') {
      if (++depth > 8) return -1
    } else if (c === ')') {
      if (--depth === 0) return p
    }
  }
  return -1
}

function pushText(runs, text) {
  if (!text) return
  const prev = runs[runs.length - 1]
  if (prev && prev.type === 'text') prev.text += text
  else runs.push({ type: 'text', text })
}

/** Emit strong text, splitting out complete inline code spans such as **`--play`**. */
function pushStrong(runs, content) {
  let pos = 0
  while (pos < content.length) {
    if (runs.length >= MAX_INLINE_RUNS) {
      pushText(runs, content.slice(pos))
      return
    }
    const open = content.indexOf('`', pos)
    if (open === -1) {
      runs.push({ type: 'strong', text: content.slice(pos) })
      return
    }
    const close = content.indexOf('`', open + 1)
    if (close === -1) {
      runs.push({ type: 'strong', text: content.slice(pos) })
      return
    }
    if (close === open + 1) {
      runs.push({ type: 'strong', text: content.slice(pos, close + 1) })
      pos = close + 1
      continue
    }
    if (open > pos) runs.push({ type: 'strong', text: content.slice(pos, open) })
    runs.push({ type: 'code', text: content.slice(open + 1, close) })
    pos = close + 1
  }
}

/**
 * Forward-only O(n) inline scanner.
 * Memoizes missing delimiters and caches the next `](` + closing paren so
 * pathological inputs (including nested `[` before a long link) stay linear.
 */
export function parseInline(text) {
  const runs = []
  const len = text.length
  let i = 0
  let noBacktick = false
  let noBold = false
  let noItalic = false
  let noLink = false
  let cachedBracket = -1
  let cachedParen = -1

  function nextLinkDelims(from) {
    if (noLink) return null
    if (cachedBracket < from) {
      cachedBracket = text.indexOf('](', from)
      if (cachedBracket === -1) {
        noLink = true
        return null
      }
      cachedParen = findClosingParen(text, cachedBracket + 2)
    }
    return { closeBracket: cachedBracket, closeParen: cachedParen }
  }

  while (i < len) {
    if (runs.length >= MAX_INLINE_RUNS) {
      pushText(runs, text.slice(i))
      break
    }

    const ch = text[i]

    if (ch === '`' && !noBacktick) {
      const end = text.indexOf('`', i + 1)
      if (end === -1) {
        noBacktick = true
      } else if (end > i + 1) {
        runs.push({ type: 'code', text: text.slice(i + 1, end) })
        i = end + 1
        continue
      }
    }

    if (ch === '*' && text[i + 1] === '*' && !noBold) {
      const end = text.indexOf('**', i + 2)
      if (end === -1) {
        noBold = true
      } else if (end > i + 2) {
        pushStrong(runs, text.slice(i + 2, end))
        i = end + 2
        continue
      }
    }

    if (ch === '*' && text[i + 1] !== '*' && text[i + 1] !== ' ' && !noItalic) {
      const end = text.indexOf('*', i + 1)
      if (end === -1) {
        noItalic = true
      } else if (end > i + 1 && text[end - 1] !== ' ') {
        runs.push({ type: 'em', text: text.slice(i + 1, end) })
        i = end + 1
        continue
      }
    }

    // Image ![alt](url) -> inert alt text only (strict img-src CSP).
    if (ch === '!' && text[i + 1] === '[') {
      const delims = nextLinkDelims(i + 2)
      if (delims && delims.closeParen !== -1) {
        const alt = text.slice(i + 2, delims.closeBracket)
        if (!alt.includes('[')) {
          if (alt.trim()) pushText(runs, alt.trim())
          i = delims.closeParen + 1
          continue
        }
      }
    }

    // Link [label](url) -> label + safe http(s) URL. The page decides whether it opens.
    if (ch === '[') {
      const delims = nextLinkDelims(i + 1)
      if (delims && delims.closeParen !== -1) {
        const label = text.slice(i + 1, delims.closeBracket)
        if (label && !label.includes('[')) {
          const url = safeReleaseUrl(text.slice(delims.closeBracket + 2, delims.closeParen), true)
          if (url) runs.push({ type: 'link', text: label, url })
          else pushText(runs, label)
          i = delims.closeParen + 1
          continue
        }
      }
    }

    let next = i + 1
    while (next < len) {
      const c = text[next]
      if (c === '`' || c === '*' || c === '[' || c === '!') break
      next++
    }
    pushText(runs, text.slice(i, next))
    i = next
  }

  return runs
}

/** Parse a GitHub Release markdown body into renderable block nodes. */
export function parseReleaseNotes(raw) {
  if (typeof raw !== 'string') return { blocks: [], truncated: false }
  let source = raw.replace(/\r\n?/g, '\n')
  let truncated = false

  if (source.length > MAX_NOTES_CHARS) {
    let cut = source.lastIndexOf('\n', MAX_NOTES_CHARS)
    if (cut < MAX_NOTES_CHARS / 2) {
      cut = MAX_NOTES_CHARS
      const code = source.charCodeAt(cut - 1)
      if (code >= 0xd800 && code <= 0xdbff) cut--
    }
    source = source.slice(0, cut)
    truncated = true
  }

  const lines = source.split('\n')
  const blocks = []
  let i = 0

  while (i < lines.length) {
    const line = lines[i]
    const trimmed = line.trim()
    if (!trimmed) {
      i++
      continue
    }

    if (blocks.length >= MAX_BLOCKS) {
      truncated = true
      break
    }

    const openFence = fenceTicks(trimmed)
    if (openFence >= 3) {
      const closing = '`'.repeat(openFence)
      const codeLines = []
      i++
      while (i < lines.length && !lines[i].trim().startsWith(closing)) {
        codeLines.push(lines[i])
        i++
      }
      if (i < lines.length) i++
      blocks.push({ type: 'code', text: codeLines.join('\n') })
      continue
    }

    const heading = parseHeading(line)
    if (heading) {
      blocks.push({ type: 'heading', level: heading.level, runs: parseInline(heading.text) })
      i++
      continue
    }

    if (isHorizontalRule(trimmed)) {
      blocks.push({ type: 'hr' })
      i++
      continue
    }

    if (i + 1 < lines.length && isPipeRow(line) && isTableSeparator(lines[i + 1])) {
      const tableLines = [line, lines[i + 1]]
      i += 2
      while (i < lines.length && isPipeRow(lines[i])) {
        tableLines.push(lines[i])
        i++
      }
      blocks.push({ type: 'code', text: tableLines.join('\n') })
      continue
    }

    const ulItem = parseUnorderedItem(line)
    if (ulItem !== null) {
      const items = [parseInline(ulItem)]
      i++
      while (i < lines.length) {
        const nextItem = parseUnorderedItem(lines[i])
        if (nextItem === null) break
        items.push(parseInline(nextItem))
        i++
      }
      blocks.push({ type: 'list', ordered: false, items })
      continue
    }

    const olItem = parseOrderedItem(line)
    if (olItem !== null) {
      const items = [parseInline(olItem)]
      i++
      while (i < lines.length) {
        const nextItem = parseOrderedItem(lines[i])
        if (nextItem === null) break
        items.push(parseInline(nextItem))
        i++
      }
      blocks.push({ type: 'list', ordered: true, items })
      continue
    }

    const para = [trimmed]
    i++
    while (i < lines.length && !isBlockStart(lines[i], lines[i + 1])) {
      para.push(lines[i].trim())
      i++
    }
    blocks.push({ type: 'paragraph', runs: parseInline(para.join(' ')) })
  }

  return { blocks, truncated }
}
