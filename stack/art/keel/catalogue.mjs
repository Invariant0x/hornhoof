// Rebuild the room contact sheet in a headless browser with a local Playwright installation.
import { build } from "vite";
import { writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { createRequire } from "node:module";

const { chromium } = createRequire(import.meta.url)("playwright");
const root = resolve(import.meta.dirname, "../../..");
const result = await build({
  root,
  configFile: false,
  publicDir: false,
  logLevel: "error",
  build: {
    write: false,
    assetsInlineLimit: 0,
    rolldownOptions: {
      input: join(import.meta.dirname, "catalogue.ts"),
      output: { format: "iife", codeSplitting: false },
    },
  },
});
// Keep the two GLBs out of the JavaScript source. All resources come from
// this Vite build, including large atlases that exceed the old inline limit.
const entry = result.output.find((part) => part.type === "chunk" && part.isEntry);
if (!entry) throw new Error("Missing catalogue entry");
const assets = new Map(
  result.output.filter((part) => part.type === "asset").map((part) => ["/" + part.fileName, part.source]),
);
const browser = await chromium.launch({
  headless: true,
  args: process.platform === "darwin" ? ["--use-gl=angle", "--use-angle=metal"] : [],
});
try {
  const page = await browser.newPage();
  page.on("pageerror", (e) => console.error(e.message.slice(0, 160)));
  await page.route("**/*", (route) => {
    const { origin, pathname } = new URL(route.request().url());
    if (origin !== "http://127.0.0.1") return route.abort();
    if (pathname === "/") return route.fulfill({ contentType: "text/html", body: "<!doctype html>" });
    const data = assets.get(pathname);
    if (!data) return route.abort();
    return route.fulfill({
      contentType: pathname.endsWith(".png") ? "image/png" : "model/gltf-binary",
      body: Buffer.from(data),
    });
  });
  await page.goto("http://127.0.0.1/");
  await page.addScriptTag({ content: entry.code });
  const url = await page.evaluate(() => window.catalogue());
  if (!url.startsWith("data:image/webp;base64,")) throw new Error("No WebP encoder");
  const bytes = Buffer.from(url.split(",")[1], "base64");
  await writeFile(join(root, "src/slices/directions/ship/shipyard/ui/web/assets/modules.webp"), bytes);
  console.log("30 views", bytes.length, "bytes");
} finally {
  await browser.close();
}
