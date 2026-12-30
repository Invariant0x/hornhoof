import { expect, test, vi } from "vitest";
import type { Session } from "@contract";
import { ownerFor } from "../ui/web/signup";

type Owner = { session: Session; hydrate: () => Promise<void> };
const session = (name: string, email: string) => ({ user: { id: "captain", name, email, owner: true }, members: [] }) as unknown as Session;

test("a repeated confirmation registers one owner and sends no second profile edit", async () => {
  const held: { current?: Owner } = {};
  const register = vi.fn(async (): Promise<Owner> => ({ session: session("Ada", "ada@example.com"), hydrate: async () => {} }));
  const rename = vi.fn(async () => session("Ada", "ada@example.com"));
  const profile = { name: "Ada", email: "Ada@Example.com" };
  const first = await ownerFor(held, profile, { register, rename });
  const second = await ownerFor(held, profile, { register, rename });
  expect(second).toBe(first);
  expect(register).toHaveBeenCalledTimes(1);
  expect(rename).not.toHaveBeenCalled();
});

test("a retry with a changed name edits the profile of the same owner", async () => {
  const held: { current?: Owner } = {};
  const register = vi.fn(async (): Promise<Owner> => ({ session: session("Ada", "ada@example.com"), hydrate: async () => {} }));
  const rename = vi.fn(async () => session("Eve", "ada@example.com"));
  await ownerFor(held, { name: "Ada", email: "ada@example.com" }, { register, rename });
  const owner = await ownerFor(held, { name: "Eve", email: "ada@example.com" }, { register, rename });
  expect(register).toHaveBeenCalledTimes(1);
  expect(rename).toHaveBeenCalledTimes(1);
  expect(owner.session.user?.name).toBe("Eve");
});

test("a failed registration holds no owner, so the next press registers once", async () => {
  const held: { current?: Owner } = {};
  const register = vi
    .fn()
    .mockRejectedValueOnce(Object.assign(new Error("offline"), { status: 503 }))
    .mockResolvedValueOnce({ session: session("Ada", "ada@example.com"), hydrate: async () => {} });
  const ports = { register, rename: vi.fn() };
  await expect(ownerFor(held, { name: "Ada", email: "ada@example.com" }, ports)).rejects.toThrow();
  expect(held.current).toBeUndefined();
  await ownerFor(held, { name: "Ada", email: "ada@example.com" }, ports);
  expect(register).toHaveBeenCalledTimes(2);
  expect(held.current).toBeDefined();
});
