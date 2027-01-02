import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import type { Directory, Session } from "@contract";
import type { Project } from "./project";

vi.mock("./shell", async (original) => ({ ...(await original<typeof import("./shell")>()), useWorldPresent: () => false }));
vi.mock("./world", () => ({ portraits: "", sampleHash: () => false, hasPerson: () => false, readPendingHullDraft: () => undefined, useLife: () => ({}), LIFE_ID: "life", LIFE_ENDPOINT: "/life" }));
vi.mock("./lazyWorld", () => ({ Bridge: () => <div data-testid="bridge" /> }));
vi.mock("./Workshop", () => ({ useWorkshop: () => ({ bar: null, receive: () => {}, open: false, toggle: () => {} }) }));
vi.mock("./delivery", () => ({ useCommsHost: () => ({ key: "local", unread: 0, atWork: new Map(), reply: async () => ({ id: "1", at: 0 }), bridge: {}, workChat: { onSelectThread: () => {} } }) }));
vi.mock("./centreGroups", () => ({ useCentreGroups: () => ({ ids: [], id: undefined, list: undefined, open: () => {}, reread: () => {} }) }));

import Preview from "./preview";

const captain = { id: "captain", name: "Captain", email: "captain@example.test", owner: true };
const session: Session = { user: captain, setup: false, external: false, members: [captain] };
const directory: Directory = { members: [{ id: "captain", name: "Captain", role: "Captain", kind: "human" }], subscriptions: [], machines: [] };
const hosted = {
  owner: true,
  session,
  crew: () => directory,
  goal: () => ({ name: "Ship", title: "Goal", onboarded: true, confirmed: true }),
  work: () => ({ scope: "initial", items: [] }),
  watch: () => () => {},
} as unknown as Project;

afterEach(() => vi.unstubAllGlobals());

test("offline file:// preview keeps the 3D Bridge while a hosted worldless ship keeps WorldlessNav", () => {
  vi.stubGlobal("location", { hash: "", pathname: "/bridge.html", search: "", protocol: "file:" });
  const offline = renderToStaticMarkup(<LocaleProvider initial="en"><Preview /></LocaleProvider>);
  expect(offline).toContain('data-testid="bridge"');
  expect(offline).not.toContain("<nav");

  vi.stubGlobal("location", { hash: "", pathname: "/", search: "", protocol: "https:" });
  const worldless = renderToStaticMarkup(<LocaleProvider initial="en"><Preview server={hosted} /></LocaleProvider>);
  expect(worldless).toContain("<nav");
  expect(worldless).not.toContain('data-testid="bridge"');
});
