import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { Markdown } from "./Markdown";

const html = (text: string) => renderToStaticMarkup(<Markdown text={text} />);

test("the signs of a result become headings, lists, a table, code and links", () => {
  const out = html(
    "# Разбор\n\n**Статус:** готово, `npm test`\n\n- раз\n  - вложенный\n- два\n\n3. три\n4. четыре\n\n| А | Б |\n|---|:-:|\n| 1 | a\\|b |\n\n```ts\nconst a = 1 < 2;\n```\n\n[сайт](https://example.com/a) и https://example.org.",
  );
  expect(out).toContain("<h3>Разбор</h3>");
  expect(out).toContain("<strong>Статус:</strong>");
  expect(out).toContain("<code>npm test</code>");
  expect(out).toContain("<li>раз<ul><li>вложенный</li></ul></li><li>два</li>");
  expect(out).toContain('<ol start="3"><li>три</li><li>четыре</li></ol>');
  expect(out).toContain("<th>А</th><th>Б</th>");
  expect(out).toContain("<td>a|b</td>");
  expect(out).toContain("<pre><code>const a = 1 &lt; 2;</code></pre>");
  expect(out).toContain('<a href="https://example.com/a" target="_blank" rel="noopener noreferrer">сайт</a>');
  expect(out).toContain('href="https://example.org"');
});

test("an address named by an address is one link, and a pair of brackets belongs to the address", () => {
  const named = html("[**https://a.com/r**](https://a.com/r/pull/12)");
  expect(named.match(/href="[^"]*"/g)).toEqual(['href="https://a.com/r/pull/12"']);
  expect(named).toContain("<strong>https://a.com/r</strong>");
  expect(html("https://a.org/wiki/Python_(язык).")).toContain('href="https://a.org/wiki/Python_(язык)"');
  expect(html("(см. https://a.com/x)")).toContain('href="https://a.com/x"');
});

test("nothing of the text is run: no tags, no links of other kinds; names with underscores stay whole", () => {
  const out = html('<img src=x onerror=alert(1)>\n[x](javascript:alert(1)) [y](data:text/html,z) file_name_here 2 * 3 * 4');
  expect(out).not.toContain("<img");
  expect(out).not.toContain("<a ");
  expect(out).not.toContain("<em>");
  expect(out).toContain("file_name_here");
});

test("a line that closes its own code is no block, and only bare signs end one", () => {
  const out = html("```npm test```\n\nafter **it**");
  expect(out).toContain("<code>npm test</code>");
  expect(out).toContain("<strong>it</strong>");
  expect(html("~~~md\n~~~js\na\n~~~\nb")).toContain("<pre><code>~~~js\na</code></pre><p>b</p>");
});

test("a sign that is never closed stays text and the reading ends", () => {
  expect(html("**a\n```\nb")).toContain("<pre><code>b</code></pre>");
  expect(html("- \n-\n|\n#")).toContain("#");
});

test("a long text of unpaired signs is laid out at once", () => {
  const size = 200_000;
  const of = (piece: string) => piece.repeat(Math.ceil(size / piece.length));
  const texts = {
    brackets: of("["),
    ticks: of("`"),
    codes: of("`` a "),
    stars: of("*a "),
    links: of("[a]("),
    addresses: of("https://a("),
    pairs: "https://" + of("()") + "(",
    rule: "-" + of(" ") + "x",
    bold: of("**a "),
    underlined: of("__a "),
    struck: of("~~a "),
    heading: "# a" + of(" ") + "b",
    divider: "a|b\n" + of(" ") + "x-",
    blanks: "- a\n" + of("\n") + "  b",
    item: "- a\n" + of("  b\n"),
  };
  for (const [name, text] of Object.entries(texts)) {
    const from = performance.now();
    html(text);
    // A loaded machine is slow several times over; a parse that grows with the square takes tens of seconds.
    expect(performance.now() - from, name).toBeLessThan(8000);
  }
}, 60_000);

test("a text that did not change is not read again: a letter typed in a long chat draws none of its lines", () => {
  expect(Markdown).toMatchObject({ $$typeof: Symbol.for("react.memo"), compare: null });
});
