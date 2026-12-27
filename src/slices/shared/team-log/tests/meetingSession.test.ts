import { expect, test } from "vitest";
import type { Directory, Member } from "@contract";
import { meetingSession } from "../ui/web/meeting";

const agent = (id: string) => ({ id, name: id, kind: "agent" }) as Member;
const directory = { members: [agent("a"), agent("b"), { id: "u", name: "u", kind: "human" } as Member] } as Directory;
const connected = (_d: Directory, m: Member) => m.id !== "b";

test("only connected agents are invited and the gathering gets a stable id", () => {
  const ids: string[] = [];
  const session = meetingSession(directory, ["a", "b", "u"], undefined, connected, (g) => (ids.push(g), "gather_1"));
  expect(session).toEqual({ initialIds: ["a"], initialMessageId: "gather_1" });
  expect(ids).toEqual(["a"]);
});

test("a given message id is kept and no id is asked", () => {
  const session = meetingSession(directory, ["a"], { initialMessageId: "mine", initialMessage: "hi" }, connected, () => {
    throw new Error("not asked");
  });
  expect(session).toEqual({ initialIds: ["a"], initialMessage: "hi", initialMessageId: "mine" });
});

test("without guests no ids are added", () => {
  expect(meetingSession(directory, ["b"], { task: undefined }, connected, () => "x")).toEqual({ task: undefined });
  expect(meetingSession(directory, undefined, undefined, connected, () => "x")).toEqual({});
});

import { keepParticipants } from "../ui/web/meeting";

test("unchanged participants keep the same array, changed ones are copied", () => {
  const prev = ["a", "b"];
  expect(keepParticipants(prev, ["a", "b"])).toBe(prev);
  const ids = ["a", "c"];
  const next = keepParticipants(prev, ids);
  expect(next).toEqual(ids);
  expect(next).not.toBe(ids);
});
