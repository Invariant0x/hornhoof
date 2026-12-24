import { describe, expect, it } from "vitest";
import deliverySrc from "./delivery.ts?raw";
import previewSrc from "./preview.tsx?raw";

// F08 MEDIA delivery 3, the host's part: only the wiring. The host hands the meeting the file ports the work chat
// has; what a meeting's file is, who gets it and when are the slices' rules, not the host's.
describe("the host's file ports reach the meeting", () => {
  it("the meeting's room gets the same ports as the work chat, and so no file where the chat has none", () => {
    const room = /<TeamLog\b[\s\S]*?\n\s*\/>/.exec(previewSrc)?.[0] ?? "";
    expect(room).toContain("media={comms.workChat.media}");
    // The ports are the chat's: given only to a signed-in owner with a link (delivery.ts), nowhere else.
    expect(deliverySrc).toContain("media: userId ? media : undefined,");
    expect(previewSrc.match(/media=\{comms\.workChat\.media\}/g)).toHaveLength(1);
    // A closed chat stays mounted: the room is told, so no microphone stays open behind it.
    expect(room).toContain('visible={panel === "chat"}');
  });

  it("the host makes no rule of its own for the meeting's files", () => {
    const room = /<TeamLog\b[\s\S]*?\n\s*\/>/.exec(previewSrc)?.[0] ?? "";
    expect(room).not.toMatch(/meeting:|hh-file|attach|upload/);
  });
});
