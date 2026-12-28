import { beforeEach, expect, test, vi } from "vitest";
import { useProjectToolChat } from "../ui/web/chat";
import {
  activateToolVersion,
  createProjectTool,
  fetchProjectTools,
  proposeToolVersion,
  rejectToolVersion,
  runToolTrial,
  type ProjectTool,
} from "../ui/web/client";
import { copy } from "../ui/web/copy";

// No DOM here: the hook is called as a function, its state and refs are kept between calls.
const hooks = vi.hoisted(() => ({ cells: [] as unknown[], at: 0 }));
vi.mock("react", async (original) => {
  const cell = (initial: unknown) => {
    const at = hooks.at++;
    if (!(at in hooks.cells)) hooks.cells[at] = initial;
    return at;
  };
  return {
    ...(await original<typeof import("react")>()),
    useState: (initial: unknown) => {
      const at = cell(initial);
      const set = (next: unknown) => {
        hooks.cells[at] = typeof next === "function" ? next(hooks.cells[at]) : next;
      };
      return [hooks.cells[at], set];
    },
    useRef: (initial: unknown) => hooks.cells[cell({ current: initial })],
    useCallback: (fn: unknown) => fn,
    useEffect: () => {},
  };
});
vi.mock("#locale", async (original) => ({
  ...(await original<typeof import("#locale")>()),
  useCopy: (words: { en: unknown }) => words.en,
  useLocale: () => ({ language: "en" }),
}));
vi.mock("../ui/web/client", () => ({
  activateToolVersion: vi.fn(),
  createProjectTool: vi.fn(),
  fetchProjectTools: vi.fn(),
  proposeToolVersion: vi.fn(),
  rejectToolVersion: vi.fn(),
  runToolTrial: vi.fn(),
}));

const reply = JSON.stringify({
  action: "project_tool",
  name: "Release tracker",
  kind: "dashboard",
  purpose: "Show release readiness",
  inputs: ["tasks"],
  permissions: ["read:tasks"],
  verificationHint: "Check counts",
  source: "return 1;",
  answer: "Prepared.",
});
/** The same with the captain's word in it. */
const go = JSON.stringify({ ...JSON.parse(reply), go: true });

const version = (n: number, extra: Partial<ProjectTool["versions"][number]> = {}) => ({
  version: n,
  createdAt: n,
  createdBy: "captain",
  initiator: "officer" as const,
  purpose: "Digest",
  inputs: ["tasks"],
  permissions: ["read:tasks", "web:read"],
  verificationHint: "check",
  status: "tested" as const,
  consentRequired: true,
  lastTrial: { passed: true, checkedAt: n, summary: `trial ${n}`, rows: [], usedSources: [] },
  ...extra,
});
const tool = (versions = [version(1)], name = "Release tracker"): ProjectTool => ({
  id: "release",
  name,
  kind: "dashboard",
  grantedPermissions: [],
  createdAt: 1,
  updatedAt: 1,
  history: [],
  versions,
});

const onChanged = vi.fn();
const chat = (owner = true) => {
  hooks.at = 0;
  return useProjectToolChat({
    snapshot: { goalTitle: "", subgoals: [], tasks: [] },
    owner,
    paused: false,
    onChanged,
  });
};

beforeEach(() => {
  hooks.cells = [];
  vi.resetAllMocks();
  vi.mocked(fetchProjectTools).mockResolvedValue({ revision: 1, tools: [] });
  vi.mocked(createProjectTool).mockResolvedValue({ revision: 2, tool: tool() });
  vi.mocked(runToolTrial).mockResolvedValue({ revision: 3, tool: tool(), trial: version(1).lastTrial });
});

test("the chat line of a module claims no saved draft when nothing was saved", async () => {
  const said = 'The first officer prepared module "Release tracker".';
  expect(chat(false).sanitizeAssistantMessage(reply)).toBe(said);
  expect((await chat(false).handleAssistantReply(reply)).text).toBe(said);
  // The words said before the module it ends with stay.
  const after = `Looked.\n\n${reply}`;
  expect(chat(false).sanitizeAssistantMessage(after)).toBe(`Looked.\n\n${said}`);
  expect((await chat(false).handleAssistantReply(after)).text).toBe(`Looked.\n\n${said}`);
});

