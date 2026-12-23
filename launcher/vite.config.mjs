import { fileURLToPath } from 'node:url'
import { defineConfig } from 'vite'

// The two bundles never share an output directory or depend on the host OS.
// A plain build is still the Windows page, even when cross-checking on a Mac.
export default defineConfig(({ mode }) => ({
  // Both pages can be opened in dev. Share only the pure comparison module
  // with the portable Mac kit outside the frontend directory.
  server: { fs: { allow: ['.', fileURLToPath(new URL('../tools/macos/comparison.mjs', import.meta.url))] } },
  ...(mode === 'macos' && { build: { outDir: 'dist-macos', rollupOptions: { input: 'macos.html' } } }),
}))
