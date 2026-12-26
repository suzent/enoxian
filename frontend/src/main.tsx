import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
// Fonts ship with the app: a stylesheet from Google blocks the first paint for
// as long as Google is unreachable (offline, or networks that block it).
import '@fontsource-variable/jetbrains-mono/wght.css'
import '@fontsource-variable/inter/wght.css'
// Before the app's own styles: its rules win by specificity, not by order.
import './styles/dither.css'
import App from './App'
import { initDotTextures } from './lib/halftone'
import { initTheme } from './lib/theme'
import { initTone } from './lib/tone'

initTheme()
initTone()
initDotTextures()

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
)
