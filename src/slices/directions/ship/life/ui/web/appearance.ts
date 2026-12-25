import type { WardrobeStyle } from "../../../routines/contract/life";
import tones from "./tones.json";
export type Profile = {
  name?: string;
  /** Local image URL supplied by the host only for agents with a provider. */
  providerMark?: string;
  portrait?: number;
  gender?: "male" | "female";
  skin?: number;
  hair?: number;
  beard?: boolean;
  style?: "short" | "waves" | "crop" | "bun" | "curls";
  level?: number;
  wardrobeStyle?: WardrobeStyle;
  tidiness?: number;
};
export type Cast = Readonly<Record<string, Profile>>;

// Physical occupations and reservations stay independent of face selection.
// Only public appearance attributes cross the host boundary.
// The four original portrait sheets each contain five rows of five.
// Keep palette, hairstyle and facial hair stable when a job or outfit changes.
const portraitSkin = [0xdba888, 0xc28c6d, 0xb7795b, 0x8a523f, 0x6c4132];
const portraitHair = [0x181516, 0x302019, 0x71371c, 0x9f7954, 0x554e4c, 0x9e9486];
const haircuts = ["bun", "waves", "curls", "short", "crop"] as const;
const portraitLooks: readonly [number, number, number, boolean?][] = [
  [0, 1, 0],
  [1, 0, 0],
  [4, 0, 2],
  [2, 0, 2],
  [0, 5, 1],
  [2, 0, 3, true],
  [1, 1, 2, true],
  [4, 4, 4, true],
  [2, 0, 1, true],
  [2, 4, 1, true],
  [1, 0, 3],
  [0, 2, 1],
  [2, 0, 0],
  [3, 0, 2],
  [0, 3, 3],
  [2, 0, 2, true],
  [3, 0, 0, true],
  [1, 5, 1, true],
  [2, 0, 0, true],
  [4, 0, 4, true],
  [2, 0, 1],
  [2, 0, 1],
  [3, 3, 4],
  [1, 1, 0],
  [1, 0, 0],
  [4, 5, 2],
  [1, 1, 0],
  [1, 0, 0],
  [0, 3, 3],
  [2, 0, 1],
  [4, 0, 2, true],
  [1, 1, 3, true],
  [2, 0, 4],
  [2, 0, 2, true],
  [1, 5, 1, true],
  [1, 0, 0],
  [4, 0, 2],
  [0, 2, 2],
  [1, 0, 1],
  [2, 0, 0],
  [2, 0, 0, true],
  [0, 1, 2, true],
  [4, 4, 4, true],
  [1, 1, 1, true],
  [2, 0, 3, true],
  [2, 1, 1],
  [0, 1, 4],
  [3, 1, 2],
  [1, 5, 1],
  [2, 0, 0],
  [0, 2, 3],
  [1, 0, 1],
  [0, 5, 0],
  [2, 0, 0],
  [4, 0, 2],
  [2, 0, 1, true],
  [0, 4, 1, true],
  [4, 0, 4, true],
  [2, 0, 3, true],
  [2, 4, 3, true],
  [2, 0, 1],
  [1, 5, 1],
  [4, 0, 2],
  [0, 3, 1],
  [1, 0, 3],
  [1, 4, 1, true],
  [3, 0, 2, true],
  [0, 1, 4, true],
  [1, 0, 1, true],
  [4, 4, 3, true],
  [2, 0, 1],
  [0, 5, 1],
  [3, 1, 2],
  [1, 0, 0],
  [0, 5, 1],
  [1, 0, 1],
  [0, 2, 0],
  [4, 0, 2],
  [0, 3, 3],
  [2, 0, 0],
  [2, 0, 3, true],
  [1, 4, 1, true],
  [4, 0, 4, true],
  [3, 0, 2, true],
  [2, 4, 0, true],
  [2, 4, 1],
  [3, 0, 4],
  [1, 0, 0],
  [0, 3, 1],
  [3, 0, 1],
  [2, 0, 2, true],
  [4, 4, 2, true],
  [1, 1, 4, true],
  [2, 0, 0],
  [1, 4, 1, true],
  [1, 0, 0],
  [2, 0, 2],
  [4, 5, 2],
  [1, 1, 1],
  [2, 0, 1],
];

function seedFor(id: string) {
  let seed = 2166136261;
  for (const c of id) seed = Math.imul(seed ^ c.charCodeAt(0), 16777619);
  return seed >>> 0;
}

