/**
 * CelestialRevealOverlay — reusable full-screen HD 1-bit Bayer celestial
 * identity reveal powered purely by Canvas 2D (`celestialGenesis.ts`), with
 * zero three.js dependency.
 *
 * Rendered via a portal into `document.body` using a top-layer `<dialog>`
 * (`showModal()`) so it always covers 100% of the viewport cleanly—above the
 * sidebar, popovers, and even open settings dialogs.
 *
 * Two modes:
 *  - `splash`: crisp ~2.1s launch reveal for returning users, fades cleanly
 *    into the app underneath; click or press any key to skip immediately.
 *  - `showcase`: on-demand full-screen view from My constellation or Settings;
 *    plays the ignition burst and keeps the celestial body alive in motion
 *    until the user clicks or presses Escape.
 */
import { useEffect, useRef } from 'react'
import { createPortal } from 'react-dom'
import { createCelestialGenesis } from '../lib/celestialGenesis'
import { useT } from '../i18n'

export type CelestialRevealMode = 'splash' | 'showcase'

interface Props {
  digest: Uint8Array
  name?: string | null
  mode: CelestialRevealMode
  onDone: () => void
}

const FRAME_MS = 1000 / 30
const SPLASH_MS = 2150
const SHOWCASE_GENESIS_MS = 2200

const clamp01 = (v: number) => Math.max(0, Math.min(1, v))
const lerp = (a: number, b: number, t: number) => a + (b - a) * t
const outCubic = (t: number) => 1 - Math.pow(1 - t, 3)
const inOutSine = (t: number) => 0.5 - 0.5 * Math.cos(Math.PI * t)

