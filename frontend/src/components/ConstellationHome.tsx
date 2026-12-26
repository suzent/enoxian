import { lazy, Suspense, useEffect, useMemo, useRef, useState } from 'react'
import { Check, LogIn, Plus, Sparkles, X } from 'lucide-react'
import { cancelDeviceOffer, getIdentity, offerCircleToDevice, type MyDevice } from '../api'
import { celestialDigest } from './identity/celestialAvatar'
import { drawSky, type SkyStar } from '../lib/constellationSky'
import { isLightInk, MarkFrameCache } from '../lib/identityMark'
import { openCircleModal } from '../lib/circleModal'
import { PRESET_LABELS, seen, useMyDevices } from './MyDevices'
import { useT } from '../i18n'

const CelestialRevealOverlay = lazy(() => import('./CelestialRevealOverlay'))

/** The standalone drawer's width on desktop; the sky centres in what is left of the page. */
const DRAWER = 312
/** Frames per second while the sky moves; it is slow, so this is plenty. */
const FPS = 30
/** The sky's opening, and the ring of dots that leaves a picked star. */
const OPEN_MS = 650, RIPPLE_MS = 700

interface LabelBox {
  key: string
  isMe: boolean
  x: number
  y: number
  w: number
  h: number
}

export interface ConstellationDevicePanelProps {
  /** Controlled device selection; when null, picks the first device missing Circles (or this computer). */
  selectedKey: string | null
  onSelectDevice?: (deviceKey: string) => void
  onClose?: () => void
  /** True when mounted inside RightPanel's "devices" sidebar tab. */
  embedded?: boolean
}

/**
 * Inspector for a device in My constellation: status & capability chips, Circle
 * coverage progress, Circles in/missing with one-click Add/Undo, and an inline
 * "Add a device" helper. Used inside RightPanel's Devices tab and as a fallback
 * drawer when ConstellationHome is rendered standalone.
 */
