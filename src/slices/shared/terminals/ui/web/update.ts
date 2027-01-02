import type { ClientName, ClientVersion } from "@contract";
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
  Grok: "grok",
  GLM: "opencode",
  API: "opencode",
  "Local model": "opencode",
};

export type CliVersion = {
  /** The version in use. */
  version?: string;
  note?: string;
};

export function cliVersion(provider: string | undefined, clients: readonly ClientVersion[] | undefined, words: Words): CliVersion {
  const row = provider ? clients?.find((c) => c.client === clientOf[provider]) : undefined;
  if (!row) return {};
  // A client that is coming or could not be fetched has no version in use.
  if (row.state === "downloading") return { note: downloadingLine(words.updateDownloading, row.client, "") };
  if (row.state === "failed") return { note: words.updateFailed };
  return { version: row.inUse ? line(row.inUse).trim() || undefined : undefined };
}
