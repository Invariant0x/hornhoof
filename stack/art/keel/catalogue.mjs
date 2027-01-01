// Rebuild the room contact sheet in a headless browser with a local Playwright installation.
import { build } from "vite";
import { readFile, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { createRequire } from "node:module";

const { chromium } = createRequire(import.meta.url)("playwright");
const root = resolve(import.meta.dirname, "../../..");
// Authoring inputs stay with the kit. The bridge ships only the finished contact sheet.
const kit = process.env.HORNHOOF_YARD_KIT;
const nose = process.env.HORNHOOF_PILOT_GLB;
if (!kit || !nose) throw new Error("Set HORNHOOF_YARD_KIT and HORNHOOF_PILOT_GLB");
const draw = await readFile(join(kit, "example/draw.js"), "utf8");
const result = await build({
  root,
  configFile: false,
  publicDir: false,
  plugins: [
    {
      name: "yard-drawing",
      resolveId(id) {
        if (id === "./yard-drawing.js") return join(import.meta.dirname, "yard-drawing.js");
      },
      load(id) {
        if (id === join(import.meta.dirname, "yard-drawing.js")) return draw;
      },
    },
  ],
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
for (const name of ["keel-worker.js", "kit/frame-kit.glb", "kit/envelope-kit.glb"]) {
  assets.set("/" + name, await readFile(join(kit, name)));
}
assets.set("/pilot.glb", await readFile(nose));
const browser = await chromium.launch({
  headless: true,
  executablePath: process.env.CHROME_BIN,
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
      contentType: pathname.endsWith(".js")
        ? "text/javascript"
        : pathname.endsWith(".png")
          ? "image/png"
          : "model/gltf-binary",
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
