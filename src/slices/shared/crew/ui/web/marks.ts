import claude from "./assets/marks/claude.svg?url";
import codex from "./assets/marks/openai.svg?url";
import kimi from "./assets/marks/kimi-dark.svg?url";
import glm from "./assets/marks/zai-dark.svg?url";
import antigravity from "./assets/marks/antigravity.svg?url";
import grok from "./assets/marks/grok.svg?url";
import { providerId, type ProviderId } from "./catalog";

const marks: Partial<Record<ProviderId, string>> = { claude, codex, kimi, glm, antigravity, grok };

/** Only bundled assets reach the uniform. Account names and custom endpoints are never image URLs. */
export function providerMark(provider: string) {
  const id = providerId(provider);
  return id ? marks[id] : undefined;
}
