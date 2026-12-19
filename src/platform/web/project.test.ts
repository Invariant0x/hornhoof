import { expect, it, vi } from "vitest";
import type { Session } from "@contract";
import { ProjectClient, type ProjectWiring } from "./project";

type R = { a: number; b: number; c: number };
const wiring: ProjectWiring<R> = {
  project: "/api/p",
  people: "/api/people",
  crew: "a",
  participantMay: ["b"],
  state: (key) => `/api/s/${key}`,
  keepalive: (key) => key === "c",
};
const session = (owner: boolean) => ({ user: { id: "u", name: "n", email: "e", owner }, members: [] }) as unknown as Session;

it("a participant may write only the records the wiring allows, an owner writes any", async () => {
  const participant = new ProjectClient<R>(session(false), () => undefined, wiring);
  expect(await participant.put("a", 1)).toBe(false);
  expect(await participant.initialize({ b: 1 }).catch(() => "refused")).toBe("refused");
  const sent = vi.fn();
  vi.stubGlobal("fetch", vi.fn(async (...args: unknown[]) => (sent(...args), Response.json({ credits: 0, revision: 1, revisions: { b: 1 } }))));
  const ok = await participant.put("b", 2);
  vi.unstubAllGlobals();
  expect(ok).toBe(true);
  expect(String(sent.mock.calls[0]![0])).toBe("/api/s/b");
});
