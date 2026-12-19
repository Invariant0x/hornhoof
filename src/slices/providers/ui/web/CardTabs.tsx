import { useId, type ButtonHTMLAttributes, type KeyboardEvent, type ReactNode } from 'react';
import s from './subscriptions.module.css';

/* count: how many the tab holds, said once, here; mark: something in the tab needs attention, so the tab says so before
   it is opened. */
export type CardTab<K extends string> = { key: K; name: string; count?: number; mark?: boolean };

const said = (tab: { name: string; count?: number }) => (tab.count === undefined ? tab.name : `${tab.name} ${tab.count}`);

/* The tab a key goes to from the one at `at`: the arrows to the next or the previous one, mirrored where the page runs
   right to left, Home and End to the first and the last; null for any other key. */
function keyTarget(key: string, rtl: boolean, at: number, count: number): number | null {
  if (key === 'Home') return 0;
  if (key === 'End') return count - 1;
  const [next, previous] = rtl ? ['ArrowLeft', 'ArrowRight'] : ['ArrowRight', 'ArrowLeft'];
  if (key === next) return at + 1;
  return key === previous ? at - 1 : null;
}

type TabProps = Pick<ButtonHTMLAttributes<HTMLButtonElement>, 'id' | 'onClick' | 'onKeyDown' | 'aria-controls'> & { tab: { name: string; count?: number; mark?: boolean }; chosen: boolean; marked: (name: string) => string };

/* One tab: its name, its count and its mark on a plate. */
function Tab({ tab, chosen, marked, ...button }: TabProps) {
  return (
    <button {...button} type="button" role="tab" aria-selected={chosen} aria-label={tab.mark ? marked(said(tab)) : undefined} tabIndex={chosen ? 0 : -1}>
      <span className={s["tab-face"]}>
        <span className="tab-name">{tab.name}</span>
        {tab.count !== undefined && <>{' '}<span className={s["tab-count"]}>{tab.count}</span></>}
        {tab.mark && <span className={s["tab-mark"]} aria-hidden="true" />}
      </span>
    </button>
  );
}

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
    const to = keyTarget(e.key, e.currentTarget.closest('[dir]')?.getAttribute('dir') === 'rtl', at, tabs.length);
    if (to === null) return;
    go(to);
    e.preventDefault();
  };
  if (!shown) return null;
  return (
    <div className={s["card-tabs"]}>
      <div className={s["card-tablist"]} role="tablist" aria-label={label}>
        {tabs.map(tab => <Tab key={tab.key} tab={tab} chosen={tab.key === shown.key} marked={marked} id={tabId(tab.key)} aria-controls={`${id}-panel`} onClick={() => onOpen(tab.key)} onKeyDown={onKeyDown} />)}
      </div>
      <div className={s["card-panel"]} role="tabpanel" id={`${id}-panel`} aria-labelledby={tabId(shown.key)} tabIndex={0}>{children}</div>
    </div>
  );
}
