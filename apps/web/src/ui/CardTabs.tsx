import { useId, type KeyboardEvent, type ReactNode } from 'react';

/* count: how many the tab holds, said once, here; mark: something in the tab needs attention, so the tab says so before
   it is opened. */
export type CardTab<K extends string> = { key: K; name: string; count?: number; mark?: boolean };

const said = (tab: { name: string; count?: number }) => (tab.count === undefined ? tab.name : `${tab.name} ${tab.count}`);

/* The tabs of a card under its head, each a whole plate with the cut of a button, the chosen one filled like it (#2223):
   one panel open, chosen by a click or from the keyboard, the arrow keys going to the next or the previous tab (mirrored
   where the page runs right to left), Home and End to the first and the last. Only the chosen tab is in the Tab order.
   The open tab is the caller's, so it outlives whatever renders the card again. marked: the name of a tab with a mark,
   for a screen reader. */
export function CardTabs<K extends string>({ label, tabs, open, onOpen, marked, children }: {
  label: string; tabs: CardTab<K>[]; open: K; onOpen: (key: K) => void; marked: (name: string) => string; children: ReactNode;
}) {
  const id = useId();
  const tabId = (key: K) => `${id}-tab-${key}`;
  const at = Math.max(0, tabs.findIndex(tab => tab.key === open));
  const shown = tabs[at];
  const go = (index: number) => {
    const next = tabs[(index + tabs.length) % tabs.length];
    if (!next) return;
    onOpen(next.key);
    document.getElementById(tabId(next.key))?.focus();
  };
  const onKeyDown = (e: KeyboardEvent<HTMLButtonElement>) => {
    const rtl = e.currentTarget.closest('[dir]')?.getAttribute('dir') === 'rtl';
    const steps: Record<string, number | undefined> = { ArrowRight: rtl ? -1 : 1, ArrowLeft: rtl ? 1 : -1 };
    const step = steps[e.key];
    if (step !== undefined) go(at + step);
    else if (e.key === 'Home') go(0);
    else if (e.key === 'End') go(tabs.length - 1);
    else return;
    e.preventDefault();
  };
  if (!shown) return null;
  return (
    <div className="card-tabs">
      <div className="card-tablist" role="tablist" aria-label={label}>
        {tabs.map(tab => (
          <button key={tab.key} type="button" role="tab" id={tabId(tab.key)} aria-controls={`${id}-panel`} aria-selected={tab.key === shown.key}
            aria-label={tab.mark ? marked(said(tab)) : undefined} tabIndex={tab.key === shown.key ? 0 : -1} onClick={() => onOpen(tab.key)} onKeyDown={onKeyDown}>
            <span className="tab-face">
              <span className="tab-name">{tab.name}</span>
              {tab.count !== undefined && <>{' '}<span className="tab-count">{tab.count}</span></>}
              {tab.mark && <span className="tab-mark" aria-hidden="true" />}
            </span>
          </button>
        ))}
      </div>
      <div className="card-panel" role="tabpanel" id={`${id}-panel`} aria-labelledby={tabId(shown.key)} tabIndex={0}>{children}</div>
    </div>
  );
}
