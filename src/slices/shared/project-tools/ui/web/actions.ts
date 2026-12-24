import type { ProjectTool, SandboxSnapshot } from "./client";
import type { ProjectToolsWords } from "./copy";

/** What a card gives to the buttons of its tool: its state and how an action is run and applied. */
export type ToolActions = {
  tool: ProjectTool;
  revision: number;
  owner: boolean;
  paused: boolean;
  busy: boolean;
  snapshot: SandboxSnapshot;
  t: ProjectToolsWords;
  run: (fn: (signal: AbortSignal) => Promise<void>) => Promise<void>;
  apply: (rev: number, updated: ProjectTool) => void;
};

/** A button that changes a tool: asks the server, then takes the tool it answers with. */
export function press(
  run: ToolActions["run"],
  take: ToolActions["apply"],
  call: (signal: AbortSignal) => Promise<{ revision: number; tool: ProjectTool }>,
) {
  return () =>
    void run(async (signal) => {
      const res = await call(signal);
      take(res.revision, res.tool);
    });
}

/** The list with `updated` in its place, or added at the end when it is new. */
export function withTool(tools: ProjectTool[], updated: ProjectTool): ProjectTool[] {
  return tools.some((item) => item.id === updated.id)
    ? tools.map((item) => (item.id === updated.id ? updated : item))
    : [...tools, updated];
}
