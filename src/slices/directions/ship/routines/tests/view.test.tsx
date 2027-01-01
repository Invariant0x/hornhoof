import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { LocaleProvider } from "#locale";
import type { WorldPerson, WorldSnapshot } from "../contract/world";
import { eventKeys, eventText, say, shipClock } from "../ui/web/labels";
import View from "../ui/web/view";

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
  people: [person, { ...person, id: "b", name: "Chen", holding: undefined, work: undefined, with: [], doing: "", manner: undefined, pose: "stand" }],
  things: [{ id: "mug-01-00", kind: "mug", state: "full of tea", at: { person: "a" } }],
  places: [
    { id: "helm", room: 1, kind: "seat", at: [0, 0, 0], approach: [0, 0] },
    { id: "wall-10", room: 10, kind: "wall", at: [0, 0, 0], approach: [0, 0] },
  ],
  events: [{ at: 60, who: "a", key: "take", params: { thing: "mug" } }],
};
test("the member card shows the character and what they are doing, or says that nobody is there yet", () => {
  const card = (memberId: string) =>
    renderToStaticMarkup(
      <LocaleProvider>
        <View life={world} memberId={memberId} />
      </LocaleProvider>,
    );
  for (const text of ["Character", "early riser", "own mug", "reading the log · tired but content", "sitting", "mug (full of tea)", "Chen", "Review", "Mira took: mug"])
    expect(card("a")).toContain(text);
  expect(card("ghost")).toContain(say("en", "noPerson"));
});

test("every event the server emits has words in all three languages", () => {
  const emitted = ["joined", "left", "did", "take", "put", "give", "came", "moved", "built"];
  expect([...eventKeys].sort()).toEqual([...emitted].sort());
  for (const language of ["en", "ru", "pt-BR"] as const)
    for (const key of emitted) {
      const text = eventText(language, { at: 0, who: "a", key, params: { to: "b", thing: "mug", code: 2, room: 10 }, text: "x" }, { person: (id) => id, thing: (id) => id });
      expect(text, `${language} ${key}`).not.toMatch(/[{}]/);
    }
  expect(shipClock(3600)).toBe("08:00");
});
