/** The name offered for an export of the settings: the PC's own date and time, so that exports of one day do not collide. */
export function settingsExportName(at) {
  const two = value => String(value).padStart(2, '0')
  const date = `${String(at.getFullYear()).padStart(4, '0')}-${two(at.getMonth() + 1)}-${two(at.getDate())}`
  const time = `${two(at.getHours())}-${two(at.getMinutes())}-${two(at.getSeconds())}`
  return `tequila-settings-${date}_${time}.json`
}
