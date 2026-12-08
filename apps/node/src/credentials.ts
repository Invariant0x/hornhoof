import { closeSync, constants, existsSync, fstatSync, lstatSync, opendirSync, openSync, readSync, rmSync, type Dir } from 'node:fs';
import { join } from 'node:path';
import type { CredKind } from '@hornhoof/protocol';
import type { JobUser } from './isolation.js';
import { ensureDir, readPrivate, writePrivate } from './providers/process.js';

/* Where each kind of plan sign-in lives in the program's home. Claude Code takes its long token from
   CLAUDE_CODE_OAUTH_TOKEN, which the node sets from this file; Codex reads auth.json; Kimi Code reads its settings, which
   the node writes from the key; Claude Code in GLM mode reads glm-key. */
export const CRED_FILES: Record<CredKind, string> = { claude_token: 'claude-oauth-token', codex_auth: 'auth.json', kimi_key: 'kimi-key', glm_key: 'glm-key' };
/* Codex renews its own sign-in, so it runs on one machine of a plan at a time: the one holding this file. */
const LEASE_FILE = 'codex-lease';
/* A machine of a Codex plan that another machine runs: it is signed out of Codex here, whatever file a Codex that still
   runs on it writes, until it holds the plan again. */
const SPARE_FILE = 'codex-spare';
/* The SHA-256 of the sign-in the plan's program refused, kept with the node's state: a node that starts again, as after an
   update, stays signed out on that sign-in, with no turn and no question to the provider, until another one comes (#2424).
   With no sign-in to name there is no mark to keep, and the node finds out again on its first turn, as before. */
const REFUSED_FILE = 'signin-refused';
const REFUSED = /^[0-9a-f]{64}$/;
/* Where a program keeps a sign-in made on the machine itself, as in a terminal, when Hornhoof gave none: Claude Code's
   .credentials.json and Kimi Code's credentials folder. Codex and Claude Code in GLM mode keep theirs in the file Hornhoof
   writes. */
const OWN_FILE: Partial<Record<CredKind, string>> = { claude_token: '.credentials.json' };
const OWN_FOLDER: Partial<Record<CredKind, string>> = { kimi_key: 'credentials' };
/* A sign-in a program keeps is a file or a few, each small. The agents own the plan's home and could put anything there, as a
   file as long as a string may be, which takes no disk: the node reads no more of it than this, nor a folder of more files,
   so no turn hangs on it and no node falls over (#2473). */
const OWN_FILES = 16;
const OWN_BYTES = 64 * 1024;

/* A token or key is one word, so it cannot break the settings it goes into. */
const WORD = /^[A-Za-z0-9._~+/=-]{8,4096}$/;

export const holdsLease = (dir: string): boolean => existsSync(join(dir, LEASE_FILE));

export const isSpare = (dir: string): boolean => existsSync(join(dir, SPARE_FILE));

export function takeLease(dir: string): void {
  writePrivate(join(dir, LEASE_FILE), '', null);
  rmSync(join(dir, SPARE_FILE), { force: true });
}

/* Another machine of the plan runs Codex now: this one keeps no sign-in of it, so it says it is signed out. */
export function giveUpLease(dir: string, home: string, user: JobUser | null = null): void {
  rmSync(join(dir, LEASE_FILE), { force: true });
  writePrivate(join(dir, SPARE_FILE), '', null);
  dropCredential(home, 'codex_auth', user);
}

/* The sign-in the plan's program refused last, as its SHA-256, or null where none was refused or the mark is unreadable. */
export function refusedSignIn(dir: string): string | null {
  const value = readPrivate(join(dir, REFUSED_FILE))?.trim() ?? null;
  return value !== null && REFUSED.test(value) ? value : null;
}

/* Marks the sign-in the plan's program refused, by its SHA-256, or takes the mark away with null or no sign-in. */
export function keepRefusedSignIn(dir: string, digest: string | null): void {
  if (digest && REFUSED.test(digest)) writePrivate(join(dir, REFUSED_FILE), `${digest}\n`, null);
  else rmSync(join(dir, REFUSED_FILE), { force: true });
}

