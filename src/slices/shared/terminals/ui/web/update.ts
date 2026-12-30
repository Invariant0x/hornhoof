import type { ClientName, ClientUpdates, ClientVersion } from "@contract";
import type { Words } from "./copy";
import { line } from "./text";
import { downloadingLine } from "../../../providers/ui/web";

// F94: what the console's header and its note say of the CLI's version.

const clientOf: Record<string, ClientName> = {
  Claude: "claude",
  Codex: "codex",
  ChatGPT: "codex",
  "OpenAI API": "codex",
  "Codex API": "codex",
  Kimi: "kimi",
  Antigravity: "antigravity",
  GLM: "opencode",
  API: "opencode",
  "Local model": "opencode",
};

const failures: Record<string, keyof Words> = {
  client_update_download: "updateDownload",
  client_update_integrity: "updateIntegrity",
  client_update_no_space: "updateNoSpace",
  client_update_unfit: "updateUnfit",
  client_update_silent: "updateUnfit",
};

export type CliVersion = {
  client?: ClientName;
  /** The version in use. */
  version?: string;
  /** The version the button offers. */
  offer?: string;
  note?: string;
};

export function cliVersion(provider: string | undefined, updates: ClientUpdates | undefined, words: Words): CliVersion {
  const row: ClientVersion | undefined = provider ? updates?.clients.find((c) => c.client === clientOf[provider]) : undefined;
  if (!row) return {};
  const clean = (value: string | null) => (value ? line(value).trim() || undefined : undefined);
  const version = clean(row.inUse);
  const next = clean(row.available);
  const phase = updates?.pressed?.client === row.client ? updates.pressed.phase : undefined;
  const newer = !!next && next !== version && row.state !== "unsupported";
  // An unfit version is not tried again until a newer one appears.
  const offered = (!phase || phase === "failed") && newer && (row.state === "available" || (row.state === "failed" && row.error !== "client_update_unfit"));
  let note: string | undefined;
  if (phase === "downloading" || (!phase && !version && row.state === "downloading")) note = downloadingLine(words.updateDownloading, row.client, next ?? "");
  else if (row.state === "failed" || phase === "failed") {
    const reason = words[(row.state === "failed" && failures[row.error ?? ""]) || "updateFailed"];
    const stays = version ? words.updateStays.replace("{v}", version) : words.updateStaysAny;
    // A client that could not be fetched at all has no version to go on with.
    note = !version && row.state === "failed" ? reason : reason + " " + stays;
  }
  return { client: row.client, version, offer: offered ? next : undefined, note };
}
