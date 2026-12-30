import type { ProjectTool, SandboxSnapshot } from "./client";
import type { ProjectToolsWords } from "./copy";

/** What a card gives to the buttons of its tool: its state and how an action is run. */
export type ToolActions = {
  tool: ProjectTool;
  revision: number;
  owner: boolean;
  paused: boolean;
  busy: boolean;
  snapshot: SandboxSnapshot;
  t: ProjectToolsWords;
  run: <T>(ask: (signal: AbortSignal) => Promise<T>) => Promise<T | null>;
  /** A tool was changed. */
  changed: () => void;
};

/** A button that changes a tool: asks the server, then says that it is `done`. */
export function press<T>(run: ToolActions["run"], done: () => void, ask: (signal: AbortSignal) => Promise<T>) {
  return () => void run(ask).then((answer) => answer && done());
}
