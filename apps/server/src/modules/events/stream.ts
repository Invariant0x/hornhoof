import type { ServerResponse } from 'node:http';
import type { FastifyInstance, FastifyRequest } from 'fastify';
import type { Ctx } from '../../app.js';
import { canReach, type Access } from '../../auth/access.js';
import { viewerOf } from '../../auth/agent-view.js';
import { requirePerson, type Person } from '../../auth/session.js';
import { ApiError, loggable } from '../../errors.js';
import type { StreamMessage } from './bus.js';
import { heardBy, heardInFull } from './stream-view.js';

/* What is said of a plan's sign-in, which goes only to the plan's owner. */
type OwnersOnly = Extract<StreamMessage, { type: 'subscription.signin' | 'subscription.connecting' }>;
const ownersOnly = (m: StreamMessage): m is OwnersOnly => m.type === 'subscription.signin' || m.type === 'subscription.connecting';

/* Whether a message is for this person at all, by where they reach and what is theirs. A task goes to everyone of the
   company, who sees all of its work; the rest that names a place goes where the person reaches. */
function isFor(m: StreamMessage, me: Person, access: Access): boolean {
  if ('spot' in m && m.type !== 'task' && !canReach(access, m.spot)) return false;
  /* It carries nothing, so every person's screens load the access that is theirs to see; a head acting for anyone sees
     none of it. */
  if (m.type === 'computer' && me.viaHead) return false;
  return !ownersOnly(m) || m.owner === me.id;
}

/* Who ended a stream: the other side, which is the browser or a hop in front of it; the person's access, signed out or
   disabled; a check of the person that failed, as of a database that did not answer; or the server as it closes. */
type Ending = 'page_left' | 'access_ended' | 'check_failed' | 'server_closing';
type End = (why: Ending, failure?: unknown) => void;

/* The end of one stream, and one line of the log that says why, how long it was open and over which way the page came, so
   that a page that showed no connection can be traced to its cause (#2262). */
function ends(req: FastifyRequest, res: ServerResponse): End {
  const since = Date.now();
  const { socket } = req.raw;
  let why: Ending = 'page_left';
  let failed: unknown;
  const said = () => {
    const broke = failed ?? socket.errored ?? undefined;
    const line = { why, openMs: Date.now() - since, overLink: req.overLink, ...(broke ? { err: loggable(broke) } : {}) };
    req.log[why === 'check_failed' ? 'warn' : 'info'](line, 'A stream closed.');
  };
  /* A page that left while the person was looked at closed before anything here listened: that is said at once. */
  if (res.destroyed) said();
  else res.on('close', said);
  return (because, failure) => {
    /* Looks overlap: the first one to end the stream says why. */
    if (res.writableEnded) return;
    [why, failed] = [because, failure];
    res.end();
  };
}

/* One Server-Sent Events stream per open page. What is said of an agent or its work goes only to people who see them. */
export function streamRoutes(app: FastifyInstance, ctx: Ctx): void {
  const open = new Set<End>();
  /* Before Fastify waits for requests to finish, since a stream never does. */
  app.addHook('preClose', async () => {
    for (const end of open) end('server_closing');
  });

  app.get('/api/stream', async (req, reply) => {
    let me = await requirePerson(req, ctx.db);
    let viewer = await viewerOf(ctx.db, me);
    const res = reply.raw;
    reply.hijack();
    const end = ends(req, res);
    /* Its page is gone already, as a tab hidden at once leaves (#2262): nothing is kept for it, no ping and no messages, which
       no end of it would ever stop. */
    if (res.destroyed) return;
    res.writeHead(200, { 'content-type': 'text/event-stream', 'cache-control': 'no-cache', connection: 'keep-alive', 'x-accel-buffering': 'no' });
    res.write(': connected\n\n');
    open.add(end);

    const send = (m: StreamMessage) => {
      if (!res.writableEnded) res.write(`data: ${JSON.stringify(m)}\n\n`);
    };
    /* Without the full view each message waits to be checked, one after the other, so they keep their order. A message that
       says the company changed may have moved who this person sees, so they look again before anything after it. */
    let checked: Promise<void> = Promise.resolve();
    const check = async (m: StreamMessage) => {
      if (m.type === 'org') await look();
      const heard = await heardBy(ctx.db, me.companyId, viewer, m);
      if (heard) send(heard);
    };
    const unsubscribe = ctx.bus.subscribe(me.companyId, m => {
      if (!isFor(m, me, viewer.access)) return;
      if (viewer.full) {
        const heard = heardInFull(viewer, m);
        if (heard) send(heard);
      } else checked = checked.then(() => check(m)).catch((err: unknown) => req.log.warn({ err }, 'A message of the stream was not checked, so it was not sent.'));
    });
    /* The ping keeps proxies from closing the stream and looks at the person again: a signed-out or disabled person stops
       hearing anything, and changed access applies from here on. A change of anyone's access looks at once. Looks overlap,
       as a change of access calls one beside the checks: each says who the person is unless one begun after it has said
       so already, so an older one that ends later never brings back what they saw before. */
    let begun = 0, said = 0;
    const look = async () => {
      const mine = ++begun;
      try {
        const person = await requirePerson(req, ctx.db);
        const seen = await viewerOf(ctx.db, person);
        if (mine > said) [me, viewer, said] = [person, seen, mine];
        return true;
      } catch (err) {
        if (err instanceof ApiError && err.status === 401) end('access_ended');
        else end('check_failed', err);
        return false;
      }
    };
    const ping = setInterval(() => {
      void look().then(ok => {
        if (ok) res.write(': ping\n\n');
      });
    }, ctx.config.streamPingMs);
    const stopLooking = ctx.bus.onAccessChange(me.companyId, () => void look());
    res.on('close', () => {
      clearInterval(ping);
      stopLooking();
      unsubscribe();
      open.delete(end);
    });
  });
}
