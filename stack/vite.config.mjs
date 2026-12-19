import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";

// The web target lives in src/app/web; shared static files (/space, /licenses) in the platform layer.
// Paths are resolved from the repository root so `vite --config stack/vite.config.mjs` works from it.
const repo = fileURLToPath(new URL("..", import.meta.url));

export default defineConfig({
  root: `${repo}src/app/web`,
  publicDir: `${repo}src/platform/web/public`,
  build: { outDir: `${repo}dist`, emptyOutDir: true },
  server: {
    host: "127.0.0.1",
    strictPort: true,
    proxy: { "/api": `http://127.0.0.1:${process.env.APP_PORT || 3000}` },
  },
  test: {
    root: repo,
    include: ["src/**/*.test.{ts,tsx}"],
  },
});
