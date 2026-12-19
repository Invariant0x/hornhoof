// Adapted from Hornhoof V2. Copyright (c) 2026 Ivan Korol. See Hornhoof-LICENSE.txt.
import type { Connection, Directory, ProviderName } from "@contract";
import { PLAN_NAMES, PLAN_PROVIDERS } from "./personal-plans";

// Same ordering and public names as prepare-worlds.mjs. Only the host
// knows which program authenticates a particular choice.
export const MODEL_PROVIDERS = ["custom_api", "local_model"] as const;
export const PROVIDER_NAMES = {
  ...PLAN_NAMES,
  custom_api: "API",
  local_model: "Local model",
} as const satisfies Record<string, ProviderName>;
export type ProviderId = keyof typeof PROVIDER_NAMES;

const providers = new Map<string, ProviderId>(
  [...PLAN_PROVIDERS, ...MODEL_PROVIDERS].map((id) => [PROVIDER_NAMES[id], id]),
);
export function displayProvider(value: string) {
  if (value === "ChatGPT") return "Codex";
  if (value === "OpenAI API") return "API";
  return value;
}
export function providerId(name: string) {
  return providers.get(displayProvider(name));
}

// An old automatically named account gets the current display name without
// changing the stored provider, user-supplied label or confirmed profile.
export function displayName(account: Pick<Connection, "name" | "provider">) {
  const { provider, name } = account;
  const label = displayProvider(provider);
  return provider !== label && name.trim() === provider ? label : name;
}

const fold = (value: string) => value.normalize("NFKC").trim().toLowerCase();
export function hasName(data: Directory, name: string, except?: string) {
  return data.subscriptions.some(
    (account) => account.id !== except && fold(displayName(account)) === fold(name),
  );
}

export function draftFor(data: Directory, provider: string) {
  let name = provider;
  for (let n = 2; hasName(data, name); n++) name = provider + " " + n;
  return { name, provider };
}

export function uid() {
  return (
    globalThis.crypto?.randomUUID?.() ??
    Date.now().toString(36) + "-" + Math.random().toString(36).slice(2)
  );
}
