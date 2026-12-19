import { defineConfig } from 'vite'

// The two bundles never share an output directory or depend on the host OS.
// A plain build is still the Windows page, even when cross-checking on a Mac.
export default defineConfig(({ mode }) => mode === 'macos'
  ? { build: { outDir: 'dist-macos', rollupOptions: { input: 'macos.html' } } }
  : {})
