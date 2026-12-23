// What the two halves of the screen share: the list of this computer's phones above and the project's registry below.
import { createContext, useCallback, useEffect, useState, type ReactNode } from "react";
import { useCopy } from "#locale";
import {
  add,
  allow,
  lend,
  offered,
  parseApps,
  problem,
  registered,
  type Device,
  type Offered,
  type Registered,
} from "./client";
import { copy, type Words } from "./copy";
import type { ShelfProps } from "./Phones";

/** The one lost record of the person and the one listed phone it may be added from. */
export type Again = { phone: Registered; device: string };
export type Said = { id: string; text: string; error?: boolean };
/** A detected ready phone (on this computer or a connected machine) that is not yet in the project. */
export type Candidate = {
  ref: string;
  model: string | null;
  wireless: boolean;
  remote: boolean;
  order?: number;
};
export type Shared = Omit<ShelfProps, "paused"> & {
  offered: Offered[];
  /** The phones of this computer that are offered to the registry. */
  toAdd: Device[];
  /** Unified choice of detected ready phones from this computer and connected machines. */
  candidates: Candidate[];
  off: boolean;
  onAdd: (ref: string, name: string) => Promise<Registered | undefined>;
  refresh: () => void;
  show: (devices: Device[] | undefined) => void;
};
const nothing = () => undefined;
const nothingAsync = async () => undefined;
const EMPTY: Shared = {
  phones: [],
  offered: [],
  busy: "",
  onLend: nothing,
  onSave: nothing,
  onAdd: nothingAsync,
  toAdd: [],
  candidates: [],
  off: false,
  refresh: nothing,
  show: nothing,
};
export const Book = createContext<Shared>(EMPTY);

// The server names no phone by one id in both lists, so a phone is told by its kind: model and how it is plugged in. While
// the registry has fewer phones of a kind online than are listed, every listed one of that kind is offered: which of them
// is missing cannot be told, and adding a phone again is harmless.
const alike = (a: Device, b: Device) => a.model === b.model && a.wireless === b.wireless;
const recorded = (device: Device) => (phone: Registered) =>
  phone.machine === null &&
  phone.online &&
  phone.model === device.model &&
  phone.transport === (device.wireless ? "wifi" : "usb");

export function toAdd(devices: Device[] | undefined, phones: Registered[] | undefined): Device[] {
  if (!devices || !phones) return [];
  const ready = devices.filter((device) => device.status === "device");
  return ready.filter(
    (device) => ready.filter((other) => alike(device, other)).length > phones.filter(recorded(device)).length,
  );
}
/** A record the server no longer knows by any listed phone is added again with one press, if nothing can be mistaken. */
export function againOf(devices: Device[] | undefined, phones: Registered[] | undefined): Again | undefined {
  const lost = phones?.filter((phone) => phone.problem === "unrecognized") ?? [];
  const free = toAdd(devices, phones);
  const [phone] = lost;
  const [device] = free;
  return phone && device && lost.length === 1 && free.length === 1 ? { phone, device: device.id } : undefined;
}
/** Builds a deduplicated choice list of ready phones from this computer and connected machines. */
export function candidatesOf(local: Device[], remote: Offered[], again?: Again): Candidate[] {
  const seen = new Set<string>();
  const raw: Candidate[] = [];
  for (const device of local) {
    if (again?.device === device.id || seen.has(device.id)) continue;
    seen.add(device.id);
    raw.push({ ref: device.id, model: device.model, wireless: device.wireless, remote: false });
  }
  for (const offer of remote) {
    if (seen.has(offer.ref)) continue;
    seen.add(offer.ref);
    raw.push({ ref: offer.ref, model: offer.model, wireless: offer.transport === "wifi", remote: true });
  }
  const key = (c: Candidate) => `${c.model ?? ""}\0${c.wireless ? 1 : 0}\0${c.remote ? 1 : 0}`;
  const totals = new Map<string, number>();
  for (const c of raw) totals.set(key(c), (totals.get(key(c)) ?? 0) + 1);
  const counts = new Map<string, number>();
  return raw.map((c) => {
    const k = key(c);
    if ((totals.get(k) ?? 0) <= 1) return c;
    const order = (counts.get(k) ?? 0) + 1;
    counts.set(k, order);
    return { ...c, order };
  });
}
/** The server keeps one record per phone: an answer with another id says that another phone was connected. */
export async function addAgain({ phone, device }: Again, words: Words): Promise<string | undefined> {
  const added = await add(device, phone.name);
  return added.id === phone.id ? undefined : words.otherPhone;
}

