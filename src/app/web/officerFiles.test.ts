import { describe, expect, it } from "vitest";
import previewSrc from "./preview.tsx?raw";

// F08 officer media: the captain's file lines leave the officer's text and go with the letter as ready-made lines;
// the mission keeps the text for the goal and its records.
describe("F08 host: the officer's files", () => {
  it("every officer turn, the live one and a held one, goes through it; a held answer keeps its whole text", () => {
    expect(previewSrc).toMatch(/async function askOfficer\([\s\S]*?return await withFiles\(mission\.reply\)\(\s*input,/);
    expect(previewSrc).toMatch(/if \(!canLink \|\| !subscription .*\) return hold\(input\);/);
  });
});

describe("F54 host: written while the officer is busy", () => {
  it("renews the held answer's chance there only, and keeps on screen what is left after the send", () => {
    expect(previewSrc).toMatch(/if \(officerBusyRef\.current && !confirmed\) chances\.renew\(\);/);
    expect(previewSrc).toMatch(/const rest = releaseHeld\(\{ read, save \}, sendingAt\.current, text\);/);
    expect(previewSrc).toMatch(/setHeld\(rest\);/);
  });
});