/* The sign-in the plan's program made on the machine itself, as its files hold it, or null where it keeps none there. */
export function ownSignIn(home: string, kind: CredKind): Uint8Array | null {
  const file = OWN_FILE[kind];
  const folder = OWN_FOLDER[kind];
  const names = file ? [file] : folder ? ownNames(home, folder) : [];
  const held: string[] = [];
  for (const name of names) {
    const text = readSmall(join(home, name), OWN_BYTES);
    if (text !== null) held.push(`${name}\n${text}`);
  }
  return held.length > 0 ? new TextEncoder().encode(held.join('\n')) : null;
}

/* The files of a program's own sign-in folder, by the order of their names: none where it is a link or no folder, or holds
   more files than a sign-in has. */
function ownNames(home: string, folder: string): string[] {
  try {
    if (!lstatSync(join(home, folder)).isDirectory()) return [];
  } catch {
    return [];
  }
  const names = firstNames(join(home, folder), OWN_FILES + 1);
  return names === null || names.length > OWN_FILES ? [] : names.sort().map(name => join(folder, name));
}

/* No more than max names of a folder, null where it cannot be read. The agents could put millions of names in the folder, and
   one read of them all held the node for seconds at each turn's start, or ran it out of memory (Security #2473): the node
   reads a few at a time and stops at max. */
function firstNames(path: string, max: number): string[] | null {
  let dir: Dir;
  try {
    dir = opendirSync(path, { bufferSize: max });
  } catch {
    return null;
  }
  try {
    const names: string[] = [];
    for (let entry = dir.readSync(); entry; entry = names.length < max ? dir.readSync() : null) names.push(entry.name);
    return names;
  } catch {
    return null;
  } finally {
    dir.closeSync();
  }
}

/* A plain file of the agents' home of at most max bytes, read as readPrivate reads one: null for anything else, and for one
   longer, however long it says it is, as a file of /proc says nothing. */