test("a module lost with a reload is said to be unsaved once the server is asked, and only then", async () => {
  const lost = "The module was not saved. Please ask again.";
  const prepared = 'The first officer prepared module "Release tracker".';
  expect(chat().sanitizeAssistantMessage(reply)).toBe(prepared);
  vi.mocked(fetchProjectTools).mockRejectedValueOnce(new Error("offline"));
  await chat().checkSaved([reply]);
  expect(chat().sanitizeAssistantMessage(reply)).toBe(prepared);
  await chat(false).checkSaved([reply]);
  expect(chat().sanitizeAssistantMessage(reply)).toBe(prepared);
  await chat().checkSaved(["Hello", reply]);
  expect(chat().sanitizeAssistantMessage(reply)).toBe(lost);
  // Made after all, it is told as it is.
  await chat().handleAssistantReply(reply);
  expect(chat().sanitizeAssistantMessage(reply)).toContain("(v1)");
});

test("a module with the captain's word is tried and turned on at once", async () => {
  const ready = tool([version(1, { initiator: "captain", consentRequired: false })]);
  vi.mocked(runToolTrial).mockResolvedValue({ revision: 3, tool: ready, trial: version(1).lastTrial });
  const on = tool([version(1, { initiator: "captain", consentRequired: false, status: "active" })]);
  vi.mocked(activateToolVersion).mockResolvedValue({ revision: 4, tool: on });
  await chat().handleAssistantReply(go);
  expect(vi.mocked(createProjectTool).mock.calls[0]![1].initiator).toBe("captain");
  expect(activateToolVersion).toHaveBeenCalledTimes(1);
  expect(chat().pending).toBeNull();
});

test("the officer's own module is tried by the button only", async () => {
  const untried = tool([version(1, { status: "draft", lastTrial: undefined })]);
  vi.mocked(createProjectTool).mockResolvedValue({ revision: 2, tool: untried });
  const { text } = await chat().handleAssistantReply(reply);
  expect(text).toBe('The first officer prepared module "Release tracker".');
  expect(runToolTrial).not.toHaveBeenCalled();
  expect(chat().pending).toMatchObject({ initiator: "officer", tool: untried });
  await chat().retryTrial();
  expect(runToolTrial).toHaveBeenCalledTimes(1);
  expect(activateToolVersion).not.toHaveBeenCalled();
});

test("the same reply after a page reload reports its own version and sends nothing", async () => {
  await chat().handleAssistantReply(go);
  const requestId = vi.mocked(createProjectTool).mock.calls[0]![1].requestId;
  hooks.cells = [];
  vi.clearAllMocks();
  vi.mocked(fetchProjectTools).mockResolvedValue({
    revision: 9,
    tools: [tool([version(1, { requestId }), version(2)])],
  });
  const { text } = await chat().handleAssistantReply(go);
  expect(text).toContain("(v1)");
  expect(text).toContain("trial 1");
  for (const send of [createProjectTool, proposeToolVersion, runToolTrial, activateToolVersion]) {
    expect(send).not.toHaveBeenCalled();
  }
});

test.each(["disabled", "rolled_back", "rejected"] as const)("a %s version is not said to await confirmation", async (status) => {
  await chat().handleAssistantReply(go);
  const requestId = vi.mocked(createProjectTool).mock.calls[0]![1].requestId;
  hooks.cells = [];
  vi.mocked(fetchProjectTools).mockResolvedValue({ revision: 9, tools: [tool([version(1, { requestId, status: "tested" }), version(2)])] });
  expect((await chat().handleAssistantReply(go)).text).toContain("(v1)");
  hooks.cells = [];
  vi.mocked(fetchProjectTools).mockResolvedValue({ revision: 10, tools: [tool([version(1, { requestId, status }), version(2)])] });
  expect((await chat().handleAssistantReply(go)).text).toBe('The first officer prepared module "Release tracker".');
});

test("a refused activation or rejection is shown in the proposal", async () => {
  await chat().handleAssistantReply(reply);
  vi.mocked(activateToolVersion).mockRejectedValue(new Error("consent refused"));
  await chat().activatePending(true);
  expect(chat().pending).toMatchObject({ error: "consent refused" });
  vi.mocked(rejectToolVersion).mockRejectedValue(new Error("stale"));
  await chat().rejectPending();
  expect(chat().pending).toMatchObject({ error: "stale" });
});

test("an answer that comes after the window was closed neither reopens it nor replaces a newer proposal", async () => {
  for (const act of ["retryTrial", "activatePending", "rejectPending"] as const) {
    for (const fails of [false, true]) {
      for (const newer of [false, true]) {
        hooks.cells = [];
        await chat().handleAssistantReply(reply);
        let release: (() => void) | undefined;
        const late = () =>
          new Promise<never>((resolve, reject) => {
            release = () =>
              fails ? reject(new Error("late")) : resolve({ revision: 4, tool: tool() } as never);
          });
        const call = { retryTrial: runToolTrial, activatePending: activateToolVersion, rejectPending: rejectToolVersion };
        vi.mocked(call[act]).mockImplementationOnce(late);
        const done = chat()[act](true as never);
        await vi.waitFor(() => expect(release).toBeDefined());
        chat().dismissPending();
        if (newer) {
          vi.mocked(createProjectTool).mockResolvedValueOnce({ revision: 5, tool: tool([version(1)], "Other") });
          await chat().handleAssistantReply(reply.replace("Release tracker", "Other"));
        }
        release!();
        await done;
        expect(chat().pending?.tool.name ?? null, `${act} fails=${fails} newer=${newer}`).toBe(newer ? "Other" : null);
      }
    }
  }
});

