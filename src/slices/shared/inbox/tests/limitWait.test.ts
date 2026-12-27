import { ApiError } from "#api";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { createInbox, resolveBinding } from "../ui/web/delivery";
import { fakeInbox, makeDirectory } from "./fakeServer";

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const MINUTE = 60_000;
// The message is whatever the transport made of it; the server's code is what tells.
const atThreshold = () => new ApiError(429, "Лимит запросов исчерпан. Попробуйте позже.", "subscription_cap");

function setup(answers: (() => Promise<string>)[]) {
  const { boxes, handle } = fakeInbox();
  vi.stubGlobal("fetch", vi.fn(handle));
  let directory = makeDirectory();
  const ask = vi.fn(() => (answers.shift() ?? (async () => "done"))());
  const inbox = createInbox({ directory: () => directory, ask });
  const move = (next: typeof directory) => (directory = next);
  return { boxes, ask, inbox, move };
}
const refused = async () => {
  throw atThreshold();
};

test("F45: a letter refused at the threshold stays queued, is tried once a minute and is answered when it lifts", async () => {
  const { boxes, ask, inbox } = setup([refused, refused]);
  const reply = inbox.deliver({ hasOverride: true, id: "l-1", recipientId: "nav", entry: "Go", history: [] });
  let answered: string | undefined;
  void reply.then((text) => (answered = text));
  await vi.advanceTimersByTimeAsync(MINUTE - 1000);
  expect(ask).toHaveBeenCalledTimes(1);
  expect(boxes.get("nav")?.letters[0]?.deliveryState).toBe("pending");
  expect(answered).toBeUndefined();
  await vi.advanceTimersByTimeAsync(2000);
  expect(ask).toHaveBeenCalledTimes(2);
  await vi.advanceTimersByTimeAsync(MINUTE);
  expect(answered).toBe("done");
  await vi.advanceTimersByTimeAsync(5 * MINUTE);
  expect(ask).toHaveBeenCalledTimes(3);
  inbox.dispose();
});

test("F45: a sender who cancels stops the retries", async () => {
  const { ask, inbox } = setup([refused]);
  const cancel = new AbortController();
  const reply = inbox.deliver({ hasOverride: true, id: "l-2", recipientId: "nav", entry: "Go", history: [], signal: cancel.signal });
  const failed = expect(reply).rejects.toThrow();
  await vi.advanceTimersByTimeAsync(1000);
  cancel.abort();
  await failed;
  await vi.advanceTimersByTimeAsync(5 * MINUTE);
  expect(ask).toHaveBeenCalledTimes(1);
  inbox.dispose();
});

/** The crew with "nav" moved to a reserve of its subscription, as the server writes it. */
function onReserve(replacedBy?: string) {
  const crew = makeDirectory();
  const home = crew.subscriptions[0]!;
  const reserve = { ...home, id: "spare", profileId: "p-spare" };
  return {
    ...crew,
    members: crew.members.map((m) =>
      m.id === "nav" ? { ...m, subscriptionId: "spare", homeSubscriptionId: home.id } : m,
    ),
    subscriptions: [{ ...home, reserveId: replacedBy ?? "spare" }, ...crew.subscriptions.slice(1), reserve],
  };
}

/** The profile the turn would take: the current subscription of "nav", as the host picks it. */
function turns(start = makeDirectory()) {
  const { boxes, handle } = fakeInbox();
  vi.stubGlobal("fetch", vi.fn(handle));
  let directory = start;
  const profiles: (string | undefined)[] = [];
  let full = true;
  const inbox = createInbox({
    directory: () => directory,
    ask: async () => {
      if (full) throw atThreshold();
      const current = resolveBinding(directory, "nav");
      profiles.push(current.available ? current.subscription.profileId : undefined);
      return "done";
    },
  });
  const send = (id: string) => {
    const got: { reply?: string; error?: unknown } = {};
    void inbox.deliver({ hasOverride: true, id, recipientId: "nav", entry: "Go", history: [] }).then(
      (reply) => (got.reply = reply),
      (error) => (got.error = error),
    );
    return got;
  };
  const move = (next: typeof directory) => {
    directory = next;
    full = false;
  };
  return { boxes, inbox, profiles, send, move };
}

