import { expect, test, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { LocaleProvider } from "#locale";
import { createSeal, encrypt, revision, unlock, storageName } from "../ui/web/cipher";
import { repository } from "../ui/web/storage";
import { Vault, directory } from "../ui/web/vault";
import View from "../ui/web/view";
const password = "fixture vault passphrase only";
const scope = "account:fixture";

test("AES-GCM authenticates revision and user, rotates IV and rejects bad passwords and bytes", async () => {
  const seal = await createSeal(password, scope);
  expect(seal.key.extractable).toBe(false);
  expect(seal.key.algorithm).toMatchObject({ name: "AES-GCM", length: 256 });
  const value = [{ text: "Fixture entry" }];
  const a = await encrypt(seal, value, 1),
    b = await encrypt(seal, value, 2);
  expect(revision(b)).toBe(2);
  expect(atob(a).slice(21, 33)).not.toBe(atob(b).slice(21, 33));
  expect((await unlock(password, b, scope)).value).toEqual(value);
  await expect(unlock("invalid", a, scope)).rejects.toThrow();
  await expect(unlock(password, a, "account:other")).rejects.toThrow();
  const bytes = atob(a);
  await expect(
    unlock(password, btoa(bytes.slice(0, 4) + String.fromCharCode(2) + bytes.slice(5)), scope),
  ).rejects.toThrow();
  await expect(
    unlock(
      password,
      btoa(bytes.slice(0, -1) + String.fromCharCode(bytes.charCodeAt(bytes.length - 1) ^ 1)),
      scope,
    ),
  ).rejects.toThrow();
});

test("offline commits only ciphertext, rejects stale writes and never publishes credentials", async () => {
  const data = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => data.get(key) ?? null,
    setItem: (key: string, value: string) => data.set(key, value),
  });
  try {
    const store = repository({}),
      signal = new AbortController().signal;
    const start = await store.read(signal);
    const created = await Vault.create(password, store.scope);
    const initial = await store.commit(start, created.blob, signal);
    const account = {
      type: "exchange",
      label: "Anywhere",
      login: "fixture username",
      password: "fixture secret value",
    } as const;
    const changed = await created.change({ type: "add", entry: account });
    await store.commit(initial, changed.blob, signal);
    await expect(store.commit(initial, changed.blob, signal)).rejects.toThrow();
    expect([...data.keys()]).toEqual([storageName]);
    const saved = (await store.read(signal)).blob!;
    for (const text of [password, account.label, account.login, account.password])
      expect(atob(saved)).not.toContain(text);
    const open = await Vault.open(password, saved, store.scope);
    const id = open.cards[0]!.id;
    expect(directory(open.cards)).toEqual([
      { id, label: "Anywhere", type: "exchange", provider: "anywhere" },
    ]);
    expect(JSON.stringify(open.cards)).not.toContain("fixture");
    const clipboard = vi.fn().mockResolvedValue(undefined);
    vi.stubGlobal("navigator", { clipboard: { writeText: clipboard } });
    await expect(open.authorize("invalid", { id, field: "password" })).rejects.toThrow();
    const permit = await open.authorize(password, { id, field: "password" });
    expect(clipboard).not.toHaveBeenCalled();
    await permit.consume();
    await expect(permit.consume()).rejects.toThrow();
    expect(clipboard).toHaveBeenCalledTimes(1);
    expect(clipboard).toHaveBeenCalledWith(account.password);
    const revoked = await open.change({ type: "revoke", id });
    expect(directory(revoked.cards)).toEqual([]);
    expect((await unlock(password, revoked.blob, store.scope)).value).toMatchObject([
      { id, fields: null },
    ]);
    expect((await revoked.change({ type: "delete", id })).cards).toHaveLength(0);
  } finally {
    vi.unstubAllGlobals();
  }
});