test("the overview learns of a draft even when its activation is refused", async () => {
  const captain = tool([version(1, { initiator: "captain", consentRequired: false })]);
  vi.mocked(runToolTrial).mockResolvedValue({ revision: 3, tool: captain, trial: version(1).lastTrial });
  vi.mocked(activateToolVersion).mockRejectedValue(new Error("refused"));
  expect((await chat().handleAssistantReply(go)).text).toBe("refused");
  expect(activateToolVersion).toHaveBeenCalled();
  expect(onChanged).toHaveBeenCalled();
});

test("a draft whose trial request failed is not called saved because of a pause", async () => {
  const untried = tool([version(1, { status: "draft", lastTrial: undefined })]);
  vi.mocked(createProjectTool).mockImplementation(async (_revision, input) => {
    untried.versions[0]!.requestId = input.requestId;
    return { revision: 2, tool: untried };
  });
  vi.mocked(runToolTrial).mockRejectedValue(new Error("offline"));
  expect((await chat().handleAssistantReply(go)).text).toContain("offline");
  expect(chat().sanitizeAssistantMessage(go)).toBe('The first officer prepared module "Release tracker".');
});

test("copy: the Russian and Portuguese lines name the first officer", () => {
  expect(copy.ru.proposalChat).toBe("Старпом подготовил модуль «{name}».");
  expect(copy["pt-BR"].proposalChat).toBe('O imediato preparou o módulo "{name}".');
});

test("stale refresh response after applyTool does not overwrite newer tools or revision", async () => {
  let resolveStale: ((v: { revision: number; tools: ProjectTool[] }) => void) | undefined;
  vi.mocked(fetchProjectTools)
    .mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveStale = resolve;
        }),
    )
    .mockResolvedValue({ revision: 2, tools: [] });
  let capturedRequestId: string | undefined;
  vi.mocked(createProjectTool).mockImplementationOnce(async (_rev, input) => {
    capturedRequestId = input.requestId;
    return { revision: 3, tool: tool([version(1, { requestId: input.requestId })]) };
  });
  vi.mocked(runToolTrial).mockImplementationOnce(async () => {
    const saved = tool([version(1, { requestId: capturedRequestId })]);
    return { revision: 4, tool: saved, trial: version(1).lastTrial };
  });

  const refreshing = chat().refresh();
  await vi.waitFor(() => expect(resolveStale).toBeDefined());
  await chat().handleAssistantReply(reply);
  resolveStale!({ revision: 1, tools: [] });
  await refreshing;

  expect(chat().promptBlock).toContain("Release tracker");
  expect(chat().sanitizeAssistantMessage(reply)).toContain("trial 1");
});

test("fetchProjectTools failure in onPending reports error without activating on stale revision", async () => {
  await chat().handleAssistantReply(reply);
  vi.mocked(fetchProjectTools).mockRejectedValueOnce(new Error("network down"));

  await chat().activatePending(true);

  expect(activateToolVersion).not.toHaveBeenCalled();
  expect(chat().pending).toMatchObject({ error: "network down" });
});

test("overlapping activatePending and handleAssistantReply keep busy true until all finish", async () => {
  await chat().handleAssistantReply(reply);
  let resolveActivate: (() => void) | undefined;
  let resolveCreate: (() => void) | undefined;
  vi.mocked(activateToolVersion).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        resolveActivate = () => resolve({ revision: 5, tool: tool() });
      }),
  );
  vi.mocked(createProjectTool).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        resolveCreate = () => resolve({ revision: 6, tool: tool([version(1)], "Other") });
      }),
  );

  const p1 = chat().activatePending(true);
  const p2 = chat().handleAssistantReply(reply.replace("Release tracker", "Other"));
  await vi.waitFor(() => expect(resolveActivate).toBeDefined());
  await vi.waitFor(() => expect(resolveCreate).toBeDefined());
  expect(chat().busy).toBe(true);

  resolveActivate!();
  await p1;
  expect(chat().busy).toBe(true);

  resolveCreate!();
  await p2;
  expect(chat().busy).toBe(false);
});
