import { TERM_CHUNK } from '@hornhoof/protocol';
import type { WebSocket } from 'ws';
import { z } from 'zod';
import type { Ctx } from '../../app.js';
import type { NodeIdentity } from '../nodes/hub.js';
import { CLOSE } from './relay.js';

export const cols = z.coerce.number().int().min(10).max(500);
export const rows = z.coerce.number().int().min(4).max(200);
const FromBrowser = z.discriminatedUnion('type', [
  z.object({ type: z.literal('input'), data: z.string().min(1).max(TERM_CHUNK) }),
  z.object({ type: z.literal('resize'), cols, rows }),
]);
export type BrowserFrame = z.infer<typeof FromBrowser>;

type Close = readonly [number, string];

/* Keys and sizes do not wait for a change of access to be told, nor for the next look. */
const KEYS_LOOK_MS = 1000;

/* Sends a protocol ping while the view is open so proxies and NAT mappings keep idle terminal sockets alive. */
function pingOpen(socket: WebSocket): void {
  if (socket.readyState === 1) socket.ping();
}

/* A view the person may no longer have, or the node cannot show, ends for good: the browser does not try it again. */
const final = ([code]: Close) => code === CLOSE.noAccess[0] || code === CLOSE.noTerminal[0];

/* The node hears once that a view ended, and whether for good. */
function closeOnNode(ctx: Ctx, termId: string, node: NodeIdentity, forGood: boolean): void {
  if (ctx.terminals.remove(termId)) ctx.hub.send(node, { type: 'term.close', termId, ...(forGood ? { final: true as const } : {}) });
}

/* One look at a time, as a look can take longer than a ping, and those that ask meanwhile share the one after it: what runs
   may have read from before they asked. */
function oneAtATime(lookNow: () => Promise<void>, goesOn: () => boolean): () => Promise<void> {
  let running: Promise<void> | null = null;
  let waiting: Promise<void> | null = null;
  const look = (): Promise<void> => {
    if (!running) {
      running = lookNow().finally(() => { running = null; });
      return running;
    }
    waiting ??= running.then(() => {
      waiting = null;
      return goesOn() ? look() : undefined;
    });
    return waiting;
  };
  return look;
}

/* An open view goes on only as long as what let it open still holds. It looks on every ping and at once when anyone's access
   changes, and ends with nothing more going out: why says how it ends, or nothing while it may go on. What comes back tells
   whether a frame of the browser may still go to the node. */
export function keepLooking(ctx: Ctx, socket: WebSocket, { termId, node, companyId }: { termId: string; node: NodeIdentity; companyId: string }, why: () => Promise<Close | null>): () => Promise<boolean> {
  let open = true;
  let looked = Date.now();
  let wantsPing = false;
  const lookNow = async () => {
    looked = Date.now();
    const close: Close | null = await why().catch((): Close => CLOSE.noAccess);
    if (!close || !open) return;
    open = false;
    closeOnNode(ctx, termId, node, final(close));
    ctx.terminals.end(socket, close);
  };
  const ping = () => {
    if (!wantsPing || !open) return;
    wantsPing = false;
    pingOpen(socket);
  };
  const look = oneAtATime(lookNow, () => open);
  const check = setInterval(() => {
    wantsPing = true;
    void look().then(ping);
  }, ctx.config.streamPingMs);
  const stopLooking = ctx.bus.onAccessChange(companyId, () => void look());
  socket.on('close', () => {
    open = false;
    clearInterval(check);
    stopLooking();
    closeOnNode(ctx, termId, node, false);
  });
  return async () => {
    if (open && Date.now() - looked >= KEYS_LOOK_MS) await look();
    return open;
  };
}

const parsed = (raw: unknown): unknown => {
  try {
    return JSON.parse(String(raw));
  } catch {
    return null;
  }
};

/* What a browser sends goes on in the order it came, as one frame may wait for what comes before the keys. Anything else is
   dropped. Only a leading app passes keys on: on a short way back to lead a frame waits for lead and goes on then, and one
   that lead does not come back for is dropped, so no key reaches a node past the checks of the machine that leads. */
export function followFrames(ctx: Ctx, socket: WebSocket, frame: (data: BrowserFrame) => Promise<void>): void {
  let frames = Promise.resolve();
  socket.on('message', raw => {
    const msg = FromBrowser.safeParse(parsed(raw));
    if (!msg.success) return;
    frames = frames
      .then(async () => {
        if (await ctx.mode.leads()) await frame(msg.data);
      })
      .catch(err => ctx.log.error({ error: String(err) }, 'What a browser sent to a terminal could not go on.'));
  });
}
