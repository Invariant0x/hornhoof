import type { Pane } from "./workChatState";

/** Where focus goes when a narrow screen swaps its one pane, in order of preference: into the conversation, its
    message field (or its header while the field is off); back on the list, the dialog that was open (or the search). */
export function focusOrder(pane: Pane): readonly string[] {
  return pane === "dialog"
    ? ['[data-focus="dialog"] textarea:not(:disabled)', '[data-focus="dialog"] [tabindex="-1"]', '[data-focus="dialog"]']
    : ['[data-focus="list"] [aria-current="true"]', '[data-focus="list"] input[type="search"]'];
}

/** After a pane change: when the element the person was on has just been hidden (a narrow screen shows one pane),
    focus moves to the first shown target of the new pane. On a wide screen both panes stay and nothing moves. */
export function focusShown(root: HTMLElement | null, pane: Pane) {
  if (!root) return;
  const active = root.ownerDocument.activeElement;
  if (active instanceof HTMLElement && root.contains(active) && active.offsetParent !== null) return;
  for (const selector of focusOrder(pane)) {
    const target = root.querySelector<HTMLElement>(selector);
    if (target && target.offsetParent !== null) {
      target.focus();
      return;
    }
  }
}
