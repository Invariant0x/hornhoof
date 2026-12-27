// Attachments of the work chat (F08, MEDIA). The host passes the file ports of message-media;
// this slice never imports them. A letter carries its files as trailing marker lines
// `[[hh-file:<id>:<size>:<type>:<name>]]` (at most four), which inbox checks and rewrites from
// its own record. Files are only shown or offered for download: never run, never rendered as a page.

import type { AskDelivery } from "./deliveryNotes";

export type MediaFile = Readonly<{ id: string; name: string; type: string; size: number }>;

/** A file already sent in some conversation of the project. */
export type ProjectFile = MediaFile & Readonly<{ thread: string; atMs: number }>;
export type FileSource = Readonly<{ thread: string; id: string }>;

/** What the host gives the chat for files: upload, removal of a draft, the address to show one and,
    once a turn answered, what the agent's CLI made of a sent file. `files`, `take` and `link` let a file
    the project already has be attached without sending it again. */
export type MediaPorts = {
  upload: (thread: string, file: File, signal?: AbortSignal) => Promise<MediaFile>;
  remove: (thread: string, id: string) => Promise<void>;
  url: (thread: string, id: string) => string;
  delivery?: AskDelivery;
  files?: (signal?: AbortSignal) => Promise<readonly ProjectFile[]>;
  /** A new draft of `thread` that shows the file `source`. */
  take?: (thread: string, source: FileSource, signal?: AbortSignal) => Promise<MediaFile>;
  /** The file a text is the address of; undefined for any other text. */
  link?: (text: string) => FileSource | undefined;
  /** The server's limit for one file, so a too large file is refused before it is sent. */
  maxBytes: number;
};

export const MAX_FILES = 4;

const MARKER = /^\[\[hh-file:([0-9a-f]{32}):(\d+):([^:\]]*):([^:\]]*)\]\]$/;

export function marker(f: MediaFile) {
  return "[[hh-file:" + f.id + ":" + f.size + ":" + encodeURIComponent(f.type) + ":" + encodeURIComponent(f.name) + "]]";
}

function parse(line: string): MediaFile | undefined {
  const m = MARKER.exec(line);
  if (!m) return undefined;
  const [, id, size, type, name] = m;
  if (id === undefined || size === undefined || type === undefined || name === undefined) return undefined;
  try {
    return { id, size: Number(size), type: decodeURIComponent(type), name: decodeURIComponent(name) };
  } catch {
    return undefined;
  }
}

/** The body of a letter: its text, then one marker line per file. */
export function compose(text: string, files: readonly MediaFile[]) {
  return [text.trim(), ...files.map(marker)].filter(Boolean).join("\n");
}

/** Text and files of a letter. Only the trailing marker lines count, as inbox reads them; all of them are shown,
    also those of a held answer that goes as several letters. */
export function split(body: string): { text: string; files: MediaFile[] } {
  const lines = body.split("\n");
  const files: MediaFile[] = [];
  for (;;) {
    const last = lines.at(-1);
    const file = last === undefined ? undefined : parse(last);
    if (!file) break;
    files.unshift(file);
    lines.pop();
  }
  return { text: lines.join("\n").trimEnd(), files };
}

/** A letter told in words, where no file can be drawn: its text, then the names of its files. */
export function letterWords(body: string) {
  const { text, files } = split(body);
  return [text, ...files.map((f) => f.name)].filter(Boolean).join("\n");
}

/** Codes with which inbox refuses a letter because of its files (the text alone would pass). */
export const LETTER_CODES: ReadonlySet<string> = new Set([
  "invalid_attachment",
  "too_many_attachments",
  "media_not_found",
  "size_mismatch",
  "already_attached",
  "attachments_not_allowed",
]);

/** The machine code of a refused request, when the error carries one. */
export function mediaCode(error: unknown): string | undefined {
  const code = error instanceof Error && "code" in error ? error.code : undefined;
  return typeof code === "string" ? code : undefined;
}

/** The address of a file of a thread; undefined where the host gives none. */
export function addressOf(media: MediaPorts | undefined, thread: string, id: string) {
  try {
    return media?.url(thread, id);
  } catch {
    return undefined;
  }
}
