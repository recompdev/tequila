# Preserve the Tequila launcher UI during merges

These instructions apply to the launcher and its subdirectories. Keep this file when merging or updating the launcher.

## Two looks

- `src/look.ts` holds the choice between Liquid Glass and Classic. Both share the logic in `src/main.ts`; only what draws the page asks for `GLASS`. `src/glass.css` is loaded in Liquid Glass only.
- A new setting or action has to be reachable in both. Classic keeps the look it had before Liquid Glass.

## Before editing

- Treat the current Liquid Glass launcher as the visual reference. Read the local rendering code in `src/main.ts` and the relevant styles in `src/glass.css` before resolving conflicts. Check the existing UI at the window size you will use for verification.
- Limit changes to the requested behavior. Ask the user before changing any other visual detail, including when a merge would otherwise change it. If a separate visual change is needed, leave that part alone until approved.

## Porting features

- Keep the current components, arrangement, labels, icons, tab order, spacing and alignment. Preserve the existing appearance of buttons, switches, segmented selectors, sliders, editable value boxes, reset arrows, dropdowns, tooltips, dialogs and notifications.
- Preserve theme tokens, contrast, blur, corner radii, animations, UI scaling and responsive behavior. Check hover, focus, selected, loading and disabled states.
- Integrate incoming logic, events and data into local controls. Reuse the matching local component and its styles for a new action. Avoid replacing a page, importing upstream styling wholesale or adding global overrides to fix a single control.
- Preserve local settings and profile behavior. Keep the launcher UI preference independent of game profiles.
- When a conflict touches UI code, review both versions and merge the behavior into the existing layout. Keep the local visual changes unless the user explicitly requests a redesign.

## Verify the merge

- Run the launcher build and tests. Compare the affected screens before and after at the same theme, scale and window size. Check a smaller window and a maximized window.
- Exercise the affected controls, including transitions between loading and completed states. Check for movement, clipped text, low contrast and duplicate selections.
- Correct unintended changes before handing off. Report what changed, what you verified and any checks you could not run.