test("key access requires explicit confirmation", async () => {
  const open = await Vault.create(password, scope);
  const entry = { type: "api", label: "Reporting", key: "fixture API only", readOnly: false } as const;
  await expect(open.change({ type: "add", entry })).rejects.toMatchObject({ issue: "readOnly" });
  const withKey = await open.change({ type: "add", entry: { ...entry, readOnly: true } });
  expect(withKey.cards.map((c) => c.type)).toEqual(["api"]);
  expect(JSON.stringify(withKey.cards)).not.toContain(entry.key);
});

test("a vault saved before, with a wallet and an exchange entry, still opens as accounts and keeps its data", async () => {
  const seal = await createSeal(password, scope);
  const old = (id: string, type: string, label: string, fields: object | null) => ({
    id,
    type,
    label,
    provider: label.toLowerCase(),
    createdAt: 1_700_000_000_000,
    fields,
  });
  const address = "0x" + "ab".repeat(20);
  const blob = await encrypt(
    seal,
    [
      old("a".repeat(32), "wallet", "Old wallet", { address }),
      old("b".repeat(32), "exchange", "Old exchange", { login: "fixture user", password: "fixture secret" }),
      old("c".repeat(32), "wallet", "Revoked wallet", null),
    ],
    4,
  );
  const open = await Vault.open(password, blob, scope);
  expect(open.cards.map((c) => [c.label, c.type, c.revoked])).toEqual([
    ["Old wallet", "wallet", false],
    ["Old exchange", "exchange", false],
    ["Revoked wallet", "wallet", true],
  ]);
  expect(JSON.stringify(open.cards)).not.toContain(address);
  const clipboard = vi.fn().mockResolvedValue(undefined);
  vi.stubGlobal("navigator", { clipboard: { writeText: clipboard } });
  try {
    await (await open.authorize(password, { id: "a".repeat(32), field: "address" })).consume();
    expect(clipboard).toHaveBeenCalledWith(address);
    // The old entries can still be revoked and deleted, and new entries are added next to them.
    const added = await open.change({
      type: "add",
      entry: { type: "exchange", label: "New account", login: "fixture login", password: "fixture secret 2" },
    });
    expect(added.cards).toHaveLength(4);
    expect((await added.change({ type: "delete", id: "a".repeat(32) })).cards).toHaveLength(3);
  } finally {
    vi.unstubAllGlobals();
  }
});

test("hosted vault sends only the sealed envelope and expected revision, and never falls back offline", async () => {
  const local = vi.fn();
  vi.stubGlobal("localStorage", { getItem: local, setItem: local });
  const fetcher = vi
    .fn()
    .mockResolvedValueOnce(Response.json({ revision: 0, blob: null }))
    .mockResolvedValueOnce(Response.json({ revision: 1 }))
    .mockResolvedValueOnce(Response.json({}, { status: 409 }));
  vi.stubGlobal("fetch", fetcher);
  try {
    const repo = repository({ hosted: true, accountId: "member-a" });
    const signal = new AbortController().signal;
    const before = await repo.read(signal);
    const created = await Vault.create(password, repo.scope);
    await repo.commit(before, created.blob, signal);
    const [path, request] = fetcher.mock.calls[1]!;
    expect(path).toBe("/api/workspace/vault/blob");
    expect(request.headers.get("X-Vault-Account")).toBe("member-a");
    expect(JSON.parse(request.body)).toEqual({ revision: 0, blob: created.blob });
    await expect(repo.commit(before, created.blob, signal)).rejects.toThrow();
    expect(local).not.toHaveBeenCalled();
  } finally {
    vi.unstubAllGlobals();
  }
});

test("the initial screen is private and localized", () => {
  const html = renderToStaticMarkup(
    <LocaleProvider initial="pt-BR">
      <View hosted accountId="member" />
    </LocaleProvider>,
  );
  expect(html).toContain("Cofre");
  expect(html).not.toMatch(/Demo|Демо|member/);
});
