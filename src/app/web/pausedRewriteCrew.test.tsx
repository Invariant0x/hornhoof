import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import type { Directory, Session } from "@contract";
import type { Project } from "./project";

type ExclusionArg = Parameters<typeof import("../../slices/shared/crew/ui/web").useExclusion>[0];
const captured = vi.hoisted(() => ({ arg: undefined as ExclusionArg | undefined }));

vi.mock("../../slices/shared/control/ui/web", () => ({ useCompanyClock: () => ({ paused: true, canControl: true, request: () => {}, useSeconds: () => 0, dialog: null }) }));
vi.mock("../../slices/shared/crew/ui/web", async (original) => ({ ...(await original<typeof import("../../slices/shared/crew/ui/web")>()), useExclusion: (arg: ExclusionArg) => ((captured.arg = arg), { request: () => {}, dialog: null }) }));
vi.mock("./shell", async (original) => ({ ...(await original<typeof import("./shell")>()), useWorldPresent: () => false }));
vi.mock("./world", () => ({ portraits: "", sampleHash: () => false, hasPerson: () => false, readPendingHullDraft: () => undefined, useLife: () => ({}), LIFE_ID: "life", LIFE_ENDPOINT: "/life" }));
vi.mock("./lazyWorld", () => ({}));
vi.mock("./Workshop", () => ({ useWorkshop: () => ({ bar: null, receive: () => {}, open: false, toggle: () => {} }) }));
vi.mock("./delivery", () => ({ useCommsHost: () => ({ key: "captain", unread: 0, atWork: new Map(), reply: async () => ({ id: "1", at: 0 }), bridge: {}, workChat: { onSelectThread: () => {} } }) }));
vi.mock("./centreGroups", () => ({ useCentreGroups: () => ({ ids: [], id: undefined, list: undefined, open: () => {}, reread: () => {} }) }));

import Preview from "./preview";

const captain = { id: "captain", name: "Captain", email: "captain@example.test", owner: true };
const guest = { id: "guest", name: "Guest", email: "guest@example.test", owner: false };
const session: Session = { user: captain, setup: false, external: false, members: [captain, guest] };

afterEach(() => {
  captured.arg = undefined;
  vi.unstubAllGlobals();
});

test("rewriteCrew saves crew cleanup on a paused owner ship", async () => {
  vi.stubGlobal("location", { hash: "", pathname: "/", search: "", protocol: "https:" });
  let current: Directory = {
    members: [
      { id: "captain", name: "Captain", role: "Captain", kind: "human" },
      { id: "guest", name: "Guest", role: "Guest", kind: "human" },
    ],
    subscriptions: [],
    machines: [],
  };
  const put = vi.fn(async (_key: "shared/crew", value: Directory) => ((current = value), true));
  const ownerServer = {
    owner: true,
    session,
    crew: () => current,
    goal: () => ({ name: "Ship", title: "Goal", onboarded: true, confirmed: true }),
    work: () => ({ scope: "initial", items: [] }),
    watch: () => () => {},
    put,
  } as unknown as Project;

  renderToStaticMarkup(<LocaleProvider initial="en"><Preview server={ownerServer} /></LocaleProvider>);
  const saved = await captured.arg!.person!.save((crew) => ({ ...crew, members: crew.members.filter((m) => m.id !== "guest") }));

  expect(saved).toBe(true);
  expect(put).toHaveBeenCalledTimes(1);
  expect(put.mock.calls[0]?.[0]).toBe("shared/crew");
  expect(put.mock.calls[0]?.[1].members.map((m) => m.id)).toEqual(["captain"]);
});
