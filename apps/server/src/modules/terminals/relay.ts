import type { WebSocket } from 'ws';
import { sameNode, type NodeIdentity, type TerminalMessage } from '../nodes/hub.js';
import { InputLine } from './input-rights.js';

/* Who watches which agent, through the node that shows its session. */
export type View = { socket: WebSocket; node: NodeIdentity; agentId: string; personId: string };

/* What a person typed counts for this long: the prompt they sent opens its turn right after. */
const TYPED_MS = 60_000;
/* An Enter pressed in a running turn counts for as long as a turn may run: what it sent may wait in the program's queue
   until that turn ends. An agent keeps only its last few. */
const PRESSED_MS = 2 * 3_600_000;
const MAX_PRESSED = 8;

type Pressed = { jobId: string; personId: string; node: NodeIdentity; at: number };

/* Why Hornhoof opened no turn for what a program took: another turn ran, or the words are tied to nobody. */
/* machine_updating: the machine the program runs on installs a build now, so no turn opens there until it is done. */
export type TurnRefusal = 'busy' | 'unknown_words' | 'machine_updating';

/* How a view ends, as the browser hears it. */
export const CLOSE = {
  exit: [1000, 'exit'],
  noTerminal: [4404, 'no_terminal'],
  nodeOffline: [4410, 'node_offline'],
  noAccess: [4403, 'no_access'],
  stopping: [1001, 'stopping'],
} as const;

/* Who ended a view: Hornhoof by its own rule, the node that showed it or went away, or else the browser or the network. */
export type Closer = 'server' | 'node' | 'browser_or_network';

/* What the log keeps of a view that closed: never a word of what it showed. */
export type Closing = { code: number; reason: string; by: Closer; secondsSinceNodeFrame: number | null };
const REASON_LOGGED = 64;

const fresh = (pressed: Pressed) => Date.now() - pressed.at < PRESSED_MS;

/* Browsers watching agents' terminals, each tied to the node that shows the session. */
export class TerminalRelay {
  private readonly views = new Map<string, View>();
  private readonly typed = new Map<string, { personId: string; node: NodeIdentity; at: number }>();
  private readonly pressed = new Map<string, Pressed[]>();
  private readonly refused = new Map<string, TurnRefusal>();
  private readonly writers = new Map<string, { personId: string; node: NodeIdentity }>();
  private readonly lines = new Map<string, InputLine>();
  private readonly ending = new WeakMap<WebSocket, { by: Closer; close: readonly [number, string] }>();
  private readonly heard = new WeakMap<WebSocket, number>();

  /* Closes a view, keeping who closed it and how for the log. */
  end(socket: WebSocket, close: readonly [number, string], by: Closer = 'server'): void {
    if (!this.ending.has(socket)) this.ending.set(socket, { by, close });
    socket.close(close[0], close[1]);
  }

  /* How a socket that closed with this code ended. A close Hornhoof began is told as it began, whatever answered it. */
  closing(socket: WebSocket, code: number, reason: string): Closing {
    const began = this.ending.get(socket);
    const heard = this.heard.get(socket);
    const secondsSinceNodeFrame = heard === undefined ? null : Math.round((Date.now() - heard) / 1000);
    if (began) return { code: began.close[0], reason: began.close[1], by: began.by, secondsSinceNodeFrame };
    return { code, reason: reason.slice(0, REASON_LOGGED), by: 'browser_or_network', secondsSinceNodeFrame };
  }

  add(termId: string, view: View): void {
    this.views.set(termId, view);
  }

  /* The view if it was still open. */
  remove(termId: string): View | undefined {
    const view = this.views.get(termId);
    this.views.delete(termId);
    return view;
  }

  /* Only the node that shows a view writes to it. */
  fromNode(id: NodeIdentity, msg: TerminalMessage): void {
    const view = this.views.get(msg.termId);
    if (!view || !sameNode(view.node, id)) return;
    this.heard.set(view.socket, Date.now());
    if (msg.type === 'term.data') {
      view.socket.send(JSON.stringify({ type: 'data', data: msg.data }));
      return;
    }
    if (msg.type === 'term.program') {
      view.socket.send(JSON.stringify({ type: 'program', running: msg.running, ...(msg.asleep ? { asleep: true } : {}) }));
      return;
    }
    this.views.delete(msg.termId);
    this.end(view.socket, CLOSE.exit, 'node');
  }

  nodeGone(id: NodeIdentity): void {
    for (const [termId, view] of this.views) {
      if (!sameNode(view.node, id)) continue;
      this.views.delete(termId);
      this.end(view.socket, CLOSE.nodeOffline, 'node');
    }
  }

  /* A person pressed Enter in the agent's terminal, which the node shows. */
  typing(agentId: string, personId: string, node: NodeIdentity): void {
    this.typed.set(agentId, { personId, node, at: Date.now() });
  }

  /* The input line of the agent's program, as all its terminals made it. */
  inputLine(agentId: string): InputLine {
    let line = this.lines.get(agentId);
    if (!line) this.lines.set(agentId, (line = new InputLine()));
    return line;
  }

  /* A person typed words in the agent's terminal, which may stay there unsent. */
  wrote(agentId: string, personId: string, node: NodeIdentity): void {
    this.writers.set(agentId, { personId, node });
  }

  /* The person who last typed words in the agent's terminal on this node, for as long as this server has run. */
  lastWriter(node: NodeIdentity, agentId: string): string | null {
    const last = this.writers.get(agentId);
    return last && sameNode(last.node, node) ? last.personId : null;
  }

  /* The person who pressed Enter in the agent's terminal on this node just now, if anyone did. One Enter opens one turn:
     the next prompt needs a new one. */
  takeTyped(node: NodeIdentity, agentId: string): string | null {
    const last = this.typed.get(agentId);
    if (!last || !sameNode(last.node, node) || Date.now() - last.at >= TYPED_MS) return null;
    this.typed.delete(agentId);
    return last.personId;
  }

  /* An Enter that waited to open a turn and opens none now, and the person who pressed it if it still counted. */
  drop(agentId: string): string | null {
    const last = this.typed.get(agentId);
    this.typed.delete(agentId);
    return last && Date.now() - last.at < TYPED_MS ? last.personId : null;
  }

  /* A person pressed Enter in the agent's running turn. The program may take it into that turn, or queue it for after. */
  pressedIn(agentId: string, jobId: string, personId: string, node: NodeIdentity): void {
    const kept = (this.pressed.get(agentId) ?? []).filter(fresh);
    kept.push({ jobId, personId, node, at: Date.now() });
    this.pressed.set(agentId, kept.slice(-MAX_PRESSED));
  }

  /* The person whose Enter in this turn sent words its node saw queued, the latest first. One Enter opens one turn. */
  takePressed(node: NodeIdentity, agentId: string, jobId: string): string | null {
    const kept = this.pressed.get(agentId) ?? [];
    const at = kept.findLastIndex(p => p.jobId === jobId && sameNode(p.node, node) && fresh(p));
    if (at < 0) return null;
    const [taken] = kept.splice(at, 1);
    if (!kept.length) this.pressed.delete(agentId);
    return taken!.personId;
  }

  refuse(agentId: string, reason: TurnRefusal): void {
    this.refused.set(agentId, reason);
  }

  /* A new turn of the agent ended what its window says about the last one it could not open. */
  turnBegan(agentId: string): void {
    this.refused.delete(agentId);
  }

  refusal(agentId: string): TurnRefusal | null {
    return this.refused.get(agentId) ?? null;
  }

  stop(): void {
    for (const view of this.views.values()) this.end(view.socket, CLOSE.stopping);
    this.views.clear();
  }
}
