import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { brotliCompressSync, gzipSync } from "node:zlib";
import { defineConfig } from "vite";

// The web target lives in src/app/web; shared static files (/licenses) in the platform layer.
// Paths are resolved from the repository root so `vite --config stack/vite.config.mjs` works from it.
const repo = fileURLToPath(new URL("..", import.meta.url));

// The radio's existing URLs work both over HTTP and next to the offline client.
export const assetFileNames = (asset) =>
  asset.names.some((name) => /^radio-\d+\.mp3$/.test(name))
    ? "space/syncwave/[name][extname]"
    : "assets/[name]-[hash][extname]";

// The server sends these in place of the original to a browser that accepts them.
// Brotli is offered over HTTPS only, so plain HTTP inside the home network gets gzip.
const precompress = {
  name: "precompress",
  apply: "build",
  writeBundle({ dir }, bundle) {
    for (const name of Object.keys(bundle).filter((file) => /\.(js|css|svg)$/.test(file))) {
      const source = readFileSync(`${dir}/${name}`);
      writeFileSync(`${dir}/${name}.br`, brotliCompressSync(source));
      writeFileSync(`${dir}/${name}.gz`, gzipSync(source, { level: 9 }));
    }
  },
};

// Tests run unbundled, so only the build sees the server's sentences fall out of the page: one of the
// platform's must be in it in each language.
const sentences = {
  name: "sentences",
  apply: "build",
  generateBundle(_, bundle) {
    // The reference configurations have an entry of their own, without the dictionary.
    if (![...this.getModuleIds()].some((id) => id.endsWith("/src/app/web/said.ts"))) return;
    const said = JSON.parse(readFileSync(`${repo}src/platform/core/said.json`, "utf8"));
    const code = Object.values(bundle).map((file) => file.code ?? "").join();
    const entry = said["No agent takes this message. Write in the thread of an agent."];
    for (const language of ["ru", "pt-BR"])
      if (!code.includes(entry[language])) this.error(`The build holds no ${language} sentences of the server.`);
  },
};

export default defineConfig({
  define: { __HORNHOOF_MOUNTED__: JSON.stringify(process.env.VITE_HORNHOOF_MOUNTED === "1") },
  plugins: [sentences, precompress],
  root: `${repo}src/app/web`,
  publicDir: `${repo}src/platform/web/public`,
  build: {
    outDir: `${repo}dist`,
    emptyOutDir: true,
    rolldownOptions: {
      output: {
        assetFileNames,
        // The bodies, clothes and faces of the crew are megabytes that rarely change: a file of
        // their own stays in the browser's cache across releases.
        codeSplitting: { groups: [{ name: "crew-data", test: /ship\/life\/ui\/web\/.+\.json$/ }] },
      },
    },
  },
  server: {
    host: "127.0.0.1",
    strictPort: true,
    proxy: { "/api": { target: `http://127.0.0.1:${process.env.APP_PORT || 3000}`, ws: true } },
  },
  test: {
    root: repo,
    include: ["src/**/*.test.{ts,tsx}"],
  },
});
