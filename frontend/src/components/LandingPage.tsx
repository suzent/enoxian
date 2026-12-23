/**
 * LandingPage — Identity-first onboarding shown when this device has no Circles yet.
 *
 * Focuses purely on giving the person their sovereign identity (or recovering
 * an existing one). The moment their identity is ready, the obelisk dives into
 * its core to reveal their HD 1-bit Bayer celestial body, then opens straight
 * onto My constellation where creating or joining Circles is one click away.
 */
import ProjectLinks from './ProjectLinks'
import { useEffect, useRef, useState, useCallback } from 'react'
import {
  getIdentity,
  setIdentity,
  linkDevice,
  createUserIdentity,
  ensureConstellation,
} from '../api'
import { useApp } from '../context/AppContext'
import { BRAND_LOGO_SRC } from '../lib/brand'
import type { Arrival, ObeliskScene } from './ObeliskScene'
import { celestialDigest } from './identity/celestialAvatar'
import { useT } from '../i18n'
import LanguageSwitch from './LanguageSwitch'

interface Props {
  onEntered: (circleId?: string, label?: string) => void
}

type UIState = 'setup' | 'mnemonic-backup' | 'link-form'

/** The person's mark and name for the landing's last moment; never waits long. */
async function arrivalFor(fallbackName: string): Promise<Arrival> {
  const lookup = (async () => {
    const info = await getIdentity()
    const key = info.user_pubkey_hex?.trim().toLowerCase()
    const digest = key && globalThis.crypto?.subtle ? await celestialDigest(key) : null
    return { digest, name: info.roster?.profile_name || info.user_handle || fallbackName }
  })().catch(() => ({ name: fallbackName }))
  const late = new Promise<Arrival>(resolve => setTimeout(() => resolve({ name: fallbackName }), 800))
  return Promise.race([lookup, late])
}

