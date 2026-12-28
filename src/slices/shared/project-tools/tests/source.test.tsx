import { isValidElement, type ReactNode } from "react";
import { expect, test, vi } from "vitest";
import { Button } from "#controls";
import { fetchVersionSource, proposeToolVersion, type ProjectTool } from "../ui/web/client";
import { copy } from "../ui/web/copy";
import { useVersionSource } from "../ui/web/source";
import { ToolCard } from "../ui/web/ToolCard";

// No DOM here: the card and its parts are called as functions, its state is kept between calls and its buttons are pressed by hand.
const hooks = vi.hoisted(() => ({ state: [] as unknown[], at: 0 }));
vi.mock("react", async (original) => ({
  ...(await original<typeof import("react")>()),
  useState: (initial: unknown) => {
    const at = hooks.at++;
    if (!(at in hooks.state)) hooks.state[at] = initial;
    const set = (next: unknown) => {
      hooks.state[at] = typeof next === "function" ? next(hooks.state[at]) : next;
    };
    return [hooks.state[at], set];
  },
}));
vi.mock("../ui/web/client", () => ({ fetchVersionSource: vi.fn(), proposeToolVersion: vi.fn() }));

type Press = () => void;

function buttons(node: ReactNode, found = new Map<string, Press>()): Map<string, Press> {
  if (Array.isArray(node)) for (const child of node) buttons(child, found);
  if (!isValidElement<{ children?: ReactNode; onClick?: Press }>(node)) return found;
  if (node.type === Button) found.set([node.props.children].flat().join(""), node.props.onClick!);
  else if (typeof node.type === "function") buttons((node.type as (p: object) => ReactNode)(node.props), found);
  buttons(node.props.children, found);
  return found;
}

const tool: ProjectTool = {
  id: "web-mod",
  name: "Web digest",
  kind: "dashboard",
  grantedPermissions: [],
  createdAt: 1,
  updatedAt: 1,
  history: [],
  versions: [
    {
      version: 1,
      createdAt: 1,
      createdBy: "captain",
      initiator: "captain",
      purpose: "Digest",
      inputs: ["tasks"],
      permissions: ["web:read"],
      verificationHint: "check",
      sourceFile: "project-tools/web-mod/v1.json",
      status: "draft",
      consentRequired: false,
    },
  ],
};

test("a new version of a module takes its code even after showing the code failed", async () => {
  vi.mocked(fetchVersionSource)
    .mockRejectedValueOnce(new Error("offline"))
    .mockResolvedValue({ source: "return 1;" });
  vi.mocked(proposeToolVersion).mockResolvedValue({ revision: 2, tool });
  const runs: Promise<unknown>[] = [];
  const card = () => {
    hooks.at = 0;
    return buttons(
      ToolCard({
        tool,
        revision: 1,
        owner: true,
        paused: false,
        busy: false,
        snapshot: { goalTitle: "", subgoals: [], tasks: [] },
        t: copy.en,
        run: (action) => {
          const answer = action(new AbortController().signal);
          runs.push(answer);
          return answer;
        },
        changed: () => {},
      }),
    );
  };

  card().get(copy.en.viewSource)!();
  await vi.waitFor(() => expect(fetchVersionSource).toHaveBeenCalledTimes(1));
  card().get(copy.en.newVersionBtn)!();
  await Promise.all(runs);

  expect(vi.mocked(proposeToolVersion).mock.calls[0]![2]).toMatchObject({ source: "return 1;", purpose: tool.versions[0]!.purpose });
});

test("code that failed to load is asked for again when it is opened once more", async () => {
  hooks.state = [];
  vi.mocked(fetchVersionSource).mockReset().mockRejectedValueOnce(new Error("offline")).mockResolvedValue({ source: "return 1;" });
  const source = () => {
    hooks.at = 0;
    return useVersionSource("web-mod", 1);
  };
  await source().toggle();
  await source().toggle();
  await source().toggle();
  expect(source().source).toBe("return 1;");
});
