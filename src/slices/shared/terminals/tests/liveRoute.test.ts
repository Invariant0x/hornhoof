import { expect, test, vi } from "vitest";
import { createLiveChannel } from "../ui/web/live";
import { createSendLive } from "../ui/web/liveRoute";
import type { TerminalFrame } from "../ui/web/session";

const who = { machineId: "local" } as never;

test("a read and a detach on page hide go to the provider API of the machine, only the detach kept alive", async () => {
  const backend = vi.fn(() => "/api/shared/providers");
  const send = vi.fn(async (_url: string, _init: RequestInit) => new Response("{}"));
  vi.stubGlobal("fetch", send);
  try {
    await createSendLive(backend)(who, { action: "read" });
    await createSendLive(backend)(who, { action: "detach" }, undefined, { keepalive: true });
    expect(backend).toHaveBeenCalledWith("local");
    expect(send.mock.calls.map(([url, init]) => [url, init.method, init.body, init.keepalive])).toEqual([
      ["/api/shared/providers/session", "POST", '{"action":"read"}', undefined],
      ["/api/shared/providers/session", "POST", '{"action":"detach"}', true],
    ]);
  } finally {
    vi.unstubAllGlobals();
  }
});

/** A live channel over the real route; only `fetch` is faked, and every `input` is refused with `code`. */
async function typedIntoRefusing(code: string) {
  const actions: string[] = [];
  const answer = (status: number, body: unknown) =>
    new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
  const screen = { profileId: "p", agentId: "a", kind: "claude", state: "live", cols: 80, rows: 24, busy: false, write: true };
  vi.stubGlobal("fetch", async (_url: string, init: RequestInit) => {
    const body = JSON.parse(String(init.body));
    actions.push(body.action);
    if (body.action === "input") return answer(409, { error: code });
    return answer(200, { ...screen, connection: body.connection ?? "c" + actions.length, cursor: body.cursor ?? 0 });
  });
  const frames: TerminalFrame[] = [];
  const send = createSendLive(() => "/api/shared/providers");
  const bound = { memberId: "a", subscriptionId: "s", ownerId: "h", provider: "claude", machineId: "local", profileId: "p" };
  const view = createLiveChannel(send, { backoffMs: 5 })(bound).attach({ cols: 80, rows: 24 }, (f) => frames.push(f));
  await vi.waitFor(() => expect(actions).toContain("read"));
  view.send({ type: "input", data: "k" });
  await new Promise((resolve) => setTimeout(resolve, 300));
  view.dispose();
  const count = (action: string) => actions.filter((a) => a === action).length;
  return { count, notices: frames.flatMap((f) => (f.type === "input" ? [f.state] : [])) };
}

test("F66: the server's code for refused keys reaches the channel through the route", async () => {
  try {
    const stale = await typedIntoRefusing("connection_stale");
    expect([stale.count("attach"), stale.count("input"), stale.notices]).toEqual([2, 1, ["lost"]]);
    // Already typed: nothing was lost and the connection stays.
    const repeated = await typedIntoRefusing("duplicate_input");
    expect([repeated.count("attach"), repeated.count("input"), repeated.notices]).toEqual([1, 1, []]);
  } finally {
    vi.unstubAllGlobals();
  }
});