export default function LandingPage({ onEntered }: Props) {
  const t = useT()
  const mountRef = useRef<HTMLDivElement>(null)
  const sceneRef = useRef<ObeliskScene | null>(null)
  const { reloadCircles, setActiveCircleId } = useApp()

  const [uiState, setUIState] = useState<UIState>('setup')

  // Identity fields
  const [userName, setUserName] = useState('')
  const [deviceLabel, setDeviceLabel] = useState('')
  const [hasUserKey, setHasUserKey] = useState(false)
  const [isEditingIdentity, setIsEditingIdentity] = useState(false)

  // Link-device / recovery form
  const [linkHandle, setLinkHandle] = useState('')
  const [linkMnemonic, setLinkMnemonic] = useState('')

  // Mnemonic backup & created personal constellation Circle id
  const [mnemonic, setMnemonic] = useState('')
  const [pendingCircleId, setPendingCircleId] = useState<string | null>(null)

  const [error, setError] = useState('')
  const [loading, setLoading] = useState(false)
  const [isLeaving, setIsLeaving] = useState(false)

  // Load identity on mount
  useEffect(() => {
    getIdentity().then(info => {
      if (info.user_handle) setUserName(info.user_handle)
      setDeviceLabel(info.device_label)
      setHasUserKey(info.has_user_key)
      if (!info.user_handle) setIsEditingIdentity(true)
    }).catch(() => { setIsEditingIdentity(true) })
  }, [])

  // Build the backdrop on mount. three.js is only fetched for this page, so
  // people who already have a Circle never download it.
  useEffect(() => {
    const mount = mountRef.current
    if (!mount) return
    let cancelled = false
    import('./ObeliskScene')
      .then(({ buildObeliskScene }) => { if (!cancelled) sceneRef.current = buildObeliskScene(mount) })
      .catch(() => { /* no WebGL or the chunk failed: the page works without it */ })
    return () => {
      cancelled = true
      sceneRef.current?.dispose()
      sceneRef.current = null
    }
  }, [])

  async function saveIdentityIfNeeded() {
    try {
      await setIdentity({
        user_handle: userName.trim() || undefined,
        device_label: deviceLabel.trim() || undefined,
      })
    } catch {
      // non-fatal — proceed
    }
  }

  /** Play the full obelisk core-dive → HD celestial reveal, then enter My constellation. */
  async function finishEntry(circleId?: string | null, fallbackName?: string) {
    if (isLeaving) return
    setIsLeaving(true)
    const enter = async () => {
      await reloadCircles()
      if (circleId) setActiveCircleId(circleId)
      onEntered(circleId || undefined)
    }
    const scene = sceneRef.current
    if (!scene) { await enter(); return }
    scene.leave(() => { void enter() }, await arrivalFor(fallbackName ?? userName))
  }

  // ── Actions ──────────────────────────────────────────────────────────────

  const handleBack = useCallback(() => {
    setError('')
    setUIState('setup')
  }, [])

  const handleCreateOrEnterIdentity = useCallback(async () => {
    setError('')
    const trimmedName = userName.trim()
    if (!hasUserKey && !trimmedName) {
      setError(t('Enter a user name to create your identity.'))
      return
    }
    setLoading(true)
    try {
      await saveIdentityIfNeeded()
      const identity = await getIdentity()
      if (!identity.has_user_key) {
        const result = await createUserIdentity(trimmedName)
        setMnemonic(result.mnemonic)
        setPendingCircleId(result.circle_id ?? null)
        setHasUserKey(true)
        // Show the 24-word recovery phrase before entering; the daemon never
        // stores it so this is the only time it exists.
        setUIState('mnemonic-backup')
        return
      }
      // Device already holds a cryptographic user key: ensure its personal
      // constellation Circle exists, then reveal and enter.
      const ensured = await ensureConstellation().catch(() => ({ circle_id: null }))
      await finishEntry(ensured.circle_id ?? pendingCircleId, trimmedName || identity.user_handle || '')
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e))
    } finally {
      setLoading(false)
    }
  }, [userName, deviceLabel, hasUserKey, pendingCircleId, t])

  const handleMnemonicConfirmed = useCallback(async () => {
    setError('')
    setLoading(true)
    try {
      let cid = pendingCircleId
      if (!cid) {
        const ensured = await ensureConstellation().catch(() => ({ circle_id: null }))
        cid = ensured.circle_id ?? null
        setPendingCircleId(cid)
      }
      await finishEntry(cid, userName)
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e))
    } finally {
      setLoading(false)
    }
  }, [pendingCircleId, userName])

  const handleLinkDevice = useCallback(async () => {
    setError('')
    if (!linkHandle.trim() || !linkMnemonic.trim()) {
      setError(t('Enter your user name and 24-word recovery phrase.'))
      return
    }
    setLoading(true)
    try {
      await saveIdentityIfNeeded()
      const result = await linkDevice(linkHandle.trim(), linkMnemonic.trim())
      setUserName(result.user_handle)
      setHasUserKey(true)
      let cid = result.circle_id ?? null
      if (!cid) {
        const ensured = await ensureConstellation().catch(() => ({ circle_id: null }))
        cid = ensured.circle_id ?? null
      }
      await finishEntry(cid, result.user_handle)
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e))
    } finally {
      setLoading(false)
    }
  }, [linkHandle, linkMnemonic, deviceLabel, t])

  // ── Shared styles ────────────────────────────────────────────────────────

  const inputStyle: React.CSSProperties = {
    fontFamily: 'var(--font-mono)',
    fontSize: 11,
    fontWeight: 700,
    background: '#fff',
    color: '#000',
    border: '1px solid #000',
    outline: 'none',
    padding: '5px 8px',
    width: '100%',
    textTransform: 'uppercase',
    letterSpacing: '0.05em',
    minHeight: 28,
  }

  const labelStyle: React.CSSProperties = {
    fontFamily: 'var(--font-mono)',
    fontSize: 10,
    fontWeight: 800,
    color: '#555',
    textTransform: 'uppercase',
    letterSpacing: '0.1em',
    display: 'block',
    marginBottom: 3,
  }

  const rowStyle: React.CSSProperties = {
    display: 'grid',
    gridTemplateColumns: '90px 1fr',
    gap: 8,
    alignItems: 'center',
    marginBottom: 8,
  }

  const btnPrimary: React.CSSProperties = {
    fontFamily: 'var(--font-mono)',
    fontSize: 11,
    fontWeight: 800,
    textTransform: 'uppercase',
    letterSpacing: '0.08em',
    background: '#000',
    color: '#fff',
    border: '1px solid #000',
    padding: '8px 12px',
    cursor: 'pointer',
    width: '100%',
    minHeight: 32,
  }

  const btnSecondary: React.CSSProperties = {
    ...btnPrimary,
    background: '#fff',
    color: '#000',
  }

  const btnGhost: React.CSSProperties = {
    fontFamily: 'var(--font-mono)',
    fontSize: 10,
    fontWeight: 700,
    textTransform: 'uppercase',
    letterSpacing: '0.08em',
    background: 'transparent',
    color: '#555',
    border: 'none',
    padding: '4px 0',
    cursor: 'pointer',
    textAlign: 'left',
  }

  const dividerStyle: React.CSSProperties = {
    borderBottom: '1px solid #000',
    margin: '10px 0',
  }

  // ── Panels ───────────────────────────────────────────────────────────────

  function renderSetup() {
    return (
      <>
        <div style={{ borderBottom: '2px solid #000', padding: '8px 12px', display: 'flex', alignItems: 'center', gap: 10 }}>
          <img src={BRAND_LOGO_SRC} alt="" style={{ width: 28, height: 28, display: 'block', flexShrink: 0, imageRendering: 'pixelated' }} />
          <div style={{ fontFamily: 'var(--font-title)', fontWeight: 900, fontSize: 16, letterSpacing: '0.15em' }}>
            ENOXIAN
          </div>
          <LanguageSwitch className="ml-auto" />
        </div>

        <div style={{ padding: '10px 12px 12px' }}>
          <div style={{ fontFamily: 'var(--font-mono)', fontSize: 10, color: '#555', fontWeight: 700, letterSpacing: '0.12em', marginBottom: 12 }}>
            {t('CLAIM YOUR IDENTITY')}
          </div>

          {!isEditingIdentity && userName ? (
            <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', marginBottom: 14, borderBottom: '1px dashed #ccc', paddingBottom: 10 }}>
              <div style={{ fontFamily: 'var(--font-mono)', fontSize: 11, fontWeight: 800, letterSpacing: '0.06em' }}>
                {userName}
                <span style={{ fontWeight: 400, color: '#555', marginLeft: 6 }}>&middot; {deviceLabel}</span>
              </div>
              <button style={btnGhost} onClick={() => setIsEditingIdentity(true)}>{t('EDIT')}</button>
            </div>
          ) : (
            <>
              <div style={rowStyle}>
                <span style={labelStyle}>{t('USER NAME')}</span>
                <input
                  style={inputStyle}
                  type="text"
                  value={userName}
                  placeholder={t('NAME')}
                  autoFocus={!userName}
                  onChange={e => setUserName(e.target.value)}
                  onKeyDown={e => { if (e.key === 'Enter' && !loading) void handleCreateOrEnterIdentity() }}
                />
              </div>
              <div style={{ ...rowStyle, marginBottom: 10 }}>
                <span style={labelStyle}>{t('DEVICE')}</span>
                <input
                  style={inputStyle}
                  type="text"
                  value={deviceLabel}
                  placeholder="DIVINING"
                  onChange={e => setDeviceLabel(e.target.value)}
                  onKeyDown={e => { if (e.key === 'Enter' && !loading) void handleCreateOrEnterIdentity() }}
                />
              </div>
              {isEditingIdentity && userName && hasUserKey && (
                <div style={{ marginBottom: 10, textAlign: 'right' }}>
                  <button style={btnGhost} onClick={async () => {
                    await saveIdentityIfNeeded()
                    setIsEditingIdentity(false)
                  }}>{t('SAVE')}</button>
                </div>
              )}
              <div style={{ ...dividerStyle, marginBottom: 12 }} />
            </>
          )}

          {error && (
            <div style={{ fontFamily: 'var(--font-mono)', fontSize: 10, color: '#000', background: '#fff', border: '1px solid #000', padding: '4px 8px', marginBottom: 8, fontWeight: 700 }}>
              {error}
            </div>
          )}

          <div style={{ display: 'grid', gap: 6 }}>
            <button style={btnPrimary} onClick={() => void handleCreateOrEnterIdentity()} disabled={loading}>
              {loading
                ? '...'
                : hasUserKey
                  ? t('ENTER MY CONSTELLATION')
                  : t('CREATE IDENTITY')}
            </button>
            {!hasUserKey && (
              <button
                style={btnSecondary}
                onClick={() => {
                  setError('')
                  if (userName.trim() && !linkHandle) setLinkHandle(userName.trim())
                  setUIState('link-form')
                }}
                disabled={loading}
              >
                {t('LINK EXISTING IDENTITY')}
              </button>
            )}
          </div>
        </div>
      </>
    )
  }

  function renderLinkForm() {
    return (
      <>
        <div style={{ borderBottom: '2px solid #000', padding: '8px 12px' }}>
          <div style={{ fontFamily: 'var(--font-title)', fontWeight: 900, fontSize: 14, letterSpacing: '0.1em' }}>
            {t('LINK EXISTING IDENTITY')}
          </div>
        </div>
        <div style={{ padding: '12px 12px 10px' }}>
          <div style={{ fontFamily: 'var(--font-mono)', fontSize: 10, color: '#555', lineHeight: 1.5, marginBottom: 8 }}>
            {t('PAIR: run')} <code style={{ color: '#000', fontWeight: 700 }}>enox link</code> {t('on your other device, then run its 4-word code here.')}
          </div>
          <div style={{ borderBottom: '1px dashed #ccc', margin: '8px 0 10px' }} />
          <div style={{ fontFamily: 'var(--font-mono)', fontSize: 10, color: '#555', fontWeight: 700, marginBottom: 8, letterSpacing: '0.06em' }}>
            {t('OR RECOVER WITH 24-WORD PHRASE')}
          </div>
          <div style={rowStyle}>
            <span style={labelStyle}>{t('USER NAME')}</span>
            <input
              style={inputStyle}
              type="text"
              value={linkHandle}
              placeholder={t('NAME')}
              autoFocus={!linkHandle}
              onChange={e => setLinkHandle(e.target.value)}
            />
          </div>
          <div style={{ ...rowStyle, alignItems: 'flex-start', marginBottom: 12 }}>
            <span style={{ ...labelStyle, paddingTop: 6 }}>{t('MNEMONIC')}</span>
            <textarea
              style={{
                ...inputStyle,
                minHeight: 68,
                resize: 'vertical',
                fontFamily: 'var(--font-mono)',
                fontSize: 10,
                textTransform: 'none',
              } as React.CSSProperties}
              value={linkMnemonic}
              onChange={e => setLinkMnemonic(e.target.value)}
              placeholder={t('24 WORDS')}
              autoFocus={!!linkHandle}
            />
          </div>

          {error && (
            <div style={{ fontFamily: 'var(--font-mono)', fontSize: 10, color: '#000', background: '#fff', border: '1px solid #000', padding: '4px 8px', marginBottom: 8, fontWeight: 700 }}>
              {error}
            </div>
          )}

          <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 6 }}>
            <button style={btnPrimary} onClick={() => void handleLinkDevice()} disabled={loading}>
              {loading ? '...' : t('LINK DEVICE')}
            </button>
            <button style={btnSecondary} onClick={handleBack} disabled={loading}>
              {t('BACK')}
            </button>
          </div>
        </div>
      </>
    )
  }

  function renderMnemonicBackup() {
    return (
      <>
        <div style={{ borderBottom: '2px solid #000', padding: '8px 12px' }}>
          <div style={{ fontFamily: 'var(--font-title)', fontWeight: 900, fontSize: 14, letterSpacing: '0.1em' }}>
            {t('SAVE YOUR RECOVERY PHRASE')}
          </div>
        </div>
        <div style={{ padding: '12px 12px 10px' }}>
          <div style={dividerStyle} />
          <p style={{ fontFamily: 'var(--font-mono)', fontSize: 10, color: '#555', fontWeight: 700, marginBottom: 10, lineHeight: 1.5 }}>
            {t('WRITE THESE WORDS AND KEEP THEM SAFE.')}<br />
            {t('YOU NEED THESE WORDS TO LINK OTHER DEVICES.')}
          </p>
          <div style={{
            border: '1px solid #000',
            padding: '10px 12px',
            fontFamily: 'var(--font-mono)',
            fontSize: 11,
            fontWeight: 700,
            lineHeight: 1.8,
            marginBottom: 12,
            wordBreak: 'break-word',
            background: '#fff',
            color: '#000',
            letterSpacing: '0.03em',
          }}>
            {mnemonic || t('(GENERATING...)')}
          </div>
          {error && (
            <div style={{
              border: '1px solid #000',
              padding: '8px 10px',
              marginBottom: 10,
              fontFamily: 'var(--font-mono)',
              fontSize: 10,
              lineHeight: 1.6,
            }}>
              {error}
              <br />
              {t('Your words are still above — save them, then try again.')}
            </div>
          )}
          <button style={btnPrimary} onClick={() => void handleMnemonicConfirmed()} disabled={loading}>
            {loading ? t('ENTERING…') : t('I HAVE SAVED IT')}
          </button>
        </div>
      </>
    )
  }

  // The ritual scene is drawn for white paper (the canvas multiplies onto it),
  // so the landing stays light whatever theme the app shell uses.
  return (
    <div data-theme="light" style={{ display: 'contents', colorScheme: 'light' }}>
      <div id="landing-solid-bg" style={{ position: 'fixed', inset: 0, zIndex: 4999, background: '#fff', transition: 'opacity 800ms ease' }} />
      <div style={{ position: 'fixed', inset: 0, zIndex: 5000, pointerEvents: 'none' }}>
        <div ref={mountRef} className="ritual-canvas" style={{ mixBlendMode: 'multiply', width: '100%', height: '100%' }} />
      </div>

      <div
        className="scroll-region"
        style={{
          position: 'fixed',
          top: '50%',
          left: 'max(10%, calc(50vw - 400px))',
          transform: 'translateY(-50%)',
          zIndex: 5010,
          width: 440,
          maxWidth: 'calc(100vw - 24px)',
          maxHeight: 'calc(100vh - 48px)',
          overflowY: 'auto',
          opacity: isLeaving ? 0 : 1,
          pointerEvents: isLeaving ? 'none' : 'auto',
          transition: 'opacity 0.4s ease',
        }}
      >
        <div
          className="sys-window"
          style={{
            background: '#fff',
            border: '2px solid #000',
            position: 'relative',
          }}
        >
          {uiState === 'setup' && renderSetup()}
          {uiState === 'link-form' && renderLinkForm()}
          {uiState === 'mnemonic-backup' && renderMnemonicBackup()}
        </div>
        {uiState === 'setup' && <ProjectLinks className="landing-project-links" />}
      </div>
    </div>
  )
}
