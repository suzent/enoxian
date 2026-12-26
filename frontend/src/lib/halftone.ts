/** Shared pieces of the dithered drawing: ordered thresholds, theme colours, and the dot textures CSS uses. */

const BAYER_4 = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5]
const BAYER_8 = Float32Array.from({ length: 64 }, (_, n) => {
  const x = n & 7, y = n >> 3
  let v = 0
  for (let k = 0; k < 3; k++) {
    const a = x >> k & 1, b = y >> k & 1
    v |= ((a ^ b) << 1 | b) << (2 * (2 - k))
  }
  return (v + 0.5) / 64
})

/** Ordered threshold in (0, 1) on a 4×4 grid. */
export const bayer4 = (x: number, y: number) => (BAYER_4[(y & 3) * 4 + (x & 3)] + 0.5) / 16
/** Ordered threshold in (0, 1) on an 8×8 grid. */
export const bayer8 = (x: number, y: number) => BAYER_8[(y & 7) << 3 | (x & 7)]
/** A fixed pseudo-random value in [0, 1) for a cell. */
export const speck = (x: number, y: number) => {
  const n = Math.sin(x * 127.1 + y * 311.7) * 43758.5453
  return n - Math.floor(n)
}

export const clamp01 = (v: number) => Math.max(0, Math.min(1, v))
export const cssVar = (name: string, el: Element = document.documentElement) => getComputedStyle(el).getPropertyValue(name).trim()
export const prefersCalm = () => typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches

/** Run `paint` whenever the theme or the colourway changes. */
export function onPaletteChange(paint: () => void): () => void {
  const observer = new MutationObserver(paint)
  observer.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme', 'data-tone'] })
  return () => observer.disconnect()
}

/** One 4px cell in `size`, a dot in `color` at its corner, for meters. */
function dotTexture(color: string, size: number): string | null {
  const scale = 2, canvas = document.createElement('canvas')
  canvas.width = canvas.height = size * scale
  const ctx = canvas.getContext('2d')
  if (!ctx) return null
  ctx.fillStyle = color
  for (let y = 0; y < size; y += 4) for (let x = 0; x < size; x += 4) ctx.fillRect(x * scale, y * scale, 3 * scale, 3 * scale)
  return `url(${canvas.toDataURL()})`
}

/** Keep --dots-acc, --dots-ok and --dots-off in step with the palette. */
export function initDotTextures() {
  const paint = () => {
    for (const [name, color, size] of [['--dots-acc', '--acc', 4], ['--dots-ok', '--ok', 4], ['--dots-off', '--dot-off', 8]] as const) {
      const texture = dotTexture(cssVar(color), size)
      if (texture) document.documentElement.style.setProperty(name, texture)
    }
  }
  paint()
  onPaletteChange(paint)
}
