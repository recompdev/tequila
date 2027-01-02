/** A card the Native version refused for this, as tequila.exe names it (apps/larp/src/native/card.rs, `turn_rebar_on`). */
const REFUSED = /(?:^|; |The native version cannot start: )((?:(?!; |The native version cannot start: ).)+?) \(LUID [0-9a-f]+\) runs without Resizable BAR/g

/** GeForce cards no BIOS setting helps. (Not the RTX 2050: its chip is that of the RTX 30.) */
const NEVER = /GeForce (?:GTX?|MX|RTX 20[678]0)\b/i

/** What to show when Native did not start for want of Resizable BAR: the long reason stays in the log. Null for every other reason. */
export function rebarNotice(message) {
  const cards = [...message.matchAll(REFUSED)].map(found => found[1])
  if (!cards.length) return null
  const card = cards.find(name => !NEVER.test(name))
  if (card === undefined) {
    return {
      title: 'Your graphics card has no Resizable BAR',
      text: 'Native needs it. RTX 20 cards and older do not have it.',
      steps: [],
    }
  }
  const steps = ['Restart into the BIOS. Turn on Above 4G Decoding and Resizable BAR, and turn off CSM.']
  let last = 'Still off? Update the BIOS.'
  if (/NVIDIA|GeForce/i.test(card)) {
    steps.push('Check it in Windows: NVIDIA Control Panel, Help, System Information has to say "Resizable BAR: Yes".')
    if (/RTX 30\d0/i.test(card)) last = 'Still off? Update the BIOS. RTX 30 cards may also need a firmware update from NVIDIA.'
  } else if (/AMD|Radeon/i.test(card)) {
    steps.push('Check it in Windows: AMD Software has to show Smart Access Memory as on.')
    if (/RX (?:5\d{3}|[45]\d0|Vega)/i.test(card)) last = 'Still off? Update the BIOS. Radeon RX 5000 cards and older may not support it.'
  }
  return { title: 'Resizable BAR is off', text: 'Native needs it. To turn it on:', steps: [...steps, last] }
}