export default function CelestialRevealOverlay({ digest, name, mode, onDone }: Props) {
  const t = useT()
  const canvasRef = useRef<HTMLCanvasElement>(null)
  const rootRef = useRef<HTMLDialogElement>(null)
  const doneRef = useRef(onDone)
  doneRef.current = onDone
  const closeRef = useRef<() => void>(() => doneRef.current())

  useEffect(() => {
    const canvas = canvasRef.current
    const root = rootRef.current
    const ctx = canvas?.getContext('2d')
    const reduce = window.matchMedia?.('(prefers-reduced-motion: reduce)')
    if (!canvas || !root || !ctx) {
      doneRef.current()
      return
    }
    if (mode === 'splash' && (reduce?.matches || document.hidden)) {
      doneRef.current()
      return
    }

    // Promote into the browser Top Layer so we cover sidebars and settings dialogs too.
    if (typeof root.showModal === 'function' && !root.open) {
      try { root.showModal() } catch {}
    }

    const genesis = createCelestialGenesis(digest)
    const start = performance.now()
    let raf = 0
    let lastFrame = -Infinity
    let finished = false
    let closingAt: number | null = null

    const finish = () => {
      if (finished) return
      finished = true
      cancelAnimationFrame(raf)
      if (root.open && typeof root.close === 'function') {
        try { root.close() } catch {}
      }
      doneRef.current()
    }

    const requestClose = () => {
      if (finished) return
      if (mode === 'splash' || reduce?.matches) {
        finish()
      } else if (closingAt === null) {
        closingAt = performance.now()
      }
    }
    closeRef.current = requestClose

    const onKeyDown = (event: KeyboardEvent) => {
      if (mode === 'splash' || event.key === 'Escape' || event.key === ' ' || event.key === 'Enter') {
        event.preventDefault()
        requestClose()
      }
    }

    const onReduceChange = () => {
      if (mode === 'splash' && reduce?.matches) finish()
    }

    window.addEventListener('keydown', onKeyDown)
    reduce?.addEventListener('change', onReduceChange)

    const safetyTimer = mode === 'splash'
      ? window.setTimeout(finish, SPLASH_MS + 600)
      : 0

    const drawName = (w: number, h: number, alpha: number, settle: number) => {
      const label = name?.trim()
      if (!label || alpha <= 0.01) return
      const chars = label.toUpperCase().split('')
      const tracking = lerp(9, 5.5, settle)
      const driftY = lerp(8, 0, settle)
      ctx.save()
      ctx.globalAlpha = alpha * 0.92
      ctx.fillStyle = '#fff'
      ctx.font = '600 18px "Cinzel Variable", Cinzel, Georgia, "Times New Roman", serif'
      ctx.textAlign = 'center'
      ctx.textBaseline = 'middle'
      const widths = chars.map(ch => ctx.measureText(ch).width)
      const totalW = widths.reduce((a, b) => a + b, 0) + tracking * Math.max(0, chars.length - 1)
      let x = w / 2 - totalW / 2
      const y = h - Math.max(76, h * 0.105) + driftY
      for (let i = 0; i < chars.length; i++) {
        ctx.fillText(chars[i], x + widths[i] / 2, y)
        x += widths[i] + tracking
      }
      ctx.restore()
    }

    const renderFrame = (now: number) => {
      const dpr = Math.min(window.devicePixelRatio || 1, 2)
      const w = window.innerWidth
      const h = window.innerHeight
      const tw = Math.round(w * dpr)
      const th = Math.round(h * dpr)
      if (canvas.width !== tw || canvas.height !== th) {
        canvas.width = tw
        canvas.height = th
      }
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0)
      ctx.fillStyle = '#000'
      ctx.fillRect(0, 0, w, h)

      const elapsed = now - start

      if (mode === 'splash') {
        const e = clamp01(elapsed / SPLASH_MS)
        const progress = clamp01(e / 0.82)
        const time = elapsed / 1000 + 4
        genesis.render(ctx, w, h, progress, time)
        const nameT = outCubic(clamp01((e - 0.18) / 0.28))
        drawName(w, h, nameT, nameT)
        const fadeOut = 1 - inOutSine(clamp01((e - 0.8) / 0.2))
        root.style.opacity = String(fadeOut)
        if (e >= 1) {
          finish()
          return
        }
      } else {
        const progress = reduce?.matches ? 1 : clamp01(elapsed / SHOWCASE_GENESIS_MS)
        const time = reduce?.matches ? 4 : elapsed / 1000 + 4
        genesis.render(ctx, w, h, progress, time)
        const nameT = reduce?.matches ? 1 : outCubic(clamp01((elapsed - 650) / 700))
        drawName(w, h, nameT, nameT)
        if (closingAt !== null) {
          const cf = clamp01((now - closingAt) / 320)
          root.style.opacity = String(1 - inOutSine(cf))
          if (cf >= 1) {
            finish()
            return
          }
        } else {
          const fadeIn = outCubic(clamp01(elapsed / 260))
          root.style.opacity = String(fadeIn)
        }
      }
    }

    const tick = (now: number) => {
      raf = requestAnimationFrame(tick)
      if (document.hidden || now - lastFrame < FRAME_MS) return
      lastFrame = now
      renderFrame(now)
    }

    if (mode === 'showcase' && reduce?.matches) {
      renderFrame(start)
    } else {
      raf = requestAnimationFrame(tick)
    }

    return () => {
      finished = true
      cancelAnimationFrame(raf)
      window.clearTimeout(safetyTimer)
      window.removeEventListener('keydown', onKeyDown)
      reduce?.removeEventListener('change', onReduceChange)
      if (root.open && typeof root.close === 'function') {
        try { root.close() } catch {}
      }
    }
  }, [digest, name, mode])

  const overlay = (
    <dialog
      ref={rootRef}
      aria-label={t('Identity celestial reveal')}
      onCancel={event => {
        event.preventDefault()
        closeRef.current()
      }}
      onClick={() => closeRef.current()}
      style={{
        position: 'fixed',
        inset: 0,
        width: '100vw',
        height: '100vh',
        maxWidth: 'none',
        maxHeight: 'none',
        margin: 0,
        padding: 0,
        border: 0,
        zIndex: 30000,
        background: '#000',
        overflow: 'hidden',
        cursor: 'pointer',
      }}
    >
      <canvas ref={canvasRef} aria-hidden="true" style={{ display: 'block', width: '100%', height: '100%' }} />
      {mode === 'showcase' && (
        <button
          type="button"
          onClick={event => {
            event.stopPropagation()
            closeRef.current()
          }}
          style={{
            position: 'fixed',
            top: 20,
            right: 24,
            zIndex: 30010,
            fontFamily: 'var(--font-mono)',
            fontSize: 10,
            fontWeight: 700,
            letterSpacing: '0.12em',
            textTransform: 'uppercase',
            color: 'rgba(255,255,255,0.68)',
            background: 'transparent',
            border: '1px solid rgba(255,255,255,0.28)',
            padding: '5px 10px',
            cursor: 'pointer',
          }}
        >
          {t('Close')} <span aria-hidden="true">Esc</span>
        </button>
      )}
    </dialog>
  )

  return typeof document !== 'undefined' ? createPortal(overlay, document.body) : overlay
}
