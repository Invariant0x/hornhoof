import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, test, vi } from "vitest";
import type { AssignmentsProps, Directory, Session } from "@contract";
import type { Project } from "./project";

const drawn = vi.hoisted(() => ({
  states: [] as unknown[],
  at: 0,
  refs: [] as { current: unknown }[],
  refAt: 0,
  onSendToPhone: undefined as AssignmentsProps["onSendToPhone"],
}));

vi.mock("react", async (original) => ({
  ...(await original<typeof import("react")>()),
  useState: (first: unknown) => {
    const at = drawn.at++;
    if (!(at in drawn.states)) drawn.states[at] = typeof first === "function" ? first() : first;
    return [drawn.states[at], (next: unknown) => { drawn.states[at] = typeof next === "function" ? next(drawn.states[at]) : next; }];
  },
  useRef: (first: unknown) => (drawn.refs[drawn.refAt++] ??= { current: first }),
}));
vi.mock("../../slices/shared/assignments/ui/web", async (original) => ({ ...(await original<typeof import("../../slices/shared/assignments/ui/web")>()), default: (props: AssignmentsProps) => ((drawn.onSendToPhone = props.onSendToPhone), null) }));
vi.mock("../../slices/shared/phones/ui/web/view", () => ({ default: ({ draft }: { draft?: string }) => <div data-phone-draft={draft} />, useOnlinePhones: () => 0 }));
vi.mock("../../slices/shared/control/ui/web", () => ({ useCompanyClock: () => ({ paused: false, canControl: false, request: () => {}, useSeconds: () => 0, dialog: null }) }));
vi.mock("./shell", async (original) => ({ ...(await original<typeof import("./shell")>()), useWorldPresent: () => false }));
vi.mock("./world", () => ({ portraits: "", sampleHash: () => false, hasPerson: () => false, readPendingHullDraft: () => undefined, useLife: () => ({}), LIFE_ID: "life", LIFE_ENDPOINT: "/life" }));
vi.mock("./lazyWorld", () => ({}));
vi.mock("./Workshop", () => ({ useWorkshop: () => ({ bar: null, receive: () => {}, open: false, toggle: () => {} }) }));
vi.mock("./delivery", () => ({ useCommsHost: () => ({ key: "guest", unread: 0, atWork: new Map(), reply: async () => ({ id: "1", at: 0 }), bridge: {}, workChat: { onSelectThread: () => {} } }) }));
vi.mock("./centreGroups", () => ({ useCentreGroups: () => ({ ids: [], id: undefined, list: undefined, open: () => {}, reread: () => {} }) }));

import { LocaleProvider } from "#locale";
import Preview from "./preview";

const captain = { id: "captain", name: "Captain", email: "captain@example.test", owner: true };
const guest = { id: "guest", name: "Guest", email: "g@example.test", owner: false };
const session: Session = { user: guest, setup: false, external: false, members: [captain, guest] };
const directory: Directory = {
  members: [{ id: "captain", name: "Captain", role: "Captain", kind: "human" }, { id: "guest", name: "Guest", role: "Guest", kind: "human" }],
  subscriptions: [],
  machines: [],
};
const memberServer = {
  owner: false,
  session,
  crew: () => directory,
  goal: () => ({ name: "Ship", title: "Goal", onboarded: true, confirmed: true }),
  work: () => ({ scope: "initial", items: [] }),
  watch: () => () => {},
} as unknown as Project;

function draw() {
  drawn.at = 0;
  drawn.refAt = 0;
  return renderToStaticMarkup(<LocaleProvider initial="en"><Preview server={memberServer} /></LocaleProvider>);
}

afterEach(() => {
  drawn.states = [];
  drawn.refs = [];
  drawn.onSendToPhone = undefined;
  vi.unstubAllGlobals();
});

test("an invited member opens Send to phone from a task with text output", () => {
  vi.stubGlobal("location", { hash: "", pathname: "/", search: "", protocol: "https:" });
  draw();
  drawn.onSendToPhone!({ id: "task-1", title: "Report", detail: "", ownerIds: ["guest"], status: "done", output: { text: "Ship report", agentId: "officer", at: 1 } });
  expect(draw()).toContain('data-phone-draft="Ship report"');
});
