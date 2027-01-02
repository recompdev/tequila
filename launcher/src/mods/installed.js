// The mods that are installed besides VISE Runner, which has a row of its own. Only to look at: Tequila Mod Tool switches, adds and removes them.

/** Those that are on first, then by name. */
export function otherMods(packages, own) {
  return packages
    .filter(p => p.id !== own)
    .sort((a, b) => Number(b.enabled) - Number(a.enabled) || a.title.localeCompare(b.title))
}

/** The list, or nothing where there is no other mod. `paused`: none loads at the next start, whatever is on. */
export function otherModsHtml(packages, own, paused, esc) {
  const mods = otherMods(packages, own)
  if (!mods.length) return ''
  return `
    <section class="card mods-installed" aria-labelledby="mods-installed-title">
      <h2 class="card-title mods-installed-title" id="mods-installed-title">Installed mods</h2>
      <ul class="mods-installed-list">${mods.map(p => `
        <li class="runtime-row">
          <div class="runtime-title-line">
            <span class="dot ${p.enabled && !paused ? 'ok' : 'hollow'}"></span>
            <span class="runtime-title" data-no-i18n>${esc(p.title || p.id)}</span>
            ${p.manual ? '<span class="runtime-detail">Manual</span>' : p.version ? `<span class="runtime-detail" data-no-i18n>${esc(p.version)}</span>` : ''}
          </div>
          <span class="readiness-pill"><span>${!p.enabled ? 'Disabled' : paused ? 'Paused' : 'Enabled'}</span></span>
        </li>`).join('')}
      </ul>
    </section>`
}
