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
      cssCodeSplit: false,
      rollupOptions: {
        input: join(root, 'workspace/window.tsx'),
        preserveEntrySignatures: 'strict',
        output: {
          entryFileNames: 'window.js',
          chunkFileNames: 'chunks/[name]-[hash].js',
          assetFileNames: (asset) =>
            asset.names?.some((name) => name.endsWith('.css')) ? 'xterm.css' : '[name]-[hash][extname]',
        },
      },
    },
  });
}
