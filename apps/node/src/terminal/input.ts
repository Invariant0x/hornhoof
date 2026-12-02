import { stripEscapes } from '../providers/process.js';
import type { TermProgram } from './programs.js';

/* Dim text is a suggestion, or a marker in Codex's history, rather than input a person typed. */
export function withoutDim(screen: string): string {
  let dim = false;
  const text = screen.split(/(\x1b\[[0-9;]*m)/).map(part => {
    const codes = part.match(/^\x1b\[([0-9;]*)m$/);
    if (!codes) return dim ? part.replace(/[^\n]/g, '') : part;
    dim = dimAfter(codes[1]!, dim);
    return '';
  }).join('');
  return stripEscapes(text);
}

function dimAfter(codes: string, dim: boolean): boolean {
  /* RGB values can contain 0, 2 or 22 without changing the text's weight. */
  const weights = (codes || '0').replace(/(?:38|48|58);(?:2;\d+;\d+;\d+|5;\d+)/g, '').split(';').filter(Boolean).map(Number);
  for (const code of weights) {
    if (code === 0 || code === 22) dim = false;
    if (code === 2) dim = true;
  }
  return dim;
}

/* Kimi Code's input is a box of its own, with `>` on its first row and the rest of a draft on the rows under it. Its welcome
   is a box too, without the `>`. */
function boxedInput(screen: string): string | null {
  const box = [...screen.matchAll(/^[ \t]*╭─[^\n]*\n[ \t]*│[ \t]*>[ \t]?([^\n]*(?:\n[ \t]*│[^\n]*)*)\n[ \t]*╰─[^\n]*$/gm)].at(-1);
  if (!box) return null;
  const rows = box[1]!.split('\n').map((row, i) => (i ? row.replace(/^[ \t]*│/, '') : row).replace(/│?[ \t]*$/, '').trim());
  return rows.join('\n').trim();
}

const SGR = '\\x1b\\[[0-9;:]*m';
const SGR_SPLIT = /(\x1b\[[0-9;:]*m)/;
const AGY_RULE = `[ \\t]*(?:${SGR})*[─━═]{2,}(?:${SGR})*[ \\t]*`;
const AGY_BOX = new RegExp(`^${AGY_RULE}\\n[ \\t]*(?:${SGR})*>([\\s\\S]*?)(?=\\n${AGY_RULE}$)`, 'gm');
const CARD_ROW = /^[ \t]*(?:[╭┌┏╔][─━═]+[╮┐┓╗]?|[│┃▌▏║][^│┃▌▏║┬┴┼]*[│┃▌▏║]?)[ \t]*$/;
const DISMISS_ROW = /^(?:[ \t]*[│┃▌▏║]?[ \t]*\(?|.*(?:[·•-]|\()[ \t]*)esc to dismiss\)?[ \t│┃▌▏║]*$/i;

type HintStyle = { dim: boolean; muted: boolean; fg: string | null; bold: boolean; reverse: boolean; bg: boolean };

const emptyHintStyle = (): HintStyle => ({ dim: false, muted: false, fg: null, bold: false, reverse: false, bg: false });

function keepSgr(screen: string): string {
  return screen.split(SGR_SPLIT).map((part, i) => (i % 2 ? part : stripEscapes(part))).join('');
}

function normalizeSgrCodes(codes: string): string {
  return (codes || '0')
    .replace(/(38|48|58):2:(?:\d*:)?(\d+):(\d+):(\d+)/g, '$1;2;$2;$3;$4')
    .replace(/(38|48|58):5:(\d+)/g, '$1;5;$2')
    .replace(/\d+:[0-9:]*/g, '59');
}

function mutedPalette(nums: number[], index: number): { skip: number; fg: string; muted: boolean } {
  const color = nums[index + 2] ?? -1;
  return { skip: 2, fg: `5:${color}`, muted: color === 8 || (color >= 238 && color <= 251) };
}

function mutedRgb(nums: number[], index: number): { skip: number; fg: string; muted: boolean } {
  const [r = 0, g = 0, b = 0] = nums.slice(index + 2, index + 5);
  const high = Math.max(r, g, b);
  return { skip: 4, fg: `2:${r}:${g}:${b}`, muted: high - Math.min(r, g, b) <= 50 && high >= 60 && high <= 185 };
}

function extendedColor(nums: number[], index: number): { skip: number; fg: string | null; muted: boolean } {
  if (nums[index + 1] === 5) return mutedPalette(nums, index);
  if (nums[index + 1] === 2) return mutedRgb(nums, index);
  return { skip: 0, fg: null, muted: false };
}

function applyForegroundSgr(style: HintStyle, code: number): void {
  if (code === 39) Object.assign(style, { fg: null, muted: false });
  else if (code === 90) Object.assign(style, { fg: '90', muted: true });
  else if ((code >= 30 && code <= 37) || (code >= 91 && code <= 97)) Object.assign(style, { fg: String(code), muted: false });
}

const SIMPLE_FLAGS: Record<number, Partial<HintStyle>> = {
  1: { bold: true }, 2: { dim: true }, 7: { reverse: true },
  22: { bold: false, dim: false }, 27: { reverse: false }, 49: { bg: false },
};

function applySimpleSgr(style: HintStyle, code: number): void {
  if (code === 0) Object.assign(style, emptyHintStyle());
  else if (SIMPLE_FLAGS[code]) Object.assign(style, SIMPLE_FLAGS[code]);
  else if ((code >= 40 && code <= 47) || (code >= 100 && code <= 107)) style.bg = true;
  else applyForegroundSgr(style, code);
}

function advanceExtendedSgr(nums: number[], index: number, code: number, style: HintStyle): number {
  const ext = extendedColor(nums, index);
  if (code === 38) Object.assign(style, { fg: ext.fg, muted: ext.muted });
  if (code === 48) style.bg = true;
  return ext.skip;
}

function advanceHintStyle(codes: string, style: HintStyle): void {
  const nums = normalizeSgrCodes(codes).split(';').map(part => Number(part || '0'));
  for (let i = 0; i < nums.length; i++) {
    const code = nums[i]!;
    if (code === 38 || code === 48 || code === 58) i += advanceExtendedSgr(nums, i, code, style);
    else applySimpleSgr(style, code);
  }
}

function styleAfter(text: string, initial = emptyHintStyle()): HintStyle {
  const style = { ...initial };
  for (const [i, part] of text.split(SGR_SPLIT).entries()) {
    if (i % 2) advanceHintStyle(part.slice(2, -1), style);
  }
  return style;
}

function lineForeground(below: string, initial: HintStyle, targetLine: number): string | null {
  const style = { ...initial };
  let line = 0;
  for (const part of below.split(/(\x1b\[[0-9;:]*m|\n)/)) {
    if (part === '\n') line++;
    else if (part.startsWith('\x1b[')) advanceHintStyle(part.slice(2, -1), style);
    else if (line === targetLine && part.trim()) return style.fg;
    if (line > targetLine) break;
  }
  return null;
}

/* Reads Muted foreground from Antigravity's '? for shortcuts' footer, or from the closing rule while a menu hides the footer. */
function footerMutedFg(below: string, initial: HintStyle): string | null {
  const footer = stripEscapes(below.replace(new RegExp(SGR, 'g'), '')).split('\n')[2]?.trimStart() ?? '';
  return lineForeground(below, initial, footer.startsWith('? for shortcuts') ? 2 : 1);
}

function isMutedHint(s: HintStyle, mutedFg: string | null): boolean {
  const explicit = mutedFg !== null && mutedFg !== '90';
  const muted = (mutedFg !== null && s.fg === mutedFg) || (explicit ? s.fg === '90' || s.fg === '5:8' : s.muted);
  return muted && !s.bold && !s.reverse && !s.bg;
}

/* Antigravity 1.5.19 renders its mode placeholder and argument hints in Muted foreground rather than SGR 2 dim weight. */
function withoutAgyHint(text: string, initial: HintStyle, mutedFg: string | null, keepDim = false): string {
  const style = { ...initial };
  return text.split(SGR_SPLIT).map((part, i) => {
    if (i % 2) {
      advanceHintStyle(part.slice(2, -1), style);
      return '';
    }
    return (!keepDim && style.dim) || isMutedHint(style, mutedFg) ? part.replace(/[^\n]/g, '') : part;
  }).join('');
}

function agyBox(screen: string): { cleaned: string; box: RegExpExecArray; start: number; entry: HintStyle; below: string; mutedFg: string | null } | null {
  const cleaned = keepSgr(screen);
  const box = [...cleaned.matchAll(AGY_BOX)].at(-1);
  if (!box) return null;
  const start = box.index! + box[0].length - box[1]!.length;
  const entry = styleAfter(cleaned.slice(0, start));
  const below = cleaned.slice(box.index! + box[0].length);
  return { cleaned, box, start, entry, below, mutedFg: footerMutedFg(below, styleAfter(box[1]!, entry)) };
}

/* Strips only Muted foreground inside Antigravity's current prompt box, leaving SGR 2 placeholders visible to completion checks. */
export function withoutAgyMutedPrompt(screen: string): string {
  const found = agyBox(screen);
  if (!found) return screen;
  const { cleaned, box, start, entry, below, mutedFg } = found;
  const kept = withoutAgyHint(box[1]!, entry, mutedFg, true);
  return (cleaned.slice(0, start) + (kept.trim() ? kept : '') + below).replace(new RegExp(SGR, 'g'), '');
}

function borderedBanner(rows: string[]): string | null {
  let start = rows.length;
  while (start > 0 && CARD_ROW.test(rows[start - 1]!)) start--;
  const card = rows.slice(start);
  const body = card[0] && /^[ \t]*[╭┌┏╔]/.test(card[0]) ? card.slice(1) : card;
  return (body.length >= 2 || /[·•-]/.test(body[0] ?? '')) && DISMISS_ROW.test(card.at(-1)!) ? card.join('\n').trim() : null;
}

function plainStartupBanner(above: string): string | null {
  if (/^[ \t]*> \S/m.test(above)) return null;
  const block = above.split(/\n[ \t]*\n/).at(-1)?.trim() ?? '';
  const last = block.split('\n').at(-1) ?? '';
  return !/^[ \t]*>/.test(last) && DISMISS_ROW.test(last) ? block : null;
}

/* A startup card standing right above Antigravity's input box that asks for Escape to dismiss it. */
export function agyBanner(screen: string): string | null {
  const found = agyBox(screen);
  if (!found) return null;
  const above = stripEscapes(found.cleaned.slice(0, found.box.index!).replace(new RegExp(SGR, 'g'), ''))
    .trimEnd()
    .replace(/(?:^|\n)[ \t]*[╰└┗╚][─━═]+[╯┘┛╝][ \t]*$/, '')
    .trimEnd();
  return borderedBanner(above.split('\n')) ?? plainStartupBanner(above);
}

/* The closing rule belongs to the next box too when history puts two boxes together. */
export function agyPrompt(screen: string): { input: string; footer: string } | null {
  const found = agyBox(screen);
  if (!found) return null;
  const footer = withoutDim(found.below).replace(new RegExp(SGR, 'g'), '').split('\n')[2] ?? '';
  return { input: withoutAgyHint(found.box[1]!, found.entry, found.mutedFg).trim(), footer: footer.trim() };
}

function promptedInput(kind: 'claude' | 'codex', screen: string, shown: string): string | null {
  const marker = kind === 'claude' ? '❯' : '›';
  const prompt = [...screen.matchAll(new RegExp(`^[ \\t]*${marker}[ \\t]?(.*)$`, 'gm'))].at(-1);
  if (!prompt) return null;
  const rest = screen.slice(prompt.index + prompt[0].length);
  if (kind === 'codex') return codexInput(prompt[1]!, rest, shown);
  /* An unfinished box may hide the rest of a person's draft. Wait for its closing rule before typing. */
  const above = screen.slice(0, prompt.index).trimEnd();
  if (/(?:^|\n)[ \t]*[─━═]{2,}[ \t]*$/.test(above)) return framedInput(prompt[1]!, rest);
  return inputRows(prompt[1]!, rest);
}

const inputRows = (first: string, below: string): string => `${first}${below.split(/\n[ \t]*[─━═╰└]/, 1)[0]!}`.replace(/[ \t]+$/gm, '').trim();

/* Codex draws its footer last, under an empty row, in whatever words and style. A person's draft can hold empty rows too, so
   only the last empty row of what the screen shows ends the input. That row and what is under it prove nothing by themselves:
   they may be the rest of a draft whose first rows are empty, on a screen with no footer. Nor does a bare prompt, whose rows may
   not be drawn yet or may not fit. So an input is empty only when Codex says so, with the dim placeholder it shows on its
   prompt's row while nothing is typed. Otherwise nobody can tell, and the words stay out. */
function codexInput(first: string, rest: string, shown: string): string | null {
  const rows = rest.split('\n');
  const seen = shown.split('\n').slice(-rows.length);
  const last = seen.findLastIndex(row => row.trim());
  const empty = seen.slice(0, last + 1).findLastIndex(row => !row.trim());
  const input = inputRows(first, rows.slice(0, empty < 0 ? last + 1 : empty).join('\n'));
  const proven = input || seen[0]!.replace(/^[ \t]*›/, '').trim();
  return proven ? input : null;
}

function framedInput(first: string, rest: string): string | null {
  const end = rest.search(/\n[ \t]*[─━═]{2,}/);
  return end < 0 ? null : `${first}${rest.slice(0, end)}`.trim();
}

/* Only the current input counts; earlier prompts belong to the conversation above it. */
export function inputOf(kind: TermProgram['kind'], screen: string): string | null {
  if (kind === 'kimi') return boxedInput(stripEscapes(screen));
  if (kind === 'antigravity') return agyPrompt(screen)?.input ?? null;
  return promptedInput(kind, withoutDim(screen), stripEscapes(screen));
}

/* The program waits at its prompt with nothing typed. */
export function atEmptyPrompt(kind: TermProgram['kind'], screen: string): boolean {
  return (kind !== 'antigravity' || !agyBanner(screen)) && inputOf(kind, screen) === '';
}
