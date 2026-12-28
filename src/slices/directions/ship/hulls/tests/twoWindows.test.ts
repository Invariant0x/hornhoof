import { afterEach, expect, it, vi } from "vitest";
import { selectHull } from "../ui/web/client";

afterEach(() => vi.unstubAllGlobals());

const pick = { hullId: "keel", hullVersion: "1", expectedRevision: 0 };
const state = (hullId: string | null, revision: number) => ({ revision, binding: hullId ? { hullId, hullVersion: "1" } : null });
const conflict = () => Response.json({ error: "no", code: "revision_conflict" }, { status: 409 });

/** The server as the second window finds it: the first write is refused, then the hull is what `now` says. */
function server(now: ReturnType<typeof state>) {
  const sent: unknown[] = [];
  vi.stubGlobal("fetch", vi.fn(async (_input: unknown, init?: RequestInit) => {
    if (init?.method !== "POST") return Response.json(now);
    sent.push(JSON.parse(String(init.body)));
    return sent.length === 1 ? conflict() : Response.json(state("keel", now.revision + 1));
  }));
  return sent;
}

it("the hull another window pinned is this window's success, with nothing written again", async () => {
  const sent = server(state("keel", 1));
  expect(await selectHull(pick)).toEqual(state("keel", 1));
  expect(sent).toEqual([pick]);
});

it("what is not there yet is written once more, on the revision just read", async () => {
  const sent = server(state(null, 3));
  expect(await selectHull(pick)).toEqual(state("keel", 4));
  expect(sent).toEqual([pick, { ...pick, expectedRevision: 3 }]);
});
