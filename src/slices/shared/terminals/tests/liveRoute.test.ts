import { expect, test, vi } from "vitest";
import { api, ApiError } from "#api";
import { createLiveChannel } from "../ui/web/live";
import { createSendLive } from "../ui/web/liveRoute";
import type { TerminalFrame } from "../ui/web/session";

const who = { machineId: "local" } as never;
const ports = () => ({ backend: vi.fn(() => "/api/shared/providers"), request: vi.fn(async () => ({ ok: true })) });

test("a read goes through the provider client of the host", async () => {
  const p = ports();
  await createSendLive(p)(who, { action: "read" });
  expect(p.backend).toHaveBeenCalledWith("local");
  expect(p.request).toHaveBeenCalledWith("/api/shared/providers/session", { action: "read" }, undefined);
});

test("a detach on page hide keeps the request alive and bypasses the retrying client", async () => {
  const p = ports();
  const send = vi.fn(async (_url: string, _init: RequestInit) => new Response("{}"));
  vi.stubGlobal("fetch", send);
  try {
    await createSendLive(p)(who, { action: "detach" }, undefined, { keepalive: true });
    expect(p.request).not.toHaveBeenCalled();
    expect(send.mock.calls[0]![0]).toBe("/api/shared/providers/session");
    expect(send.mock.calls[0]![1].keepalive).toBe(true);
  } finally {
    vi.unstubAllGlobals();
  }
});

/** A host client that rewords every refusal for people, as the provider client of the host does. */
async function rewording(url: string, body: unknown, signal?: AbortSignal) {
  try {
    return await api(url, { method: "POST", body: JSON.stringify(body), signal });
  } catch (error) {
    if (error instanceof ApiError) throw new ApiError(error.status, "Busy, try later");
    throw error;
  }
}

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
  const send = createSendLive({ backend: () => "/api/shared/providers", request: rewording });
  const bound = { memberId: "a", subscriptionId: "s", ownerId: "h", provider: "claude", machineId: "local", profileId: "p" };
  const view = createLiveChannel(send, { backoffMs: 5 })(bound).attach({ cols: 80, rows: 24 }, (f) => frames.push(f));
  await vi.waitFor(() => expect(actions).toContain("read"));
  view.send({ type: "input", data: "k" });
  await new Promise((resolve) => setTimeout(resolve, 300));
  view.dispose();
  const count = (action: string) => actions.filter((a) => a === action).length;
  return { count, notices: frames.flatMap((f) => (f.type === "input" ? [f.state] : [])) };
}

test("F66: the server's code for refused keys reaches the channel past the host client that rewords errors", async () => {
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

test("F66: the server's reason of a refused attach reaches the channel through the route", async () => {
  vi.stubGlobal("fetch", async () =>
    new Response(JSON.stringify({ error: "Подключение без терминала", reason: "profile_not_supported" }), { status: 409 }),
  );
  // A host client that rewords refusals but leaves one with a reason as it is, as the provider client does.
  const request = async (url: string, body: unknown, signal?: AbortSignal) => {
    try {
      return await api(url, { method: "POST", body: JSON.stringify(body), signal });
    } catch (error) {
      if (error instanceof ApiError && !error.reason) throw new ApiError(error.status, "Busy, try later");
      throw error;
    }
  };
  const frames: TerminalFrame[] = [];
  const send = createSendLive({ backend: () => "/api/shared/providers", request });
  const bound = { memberId: "a", subscriptionId: "s", ownerId: "h", provider: "codex", machineId: "local", profileId: "p" };
  const view = createLiveChannel(send)(bound).attach({ cols: 80, rows: 24 }, (f) => frames.push(f));
  await vi.waitFor(() => expect(frames).toHaveLength(1));
  view.dispose();
  vi.unstubAllGlobals();
  expect(frames[0]).toMatchObject({ type: "mirror", state: "unavailable", screen: { reason: "profile_not_supported" } });
});
