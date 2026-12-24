// Adapted from Hornhoof V2. Copyright (c) 2026 Ivan Korol. See Hornhoof-LICENSE.txt.
import type { Connection, Directory, ProviderName } from "@contract";
import type { CrewWords } from "./crewCopy";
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
/** The shown name of a provider; the stored value is a key and never changes. `localModel` is the word for "Local model" in the interface language. */
export function displayProvider(value: string, localModel?: string) {
  if (value === "ChatGPT") return "Codex";
  if (value === "OpenAI API") return "API";
  if (value === "Local model" && localModel) return localModel;
  return value;
}
/** The shown name of a provider choice; `PROVIDER_NAMES` is the key map of the stored values. */
export const providerLabel = (id: ProviderId, localModel: string) =>
  id === "local_model" ? localModel : PROVIDER_NAMES[id];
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
export function hasName({ subscriptions }: Pick<Directory, "subscriptions">, name: string) {
  return subscriptions.some((account) => fold(displayName(account)) === fold(name));
}

export function draftFor(data: Directory, provider: string) {
  let name = provider;
  for (let n = 2; hasName(data, name); n++) name = provider + " " + n;
  return { name, provider };
}

/** The name offered for a new connection: the provider as the interface calls it. */
export function suggestedName(data: Directory, id: ProviderId, localModel: string) {
  return draftFor(data, providerLabel(id, localModel)).name;
}

export function uid() {
  return (
    globalThis.crypto?.randomUUID?.() ??
    Date.now().toString(36) + "-" + Math.random().toString(36).slice(2)
  );
}

/** The providers whose connection is a sign-in that can end and be repeated; a key is not. */
const SIGNS_IN = ["Codex", "ChatGPT", "Claude", "Kimi", "Antigravity"];
export const signsIn = ({ provider, profileId }: Connection) => !!profileId && SIGNS_IN.includes(provider);

/** What a subscription is called in the list and the card; an ended sign-in is not "enabled". */
export function connectionStatus({ enabled, limitsState }: Connection, words: CrewWords) {
  if (enabled && limitsState === "signed-out") return { text: words.loginNeeded, ok: false, warn: true };
  return { text: enabled ? words.enabled : words.disabled, ok: enabled, warn: undefined };
}

/** F100: the row of a subscription says what is wrong on any of its computers. */
export function rowStatus(records: readonly Connection[], words: CrewWords) {
  const each = records.map((s) => connectionStatus(s, words));
  return each.find((s) => !s.ok) ?? each[0]!;
}
