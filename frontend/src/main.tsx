import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
// Fonts ship with the app: a stylesheet from Google blocks the first paint for
// as long as Google is unreachable (offline, or networks that block it).
import '@fontsource-variable/jetbrains-mono/wght.css'
import '@fontsource-variable/cinzel/wght.css'
import App from './App'
import { initTheme } from './lib/theme'

initTheme()

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
)
