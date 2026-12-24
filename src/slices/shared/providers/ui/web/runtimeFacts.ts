import type { FactSource, RuntimeFacts } from "@contract";
import { endpoint, request } from "./client";

export type { FactSource, RuntimeFacts };

type Via = NonNullable<RuntimeFacts["via"]>;
const SOURCES: readonly FactSource[] = ["cli", "cli-cached", "setting"];
const VIAS: readonly Via[] = ["protocol", "journal", "status-line"];
const plain = (v: unknown): v is string => typeof v === "string" && v.length > 0 && v.length <= 64 && !/[\p{Cc}\p{Cf}<>]/u.test(v);
const source = (v: unknown): FactSource | undefined => SOURCES.find((s) => s === v);
const reported = (s?: FactSource) => s === "cli" || s === "cli-cached";

/**
 * F46 v2: the model and effort of this work, for a card with or without a terminal. Each value has its source:
 * `cli` (the live line's CLI said it), `cli-cached` (it said so before; `confirmedAt` is when) or `setting` (the
 * assignment the CLI is given). Only reads: no attach, no connection. A value nobody knows is left out.
 * `base` is the provider API of the installation the profile is on (see `providerBackend`).
 */
export async function runtimeFacts(profile: string, agentId: string, signal?: AbortSignal, base = endpoint): Promise<RuntimeFacts> {
  const reply = await request<Record<string, unknown> | null>(
    base + "/session",
    { expectedProfile: profile, agentId, action: "facts" },
    signal,
  );
  const facts: RuntimeFacts = {};
  if (!reply || typeof reply !== "object" || Array.isArray(reply)) return facts;
  const modelSource = source(reply.modelSource);
  const effortSource = source(reply.effortSource);
  if (plain(reply.model) && modelSource) {
    facts.model = reply.model;
    facts.modelSource = modelSource;
  }
  if (plain(reply.effort) && effortSource) {
    facts.effort = reply.effort;
    facts.effortSource = effortSource;
  }
  if (reported(facts.modelSource) || reported(facts.effortSource)) {
    const via = VIAS.find((v) => v === reply.via);
    if (via) facts.via = via;
    const at = reply.confirmedAt;
    if (typeof at === "number" && Number.isSafeInteger(at) && at > 0) facts.confirmedAt = at;
  }
  return facts;
}
