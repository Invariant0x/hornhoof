import { expect, test } from "vitest";
import { matchesKind, type Kind } from "../ui/web/client";

// Codex API (contract v2 §0): a profile of its own, chosen by the owner. It matches no other kind.

const KINDS: readonly Kind[] = ["plan", "api", "claude", "kimi", "antigravity", "custom_api", "glm", "local_model", "codex_api"];

test("codex_api matches only itself, both ways", () => {
  for (const other of KINDS) {
    expect(matchesKind("codex_api", other), other).toBe(other === "codex_api");
    expect(matchesKind(other, "codex_api"), other).toBe(other === "codex_api");
  }
});
