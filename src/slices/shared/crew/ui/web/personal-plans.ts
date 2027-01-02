// Adapted from Hornhoof V2. Copyright (c) 2026 Ivan Korol. See Hornhoof-LICENSE.txt.
// Personal subscriptions available on a machine in both company wizards.
export const PLAN_PROVIDERS = ["claude", "codex", "kimi", "glm", "antigravity", "grok"] as const;
export type PlanProvider = (typeof PLAN_PROVIDERS)[number];
export const PLAN_NAMES = {
  claude: "Claude",
  codex: "Codex",
  kimi: "Kimi",
  glm: "GLM",
  antigravity: "Antigravity",
  grok: "Grok",
} as const satisfies Record<PlanProvider, string>;
