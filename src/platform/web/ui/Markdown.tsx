import { Fragment, memo, type ReactNode } from "react";
import s from "./markdown.module.css";

// The Markdown that models write, as React elements. Nothing of the text is ever HTML: what is not a known
// sign stays text. A link is one only for http, https and mail, and it opens outside.

// A text may be a megabyte: every sign that waits for its pair gives up within a line and a bounded length.
const INLINE =
  /(`+)([\s\S]+?)\1|\[([^[\]\n]{1,500})\]\(([^()\s]*(?:\([^()\s]*\)[^()\s]*)*)(?:\s+"[^"]*")?\)|\*\*(?=\S)([^\n]{0,1000}?\S)\*\*|__(?=\S)([^\n]{0,1000}?\S)__(?![\p{L}\p{N}])|~~(?=\S)([^\n]{0,1000}?\S)~~|\*(?=[^\s*])([^*\n]*?[^\s*])\*|(?<![\p{L}\p{N}])_(?=\S)([^_\n]*?\S)_(?![\p{L}\p{N}])|(https?:\/\/[^\s<>()]*(?:\([^\s<>()]*\)[^\s<>()]*)*(?<=[^.,:;!?'"»])(?<!:\/\/))/u;

const link = (href: string, body: ReactNode) =>
  /^(https?:|mailto:)/i.test(href) ? (
    <a href={href} target="_blank" rel="noopener noreferrer">
      {body}
    </a>
  ) : (
    body
  );

/** `linked`: the text is a link already, and an address in it opens nothing of its own. */
function inline(text: string, linked = false): ReactNode[] {
  const out: ReactNode[] = [];
  let rest = text;
  for (let m = INLINE.exec(rest); m; m = INLINE.exec(rest)) {
    const [all, , code, label, href, strong, strong2, gone, em, em2, url] = m;
    out.push(rest.slice(0, m.index));
    const key = out.length;
    if (code !== undefined) out.push(<code key={key}>{code}</code>);
    else if (label !== undefined) out.push(<Fragment key={key}>{link(href!, inline(label, true))}</Fragment>);
    else if (url !== undefined) out.push(<Fragment key={key}>{linked ? url : link(url, url)}</Fragment>);
    else if (gone !== undefined) out.push(<del key={key}>{inline(gone, linked)}</del>);
    else if (em !== undefined || em2 !== undefined) out.push(<em key={key}>{inline(em ?? em2!, linked)}</em>);
    else out.push(<strong key={key}>{inline(strong ?? strong2!, linked)}</strong>);
    rest = rest.slice(m.index + all.length);
  }
  out.push(rest);
  return out;
}

// A line with its own closing signs is code within a text, not the start of a block.
const FENCE = /^\s*(```+(?=[^`]*$)|~~~+)/;
const HEADING = /^(#{1,6})\s+(.*)$/;
const RULE = /^\s*([-*_])(\s*\1){2,}\s*$/;
const ITEM = /^(\s*)([-*+]|\d{1,9}[.)])\s+(.*)$/;
const QUOTE = /^\s*>\s?/;
const DIVIDER = /^\s*(?:\|\s*)?:?-+:?\s*(?:\|\s*:?-+:?\s*)*(?:\|\s*)?$/;
const table = (lines: string[], i: number) => lines[i]!.includes("|") && !!lines[i + 1]?.includes("-") && DIVIDER.test(lines[i + 1]!);
const starts = (lines: string[], i: number) =>
  [FENCE, HEADING, RULE, ITEM, QUOTE].some((sign) => sign.test(lines[i]!)) || table(lines, i);
const cells = (row: string) =>
  row
    .trim()
    .replace(/^\||(?<!\\)\|$/g, "")
    .split(/(?<!\\)\|/)
    .map((cell) => cell.trim().replaceAll("\\|", "|"));
const indent = (line: string) => line.length - line.trimStart().length;
/** A heading without its closing signs. */
const title = (text: string) => {
  const whole = text.trimEnd();
  let end = whole.length;
  while (whole[end - 1] === "#") end--;
  return whole.slice(0, end).trimEnd();
};

function blocks(lines: string[]): ReactNode[] {
  const out: ReactNode[] = [];
  let i = 0;
  const take = (more: (line: string) => boolean) => {
    const from = i;
    while (i < lines.length && more(lines[i]!)) i++;
    return lines.slice(from, i);
  };
  while (i < lines.length) {
    const line = lines[i]!;
    const key = out.length;
    const fence = FENCE.exec(line)?.[1];
    const heading = HEADING.exec(line);
    const item = ITEM.exec(line);
    if (!line.trim()) i++;
    else if (fence) {
      i++;
      const code = take((l) => !l.trim().startsWith(fence) || l.trim().replaceAll(fence[0]!, "") !== "");
      i++;
      out.push(
        <pre key={key}>
          <code>{code.join("\n")}</code>
        </pre>,
      );
    } else if (heading) {
      i++;
      // The card's own title is the second level.
      const Tag = `h${Math.min(heading[1]!.length + 2, 6)}` as "h3";
      out.push(<Tag key={key}>{inline(title(heading[2]!))}</Tag>);
    } else if (RULE.test(line)) {
      i++;
      out.push(<hr key={key} />);
    } else if (table(lines, i)) {
      const head = cells(line);
      i += 2;
      const rows = take((l) => l.includes("|")).map(cells);
      out.push(
        <div key={key} className={s.table}>
          <table>
            <thead>
              <tr>
                {head.map((cell, n) => (
                  <th key={n}>{inline(cell)}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {rows.map((row, r) => (
                <tr key={r}>
                  {head.map((_, n) => (
                    <td key={n}>{inline(row[n] ?? "")}</td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>,
      );
    } else if (QUOTE.test(line)) {
      out.push(<blockquote key={key}>{blocks(take((l) => QUOTE.test(l)).map((l) => l.replace(QUOTE, "")))}</blockquote>);
    } else if (item) {
      const level = item[1]!.length;
      const ordered = /\d/.test(item[2]!);
      const items: ReactNode[] = [];
      for (let m = ITEM.exec(lines[i] ?? ""); m && m[1]!.length === level && /\d/.test(m[2]!) === ordered; ) {
        i++;
        // What is set further in belongs to the item, with the blank lines between.
        const under: string[] = [];
        let next = i;
        while (i < lines.length) {
          // The next line with words; found once for a whole run of blank ones.
          if (next < i) next = i;
          while (next < lines.length && !lines[next]!.trim()) next++;
          if (next === lines.length || indent(lines[next]!) <= level) break;
          under.push(lines[i++]!);
        }
        const cut = under.reduce((least, l) => (l.trim() ? Math.min(least, indent(l)) : least), Infinity);
        items.push(
          <li key={items.length}>
            {inline(m[3]!)}
            {under.length > 0 && blocks(under.map((l) => l.slice(cut)))}
          </li>,
        );
        while (i < lines.length && !lines[i]!.trim() && ITEM.exec(lines[i + 1] ?? "")?.[1]?.length === level) i++;
        m = ITEM.exec(lines[i] ?? "");
      }
      out.push(
        ordered ? (
          <ol key={key} start={Number.parseInt(item[2]!, 10)}>
            {items}
          </ol>
        ) : (
          <ul key={key}>{items}</ul>
        ),
      );
    } else {
      i++;
      const text = [line, ...take((l) => !!l.trim() && !starts(lines, i))];
      out.push(<p key={key}>{inline(text.join("\n"))}</p>);
    }
  }
  return out;
}

// A long chat draws again with every letter typed: a text that did not change is not read again.
export const Markdown = memo(function Markdown({ text }: { text: string }) {
  return (
    <div className={s.markdown} dir="auto" data-text>
      {blocks(text.replace(/\r\n?/g, "\n").split("\n"))}
    </div>
  );
});