export function ConstellationDevicePanel({ selectedKey, onSelectDevice, onClose, embedded = false }: ConstellationDevicePanelProps) {
  const t = useT()
  const { data, reload } = useMyDevices()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [addHelp, setAddHelp] = useState(false)

  const circles = useMemo(() => (data?.circles ?? []).filter(c => !c.personal), [data])
  const devices = data?.devices ?? []
  const others = useMemo(() => devices.filter(d => !d.this_device), [devices])
  const me = devices.find(d => d.this_device) ?? null
  const fallbackKey = others.find(d => d.circles.filter(id => circles.some(c => c.id === id)).length < circles.length)?.device_key ?? me?.device_key ?? null
  const activeKey = selectedKey ?? fallbackKey
  const selected = devices.find(d => d.device_key === activeKey) ?? null

  useEffect(() => { setError(null) }, [activeKey])

  const offer = async (device: MyDevice, ids: string[], cancel = false) => {
    setBusy(true)
    setError(null)
    try {
      for (const id of ids) {
        if (cancel) await cancelDeviceOffer(device.device_key, id)
        else await offerCircleToDevice(device.device_key, id)
      }
      await reload()
    } catch (e: any) {
      setError(e?.message ?? String(e))
    } finally {
      setBusy(false)
    }
  }

  const deviceName = (d: MyDevice) => d.name || d.fingerprint

  if (!selected) {
    return (
      <div className="constellation-device-panel constellation-device-panel--empty">
        <p className="constellation-home__note">{t('Loading your devices…')}</p>
      </div>
    )
  }

  const inside = circles.filter(c => selected.circles.includes(c.id))
  const missing = circles.filter(c => !selected.circles.includes(c.id))
  const addable = missing.filter(c => !selected.pending_circles.includes(c.id))
  const ratio = circles.length > 0 ? Math.round((inside.length / circles.length) * 100) : 100

  const content = (
    <>
      {embedded && devices.length > 1 && (
        <div className="constellation-home__switcher" role="tablist" aria-label={t('My devices')}>
          {devices.map(d => {
            const active = d.device_key === selected.device_key
            return (
              <button
                key={d.device_key}
                type="button"
                role="tab"
                aria-selected={active}
                className={`constellation-home__switch-chip${active ? ' is-active' : ''}`}
                onClick={() => onSelectDevice?.(d.device_key)}
              >
                <span className={`constellation-home__dot${d.this_device ? ' is-me' : d.online ? '' : ' is-off'}`} aria-hidden="true" />
                <span>{deviceName(d)}</span>
              </button>
            )
          })}
        </div>
      )}

      <div className="constellation-home__drawer-head">
        {(!embedded || selected.this_device) && (
          <div className="constellation-home__drawer-bar">
            <span className="constellation-home__kicker">{selected.this_device ? t('THIS COMPUTER') : t('DEVICE')}</span>
            {!embedded && onClose && (
              <button
                type="button"
                className="constellation-home__close"
                aria-label={t('Close')}
                onClick={onClose}
              >
                <X size={14} aria-hidden="true" />
              </button>
            )}
          </div>
        )}
        <h3>{deviceName(selected)}</h3>
        <div className="constellation-home__chips">
          <span className={`constellation-home__chip${selected.online ? ' is-online' : ' is-offline'}`}>
            <span className={`constellation-home__dot${selected.online ? '' : ' is-off'}`} aria-hidden="true" />
            {selected.online ? t('online') : t('offline')}
          </span>
          <span className="constellation-home__chip">{t(PRESET_LABELS[selected.preset] ?? selected.preset)}</span>
          {selected.can_link && <span className="constellation-home__chip">{t('can link new devices')}</span>}
        </div>
        {!selected.online && (
          <p className="constellation-home__meta">{seen(selected.last_seen)}</p>
        )}
        {circles.length > 0 && (
          <div className="constellation-home__meter" aria-hidden="true">
            <div className="constellation-home__meter-head">
              <span>{t('{n}/{total} Circles', { n: inside.length, total: circles.length })}</span>
              <span>{ratio}%</span>
            </div>
            <div className="constellation-home__meter-track">
              <div className="constellation-home__meter-fill" style={{ width: `${ratio}%` }} />
            </div>
          </div>
        )}
      </div>

      <div className="constellation-home__drawer-body">
        {(inside.length > 0 || missing.length === 0) && (
          <section className="constellation-home__section">
            <span className="constellation-home__kicker">{t('IN {n}', { n: inside.length })}</span>
            {inside.length > 0 && (
              <ul className="constellation-home__circles">
                {inside.map(c => (
                  <li key={c.id} className="is-in">
                    <span className="constellation-home__circle-name">
                      <span className="constellation-home__circle-pip is-in" aria-hidden="true" />
                      <span>{c.name}</span>
                    </span>
                    <Check size={13} className="constellation-home__check" aria-label={t('In this Circle')} />
                  </li>
                ))}
              </ul>
            )}
          </section>
        )}

        {missing.length > 0 && (
          <section className="constellation-home__section">
            <span className="constellation-home__kicker">{t('NOT IN YET · {n}', { n: missing.length })}</span>
            <ul className="constellation-home__circles">
              {missing.map(c => {
                const pending = selected.pending_circles.includes(c.id)
                return (
                  <li key={c.id}>
                    <span className="constellation-home__circle-name">
                      <span className={`constellation-home__circle-pip${pending ? ' is-pending' : ''}`} aria-hidden="true" />
                      <span>{c.name}</span>
                    </span>
                    {selected.this_device ? null : pending ? (
                      <button type="button" className="constellation-home__undo" disabled={busy} onClick={() => offer(selected, [c.id], true)}>
                        {t('Sent')} · {t('Undo')}
                      </button>
                    ) : selected.reachable ? (
                      <button type="button" className="constellation-home__btn" disabled={busy} onClick={() => offer(selected, [c.id])}>{t('Add')}</button>
                    ) : null}
                  </li>
                )
              })}
            </ul>
          </section>
        )}

        {!selected.this_device && missing.length > 0 && !selected.reachable && (
          <p className="constellation-home__note">{t('Not reachable yet. It may need to update or come online.')}</p>
        )}
        {!selected.this_device && missing.some(c => selected.pending_circles.includes(c.id)) && (
          <p className="constellation-home__note">{t('Sent. It joins when it comes online.')}</p>
        )}
        {selected.this_device && missing.length === 0 && (
          <p className="constellation-home__note">{t('All your Circles are on this computer.')}</p>
        )}
        {error && <p className="constellation-home__error" role="alert">{error}</p>}
      </div>

      <div className="constellation-home__drawer-foot">
        {!selected.this_device && selected.reachable && addable.length > 1 && (
          <button type="button" className="constellation-home__all" disabled={busy} onClick={() => offer(selected, addable.map(c => c.id))}>
            {busy ? t('Sending…') : t('Add all {n} missing Circles', { n: addable.length })}
          </button>
        )}
        {embedded && (
          <>
            <button
              type="button"
              className={`constellation-home__btn constellation-home__btn--full${addHelp ? ' is-open' : ''}`}
              aria-expanded={addHelp}
              onClick={() => setAddHelp(open => !open)}
            >
              <Plus size={12} aria-hidden="true" />{t('Add a device')}
            </button>
            {addHelp && (
              <p className="constellation-home__note">
                {t('To add a computer, install enoxian on it and run enox link on this one.')}
              </p>
            )}
          </>
        )}
      </div>
    </>
  )

  if (embedded) {
    return <div className="constellation-device-panel">{content}</div>
  }
  return (
    <aside className="constellation-home__drawer" aria-label={deviceName(selected)}>
      {content}
    </aside>
  )
}

