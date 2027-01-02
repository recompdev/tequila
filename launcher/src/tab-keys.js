/** The page an arrow key, Home or End goes to from the focused tab, or -1 for another key. */
export function tabForKey(key, index, count) {
  if (!count || index < 0) return -1
  if (key === 'ArrowRight' || key === 'ArrowDown') return (index + 1) % count
  if (key === 'ArrowLeft' || key === 'ArrowUp') return (index + count - 1) % count
  if (key === 'Home') return 0
  if (key === 'End') return count - 1
  return -1
}
