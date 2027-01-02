// F94: the one sentence of a client being downloaded, for the terminal's window and for the sign-in form.
export const downloading = {
  en: { version: "Downloading {name} {v}…" },
  ru: { version: "Скачиваем {name} {v}…" },
  "pt-BR": { version: "Baixando {name} {v}…" },
};

const names: Record<string, string> = { claude: "Claude Code", antigravity: "Antigravity", codex: "Codex", kimi: "Kimi", opencode: "OpenCode", grok: "Grok" };

/** The sentence with the program a row of `/client-versions` names and its version. */
export const downloadingLine = (sentence: string, client: string, version: string) =>
  sentence.replace("{name}", names[client] ?? client).replace("{v}", version);