interface Props {
  /** When managed by RightPanel's "devices" tab, selection is lifted here. */
  selectedDeviceKey?: string | null
  onSelectDevice?: (deviceKey: string) => void
  /** When true, device details open in RightPanel's "devices" tab instead of an inline drawer. */
  externalInspector?: boolean
}

/**
 * My constellation's home page: this device's mark at the centre of a sky and
 * each of the user's other devices as a star, laid out the way the user's
 * celestial body would hold them. Picking a star opens the Devices sidebar tab
 * (or inline drawer in standalone mode) showing that device's Circles.
 */
export default function ConstellationHome({ selectedDeviceKey, onSelectDevice, externalInspector = false }: Props = {}) {
  const t = useT()
  const { data } = useMyDevices()
  const [digest, setDigest] = useState<Uint8Array | null>(null)
  const [identityLabel, setIdentityLabel] = useState<string | null>(null)
  const [showcasing, setShowcasing] = useState(false)
  // Standalone fallback state: `null` = auto-open on first device missing Circles; `''` = dismissed.
  const [picked, setPicked] = useState<string | null>(null)
  const [addHelp, setAddHelp] = useState(false)
  const [size, setSize] = useState({ width: 0, height: 0 })
  const [hoveredKey, setHoveredKey] = useState<string | null>(null)
  const skyRef = useRef<HTMLDivElement>(null)
  const canvasRef = useRef<HTMLCanvasElement>(null)
  const labelRefs = useRef(new Map<string, HTMLButtonElement>())
  const starsRef = useRef<SkyStar[]>([])
  const hoveredRef = useRef<string | null>(null)
  // Persistent animation clock & smooth camera/parallax state so picking a star or
  // resizing the sidebar NEVER resets orbital positions.
  const clockStartRef = useRef<number | null>(null)
  const camRef = useRef({ cx: 0, cy: 0, markR: 0, ready: false })
  const pointerTargetRef = useRef({ x: 0, y: 0 })
  const pointerSmoothRef = useRef({ x: 0, y: 0 })
  const selectFlashRef = useRef<{ key: string; at: number | null } | null>(null)
  /** When the sky first drew, and when its devices were first known. */
  const openedRef = useRef({ sky: 0, devices: 0 })
  const drawOnceRef = useRef<((now: number) => void) | null>(null)

  useEffect(() => { hoveredRef.current = hoveredKey }, [hoveredKey])

  useEffect(() => {
    let cancelled = false
    getIdentity()
      .then(async identity => {
        if (!cancelled) setIdentityLabel(identity.roster?.profile_name || identity.user_handle || null)
        return identity.user_pubkey_hex && globalThis.crypto?.subtle
          ? celestialDigest(identity.user_pubkey_hex.trim().toLowerCase())
          : null
      })
      .then(next => { if (!cancelled && next) setDigest(next) })
      .catch(() => {})
    return () => { cancelled = true }
  }, [])

  useEffect(() => {
    const sky = skyRef.current
    if (!sky) return
    const measure = () => setSize({ width: sky.clientWidth, height: sky.clientHeight })
    measure()
    if (typeof ResizeObserver === 'undefined') return
    const observer = new ResizeObserver(measure)
    observer.observe(sky)
    return () => observer.disconnect()
  }, [])

  const circles = useMemo(() => (data?.circles ?? []).filter(c => !c.personal), [data])
  const yours = (d: MyDevice) => d.circles.filter(id => circles.some(c => c.id === id))
  const me = data?.devices.find(d => d.this_device) ?? null
  const others = useMemo(() => data?.devices.filter(d => !d.this_device) ?? [], [data])

  // In standalone mode, auto-open on the first device missing a Circle.
  const autoKey = others.find(d => d.circles.filter(id => circles.some(c => c.id === id)).length < circles.length)?.device_key ?? null
  const selectedKey = externalInspector
    ? (selectedDeviceKey ?? null)
    : (picked === '' ? null : (picked ?? autoKey))
  const selected = data?.devices.find(d => d.device_key === selectedKey) ?? null

  const inlineDrawerOpen = !externalInspector && !!selected
  const wide = size.width > 760 && inlineDrawerOpen
  const skyRight = wide ? size.width - DRAWER : size.width
  const cx = skyRight / 2
  const cy = size.height / 2 + 10
  const markR = Math.max(58, Math.min(102, Math.min(skyRight, size.height) / 7.4))

  // Keep latest layout & selection in a ref so the animation loop never restarts or resets orbits.
  const sceneRef = useRef({ size, others, selectedKey, me, wide, skyRight, cx, cy, markR })
  sceneRef.current = { size, others, selectedKey, me, wide, skyRight, cx, cy, markR }

  // Fire a crisp lock-on ripple on the newly selected star without disturbing the orbital clock.
  const prevSelectedRef = useRef<string | null>(null)
  useEffect(() => {
    if (selectedKey && selectedKey !== prevSelectedRef.current) {
      selectFlashRef.current = { key: selectedKey, at: null }
    }
    prevSelectedRef.current = selectedKey
    // For reduced-motion mode, repaint once when selection/layout updates.
    if (window.matchMedia?.('(prefers-reduced-motion: reduce)').matches) {
      drawOnceRef.current?.(performance.now())
    }
  }, [selectedKey, size, others, me, wide, skyRight, cx, cy, markR])

  const chooseDevice = (key: string) => {
    selectFlashRef.current = { key, at: null }
    if (externalInspector) onSelectDevice?.(key)
    else setPicked(key)
  }

  // Draw the sky on a single continuous clock, never restarting when a star is clicked.
  useEffect(() => {
    const canvas = canvasRef.current
    if (!canvas || !digest) return
    const ctx = canvas.getContext('2d')
    if (!ctx) return
    const still = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false
    let raf = 0, last = 0, drawnWidth = 0
    // The centre mark is most of each frame's work; after one loop it is all cached.
    const markCache = new MarkFrameCache()

    const renderFrame = (now: number) => {
      const s = sceneRef.current
      if (s.size.width === 0 || s.size.height === 0) return
      const dpr = Math.min(window.devicePixelRatio || 1, 2)
      const pw = Math.round(s.size.width * dpr), ph = Math.round(s.size.height * dpr)
      if (canvas.width !== pw || canvas.height !== ph) {
        canvas.width = pw
        canvas.height = ph
        // Its own size, not 100%: a panel opening beside it would squash the last frame.
        canvas.style.width = `${s.size.width}px`
        canvas.style.height = `${s.size.height}px`
      }
      if (clockStartRef.current === null) clockStartRef.current = now
      const dt = last ? Math.min((now - last) / 1000, 0.1) : 1 / FPS

      // Smoothly glide camera centre & scale when the sidebar opens/closes or resizes.
      const cam = camRef.current
      if (!cam.ready || still) {
        cam.cx = s.cx; cam.cy = s.cy; cam.markR = s.markR; cam.ready = true
      } else {
        const ease = 1 - Math.exp(-dt * 11)
        cam.cx += (s.cx - cam.cx) * ease
        cam.cy += (s.cy - cam.cy) * ease
        cam.markR += (s.markR - cam.markR) * ease
      }

      // Smooth subtle pointer parallax for observatory depth.
      const pEase = 1 - Math.exp(-dt * 6)
      pointerSmoothRef.current.x += (pointerTargetRef.current.x - pointerSmoothRef.current.x) * pEase
      pointerSmoothRef.current.y += (pointerTargetRef.current.y - pointerSmoothRef.current.y) * pEase

      const safeInset = {
        left: Math.min(112, Math.max(54, s.skyRight * 0.13)),
        right: (s.wide ? DRAWER : 0) + Math.min(112, Math.max(54, s.skyRight * 0.13)),
        top: 96,
        bottom: 76,
      }
      const style = getComputedStyle(canvas)
      const color = style.color || '#0a0a0a'
      const hovered = hoveredRef.current
      const devices = s.others.map(d => ({
        key: d.device_key,
        online: d.online,
        selected: d.device_key === s.selectedKey,
        hovered: d.device_key === hovered,
      }))

      // The corner brackets snap in (240ms) while a ring of dots leaves the star. Both
      // count from the first frame that shows them: opening the panel can hold that one up.
      let selectFlash: { key: string; progress: number } | null = null
      let ripple: { key: string; progress: number } | null = null
      const flash = selectFlashRef.current
      if (flash && !still) {
        flash.at ??= now
        const snapped = (now - flash.at) / 240, rippled = (now - flash.at) / RIPPLE_MS
        if (snapped < 1) selectFlash = { key: flash.key, progress: snapped }
        if (rippled < 1) ripple = { key: flash.key, progress: rippled }
        else selectFlashRef.current = null
      }

      // Opening: the mark gathers and the sky spreads from it, then the devices light one after another.
      const opened = openedRef.current
      opened.sky ||= now
      if (s.me || s.others.length) opened.devices ||= Math.max(now, opened.sky + OPEN_MS * 0.45)
      const reveal = still ? 1 : Math.min(1, (now - opened.sky) / OPEN_MS)
      const lit = (i: number) => still ? 1 : opened.devices ? Math.max(0, Math.min(1, (now - opened.devices - i * 80) / 220)) : 0

      ctx.setTransform(dpr, 0, 0, dpr, 0, 0)
      ctx.clearRect(0, 0, s.size.width, s.size.height)
      const stars = drawSky(ctx, {
        digest, devices, width: s.size.width, height: s.size.height,
        cx: cam.cx, cy: cam.cy, markR: cam.markR,
        time: still ? 0 : (now - clockStartRef.current) / 1000 + 4,
        dark: isLightInk(color),
        color,
        centreSelected: !!s.me && s.selectedKey === s.me.device_key,
        centreHovered: !!s.me && hovered === s.me.device_key,
        safeInset,
        parallax: still ? undefined : pointerSmoothRef.current,
        selectFlash,
        reveal,
        lit,
        ripple,
        centreKey: s.me?.device_key,
        markCache,
      })
      starsRef.current = [...stars, ...(s.me ? [{ key: s.me.device_key, x: cam.cx, y: cam.cy + cam.markR + 10, r: 8, hidden: false }] : [])]

      // Position labels smartly: outward from the centre mark, strictly inside the safe sky area,
      // and separated from each other so no label ever overlaps the orb, header, footer, or edge.
      const skyLeft = 16
      const skyMaxX = s.skyRight - 16
      const skyBottom = s.size.height - 54
      const boxes: LabelBox[] = []

      for (const star of starsRef.current) {
        const label = labelRefs.current.get(star.key)
        if (!label) continue
        label.style.visibility = star.hidden ? 'hidden' : 'visible'
        if (star.hidden) continue
        const place = s.others.findIndex(d => d.device_key === star.key)
        label.style.opacity = String(lit(Math.max(0, place)))
        const w = label.offsetWidth || 120
        const h = label.offsetHeight || 38
        const isMe = !!s.me && star.key === s.me.device_key
        if (isMe) {
          boxes.push({
            key: star.key,
            isMe: true,
            x: Math.max(skyLeft + w / 2, Math.min(skyMaxX - w / 2, cam.cx)),
            y: Math.min(skyBottom - h, cam.cy + cam.markR + 22),
            w,
            h,
          })
          continue
        }
        // Stars in the upper hemisphere place their label above the star so it never drops onto the central orb.
        const above = star.y < cam.cy - cam.markR * 0.15
        let x = Math.max(skyLeft + w / 2, Math.min(skyMaxX - w / 2, star.x))
        let y = above ? star.y - star.r - 16 - h : star.y + star.r + 16

        // Avoid the top-left header lockup.
        if (x - w / 2 < 380 && y < 92) {
          y = star.y + star.r + 16
        }
        // Keep away from the central celestial body's frame ring.
        const labelCenterY = y + h / 2
        const nearestX = Math.max(x - w / 2, Math.min(cam.cx, x + w / 2))
        const nearestY = Math.max(y, Math.min(cam.cy, y + h))
        const clearance = cam.markR + 16
        if (Math.hypot(nearestX - cam.cx, nearestY - cam.cy) < clearance) {
          y = labelCenterY < cam.cy
            ? Math.min(y, cam.cy - clearance - h - 4)
            : Math.max(y, cam.cy + clearance + 4)
        }
        y = Math.max(14, Math.min(skyBottom - h, y))
        boxes.push({ key: star.key, isMe: false, x, y, w, h })
      }

      // Two-pass vertical separation so nearby device labels never collide with each other.
      for (let pass = 0; pass < 2; pass++) {
        for (let i = 0; i < boxes.length; i++) {
          for (let j = i + 1; j < boxes.length; j++) {
            const a = boxes[i], b = boxes[j]
            const overlapX = (a.w + b.w) / 2 + 8 - Math.abs(a.x - b.x)
            const overlapY = (a.h + b.h) / 2 + 6 - Math.abs((a.y + a.h / 2) - (b.y + b.h / 2))
            if (overlapX > 0 && overlapY > 0) {
              const push = overlapY / 2 + 2
              const aAbove = (a.y + a.h / 2) <= (b.y + b.h / 2)
              if (!a.isMe) a.y = Math.max(14, Math.min(skyBottom - a.h, a.y + (aAbove ? -push : push)))
              if (!b.isMe) b.y = Math.max(14, Math.min(skyBottom - b.h, b.y + (aAbove ? push : -push)))
            }
          }
        }
      }

      for (const box of boxes) {
        const label = labelRefs.current.get(box.key)
        if (!label) continue
        // Buttons never take a transform here (globals.css), so place by left/top (with CSS translate -50% 0).
        label.style.left = `${Math.round(box.x)}px`
        label.style.top = `${Math.round(box.y)}px`
      }
    }

    drawOnceRef.current = renderFrame
    const frame = (now: number) => {
      raf = requestAnimationFrame(frame)
      // A panel opening beside the sky resizes it: follow at once, not at the sky's own pace.
      const { width } = sceneRef.current.size
      const resized = width !== drawnWidth
      if (document.hidden || (!resized && now - last < 1000 / FPS)) return
      drawnWidth = width
      renderFrame(now)
      last = now
      if (still) cancelAnimationFrame(raf)
    }
    raf = requestAnimationFrame(frame)
    return () => {
      cancelAnimationFrame(raf)
      drawOnceRef.current = null
    }
  }, [digest])

  const starAt = (x: number, y: number): string | null => {
    const cam = camRef.current
    const curCx = cam.ready ? cam.cx : cx
    const curCy = cam.ready ? cam.cy : cy
    const curR = cam.ready ? cam.markR : markR
    const hit = starsRef.current.find(s => !s.hidden && !(me && s.key === me.device_key) && Math.hypot(s.x - x, s.y - y) < s.r + 18)
    if (hit) return hit.key
    if (me && Math.hypot(x - curCx, y - curCy) < curR + 12) return me.device_key
    return null
  }

  const pickAt = (x: number, y: number) => {
    const key = starAt(x, y)
    if (key) chooseDevice(key)
  }

  const online = data?.devices.filter(d => d.online).length ?? 0
  const deviceName = (d: MyDevice) => d.name || d.fingerprint

  return (
    <div className="constellation-home">
      <div ref={skyRef} className="constellation-home__sky">
        <canvas
          ref={canvasRef}
          aria-hidden="true"
          style={{ cursor: hoveredKey ? 'pointer' : 'default' }}
          onPointerMove={event => {
            const box = event.currentTarget.getBoundingClientRect()
            const lx = event.clientX - box.left, ly = event.clientY - box.top
            pointerTargetRef.current = {
              x: box.width > 0 ? (lx / box.width) * 2 - 1 : 0,
              y: box.height > 0 ? (ly / box.height) * 2 - 1 : 0,
            }
            const key = starAt(lx, ly)
            if (key !== hoveredRef.current) setHoveredKey(key)
          }}
          onPointerLeave={() => {
            pointerTargetRef.current = { x: 0, y: 0 }
            if (hoveredRef.current) setHoveredKey(null)
          }}
          onClick={event => {
            const box = event.currentTarget.getBoundingClientRect()
            pickAt(event.clientX - box.left, event.clientY - box.top)
          }}
        />
        {data?.devices.map(d => {
          const isSelected = d.device_key === selectedKey
          const isHovered = d.device_key === hoveredKey
          const subtitle = d.this_device
            ? t('This computer')
            : d.online
              ? t('online')
              : d.last_seen
                ? seen(d.last_seen)
                : t('offline')
          return (
            <button
              key={d.device_key}
              ref={el => { if (el) labelRefs.current.set(d.device_key, el); else labelRefs.current.delete(d.device_key) }}
              type="button"
              className={`constellation-home__label${isSelected ? ' is-selected' : ''}${isHovered ? ' is-hovered' : ''}${d.this_device ? ' is-me' : ''}`}
              aria-pressed={isSelected}
              onPointerEnter={() => setHoveredKey(d.device_key)}
              onPointerLeave={() => setHoveredKey(prev => prev === d.device_key ? null : prev)}
              onClick={() => chooseDevice(d.device_key)}
            >
              <span className="constellation-home__label-name">
                <span className={`constellation-home__dot${d.this_device ? ' is-me' : d.online ? '' : ' is-off'}`} aria-hidden="true" />
                <b>{deviceName(d)}</b>
              </span>
              <small>
                {subtitle}
                {' · '}{t('{n}/{total} Circles', { n: yours(d).length, total: circles.length })}
              </small>
            </button>
          )
        })}
      </div>

      <header className="constellation-home__head">
        <div className="constellation-home__head-top">
          <span className="constellation-home__kicker">MY CONSTELLATION</span>
          {data && (
            <span className="constellation-home__badge">
              <span className="constellation-home__dot" aria-hidden="true" />
              {t('{online}/{total} ONLINE', { online, total: data.devices.length })}
            </span>
          )}
        </div>
        {!externalInspector && <h2>{t('My constellation')}</h2>}
        <p>
          {data
            ? data.devices.length === 1
              ? t('1 device · {online} online. This computer is at the centre; pick a star to see a device.', { online })
              : t('{n} devices · {online} online. This computer is at the centre; pick a star to see a device.', { n: data.devices.length, online })
            : t('Loading your devices…')}
        </p>
      </header>

      <footer className={`constellation-home__foot${wide ? ' has-drawer' : ''}`}>
        <div className="constellation-home__legend">
          <span className="constellation-home__legend-item"><span className="constellation-home__dot" />{t('online')}</span>
          <span className="constellation-home__legend-item"><span className="constellation-home__dot is-off" />{t('offline')}</span>
        </div>
        {!externalInspector && (
          <>
            <span className="constellation-home__divider" aria-hidden="true" />
            <button
              type="button"
              className={`constellation-home__btn constellation-home__btn--add${addHelp ? ' is-open' : ''}`}
              aria-expanded={addHelp}
              onClick={() => setAddHelp(open => !open)}
            >
              <Plus size={12} aria-hidden="true" />{t('Add a device')}
            </button>
            {addHelp && (
              <span className="constellation-home__help">
                {t('To add a computer, install enoxian on it and run enox link on this one.')}
              </span>
            )}
          </>
        )}
        {circles.length === 0 && (
          <>
            <span className="constellation-home__divider" aria-hidden="true" />
            <button type="button" className="constellation-home__btn" onClick={() => openCircleModal('init')}>
              <Plus size={12} aria-hidden="true" />{t('New Circle')}
            </button>
            <button type="button" className="constellation-home__btn" onClick={() => openCircleModal('enter')}>
              <LogIn size={12} aria-hidden="true" />{t('Enter Circle')}
            </button>
          </>
        )}
        {digest && (
          <>
            <span className="constellation-home__divider" aria-hidden="true" />
            <button type="button" className="constellation-home__btn" onClick={() => setShowcasing(true)}>
              <Sparkles size={12} aria-hidden="true" />{t('Replay identity')}
            </button>
          </>
        )}
      </footer>

      {showcasing && digest && (
        <Suspense fallback={null}>
          <CelestialRevealOverlay
            digest={digest}
            name={identityLabel}
            mode="showcase"
            onDone={() => setShowcasing(false)}
          />
        </Suspense>
      )}

      {inlineDrawerOpen && (
        <ConstellationDevicePanel
          selectedKey={selectedKey}
          onClose={() => setPicked('')}
        />
      )}
    </div>
  )
}