/** What is in the list, whatever its order: the list is polled and comes as a new array every time. */
const contents = (devices: Device[] | undefined) =>
  JSON.stringify((devices ?? []).map((d) => [d.id, d.status, d.model, d.wireless]).sort());
/** The records, and the list of this computer's phones they were read with. */
type Known = { phones: Registered[]; devices?: Device[] };

/** Merges a server-returned phone into the registry list without creating duplicates. */
function upsertPhone(phones: Registered[], added: Registered): Registered[] {
  const exists = phones.some((p) => p.id === added.id);
  return exists ? phones.map((p) => (p.id === added.id ? added : p)) : [...phones, added];
}

/** The records of the registry and the phones the machines report, read again when something may have changed them. */
function useRecords(paused: boolean, devices: Device[] | undefined) {
  const [known, setKnown] = useState<Known>({ phones: [] });
  const [reported, setReported] = useState<Offered[]>([]);
  const [attempt, setAttempt] = useState(0);
  const list = contents(devices);
  useEffect(() => {
    if (paused) return;
    const ctrl = new AbortController();
    // A read that fails changes nothing: what is on the screen, with what was typed into it, stays.
    registered(ctrl.signal)
      .then((r) => setKnown({ phones: r.phones, devices }))
      .catch(nothing);
    offered(ctrl.signal).then(setReported).catch(nothing);
    return () => ctrl.abort();
  }, [paused, attempt, list]);
  const reread = useCallback(() => setAttempt((n) => n + 1), []);
  const noteAdded = useCallback((ref: string, added: Registered) => {
    if (added?.id) {
      setKnown((prev) => ({ ...prev, phones: upsertPhone(prev.phones, added) }));
    }
    setReported((prev) => prev.filter((o) => o.ref !== ref));
  }, []);
  return { known, reported, reread, noteAdded };
}

/** What the person of a phone does with the registry, and what the screen says of it. */
export function useRegistry(paused: boolean, devices: Device[] | undefined, words: Words): Shared {
  const { known, reported, reread, noteAdded } = useRecords(paused, devices);
  const [busy, setBusy] = useState("");
  const [notice, setNotice] = useState<Said>();
  const run = async (id: string, work: () => Promise<string | undefined>) => {
    setBusy(id);
    try {
      const text = await work();
      setNotice(text ? { id, text } : undefined);
    } catch (error) {
      setNotice({ id, text: words[problem(error)], error: true });
    } finally {
      setBusy("");
      reread();
    }
  };
  const quietly = (id: string, work: () => Promise<unknown>, done?: string) =>
    void run(id, () => work().then(() => done));
  const addPhone = async (ref: string, name: string): Promise<Registered | undefined> => {
    setBusy(ref);
    try {
      const added = await add(ref, name);
      noteAdded(ref, added);
      setNotice({ id: added?.id || ref, text: words.added });
      return added;
    } catch (error) {
      setNotice({ id: ref, text: words[problem(error)], error: true });
      return undefined;
    } finally {
      setBusy("");
      reread();
    }
  };
  const save = (id: string, text: string) => {
    const { apps, bad, tooMany } = parseApps(text);
    if (bad.length) return setNotice({ id, text: `${words.appsBad} ${bad.join(", ")}`, error: true });
    if (tooMany) return setNotice({ id, text: words.appsMany, error: true });
    quietly(id, () => allow(id, apps), words.appsSaved);
  };
  // Judged by the list the records were read with, so that a card keeps its typed name while they are read again; a phone
  // that has gone since is not offered.
  const ready = new Set(devices?.filter((d) => d.status === "device").map((d) => d.id));
  const localToAdd = toAdd(known.devices, known.phones).filter((d) => ready.has(d.id));
  const again = againOf(known.devices, known.phones);
  const activeAgain = again && ready.has(again.device) ? again : undefined;
  return {
    phones: known.phones,
    offered: reported,
    busy,
    notice,
    toAdd: localToAdd,
    candidates: candidatesOf(localToAdd, reported, activeAgain),
    again: activeAgain,
    off: paused || busy !== "",
    onLend: (id, lending) => quietly(id, () => lend(id, lending)),
    onSave: save,
    onAdd: addPhone,
    onAgain: (one) => void run(one.phone.id, () => addAgain(one, words)),
    refresh: reread,
    show: nothing,
  };
}

/** Holds what both halves share: the upper one tells the list of phones it shows, the lower one reads the registry. */
export function Project({ paused = false, children }: { paused?: boolean; children: ReactNode }) {
  const [devices, show] = useState<Device[]>();
  const shared = useRegistry(paused, devices, useCopy(copy));
  return <Book.Provider value={{ ...shared, show }}>{children}</Book.Provider>;
}
