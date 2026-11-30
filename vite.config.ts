import fs from 'node:fs'
import vue from '@vitejs/plugin-vue'
import { defineConfig, type Plugin } from 'vite'

// While the dev server runs, public/hot holds its URL; the server's `vite` crate reads it
// per request and points the page's asset tags at the dev server instead of the build.
function hotFile(): Plugin {
  const remove = () => fs.rmSync('public/hot', { force: true })
  return {
    name: 'hot-file',
    configureServer(server) {
      server.httpServer?.once('listening', () => {
        fs.mkdirSync('public', { recursive: true })
        fs.writeFileSync('public/hot', `http://localhost:${server.config.server.port}`)
      })
      process.once('exit', remove)
      for (const signal of ['SIGINT', 'SIGTERM'] as const) {
        process.once(signal, () => process.exit())
      }
    },
  }
}

// `vite` serves app.ts for the Rust server (Inertia) and preview.html for working on pages
// without a backend. The production build only bundles the Inertia entry, under /build/.
export default defineConfig(({ command }) => ({
  base: command === 'build' ? '/build/' : '/',
  publicDir: false,
  plugins: [vue(), hotFile()],
  build: {
    manifest: true,
    outDir: 'public/build',
    rollupOptions: { input: 'resources/js/app.ts' },
  },
  server: { port: 5173, strictPort: true, origin: 'http://localhost:5173' },
}))
