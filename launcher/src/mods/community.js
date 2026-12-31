// A community where players who read Chinese find help and mods. Only the launcher's own language decides, as it is shown now ("Follow system
// language" is one of the languages by then), never the game's nor where the player is. In any other language there is nothing of it on the page.

/** `link` names an address in `COMMUNITY_LINKS` (src-tauri/src/main.rs). */
const NOTICES = {
  'zh-CN': { before: '下载模组遇到困难？可以前往 ', name: 'Vre+ 中文玩家社区', after: '。', note: '第三方网站', link: 'vre-zh' },
  'zh-TW': { before: '下載模組遇到困難？可以前往 ', name: 'Vre+ 中文玩家社群', after: '。', note: '第三方網站', link: 'vre-zh' },
}

export function communityNotice(language) {
  return Object.hasOwn(NOTICES, language) ? NOTICES[language] : null
}

/** The line for the Mods page, or nothing. */
export function communityNoticeHtml(language) {
  const notice = communityNotice(language)
  if (!notice) return ''
  return `<p class="mods-community" lang="${language}" data-no-i18n>${notice.before}<button type="button" class="mods-community-link" data-action="open-link" data-link="${notice.link}">${notice.name}</button>${notice.after}<small>${notice.note}</small></p>`
}
