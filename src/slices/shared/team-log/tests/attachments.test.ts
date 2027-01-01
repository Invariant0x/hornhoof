import { expect, test } from "vitest";
import { compose, letterWords, marker, mediaCode, split, type MediaFile } from "../ui/web/attachments";
import { kindOf } from "#controls";

const photo: MediaFile = { id: "a".repeat(32), name: "кот: рыжий].jpg", type: "image/jpeg", size: 2048 };
const voice: MediaFile = { id: "b".repeat(32), name: "voice.webm", type: "audio/webm", size: 512 };

/** The value, or a failed test when it is missing. */
test("a marker carries id, exact size, and the type and name URL-encoded, so a colon or a bracket cannot break it", () => {
  const line = marker(photo);
  expect(line).toBe("[[hh-file:" + photo.id + ":2048:image%2Fjpeg:%D0%BA%D0%BE%D1%82%3A%20%D1%80%D1%8B%D0%B6%D0%B8%D0%B9%5D.jpg]]");
  expect(split(line)).toEqual({ text: "", files: [photo] });
});

test("the text and the files of a letter are composed one marker per line after the text, and split back", () => {
  const body = compose("  Look at this  ", [photo, voice]);
  expect(body).toBe("Look at this\n" + marker(photo) + "\n" + marker(voice));
  expect(split(body)).toEqual({ text: "Look at this", files: [photo, voice] });
  expect(compose("", [voice])).toBe(marker(voice));
  expect(compose("just text", [])).toBe("just text");
});

test("only the trailing marker lines are files: one in the middle of the text stays text", () => {
  const body = "before\n" + marker(photo) + "\nafter";
  expect(split(body)).toEqual({ text: body, files: [] });
});

test("every trailing marker is a file, more than one letter takes too", () => {
  const five = [0, 1, 2, 3, 4].map((n) => ({ ...voice, id: String(n).repeat(32) }));
  const body = five.map(marker).join("\n");
  const out = split(body);
  expect(out.files).toEqual(five);
  expect(out.text).toBe("");
});

test("a malformed marker (short id, bad size, broken encoding) is never shown as a file", () => {
  for (const bad of [
    "[[hh-file:abc:1:image%2Fjpeg:x.jpg]]",
    "[[hh-file:" + "A".repeat(32) + ":1:image%2Fjpeg:x.jpg]]",
    "[[hh-file:" + "a".repeat(32) + ":-1:image%2Fjpeg:x.jpg]]",
    "[[hh-file:" + "a".repeat(32) + ":1:image%2Fjpeg:%E0%A4%A.jpg]]",
  ]) {
    expect(split(bad)).toEqual({ text: bad, files: [] });
  }
});

test("a file is shown by its kind: picture, video, sound or a plain file to download", () => {
  expect(kindOf("image/png")).toBe("image");
  expect(kindOf("video/mp4")).toBe("video");
  expect(kindOf("audio/ogg")).toBe("audio");
  expect(kindOf("application/pdf")).toBe("file");
  expect(kindOf("image/svg+xml")).toBe("file");
  expect(kindOf("text/html")).toBe("file");
});

test("the machine code of a refusal is read from the error, and nothing else is guessed", () => {
  expect(mediaCode(Object.assign(new Error("x"), { code: "media_too_large" }))).toBe("media_too_large");
  expect(mediaCode(new Error("x"))).toBeUndefined();
  expect(mediaCode("media_too_large")).toBeUndefined();
});

test("a letter told in words shows its text and the names of its files, not their lines", () => {
  const line = "[[hh-file:" + "a".repeat(32) + ":39:text/markdown:crew-note.md]]";
  expect(letterWords("Notes\n" + line)).toBe("Notes\ncrew-note.md");
  expect(letterWords(line)).toBe("crew-note.md");
});
