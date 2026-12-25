import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, test, vi } from "vitest";
import { ApiError } from "#api";
import { LocaleProvider } from "#locale";
import type { WorldPerson, WorldSnapshot } from "../contract/world";
import { createFeed, type FeedState } from "../ui/web/feed";
import { eventKeys, eventText, say, shipClock } from "../ui/web/labels";
import View, { actionErrorText, LifePanel } from "../ui/web/view";

const person: WorldPerson = {
  id: "a",
  name: "Mira",
  traits: { patience: 2, tidiness: 4, sociability: 5, chronotype: "early", drink: "tea", habits: ["own-mug"] },
  room: 1,
  at: [0, 0],
  facing: 0,
  pose: "sit",
  holding: "mug-01-00",
  doing: "reading the log",
  manner: "tired but content",
  with: ["b"],
  work: { id: "t", title: "Review" },
};
const world: WorldSnapshot = {
  revision: 3,
  seconds: 0,
  paused: false,
  alive: true,
  people: [person, { ...person, id: "b", name: "Chen", holding: undefined, work: undefined, with: [], doing: "", manner: undefined, pose: "stand", held: true }],
  things: [{ id: "mug-01-00", kind: "mug", state: "full of tea", at: { person: "a" } }],
  places: [
    { id: "helm", room: 1, kind: "seat", at: [0, 0, 0], approach: [0, 0] },
    { id: "wall-10", room: 10, kind: "wall", at: [0, 0, 0], approach: [0, 0] },
  ],
  events: [{ at: 60, who: "a", key: "take", params: { thing: "mug" } }],
};
const actions = { owner: true, alive: vi.fn(), hold: vi.fn(), muster: vi.fn(), clear: vi.fn(), revert: vi.fn() };
const panel = (patch: Partial<WorldSnapshot> = {}, owner = true) =>
  renderToStaticMarkup(<LifePanel life={{ ...world, ...patch }} language="en" actions={{ ...actions, owner }} />);

describe("the Life panel", () => {
  test("says what each person does and how, what is in their hands and with whom", () => {
    const html = panel();
    for (const text of ["reading the log · tired but content", "sitting", "mug (full of tea)", "Chen", "Review", "Mira took: mug"])
      expect(html).toContain(text);
    expect(html).not.toContain("Energy");
  });

  test("only the captain holds, musters and switches; a held person can be released", () => {
    expect(panel()).toContain("Release");
    expect(panel()).toContain("Crew lives between tasks");
    expect(panel()).toContain("Muster: Living Quarters");
    const guest = panel({}, false);
    for (const text of ["Release", "Crew lives between tasks", "Muster"]) expect(guest).not.toContain(text);
  });

  test("shows the muster in force and the empty crew", () => {
    const html = panel({ alarm: { id: 1, rooms: [1], safe: 10, reason: "muster", by: "captain" }, people: [], events: [] });
    expect(html).toContain("Evacuation: Pilot cabin");
    expect(html).toContain(say("en", "empty"));
    expect(html).toContain(say("en", "noEvents"));
  });

  test("the member card shows the character, or says that nobody is there yet", () => {
    const card = (memberId: string) =>
      renderToStaticMarkup(
        <LocaleProvider>
          <View life={world} memberId={memberId} />
        </LocaleProvider>,
      );
    for (const text of ["Character", "early riser", "own mug", "reading the log", "Mira took: mug"]) expect(card("a")).toContain(text);
    expect(card("ghost")).toContain(say("en", "noPerson"));
  });
});

test("every event the server emits has words in all three languages", () => {
  const emitted = ["joined", "left", "did", "take", "put", "give", "reverted", "came", "moved", "built", "evacuation.start", "evacuation.over"];
  expect([...eventKeys].sort()).toEqual([...emitted].sort());
  for (const language of ["en", "ru", "pt-BR"] as const)
    for (const key of emitted) {
      const text = eventText(language, { at: 0, who: "a", key, params: { to: "b", thing: "mug", code: 2, room: 10 }, text: "x" }, { person: (id) => id, thing: (id) => id });
      expect(text, `${language} ${key}`).not.toMatch(/[{}]/);
    }
  expect(shipClock(3600)).toBe("08:00");
});

test("an order refused by the server is said by its action and status", () => {
  expect(actionErrorText(new ApiError(403, "x"), "/hold", "en")).toBe(say("en", "captainOnly"));
  expect(actionErrorText(new ApiError(422, "x"), "/muster", "en")).toBe(say("en", "musterNowhere"));
});

describe("the feed", () => {
  test("a failed poll keeps the last snapshot, reports the error and the next poll recovers", async () => {
    const states: FeedState[] = [];
    const load = vi.fn().mockResolvedValueOnce(world).mockRejectedValueOnce(new Error("down")).mockResolvedValueOnce(undefined);
    const feed = createFeed("/api/directions/ship/routines", load, (s) => states.push(s));
    await feed.poll();
    expect(load).toHaveBeenLastCalledWith("/api/directions/ship/routines");
    await feed.poll();
    expect(states.at(-1)).toEqual({ snapshot: world, error: "down" });
    await feed.poll();
    expect(load).toHaveBeenLastCalledWith("/api/directions/ship/routines?since=3");
    expect(states.at(-1)).toEqual({ snapshot: world, error: undefined });
  });

  test("polls never overlap, a stopped feed stays silent and an adopted answer moves the revision", async () => {
    let done: (value: undefined) => void = () => undefined;
    const load = vi.fn(() => new Promise<undefined>((resolve) => (done = resolve)));
    const publish = vi.fn();
    const feed = createFeed("/x", load, publish);
    const first = feed.poll();
    await feed.poll();
    expect(load).toHaveBeenCalledTimes(1);
    feed.stop();
    done(undefined);
    await first;
    expect(publish).not.toHaveBeenCalled();
    const next = createFeed("/x", vi.fn().mockResolvedValue(undefined), publish);
    next.adopt(world);
    expect(publish).toHaveBeenLastCalledWith({ snapshot: world });
  });
});
