import { lazy, Suspense, useEffect, useMemo, useRef, useState } from 'react'
import { Check, LogIn, Plus, Sparkles } from 'lucide-react'
import { cancelDeviceOffer, getIdentity, offerCircleToDevice, type MyDevice } from '../api'
import { celestialDigest } from './identity/celestialAvatar'
import { drawSky, type SkyStar } from '../lib/constellationSky'
import { isLightInk } from '../lib/identityMark'
import { openCircleModal } from '../lib/circleModal'
import { PRESET_LABELS, seen, useMyDevices } from './MyDevices'
import { useT } from '../i18n'

const CelestialRevealOverlay = lazy(() => import('./CelestialRevealOverlay'))

/** The drawer's width; the sky centres in what is left of the page. */
const DRAWER = 300
/** Frames per second while the sky moves; it is slow, so this is plenty. */
const FPS = 30

/**
 * My constellation's home page: this device's mark at the centre of a sky and
 * each of the user's other devices as a star, laid out the way the user's
 * celestial body would hold them. Picking a star opens a drawer that lists the
 * user's Circles that device is in and adds it to the others, no link needed.
 */
export default function ConstellationHome() {
  const t = useT()
  const { data, reload } = useMyDevices()
  const [digest, setDigest] = useState<Uint8Array | null>(null)
  const [identityLabel, setIdentityLabel] = useState<string | null>(null)
  const [showcasing, setShowcasing] = useState(false)
  const [picked, setPicked] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [addHelp, setAddHelp] = useState(false)
  const [size, setSize] = useState({ width: 0, height: 0 })
  const skyRef = useRef<HTMLDivElement>(null)
  const canvasRef = useRef<HTMLCanvasElement>(null)
  const labelRefs = useRef(new Map<string, HTMLButtonElement>())
  const starsRef = useRef<SkyStar[]>([])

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
  // Open on the first device that is missing a Circle, where there is work to do.
  const selectedKey = picked ?? others.find(d => d.circles.filter(id => circles.some(c => c.id === id)).length < circles.length)?.device_key ?? null
  const selected = data?.devices.find(d => d.device_key === selectedKey) ?? null

  // Draw the sky, and keep it moving unless motion is reduced or the page hidden.
  useEffect(() => {
    const canvas = canvasRef.current
    if (!canvas || !digest || size.width === 0) return
    const ctx = canvas.getContext('2d')
    if (!ctx) return
    const dpr = Math.min(window.devicePixelRatio || 1, 2)
    canvas.width = Math.round(size.width * dpr)
    canvas.height = Math.round(size.height * dpr)
    const wide = size.width > 760 && !!selected
    const cx = (wide ? size.width - DRAWER - 20 : size.width) / 2, cy = size.height / 2 + 16
    const markR = Math.max(56, Math.min(92, Math.min(size.width - (wide ? DRAWER : 0), size.height) / 8.5))
    const devices = others.map(d => ({ key: d.device_key, online: d.online, selected: d.device_key === selectedKey }))
    const still = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false
    let raf = 0, last = 0, start = 0
    const frame = (now: number) => {
      raf = requestAnimationFrame(frame)
      if (document.hidden || now - last < 1000 / FPS) return
      last = now
      if (!start) start = now
      const color = getComputedStyle(canvas).color || '#0a0a0a'
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0)
      ctx.clearRect(0, 0, size.width, size.height)
      const stars = drawSky(ctx, {
        digest, devices, width: size.width, height: size.height, cx, cy, markR,
        time: still ? 0 : (now - start) / 1000 + 4, dark: isLightInk(color), color,
        centreSelected: !!me && selectedKey === me.device_key,
      })
      starsRef.current = [...stars, ...(me ? [{ key: me.device_key, x: cx, y: cy + markR - 6, r: 6, hidden: false }] : [])]
      for (const star of starsRef.current) {
        const label = labelRefs.current.get(star.key)
        if (!label) continue
        label.style.visibility = star.hidden ? 'hidden' : 'visible'
        // Buttons never take a transform here (globals.css), so place it by its corner.
        label.style.left = `${Math.round(star.x)}px`
        label.style.top = `${Math.round(star.y + star.r + 10)}px`
      }
      if (still) cancelAnimationFrame(raf)
    }
    raf = requestAnimationFrame(frame)
    return () => cancelAnimationFrame(raf)
  }, [digest, size, others, selectedKey, selected, me])

  const pickAt = (x: number, y: number) => {
    const hit = starsRef.current.find(s => !s.hidden && Math.hypot(s.x - x, s.y - y) < s.r + 14)
    if (hit) { setPicked(hit.key); setError(null); return }
    const wide = size.width > 760 && !!selected, cx = (wide ? size.width - DRAWER - 20 : size.width) / 2, cy = size.height / 2 + 16
    if (me && Math.hypot(x - cx, y - cy) < 80) { setPicked(me.device_key); setError(null) }
  }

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

  const online = data?.devices.filter(d => d.online).length ?? 0
  const deviceName = (d: MyDevice) => d.name || d.fingerprint

  return (
    <div className="constellation-home">
      <div ref={skyRef} className="constellation-home__sky">
        <canvas
          ref={canvasRef}
          aria-hidden="true"
          onClick={event => {
            const box = event.currentTarget.getBoundingClientRect()
            pickAt(event.clientX - box.left, event.clientY - box.top)
          }}
        />
        {data?.devices.map(d => (
          <button
            key={d.device_key}
            ref={el => { if (el) labelRefs.current.set(d.device_key, el); else labelRefs.current.delete(d.device_key) }}
            type="button"
            className={`constellation-home__label${d.device_key === selectedKey ? ' is-selected' : ''}${d.this_device ? ' is-me' : ''}`}
            aria-pressed={d.device_key === selectedKey}
            onClick={() => { setPicked(d.device_key); setError(null) }}
          >
            <b>{deviceName(d)}</b>
            <small>
              {d.this_device ? t('This computer') : d.online ? t('online') : seen(d.last_seen)}
              {' · '}{t('{n}/{total} Circles', { n: yours(d).length, total: circles.length })}
            </small>
          </button>
        ))}
      </div>

      <header className="constellation-home__head">
        <span className="constellation-home__kicker">MY CONSTELLATION</span>
        <h2>{t('My constellation')}</h2>
        <p>
          {data
            ? t('{n} devices · {online} online. This computer is at the centre; pick a star to see a device.', { n: data.devices.length, online })
            : t('Loading your devices…')}
        </p>
      </header>

      <footer className="constellation-home__foot">
        <span><span className="constellation-home__dot" />{t('online')}</span>
        <span><span className="constellation-home__dot is-off" />{t('offline')}</span>
        <button type="button" className="constellation-home__btn" aria-expanded={addHelp} onClick={() => setAddHelp(open => !open)}>
          <Plus size={12} aria-hidden="true" />{t('Add a device')}
        </button>
        {circles.length === 0 && (
          <>
            <button type="button" className="constellation-home__btn" onClick={() => openCircleModal('init')}>
              <Plus size={12} aria-hidden="true" />{t('New Circle')}
            </button>
            <button type="button" className="constellation-home__btn" onClick={() => openCircleModal('enter')}>
              <LogIn size={12} aria-hidden="true" />{t('Enter Circle')}
            </button>
          </>
        )}
        {digest && (
          <button type="button" className="constellation-home__btn" onClick={() => setShowcasing(true)}>
            <Sparkles size={12} aria-hidden="true" />{t('Replay identity')}
          </button>
        )}
        {addHelp && <span className="constellation-home__help">{t('To add a computer, install enoxian on it and run enox link on this one.')}</span>}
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

      {selected && (
        <aside className="constellation-home__drawer" aria-label={deviceName(selected)}>
          <span className="constellation-home__kicker">{selected.this_device ? t('THIS COMPUTER') : t('DEVICE')}</span>
          <h3>{deviceName(selected)}</h3>
          <p className="constellation-home__meta">
            <span className={`constellation-home__dot${selected.online ? '' : ' is-off'}`} />
            {selected.online ? t('online') : seen(selected.last_seen)}
            {' · '}{t(PRESET_LABELS[selected.preset] ?? selected.preset)}
            {selected.can_link && <>{' · '}{t('can link new devices')}</>}
          </p>
          {(() => {
            const inside = circles.filter(c => selected.circles.includes(c.id))
            const missing = circles.filter(c => !selected.circles.includes(c.id))
            const addable = missing.filter(c => !selected.pending_circles.includes(c.id))
            return (
              <>
                <span className="constellation-home__kicker">{t('IN {n}', { n: inside.length })}</span>
                <ul className="constellation-home__circles">
                  {inside.map(c => <li key={c.id}><span>{c.name}</span><Check size={12} aria-label={t('In this Circle')} /></li>)}
                </ul>
                {missing.length > 0 && (
                  <>
                    <span className="constellation-home__kicker">{t('NOT IN YET · {n}', { n: missing.length })}</span>
                    <ul className="constellation-home__circles">
                      {missing.map(c => {
                        const pending = selected.pending_circles.includes(c.id)
                        return (
                          <li key={c.id}>
                            <span>{c.name}</span>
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
                  </>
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
                <span className="constellation-home__spacer" />
                {!selected.this_device && selected.reachable && addable.length > 1 && (
                  <button type="button" className="constellation-home__all" disabled={busy} onClick={() => offer(selected, addable.map(c => c.id))}>
                    {busy ? t('Sending…') : t('Add all {n} missing Circles', { n: addable.length })}
                  </button>
                )}
              </>
            )
          })()}
        </aside>
      )}
    </div>
  )
}
