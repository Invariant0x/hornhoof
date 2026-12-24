// @ts-expect-error The web build has no Node types; only this test reads files.
import { readdirSync, readFileSync } from "node:fs";
import { expect, test } from "vitest";

/** The house style: a size, a weight, a line, a distance, a width or a colour comes from `tokens.css`. */

/** What stays raw, each with why. An entry that no longer meets a declaration fails too. */
const BRAND = "a provider's own colour on its mark";
const PICTURE = "a monogram as large as the picture it stands in for";
const BANNER = "a banner heading that grows with the screen past the largest step";
const CREW = "slices/shared/crew/ui/web/";
const SWITCH = "slices/shared/settings/ui/web/settings.module.css: ";
const APPROVED = "the owner approved this switch as it is";
const EXCEPTIONS: Readonly<Record<string, string>> = {
  [CREW + "connect.module.css: color: #f29b73"]: BRAND,
  [CREW + "connect.module.css: color: #91bfff"]: BRAND,
  [CREW + "connect.module.css: color: #b2acff"]: BRAND,
  [CREW + "connect.module.css: color: #8ce7a4"]: BRAND,
  [CREW + "crew.module.css: --initial: 26px"]: PICTURE,
  [CREW + "profile.module.css: --initial: 32px"]: PICTURE,
  [CREW + "roster.module.css: --initial: 32px"]: PICTURE,
  "slices/shared/goals/ui/web/overview.module.css: font: var(--ui-medium) clamp(var(--ui-size-heading), 2.5cqw, 35px)/var(--ui-leading-title) var(--ui-display)": BANNER,
  "slices/shared/welcome/ui/web/Introduction.module.css: font: var(--ui-bold) clamp(var(--ui-size-heading), 5.5vw, 27px)/var(--ui-leading-title) var(--ui-display)": BANNER,
  "slices/shared/welcome/ui/web/Introduction.module.css: font-size: clamp(var(--ui-size-heading), 5.7vw, 33px)": BANNER,
  "slices/shared/phones/ui/web/addPhone.module.css: letter-spacing: 0.35em": "the pairing code is read digit by digit",
  [SWITCH + "background: #122233"]: APPROVED,
  [SWITCH + "border: var(--ui-border) solid #46667f"]: APPROVED,
  [SWITCH + "padding: 3px"]: APPROVED,
  [SWITCH + "background: #7894a8"]: APPROVED,
  [SWITCH + "background: #173f57"]: APPROVED,
  [SWITCH + "border-color: #70bdde"]: APPROVED,
  [SWITCH + "background: #a3eeff"]: APPROVED,
};

const RAW_COLOUR = /#[0-9a-f]{3,8}\b|\b(?:rgba?|hsla?)\(|(?<![-\w])(?:white|black)(?![-\w])/i;
const PX = /(?<![-\w.])(?:\d*\.)?\d+(?:px|rem)\b/;
/** A distance of its own: a positive step a token covers. A layout offset over 27px or a pull back is not one. */
const ownDistance = (value: string) =>
  value.replace(/\([^()]*(?:\([^()]*\))?[^()]*\)/g, "").split(/\s+/).some((word) => /^(\d*\.)?\d+px$/.test(word) && parseFloat(word) > 0 && parseFloat(word) <= 27);

function raw(property: string, value: string): boolean {
  if (RAW_COLOUR.test(value.replace(/url\([^)]*\)/g, ""))) return true;
  if (property === "font-size" || property === "--initial") return PX.test(value) || /\d(em|%)/.test(value);
  if (property === "font-weight") return /^(\d|bold|normal)/.test(value);
  if (property === "line-height") return /^\d/.test(value) && value !== "1" && value !== "0";
  if (property === "font") return PX.test(value) || /(?<![-\w.])[1-9]00(?![\w%])|(?<![-\w.])\d[1-9]0(?![\w%])/.test(value);
  if (property === "letter-spacing") return /\d(em|px)/.test(value) && parseFloat(value) !== 0;
  if (/^(gap|row-gap|column-gap|(padding|margin)(-[a-z-]+)?)$/.test(property)) return ownDistance(value);
  if (/^(border(-(top|right|bottom|left|block|inline)(-(start|end))?)?(-width)?|outline(-width)?)$/.test(property)) return PX.test(value);
  if (property.endsWith("radius")) return PX.test(value);
  // An icon keeps the set's own stroke; a drawn line takes a line width of the scale.
  return property === "stroke-width" && !value.startsWith("var(--ui-border");
}

/** Every declaration of the stylesheets outside the game, as "file: property: value". */
function declarations(): { place: string; property: string; value: string }[] {
  return (readdirSync("src", { recursive: true }) as string[])
    .filter((name) => name.endsWith(".css") && !name.includes("directions/ship") && !/(tokens|fonts)\.css$/.test(name))
    .flatMap((name) => {
      const css = (readFileSync("src/" + name, "utf8") as string).replace(/\/\*[\s\S]*?\*\/|@font-face\s*\{[^}]*\}/g, "");
      return [...css.matchAll(/(?<![-\w])(--[\w-]+|[a-z][a-z-]*)\s*:\s*([^;{}]+?)\s*(?:!important\s*)?(?=[;}])/g)]
        .map(([, property, found]) => {
          const value = found!.replace(/\s+/g, " ");
          return { place: `${name}: ${property}: ${value}`, property: property!, value };
        });
    });
}

test("a stylesheet takes its sizes, weights, lines, distances, widths and colours from the shared tokens", () => {
  const found = declarations().filter((d) => raw(d.property, d.value)).map((d) => d.place);
  expect(found.filter((place) => !EXCEPTIONS[place])).toEqual([]);
  expect(Object.keys(EXCEPTIONS).filter((place) => !found.includes(place))).toEqual([]);
});

test("the rule tells a raw value from a token", () => {
  for (const [property, value] of [["font-size", "15px"], ["font-weight", "500"], ["line-height", "1.4"], ["font", "500 14px Onest"],
    ["padding", "9px var(--ui-space-8)"], ["border", "1px solid var(--ui-line)"], ["color", "#fff"], ["background", "rgb(0 0 0 / 40%)"]] as const) {
    expect(raw(property, value), property + ": " + value).toBe(true);
  }
  for (const [property, value] of [["font-size", "var(--ui-size-body)"], ["line-height", "1"], ["padding", "calc(100% - 4px) 40px -8px"],
    ["font", "var(--ui-medium) var(--ui-size-body)/var(--ui-leading-row) var(--ui-font)"], ["white-space", "nowrap"],
    ["color", "color-mix(in srgb, var(--ui-text) 50%, transparent)"]] as const) {
    expect(raw(property, value), property + ": " + value).toBe(false);
  }
});

test("a connecting line of the goal graph is drawn by one thing: its stylesheet adds no piece beside the SVG", () => {
  expect(readFileSync("src/slices/shared/assignments/ui/web/graph.module.css", "utf8")).not.toMatch(/::(before|after)/);
});
