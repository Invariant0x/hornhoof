import { expect, it } from "vitest";
import previewSrc from "./preview.tsx?raw";

it("a new name replaces the session through the client, so no request of the old one signs the captain out", () => {
  expect(previewSrc).toMatch(/await server\.changeSession\(\(\) => updateProfile\(\{ name: value\.name, email: value\.email \}\)\);/);
  expect(previewSrc).not.toMatch(/server\.session = /);
});
