import type { PhoneProblem } from '@hornhoof/protocol';
import { inArray, isNull } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import { companyPhones, machines, people } from '../../db/schema.js';
import { saying } from '../../locales/index.js';
import { onAgent } from '../conversation/line.js';
import { insertTurn, pump } from '../conversation/queue.js';
import { operationsResponder } from '../nodes/machine-low-signal.js';
import { phoneLinks } from './presence.js';
import type { CompanyPhone } from './store.js';

/* Operations hears of a phone that its computer does not list ready, once its node had time to mend what it can: it looks for
   the adb server of the computer again and asks adb to reconnect an offline phone by itself, so a phone that is back within a
   few minutes is told to nobody. What stays is for a person or for the machine: the phone waits for its owner to allow
   debugging, its cable needs plugging in again, or the adb server of the computer stays away. Each phone is told once per
   reason while it stays, and again if the reason changes or it comes back and goes away once more. A computer that is offline
   is the business of the machine signals, not of this one. */

const GRACE_MS = 3 * 60_000;
type Episode = { since: number; told: boolean };
const episodes = new WeakMap<Ctx, Map<string, Episode>>();
const episodeKey = (phone: CompanyPhone, problem: PhoneProblem) => `${phone.id}\0${problem}`;

const CAUSE: Record<PhoneProblem, string> = {
  adb_down: 'the adb server of the computer did not answer, so none of its phones is listed. The node looks for that server again by itself and brings the phones back once it answers; what is left is the server on the computer, which stopped or was never started',
  unauthorized: 'the phone waits for its owner to allow USB debugging: the owner needs to unlock it and tap Allow on its screen',
  offline: 'adb lists the phone as offline and the node asked adb to reconnect it without success: the owner needs to plug the cable in again and unlock the phone',
  not_listed: 'adb on the computer does not list the phone at all: the cable may be out, a cable that only charges, or USB debugging switched off on the phone',
};

type Trouble = { phone: CompanyPhone; problem: PhoneProblem };

/* The phones whose trouble has stayed past its grace and was not told yet. */
function dueTroubles(ctx: Ctx, phones: CompanyPhone[], troubles: Map<string, PhoneProblem>): Trouble[] {
  const found = episodes.get(ctx) ?? new Map<string, Episode>();
  episodes.set(ctx, found);
  const now = ctx.clock();
  const current = new Set<string>();
  for (const phone of phones) {
    const problem = troubles.get(phone.id);
    if (!problem) continue;
    const key = episodeKey(phone, problem);
    current.add(key);
    if (!found.has(key)) found.set(key, { since: now, told: false });
  }
  for (const key of [...found.keys()]) if (!current.has(key)) found.delete(key);
  return phones.flatMap(phone => {
    const problem = troubles.get(phone.id);
    const episode = problem && found.get(episodeKey(phone, problem));
    return problem && episode && !episode.told && now - episode.since >= GRACE_MS ? [{ phone, problem }] : [];
  });
}

const markTold = (ctx: Ctx, due: Trouble[]) => {
  for (const { phone, problem } of due) {
    const episode = episodes.get(ctx)?.get(episodeKey(phone, problem));
    if (episode) episode.told = true;
  }
};

function promptFor(machine: string, due: Trouble[], owners: Map<string, string>): string {
  const lines = due.map(({ phone, problem }) => `- ${phone.name} (owner ${owners.get(phone.personId) ?? 'unknown'}): ${CAUSE[problem]}`);
  return (
    `Hornhoof: on ${machine}, these phones have not been listed ready by their computer for a few minutes:\n${lines.join('\n')}\n` +
    `The node already did what it can itself, and a phone comes back by itself once the cause is gone. Tell the owner of each phone, in plain words and with no commands, what to do on the phone or with its cable. ` +
    `Only where the adb server of the computer stays away, look at the computer with your Operations tools.`
  );
}

async function tellCompany(ctx: Ctx, companyId: string, due: Trouble[]): Promise<void> {
  const ops = await operationsResponder(ctx, companyId);
  if (!ops) return;
  const hosts = await ctx.db.select({ id: machines.id, hostname: machines.hostname }).from(machines).where(inArray(machines.id, [...new Set(due.map(({ phone }) => phone.machineId))]));
  const owners = new Map((await ctx.db.select({ id: people.id, name: people.name }).from(people).where(inArray(people.id, [...new Set(due.map(({ phone }) => phone.personId))]))).map(person => [person.id, person.name]));
  for (const { id, hostname } of hosts) {
    const here = due.filter(({ phone }) => phone.machineId === id);
    const label = `machine ${hostname}`;
    const prompt = promptFor(label, here, owners);
    await onAgent(ctx, ops.id, () =>
      insertTurn(ctx, {
        companyId,
        agentId: ops.id,
        prompt,
        createdBy: null,
        message: { personId: null, text: prompt, notification: { source: 'machine', tasks: [], detail: saying(words => words.notices.phoneTrouble(label)) } },
      }),
    );
    await pump(ctx, ops.id);
    markTold(ctx, here);
  }
}

/* One look at every phone of every company, once a minute: its node is asked what adb lists, which is also what makes an
   offline phone be asked to reconnect while nobody looks at the phones page. */
export async function tellOfPhoneTrouble(ctx: Ctx): Promise<void> {
  const phones = await ctx.db.select().from(companyPhones).where(isNull(companyPhones.removedAt));
  if (!phones.length) return;
  const links = await phoneLinks(ctx, phones);
  const troubles = new Map<string, PhoneProblem>();
  for (const phone of phones) {
    const link = links.get(phone.id);
    if (link?.connection === 'not_connected' && link.problem) troubles.set(phone.id, link.problem);
  }
  const due = dueTroubles(ctx, phones, troubles);
  for (const companyId of new Set(due.map(({ phone }) => phone.companyId))) await tellCompany(ctx, companyId, due.filter(({ phone }) => phone.companyId === companyId));
}