const has = (portrait: number, ids: number[]) => ids.includes(portrait);
const coats = [
  [0x364b60, 0x344b57, 0x393f4a, 0x4a4848, 0x51474c],
  [0x984933, 0x854535, 0x8c4a31, 0xa24f32, 0x764136],
  [0x455342, 0x41494c, 0x47543c, 0x44534e, 0x3b4d44],
  [0x4e4d58, 0x534649, 0x40505e, 0x424f5f, 0x624a48],
];
export function appearance(id: string, p?: Profile) {
  // A persisted portrait determines the model, including the first officer.
  // Before a directory exists use a stable fallback with no role assumptions.
  const portrait =
    Number.isInteger(p?.portrait) && p!.portrait! >= 0 && p!.portrait! < 100
      ? p!.portrait!
      : seedFor("unassigned/" + id) % 100;
  const preset = portraitLooks[portrait]!;
  const [aperture, smile, brow, lipDepth, tilt, expression, eyeSpan] = tones.guide[portrait]!;
  const seed = seedFor("face/" + portrait);
  const fine = p?.gender ? p.gender === "female" : (Math.floor(portrait / 5) % 5) % 2 === 0;
  const style =
    p?.style ??
    (has(portrait, [8, 11, 15, 17, 33, 34, 47, 48, 60, 61, 71, 76, 83, 88, 98])
      ? "curls"
      : haircuts[preset[2]]!);
  const level = Math.max(1, Math.min(10, Math.round(p?.level ?? 1)));
  const tier: 1 | 2 | 3 | 4 = level <= 2 ? 1 : level <= 5 ? 2 : level <= 8 ? 3 : 4;
  const wardrobeStyle = p?.wardrobeStyle;
  const styleSet: Record<WardrobeStyle, number> = { tailored: 0, field: 1, minimal: 2, accent: 3 };
  // A wardrobe unknown to these figures leaves the person in the colours of their portrait.
  const set = styleSet[wardrobeStyle!] ?? Math.floor(portrait / 25);
  const cuffRolled =
    wardrobeStyle === "field" ||
    (p?.tidiness !== undefined && p.tidiness <= 2 && wardrobeStyle !== "tailored");
  const pouchMode: "none" | "single" | "dual" =
    wardrobeStyle === "tailored"
      ? "none"
      : wardrobeStyle === "field"
        ? "dual"
        : wardrobeStyle === "minimal"
          ? "single"
          : wardrobeStyle === "accent"
            ? tier >= 3
              ? "dual"
              : "single"
            : set === 0
              ? "none"
              : seed % 2 === 0
                ? "single"
                : "dual";
  const gray = has(
    portrait,
    [
      4, 7, 9, 17, 25, 31, 34, 38, 42, 48, 52, 56, 59, 61, 65, 69, 71, 74, 81, 82, 84, 85, 88, 91, 94,
      97,
    ],
  );
  const accessory = has(portrait, [12, 39])
    ? "wrap"
    : portrait === 16
      ? "turban"
      : portrait === 31
        ? "cap"
        : portrait === 69
          ? "knit"
          : undefined;
  const shade = has(
    portrait,
    [6, 7, 9, 15, 16, 17, 30, 31, 33, 34, 41, 56, 57, 65, 66, 81, 82, 83, 91, 94],
  );
  return {
    id,
    portrait,
    aperture: Math.max(0.56, Math.min(1.012, aperture! / 0.351)),
    smile: Math.max(0.817, Math.min(1.31, smile! / 0.626)),
    brow: Math.max(-0.0024, Math.min(0.0035, (brow! - 0.806) * 0.013)),
    lipDepth: Math.max(0.73, Math.min(1.18, lipDepth! / 0.164)),
    tilt: Math.max(-0.094, Math.min(0.127, tilt! - 0.026)),
    expression: Math.max(-0.0018, Math.min(0.0035, expression! * 0.015)),
    eyeSpan: Math.max(0.917, Math.min(1.101, eyeSpan! / 0.597)),
    seed,
    walk: {
      swing: 0.93 + (seed % 16) * 0.016,
      elbow: (((seed >>> 8) % 16) - 7.5) * 0.009,
      twist: 0.75 + ((seed >>> 16) % 16) * 0.031,
      sway: 0.77 + ((seed >>> 24) % 16) * 0.025,
    },
    fine,
    style,
    accessory,
    set,
    level,
    tier,
    wardrobeStyle,
    cuffRolled,
    pouchMode,
    gray,
    headset: has(portrait, [1, 8, 13, 19, 21, 24, 35, 43, 78, 90]),
    glasses: has(portrait, [9, 24, 42, 44, 52, 56, 59, 61, 65, 68, 71, 83, 87, 94, 98]),
    goggles: has(portrait, [26, 33, 37, 48]),
    earrings: has(
      portrait,
      [
        2, 3, 4, 10, 12, 14, 20, 22, 24, 25, 29, 35, 36, 45, 46, 52, 53, 54, 61, 62, 63, 70, 71, 72, 75,
        76, 77, 78, 79, 85, 86, 89, 95, 96, 97, 98, 99,
      ],
    ),
    locs: has(portrait, [2, 30, 36, 62, 91]),
    braid: has(portrait, [4, 20, 63, 70, 74, 93, 99]),
    bangs: has(portrait, [10, 24, 35, 49, 64, 95]),
    shaved: has(portrait, [7, 42, 46, 57, 67, 82, 86]),
    freckles: has(portrait, [0, 3, 11, 23, 26, 28, 37, 50, 53, 63, 76, 78, 88, 96, 98]),
    skin: p?.skin ?? portraitSkin[preset[0]]!,
    hair: p?.hair ?? portraitHair[preset[1]]!,
    beard: p?.beard ?? (!fine && Boolean(preset[3])),
    fullBeard: shade && !fine && (p?.beard ?? true),
    iris: has(
      portrait,
      [0, 4, 6, 11, 17, 28, 37, 46, 48, 50, 56, 63, 65, 67, 71, 74, 76, 78, 81, 85, 88, 94, 98],
    )
      ? 0x51706c
      : 0x60391e,
    cloth: !wardrobeStyle && portrait === 14 ? 0x534e72 : coats[set]![seed % 5]!,
    height: 0.985 + ((seed >>> 12) % 9) * 0.0058,
    torso: 1.026 + ((seed >>> 17) % 5) * 0.004,
    headWidth: 0.965 + ((seed >>> 23) % 9) * 0.0084,
  };
}
export type Appearance = ReturnType<typeof appearance>;