test("F45: a letter queued at home is delivered on the reserve, by the reserve's profile", async () => {
  const { boxes, inbox, profiles, send, move } = turns();
  const got = send("h-1");
  await vi.advanceTimersByTimeAsync(1000);
  move(onReserve());
  await vi.advanceTimersByTimeAsync(MINUTE);
  expect(got.reply).toBe("done");
  expect(profiles).toEqual(["p-spare"]);
  expect(boxes.get("nav")?.letters[0]?.deliveryState).toBe("completed");
  inbox.dispose();
});

test("F45: a letter queued on the reserve is delivered after the return", async () => {
  const { boxes, inbox, profiles, send, move } = turns(onReserve());
  const got = send("r-1");
  await vi.advanceTimersByTimeAsync(1000);
  expect(boxes.get("nav")?.letters[0]?.binding.subscriptionId).toBe(makeDirectory().subscriptions[0]!.id);
  move(makeDirectory());
  await vi.advanceTimersByTimeAsync(MINUTE);
  expect(got.reply).toBe("done");
  expect(profiles).toEqual([makeDirectory().subscriptions[0]!.profileId]);
  inbox.dispose();
});

test("F45: a reserve the owner has replaced meanwhile does not match the letter", async () => {
  const { boxes, inbox, profiles, send, move } = turns();
  send("x-1");
  await vi.advanceTimersByTimeAsync(1000);
  move(onReserve("another"));
  await vi.advanceTimersByTimeAsync(3 * MINUTE);
  expect(profiles).toEqual([]);
  expect(boxes.get("nav")?.letters[0]?.deliveryState).toBe("pending");
  const got = send("x-2");
  await vi.advanceTimersByTimeAsync(5000);
  expect((got.error as { code?: string } | undefined)?.code).toBe("binding_mismatch");
  inbox.dispose();
});

test("F45: while the agent is on another subscription nothing is asked; the letter goes once it is back", async () => {
  const { ask, inbox, move } = setup([refused]);
  const home = makeDirectory();
  const reply = inbox.deliver({ hasOverride: true, id: "l-3", recipientId: "nav", entry: "Go", history: [] });
  let answered: string | undefined;
  void reply.then((text) => (answered = text));
  await vi.advanceTimersByTimeAsync(1000);
  move({ ...home, subscriptions: home.subscriptions.map((s) => ({ ...s, profileId: "reserve" })) });
  await vi.advanceTimersByTimeAsync(3 * MINUTE);
  expect(ask).toHaveBeenCalledTimes(1);
  move(home);
  await vi.advanceTimersByTimeAsync(MINUTE);
  expect(answered).toBe("done");
  inbox.dispose();
});

test("F45: another refusal at 429 still needs the owner", async () => {
  const { boxes, ask, inbox } = setup([
    async () => {
      throw new ApiError(429, "Лимит запросов исчерпан");
    },
  ]);
  const failed = expect(inbox.deliver({ hasOverride: true, id: "l-4", recipientId: "nav", entry: "Go", history: [] })).rejects.toThrow();
  await vi.advanceTimersByTimeAsync(5 * MINUTE);
  await failed;
  expect(ask).toHaveBeenCalledTimes(1);
  expect(boxes.get("nav")?.letters[0]?.deliveryState).toBe("pending");
  inbox.dispose();
});

test("F08: a letter that waits on a pause or for an unreachable agent is in the box all the same", async () => {
  const { boxes, handle } = fakeInbox();
  vi.stubGlobal("fetch", vi.fn(handle));
  const away = makeDirectory();
  away.subscriptions[0]!.enabled = false;
  const waiting = [{ paused: () => true, directory: () => makeDirectory() }, { directory: () => away }];
  for (const [i, over] of waiting.entries()) {
    const inbox = createInbox({ ask: vi.fn(), ...over });
    const onTaken = vi.fn();
    const sent = inbox.deliver({ hasOverride: true, id: `l-q${i}`, recipientId: "nav", entry: "Go", history: [], onTaken });
    await expect(sent).rejects.toMatchObject({ queued: true });
    expect(onTaken).toHaveBeenCalledTimes(1);
    inbox.dispose();
  }
  expect(boxes.get("nav")?.letters).toHaveLength(2);
});

test("F08: the sender is told the letter is in the box before anybody answered it", async () => {
  const { inbox } = setup([() => new Promise<string>(() => undefined)]);
  const onTaken = vi.fn();
  void inbox.deliver({ hasOverride: true, id: "l-taken", recipientId: "nav", entry: "Go", history: [], onTaken }).catch(() => undefined);
  await vi.advanceTimersByTimeAsync(0);
  expect(onTaken).toHaveBeenCalledTimes(1);
  inbox.dispose();
});
