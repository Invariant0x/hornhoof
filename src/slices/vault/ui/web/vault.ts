import { createSeal, decrypt, encrypt, InvalidEnvelope, revision, unlock, type Seal } from "./cipher";

// What can be created. Records written before are still read: "wallet" is a legacy kind (a saved
// address), opened as an account; it is never created any more.
export const kinds = ["exchange", "api"] as const;
const stored = [...kinds, "wallet"] as const;
export type Kind = (typeof stored)[number];
export type Visible = { id: string; label: string; provider: string; type: Kind };
export type Card = Visible & { createdAt: number; revoked: boolean };
export type Input =
  | { type: "exchange"; label: string; login: string; password: string }
  | { type: "api"; label: string; key: string; readOnly: boolean };
export type Change = { type: "add"; entry: Input } | { type: "revoke" | "delete"; id: string };
export type CopyField = "login" | "password" | "key" | "address";
export type RequestCopy = { id: string; field: CopyField };
type Fields = { login: string; password: string } | { key: string } | { address: string };
type Entry = Omit<Card, "revoked"> & { fields: Fields | null };
export type InputIssue =
  | "label"
  | "login"
  | "password"
  | "apiKey"
  | "readOnly"
  | "duplicate"
  | "publicName";
export class InvalidInput extends Error {
  constructor(public issue: InputIssue) {
    super();
  }
}
export class CopyUnavailable extends Error {}
export class Expired extends Error {}

function identifier() {
  return Array.from(crypto.getRandomValues(new Uint8Array(16)), (n) =>
    n.toString(16).padStart(2, "0"),
  ).join("");
}
const hasText = (s: unknown, max: number): s is string =>
  typeof s === "string" && !!s.trim() && s.length <= max;
function fields(entry: Input): Fields {
  switch (entry.type) {
    case "exchange":
      if (!hasText(entry.login, 320)) throw new InvalidInput("login");
      if (!hasText(entry.password, 4096)) throw new InvalidInput("password");
      return { login: entry.login.trim(), password: entry.password };
    case "api":
      if (!hasText(entry.key, 8192)) throw new InvalidInput("apiKey");
      if (entry.readOnly !== true) throw new InvalidInput("readOnly");
      return { key: entry.key.trim() };
  }
}
function makeEntry(input: Input): Entry {
  const label = input.label.trim();
  if (!hasText(label, 64) || /[\r\n]/.test(label)) throw new InvalidInput("label");
  const values = fields(input);
  if (Object.values(values).some((value) => label.toLowerCase() === value.trim().toLowerCase()))
    throw new InvalidInput("publicName");
  return {
    id: identifier(),
    type: input.type,
    label,
    provider: label.toLowerCase(),
    createdAt: Date.now(),
    fields: values,
  };
}
function valid(entry: Entry) {
  if (
    !entry ||
    !stored.includes(entry.type) ||
    !hasText(entry.label, 64) ||
    typeof entry.id !== "string" ||
    !/^[0-9a-f]{32}$/.test(entry.id) ||
    entry.provider !== entry.label.toLowerCase() ||
    !Number.isSafeInteger(entry.createdAt) ||
    entry.createdAt <= 0 ||
    entry.createdAt > 8640000000000000
  )
    return false;
  const data = entry.fields;
  if (data === null) return true;
  if (!data || typeof data !== "object") return false;
  if (entry.type === "exchange")
    return "login" in data && hasText(data.login, 320) && hasText(data.password, 4096);
  if (entry.type === "api") return "key" in data && hasText(data.key, 8192);
  return "address" in data && hasText(data.address, 200);
}
function records(value: unknown): Entry[] {
  if (
    !Array.isArray(value) ||
    !value.every(valid) ||
    new Set(value.map((row) => row.id)).size !== value.length
  )
    throw new InvalidEnvelope();
  return value;
}
export function directory(cards: readonly Card[]): Visible[] {
  return cards
    .filter((c) => !c.revoked)
    .map(({ id, label, provider, type }) => ({ id, label, provider, type }));
}

export type Permit = { consume: () => Promise<void>; dispose: () => void };
export const copyWindow = 15_000;
// The secret is held only for this one confirmed action. It is never a
// prop, render value, return value or argument to a host callback.
function permit(text: string): Permit {
  const deadline = performance.now() + copyWindow;
  const dispose = () => {
    text = "";
  };
  async function consume() {
    const value = text;
    dispose();
    if (!value || performance.now() > deadline) throw new Expired();
    try {
      await navigator.clipboard.writeText(value);
    } catch {
      throw new CopyUnavailable();
    }
  }
  return { consume, dispose };
}

export class Vault {
  #seal: Seal;
  readonly blob: string;
  readonly cards: readonly Card[];
  private constructor(seal: Seal, blob: string, items: Entry[]) {
    this.#seal = seal;
    this.blob = blob;
    this.cards = items.map(({ id, provider, label, type, createdAt, fields }) => ({
      id,
      provider,
      label,
      type,
      createdAt,
      revoked: fields === null,
    }));
  }
  static async create(password: string, scope: string) {
    const seal = await createSeal(password, scope);
    return new Vault(seal, await encrypt(seal, [], 1), []);
  }
  static async open(password: string, blob: string, scope: string) {
    const { seal, value } = await unlock(password, blob, scope);
    return new Vault(seal, blob, records(value));
  }
  async change(event: Change) {
    const list = records(await decrypt(this.#seal, this.blob));
    if (event.type === "add") {
      const entry = makeEntry(event.entry);
      if (list.some((c) => c.type === entry.type && c.provider === entry.provider && c.fields !== null))
        throw new InvalidInput("duplicate");
      list.unshift(entry);
    } else {
      const index = list.findIndex((c) => c.id === event.id);
      if (index < 0) throw new InvalidEnvelope();
      if (event.type === "delete") list.splice(index, 1);
      else list[index]!.fields = null;
    }
    const blob = await encrypt(this.#seal, list, revision(this.blob) + 1);
    return new Vault(this.#seal, blob, list);
  }
  async authorize(password: string, request: RequestCopy) {
    const { value } = await unlock(password, this.blob, this.#seal.scope);
    const row = records(value).find((c) => c.id === request.id);
    if (!row?.fields) throw new InvalidEnvelope();
    const field = request.field;
    if (row.type === "exchange" && "login" in row.fields && (field === "login" || field === "password"))
      return permit(row.fields[field]);
    if (row.type === "api" && "key" in row.fields && field === "key") return permit(row.fields.key);
    if (row.type === "wallet" && "address" in row.fields && field === "address")
      return permit(row.fields.address);
    throw new InvalidEnvelope();
  }
}
