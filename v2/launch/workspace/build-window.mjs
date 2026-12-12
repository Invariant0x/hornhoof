import { build } from 'vite';
import { join } from 'node:path';

// The browser can fetch the shared window's initial imports with the page that opens an existing company.
export function buildWindow(root) {
  return build({
    configFile: false,
    base: './',
    logLevel: 'error',
    define: { 'process.env.NODE_ENV': JSON.stringify('production') },
    esbuild: { jsx: 'automatic' },
    plugins: [
      {
        name: 'workspace-entry',
        generateBundle(_, files) {
          const paths = new Set();
          function include(path) {
            if (paths.has(path)) return;
            paths.add(path);
            for (const child of files[path]?.imports || []) include(child);
          }
          include('window.js');
          this.emitFile({ type: 'asset', fileName: 'entry.json', source: JSON.stringify([...paths]) });
        },
      },
    ],
    build: {
      outDir: join(root, 'ui/runtime'),
      emptyOutDir: false,
      reportCompressedSize: false,
      cssCodeSplit: true,
      rollupOptions: {
        treeshake: {
          // Pure protocol barrel: exports and schemas only, safe to skip side-effect marking
          moduleSideEffects: (id) => !id.replace(/\\/g, '/').endsWith('/packages/protocol/dist/index.js'),
        },
        input: join(root, 'workspace/window.tsx'),
        preserveEntrySignatures: 'strict',
        output: {
          entryFileNames: 'window.js',
          chunkFileNames: 'chunks/[name]-[hash].js',
          assetFileNames: 'chunks/[name]-[hash][extname]',
        },
      },
    },
  });
}
