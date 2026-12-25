import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import { readFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { join } from 'node:path'

// In dev, enoxd requires the local API token on every request. The daemon
// injects it into its own served HTML, but Vite serves the frontend from source
// without that injection — so the dev proxy reads the token from disk and adds
// the Authorization header (and a ?token= for WS) to proxied requests. Keeps the
// dev workflow working against a hardened daemon. See docs/reference/daemon.md.
function apiToken(): string | null {
  try {
    return readFileSync(join(homedir(), '.enoxian', 'api.token'), 'utf8').trim() || null
  } catch {
    return null
  }
}

const TOKEN = apiToken()
const target = 'http://127.0.0.1:36521'
const authHeaders = TOKEN ? { Authorization: `Bearer ${TOKEN}` } : undefined

// Inject the token into the dev HTML the same way the daemon does for its
// production HTML, so the frontend's window.__ENOX_TOKEN__ is set — this is what
// authenticates WebSocket/SSE (via ?token=) in dev.
function injectToken() {
  return {
    name: 'inject-enox-token',
    transformIndexHtml(html: string) {
      if (!TOKEN) return html
      return html.replace(
        '</head>',
        `<script>window.__ENOX_TOKEN__=${JSON.stringify(TOKEN)};</script></head>`,
      )
    },
  }
}

export default defineConfig({
  plugins: [react(), injectToken()],
  server: {
    port: 36520,
    proxy: {
      '/circles': {
        target,
        ws: true,
        headers: authHeaders,
      },
      '/api': { target, headers: authHeaders },
      '/shutdown': { target, headers: authHeaders },
    },
  },
  build: {
    outDir: '../static',
    emptyOutDir: true,
    rolldownOptions: {
      output: {
        // Groups are matched by priority (highest first). yjs sits apart from
        // CodeMirror because the file preview needs it while the editor is
        // loaded only once a file is opened; three is loaded only by the
        // first-run scene.
        codeSplitting: {
          groups: [
            { name: 'vendor-three', test: /node_modules[\\/]three[\\/]/, priority: 50 },
            { name: 'vendor-yjs', test: /node_modules[\\/](yjs|y-protocols|lib0)[\\/]/, priority: 40 },
            { name: 'vendor-editor', test: /node_modules[\\/](@codemirror|@lezer|y-codemirror\.next|style-mod|w3c-keyname|crelt|@marijn)[\\/]/, priority: 30 },
            { name: 'vendor-react', test: /node_modules[\\/](react|react-dom|scheduler|lucide-react)[\\/]/, priority: 20 },
            { name: 'vendor', test: /node_modules[\\/]/, priority: 10 },
          ],
        },
      },
    },
  },
})
