import { useEffect, useState } from "react";
import type { Connection, Directory } from "@contract";
import { api, bounded } from "#api";

/** F100: what a computer says of a sign-in it holds: whose account (a digest), the mail and the plan. */
type Listed = { id: string; account?: string; mail?: string; plan?: string };
type Backend = (machineId?: string) => string;
type Known = ReadonlyMap<string, Listed>;
/** How long a computer is waited for: the record of a new sign-in waits for this answer. */
const ANSWER = 10_000;

const at = (s: Connection) => `${s.machineId}/${s.profileId}`;
const reachable = (team: Directory, s: Connection) =>
  !!s.profileId && team.machines.some((m) => m.online && m.id === s.machineId);

/** The sign-ins of `computers`, by computer and profile; a computer that does not answer adds none. */
async function ask(computers: readonly string[], backend: Backend): Promise<Known> {
  const known = new Map<string, Listed>();
  await Promise.all(
    [...new Set(computers)].map(async (machine) => {
      try {
        const signal = bounded(new AbortController().signal, ANSWER);
        const answer = await api<{ profiles?: Listed[] }>(backend(machine) + "/profiles", { signal });
        for (const p of answer.profiles ?? []) known.set(`${machine}/${p.id}`, p);
      } catch {
        // Nothing is said of its sign-ins.
      }
    }),
  );
  return known;
}

/** The records a new sign-in of `item` may turn out to be the same account as. */
export const sameKind = (team: Directory, item: Connection) =>
  team.subscriptions.filter(
    (s) => s.ownerId === item.ownerId && s.provider === item.provider && reachable(team, s),
  );

/** The record whose sign-in is of the account `profileId`, just connected for `item`, is of: the one on the same
 * computer before the others, so that a computer never has two of one account. */
export async function twinOf(team: Directory, item: Connection, profileId: string, backend: Backend) {
  const others = sameKind(team, item);
  const known = await ask([item.machineId!, ...others.map((s) => s.machineId!)], backend);
  const account = known.get(`${item.machineId}/${profileId}`)?.account;
  if (!account) return;
  // Every computer has a profile named "main": only the new sign-in itself is left out.
  const twins = others.filter(
    (s) => !(s.machineId === item.machineId && s.profileId === profileId) && known.get(at(s))?.account === account,
  );
  return twins.find((s) => s.machineId === item.machineId) ?? twins[0];
}

/** The subscriptions with the mail and the plan of each, for showing: `withNoTelemetry` keeps them out of the crew.
 * `join` is told at each reading whose account a record is. */
export function useSignIns(
  team: Directory,
  enabled: boolean,
  backend: Backend,
  join?: (accountOf: (s: Connection) => string | undefined) => void,
): Directory {
  const [known, store] = useState<Known>(new Map());
  const sources = JSON.stringify(team.subscriptions.filter((s) => reachable(team, s)).map(at));
  useEffect(() => {
    if (!enabled) return;
    let gone = false;
    const computers = (JSON.parse(sources) as string[]).map((source) => source.split("/")[0]!);
    void ask(computers, backend).then((found) => {
      if (gone) return;
      store(found);
      join?.((s) => found.get(at(s))?.account);
    });
    return () => {
      gone = true;
    };
  }, [enabled, sources, backend]);
  return {
    ...team,
    subscriptions: team.subscriptions.map((s) => {
      const { mail, plan } = known.get(at(s)) ?? {};
      return mail || plan ? { ...s, signIn: { mail, plan } } : s;
    }),
  };
}