function readSmall(path: string, max: number): string | null {
  let fd: number;
  try {
    fd = openSync(path, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
  } catch {
    return null;
  }
  try {
    const st = fstatSync(fd);
    return st.isFile() && st.nlink === 1 && st.size <= max ? readUpTo(fd, max) : null;
  } catch {
    return null;
  } finally {
    closeSync(fd);
  }
}

function readUpTo(fd: number, max: number): string | null {
  const buffer = Buffer.alloc(max + 1);
  let length = 0, got = 0;
  do {
    got = readSync(fd, buffer, length, buffer.length - length, null);
    length += got;
  } while (got > 0 && length <= max);
  return length > max ? null : buffer.toString('utf8', 0, length);
}

/* The agents own the plan's home, so the node reads nothing there through a link. */
const read = readPrivate;
/* The sign-in Hornhoof gave lies there too, where the plan's agent may put any file in its place, and the node reads it at
   the start of each turn: it is read only up to the size of a sign-in, a key of one word or a Codex auth.json of a few KiB,
   so that what an agent puts there stops no turn and fills no memory of the node (#2473). */
const readSignIn = (path: string): string | null => readSmall(path, OWN_BYTES);

/* Keeps a plan's sign-in where its program reads it, readable by the agents' user alone. A Codex sign-in waits while
   another machine holds the plan's lease; false then. Throws on a value that is not a sign-in of that kind. */
export function applyCredential(dir: string, home: string, kind: CredKind, plain: Uint8Array, user: JobUser | null = null): boolean {
  const text = new TextDecoder().decode(plain);
  if (kind === 'codex_auth') {
    const auth: unknown = JSON.parse(text);
    if (!auth || typeof auth !== 'object' || Array.isArray(auth)) throw new Error('A Codex sign-in is a JSON object.');
    if (!holdsLease(dir)) return false;
    writePrivate(join(ensureDir(home), CRED_FILES.codex_auth), text, user);
    return true;
  }
  const value = text.trim();
  if (!WORD.test(value)) throw new Error('A sign-in key is one word of letters, digits and signs.');
  writePrivate(join(ensureDir(home), CRED_FILES[kind]), value + '\n', user);
  if (kind === 'kimi_key') writePrivate(join(home, 'config.toml'), kimiConfig(read(join(home, 'config.toml')) ?? '', value), user);
  return true;
}

export function dropCredential(home: string, kind: CredKind, user: JobUser | null = null): void {
  rmSync(join(home, CRED_FILES[kind]), { force: true });
  const config = kind === 'kimi_key' ? read(join(home, 'config.toml')) : null;
  if (config !== null) writePrivate(join(home, 'config.toml'), withoutKimiKey(config), user);
}

/* The sign-in this node holds, to seal for the plan's other nodes. */
export function heldCredential(home: string, kind: CredKind): Uint8Array | null {
  const text = readSignIn(join(home, CRED_FILES[kind]));
  if (text === null) return null;
  return new TextEncoder().encode(kind === 'codex_auth' ? text : text.trim());
}

/* The keys and tokens given to this node, which no screen or log shows. Codex's tokens are its adapter's to name. */
export function credentialSecrets(home: string): string[] {
  return (['claude_token', 'kimi_key', 'glm_key'] as const).map(k => readSignIn(join(home, CRED_FILES[k]))?.trim() ?? '').filter(Boolean);
}

/* Kimi Code with a Kimi Code membership key: a provider of type kimi at the coding endpoint with the key, and the
   coding model on it, as https://www.kimi.com/code/docs/en/kimi-code-cli/configuration/providers.html and
   .../configuration/config-files.html describe (checked 2026-11-02):
     [providers."<name>"]  type = "kimi", base_url = "https://api.kimi.com/coding/v1", api_key = "sk-..."
     [models."<alias>"]    provider = "<name>", model = "kimi-for-coding", max_context_size = 262144
   The alias is the one /login writes for that model, so an agent's model runs on a node signed in either way. */
const KIMI_PROVIDER = 'hornhoof-key';
const KIMI_MODEL = 'kimi-code/kimi-for-coding';
const KIMI_TABLES = [
  `[providers."${KIMI_PROVIDER}"]`,
  'type = "kimi"',
  'base_url = "https://api.kimi.com/coding/v1"',
  'api_key = "%KEY%"',
  '',
  `[models."${KIMI_MODEL}"]`,
  `provider = "${KIMI_PROVIDER}"`,
  'model = "kimi-for-coding"',
  'max_context_size = 262144',
  'display_name = "Kimi for Coding"',
  'capabilities = ["thinking", "always_thinking", "image_in", "video_in", "tool_use"]',
  '',
].join('\n');

/* A table this node writes: its provider with any of its own subtables, and the model, but not the model's overrides. */
function ours(header: string): boolean {
  const name = header.replace(/^\s*\[+\s*|\s*\]+\s*$/g, '');
  return name === `providers."${KIMI_PROVIDER}"` || name.startsWith(`providers."${KIMI_PROVIDER}".`) || name === `models."${KIMI_MODEL}"`;
}

function withoutKimiKey(config: string): string {
  const kept: string[] = [];
  let skip = false;
  for (const line of config.split('\n')) {
    if (/^\s*\[/.test(line)) skip = ours(line);
    if (!skip) kept.push(line);
  }
  return kept.join('\n').replace(/\n{3,}/g, '\n\n');
}

function kimiConfig(config: string, key: string): string {
  const rest = withoutKimiKey(config);
  const first = rest.search(/^\s*\[/m);
  const top = (first < 0 ? rest : rest.slice(0, first)).split('\n').filter(l => !/^\s*default_model\s*=/.test(l)).join('\n').trim();
  const tables = (first < 0 ? '' : rest.slice(first)).trim();
  return [`default_model = "${KIMI_MODEL}"`, top, tables, KIMI_TABLES.replace('%KEY%', key)].filter(Boolean).join('\n\n').replace(/\n*$/, '\n');
}
