// Package the interactive review client for offline use, independently of the installed game.
import { build } from "vite";
import { writeMap } from "../../standard/roadmap.mjs";
import { assetFileNames } from "../vite.config.mjs";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
const out = resolve(process.argv[2] || "target/bridge");
const root = resolve(import.meta.dirname, "../..");
const source = resolve(root, "src/app/web/main.tsx");
const result = await build({
  root,
  configFile: false,
  publicDir: false,
  logLevel: "error",
  build: {
    write: false,
    cssCodeSplit: false,
    assetsInlineLimit: 64 * 1024 * 1024,
    rolldownOptions: { input: source, output: { format: "iife", codeSplitting: false, assetFileNames } },
  },
});
const parts = result.output;
const js = parts.find((o) => o.type === "chunk" && o.isEntry)?.code;
const css = parts.find((o) => o.fileName.endsWith(".css"))?.source;
const tracks = parts.filter((o) => o.type === "asset" && /^space\/syncwave\/radio-\d+\.mp3$/.test(o.fileName));
if (!js || !css || parts.length !== 2 + tracks.length)
  throw Error("Expected inline bundle, received " + parts.map((x) => x.fileName).join(", "));
const license = [
  "src/platform/web/public/licenses/meshoptimizer-LICENSE.txt",
  "src/platform/web/public/licenses/onest-OFL.txt",
  "src/platform/web/public/licenses/tektur-OFL.txt",
  "src/platform/web/public/licenses/hornhoof-v2-LICENSE.txt",
  ...["lucide-react", "three", "react", "react-dom", "@xterm/xterm", "@xterm/addon-fit", "uqr"].map(
    (name) => "node_modules/" + name + "/LICENSE",
  ),
]
  .map((x) => readFileSync(join(root, x), "utf8"))
  .join("\n\n");
const html = readFileSync(join(import.meta.dirname, "index.html"), "utf8")
  .replace("</head>", () => "<style>" + css + "</style></head>")
  .replace(
    '<script type="module" src="./main.tsx"></script>',
    () =>
      '<script type="text/plain" id="licenses">' +
      license +
      "</script><script>" +
      js.replaceAll(/<\/script/gi, "<\\/script") +
      "</script>",
  );
mkdirSync(out, { recursive: true });
if (tracks.length) mkdirSync(join(out, "space/syncwave"), { recursive: true });
for (const track of tracks) writeFileSync(join(out, track.fileName), track.source);
writeFileSync(join(out, "Мостик.html"), html);
console.log("Мостик · " + (Buffer.byteLength(html) / 1048576).toFixed(1) + " МиБ + SyncWave · " + out);

writeMap(root, out);
