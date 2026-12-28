import type { ClientName, ClientUpdates, ClientVersion, TerminalLaneKind } from "@contract";
import type { Words } from "./copy";
import { line } from "./text";
import { downloadingLine } from "../../../providers/ui/web";

// F94: what the console's header and its note say of the CLI's version.

const clientOf: Record<TerminalLaneKind, ClientName> = {
  plan: "codex",
  claude: "claude",
  kimi: "kimi",
  antigravity: "antigravity",
  api: "opencode",
  glm: "opencode",
  custom_api: "opencode",
  local_model: "opencode",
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

export function cliVersion(kind: TerminalLaneKind | undefined, updates: ClientUpdates | undefined, words: Words): CliVersion {
  const row: ClientVersion | undefined = kind && updates?.clients.find((c) => c.client === clientOf[kind]);
  if (!row) return {};
  const clean = (value: string | null) => (value ? line(value).trim() || undefined : undefined);
  const inUse = clean(row.inUse);
  // A running line keeps the version it was started with.
  const running = updates?.line?.client === row.client ? updates.line : undefined;
  const version = clean(running?.version ?? null) ?? inUse;
  const next = clean(row.available);
  const phase = updates?.pressed?.client === row.client ? updates.pressed.phase : undefined;
  const newer = !!next && next !== inUse && row.state !== "unsupported";
  // An unfit version is not tried again until a newer one appears.
  const offered = (!phase || phase === "failed") && newer && (row.state === "available" || (row.state === "failed" && row.error !== "client_update_unfit"));
  let note: string | undefined;
  if (phase === "downloading" || (!phase && !version && row.state === "downloading")) note = downloadingLine(words.updateDownloading, row.client, next ?? "");
  else if (phase === "after_turn") note = words.updateAfterTurn.replace("{v}", next ?? "");
  else if (row.state === "failed" || phase === "failed") {
    const reason = words[(row.state === "failed" && failures[row.error ?? ""]) || "updateFailed"];
    const stays = version ? words.updateStays.replace("{v}", version) : words.updateStaysAny;
    // A client that could not be fetched at all has no version to go on with.
    note = !version && row.state === "failed" ? reason : reason + " " + stays;
  }
  return { client: row.client, version, offer: offered ? next : undefined, note };
}
