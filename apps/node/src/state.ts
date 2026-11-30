import { chmodSync, existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { PROVIDER_IDS, type ProviderId } from '@hornhoof/protocol';
import { z } from 'zod';

/* What the installer wrote: where Hornhoof is, the id it named this node by, the plan's program and the node's key. No
   provider: the machine's own node, which has no plan. */
export type NodeState = { server: string; subscriptionId: string; provider: ProviderId | null; key: string };

const State = z.object({ server: z.string().url(), subscriptionId: z.string().min(1), provider: z.enum(PROVIDER_IDS).nullable(), key: z.string().min(16) });

export const dataDir = (): string => process.env.HORNHOOF_DATA || '/data';

function readJson(path: string): unknown {
  try {
    return JSON.parse(readFileSync(path, 'utf8'));
  } catch {
    return null;
  }
}

function writePrivate(path: string, data: unknown): void {
  writeFileSync(path, JSON.stringify(data, null, 2) + '\n', { mode: 0o600 });
  chmodSync(path, 0o600);
}

export function readState(dir: string): NodeState | null {
  const parsed = State.safeParse(readJson(join(dir, 'node.json')));
  return parsed.success ? parsed.data : null;
}

/* The front of the node's own computer, which the installer names for a node it puts on that front's network: the node
   goes there, whatever address its container has. node.json keeps the address it joined through, which an installer that
   knows no such name puts it back on. */
export function atFront(state: NodeState | null, front = process.env.HORNHOOF_FRONT_URL): NodeState | null {
  return state && front && /^https?:\/\/\S+$/.test(front) && URL.canParse(front) ? { ...state, server: front } : state;
}

export function writeState(dir: string, state: NodeState): void {
  writePrivate(join(dir, 'node.json'), State.parse(state));
}

/* After Hornhoof removes the subscription the node keeps the container alive but does nothing. */
export function markRemoved(dir: string): void {
  writeFileSync(join(dir, 'removed'), new Date().toISOString() + '\n');
}

export const isRemoved = (dir: string): boolean => existsSync(join(dir, 'removed'));

/* Which work folder each agent session lives in, so a resumed session sees its own files. */
export function readSessions(dir: string): Record<string, string> {
  const data = readJson(join(dir, 'sessions.json'));
  return data && typeof data === 'object' ? (data as Record<string, string>) : {};
}

export function rememberSession(dir: string, sessionId: string, workDir: string): void {
  writePrivate(join(dir, 'sessions.json'), { ...readSessions(dir), [sessionId]: workDir });
}
