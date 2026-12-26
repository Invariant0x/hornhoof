import { useEffect, useRef, useState, type ReactNode } from "react";
import { isOwn } from "../../slices/shared/crew/ui/web";
import type { Connection, Directory } from "@contract";
import { Window } from "#controls";

/** Escape belongs to the console (vim, less, CLI menus): it never reaches the screens under the page. */
export function keepEscape(e: { key: string; stopPropagation(): void }) {
  if (e.key === "Escape") e.stopPropagation();
}

/**
 * Escape with the focus outside the page (on body) is marked as handled before any screen sees it: the windows
 * under the page skip a handled Escape, so it closes nothing while the terminal is shown.
 */
export function quietOutside(e: { key: string; target: unknown; preventDefault(): void }, page: { contains(node: Node | null): boolean } | null) {
  if (e.key === "Escape" && !page?.contains(e.target as Node | null)) e.preventDefault();
}

const stay = () => undefined;

/**
 * U4/F66: the terminal as a page of the host, in its content area under the common header. It lies over the
 * screen it was opened from, which stays mounted; the way back is the console's own bar.
 */
export function TerminalPage({ title, children }: { title: string; children: ReactNode }) {
  const page = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const quiet = (e: KeyboardEvent) => quietOutside(e, page.current);
    window.addEventListener("keydown", quiet, true);
    return () => window.removeEventListener("keydown", quiet, true);
  }, []);
  return (
    <div ref={page} onKeyDown={keepEscape}>
      <Window title={title} size="large" onClose={stay}>
        {children}
      </Window>
    </div>
  );
}

/** "Sign in again" on the agent's console: for the owner (`canLink`), on their own subscription, on whichever computer it lives. */
export function signInFor(directory: Directory, memberId: string, canLink: boolean, signIn: (account: Connection) => void, viewer?: string) {
  const account = accountOf(directory, memberId, canLink);
  return account && isOwn(directory, viewer, account.ownerId) ? () => signIn(account) : undefined;
}

/** The agent's subscription, when it lives on this computer: the versions of its client are told here only. */
export function ownAccount(directory: Directory, memberId: string, canLink: boolean) {
  const account = accountOf(directory, memberId, canLink);
  return account?.machineId === "local" ? account : undefined;
}

function accountOf(directory: Directory, memberId: string, canLink: boolean) {
  const id = directory.members.find((m) => m.id === memberId)?.subscriptionId;
  const account = directory.subscriptions.find((s) => s.id === id);
  return canLink && account?.profileId ? account : undefined;
}

type SetupState = {
  canLink: boolean;
  paused: boolean;
  /** Whether the agent has a reachable line (connectedAgent). */
  reachable: (id: string) => boolean;
  panel: string | undefined;
  terminalId: string;
  terminalFrom: "chat" | "profile" | "messenger" | "setup";
  lineLive: (id: string) => void;
  open: (id: string, from: "setup") => void;
  setPanels: (update: (stack: string[]) => string[]) => void;
};

/**
 * The setup terminal: a letter held for its owner's action opens the agent's console once; when the console is
 * live again its held letters go out, and a console opened for that closes by itself. It reads the host's state
 * when it acts, so its callbacks stay the same.
 */
export function setupTerminal(now: () => SetupState) {
  let waiting: string | undefined;
  return {
    request(id: string) {
      const s = now();
      if (!s.canLink || s.paused || !s.reachable(id)) return;
      waiting = id;
      if (s.panel !== "terminal") s.open(id, "setup");
    },
    onState(state: string) {
      const s = now();
      if (state === "owner-action") {
        waiting = s.terminalId;
      } else if (state === "live" && waiting === s.terminalId) {
        waiting = undefined;
        s.lineLive(s.terminalId);
        if (s.terminalFrom === "setup") s.setPanels((stack) => (stack.at(-1) === "terminal" ? stack.slice(0, -1) : stack));
      }
    },
  };
}

/** The host's one setup terminal, fed with the state of this render. */
export function useSetupTerminal(state: SetupState) {
  const latest = useRef(state);
  latest.current = state;
  const [setup] = useState(() => setupTerminal(() => latest.current));
  return setup;
}
