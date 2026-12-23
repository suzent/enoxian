/**
 * LandingPage — first-run screen shown when the user has no circles.
 *
 * Combines:
 *  - A full-screen dithered obelisk scene (ObeliskScene, three.js loaded on demand)
 *  - A centered sys-window overlay for identity setup + circle init/enter
 */
import CreateCircleForm from './CreateCircleForm'
import ProjectLinks from './ProjectLinks'
import { useEffect, useRef, useState, useCallback } from 'react'
import {
  getIdentity,
  setIdentity,
  linkDevice,
  initCircle,
  enterCircle,
  createUserIdentity,
} from '../api'
import { useApp } from '../context/AppContext'
import { BRAND_LOGO_SRC } from '../lib/brand'

// ── Types ─────────────────────────────────────────────────────────────────────

interface Props {
  onEntered: (circleId?: string, label?: string) => void
}

type UIState = 'setup' | 'init-form' | 'enter-form' | 'mnemonic-backup' | 'onboard'

import type { Arrival, ObeliskScene } from './ObeliskScene'
import { celestialDigest } from './identity/celestialAvatar'
import OnboardingSetup from './OnboardingSetup'
import { useT } from '../i18n'
import LanguageSwitch from './LanguageSwitch'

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

  // UI state
  const [uiState, setUIState] = useState<UIState>('setup')
  const [linkExpanded, setLinkExpanded] = useState(false)

  // Identity fields
  const [userName, setUserName] = useState('')
  const [deviceLabel, setDeviceLabel] = useState('')
  const [hasUserKey, setHasUserKey] = useState(false)
  const [isEditingIdentity, setIsEditingIdentity] = useState(false)

  // Init-circle form
  const [circleName, setCircleName] = useState('')

  // Enter-circle form
  const [inviteUri, setInviteUri] = useState('')

  // Link-device form
  const [linkHandle, setLinkHandle] = useState('')
  const [linkMnemonic, setLinkMnemonic] = useState('')
  const [linkSuccess, setLinkSuccess] = useState(false)

  // Mnemonic backup
  const [mnemonic, setMnemonic] = useState('')
  const [pendingCircleId, setPendingCircleId] = useState<string | null>(null)

  // The Circle just created or joined, held while its agents and Warden are set up
  const [entry, setEntry] = useState<{ circleId?: string | null; label?: string } | null>(null)

  // Error / loading / eruption
  const [error, setError] = useState('')
  const [loading, setLoading] = useState(false)
  const [isLeaving, setIsLeaving] = useState(false)

  // Load identity on mount
  useEffect(() => {
    getIdentity().then(info => {
      if (info.user_handle) setUserName(info.user_handle)
      setDeviceLabel(info.device_label)
      setHasUserKey(info.has_user_key)
      // If identity not yet configured, start in edit mode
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

  // ── Helpers ─────────────────────────────────────────────────────────────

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

  // Setup comes before the circle list reloads: once a Circle is listed, the
  // app leaves this page.
  async function completeEntry(circleId?: string | null) {
    setEntry({ circleId, label: uiState === 'enter-form' ? undefined : circleName.trim() || 'DEFAULT' })
    setUIState('onboard')
  }

  async function finishEntry() {
    if (isLeaving) return
    const circleId = entry?.circleId
    setIsLeaving(true)
    const enter = async () => {
      await reloadCircles()
      if (circleId) setActiveCircleId(circleId)
      onEntered(circleId || undefined, entry?.label)
    }
    const scene = sceneRef.current
    if (!scene) { await enter(); return }
    scene.leave(() => { void enter() }, await arrivalFor(userName))
  }

  // ── Actions ──────────────────────────────────────────────────────────────

  const handleInitClick = useCallback(() => {
    setError('')
    setUIState('init-form')
  }, [])

  const handleEnterClick = useCallback(() => {
    setError('')
    setUIState('enter-form')
  }, [])

  const handleBack = useCallback(() => {
    setError('')
    setUIState('setup')
  }, [])

  const handleCreateCircle = useCallback(async () => {
    setError('')
    setLoading(true)
    try {
      await saveIdentityIfNeeded()
      // If no user identity yet, create one first to get mnemonic
      const identity = await getIdentity()
      if (!identity.has_user_key && userName.trim()) {
        const result = await createUserIdentity(userName.trim())
        setMnemonic(result.mnemonic)
        // Show the phrase before anything else that can fail. The daemon no
        // longer stores it, so this response is the only time it exists — and
        // a failure here used to skip the backup screen, leaving an identity
        // whose phrase was never displayed and could never be shown again
        // (the retry sees has_user_key and takes the other branch).
        setUIState('mnemonic-backup')
        return
      }
      const created = await initCircle(circleName.trim() || 'DEFAULT', userName.trim() || undefined, 'auto')
      await completeEntry(created.circle_id)
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e))
    } finally {
      setLoading(false)
    }
  }, [circleName, userName, deviceLabel])

  const handleJoinCircle = useCallback(async () => {
    setError('')
    setLoading(true)
    try {
      await saveIdentityIfNeeded()
      const entered = await enterCircle(inviteUri.trim(), userName.trim() || undefined)
      await completeEntry(entered.circle_id)
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e))
    } finally {
      setLoading(false)
    }
  }, [inviteUri, userName, deviceLabel])

  const handleLinkDevice = useCallback(async () => {
    setError('')
    setLoading(true)
    try {
      const result = await linkDevice(linkHandle.trim(), linkMnemonic.trim())
      setUserName(result.user_handle)
      setLinkSuccess(true)
      setLinkExpanded(false)
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e))
    } finally {
      setLoading(false)
    }
  }, [linkHandle, linkMnemonic])

  const handleMnemonicConfirmed = useCallback(async () => {
    // The Circle is created here, not before the phrase was shown, so a failure
    // leaves the user on this screen with the words still in front of them
    // rather than past the only chance to read them.
    setError('')
    setLoading(true)
    try {
      if (pendingCircleId) {
        await completeEntry(pendingCircleId)
        return
      }
      const created = await initCircle(
        circleName.trim() || 'DEFAULT',
        userName.trim() || undefined,
        'auto',
      )
      setPendingCircleId(created.circle_id ?? null)
      await completeEntry(created.circle_id)
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : String(e))
    } finally {
      setLoading(false)
    }
  }, [pendingCircleId, circleName, userName])

  // ── Shared input style ────────────────────────────────────────────────────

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

  // ── Render panels ─────────────────────────────────────────────────────────

  function renderSetup() {
    return (
      <>
        {/* Header */}
        <div style={{ borderBottom: '2px solid #000', padding: '8px 12px', display: 'flex', alignItems: 'center', gap: 10 }}>
          <img src={BRAND_LOGO_SRC} alt="" style={{ width: 28, height: 28, display: 'block', flexShrink: 0, imageRendering: 'pixelated' }} />
          <div style={{ fontFamily: 'var(--font-title)', fontWeight: 900, fontSize: 16, letterSpacing: '0.15em' }}>
            ENOXIAN
          </div>
          <LanguageSwitch className="ml-auto" />
        </div>

        <div style={{ padding: '10px 12px 0' }}>
          <div style={{ fontFamily: 'var(--font-mono)', fontSize: 10, color: '#555', fontWeight: 700, letterSpacing: '0.12em', marginBottom: 12 }}>
            {t('LOCAL-FIRST COLLABORATION')}
          </div>

          {/* ── Identity section ──────────────────────────────────────────── */}
          {!isEditingIdentity && userName ? (
            /* Compact identity line when already configured */
            <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', marginBottom: 14, borderBottom: '1px dashed #ccc', paddingBottom: 10 }}>
              <div style={{ fontFamily: 'var(--font-mono)', fontSize: 11, fontWeight: 800, letterSpacing: '0.06em' }}>
                {userName}
                <span style={{ fontWeight: 400, color: '#555', marginLeft: 6 }}>&middot; {deviceLabel}</span>
              </div>
              <button style={btnGhost} onClick={() => setIsEditingIdentity(true)}>{t('EDIT')}</button>
            </div>
          ) : (
            /* Input fields for first run or when editing */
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
                />
              </div>
              {isEditingIdentity && userName && (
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

          {linkSuccess && (
            <div style={{ fontFamily: 'var(--font-mono)', fontSize: 10, color: '#555', marginBottom: 8, fontWeight: 700 }}>
              {t('DEVICE LINKED · IDENTITY LOADED')}
            </div>
          )}

          {/* Primary actions */}
          <div style={{ display: 'grid', gap: 6, marginBottom: 8 }}>
            <button style={btnPrimary} onClick={handleInitClick} disabled={loading}>
              {t('CREATE NEW CIRCLE')}
            </button>
            <button style={btnSecondary} onClick={handleEnterClick} disabled={loading}>
              {t('ENTER THE CIRCLE')}
            </button>
          </div>
        </div>

        {/* Link another device — only shown when no cryptographic user key yet */}
        {!hasUserKey && (
          <div style={{ borderTop: '1px solid #ddd', padding: '8px 12px' }}>
            <button style={btnGhost} onClick={() => setLinkExpanded(v => !v)}>
              {linkExpanded ? '↑' : '↓'} {t('LINK THIS DEVICE TO AN EXISTING USER')}
            </button>

            {linkExpanded && (
              <div style={{ marginTop: 8 }}>
                <div style={dividerStyle} />
                <div style={{ fontFamily: 'var(--font-mono)', fontSize: 10, color: '#555', lineHeight: 1.5, marginBottom: 8 }}>
                  {t('PAIR: run')} <code style={{ color: '#000', fontWeight: 700 }}>enox link</code> {t('on your other device, then run its 4-word code here.')}
                </div>
                <div style={{ borderBottom: '1px dashed #ccc', margin: '8px 0' }} />
                <div style={{ fontFamily: 'var(--font-mono)', fontSize: 10, color: '#555', fontWeight: 700, marginBottom: 6, letterSpacing: '0.06em' }}>
                  {t('OR RECOVER WITH 24-WORD PHRASE')}
                </div>
                <div style={rowStyle}>
                  <span style={labelStyle}>{t('USER NAME')}</span>
                  <input style={inputStyle} type="text" value={linkHandle} onChange={e => setLinkHandle(e.target.value)} />
                </div>
                <div style={{ ...rowStyle, alignItems: 'flex-start' }}>
                  <span style={{ ...labelStyle, paddingTop: 6 }}>{t('MNEMONIC')}</span>
                  <textarea
                    style={{ ...inputStyle, minHeight: 60, resize: 'vertical', fontFamily: 'var(--font-mono)', fontSize: 10 } as React.CSSProperties}
                    value={linkMnemonic}
                    onChange={e => setLinkMnemonic(e.target.value)}
                    placeholder={t('24 WORDS')}
                  />
                </div>
                <button style={{ ...btnSecondary, marginTop: 4 }} onClick={handleLinkDevice} disabled={loading}>
                  {loading ? '...' : t('LINK DEVICE')}
                </button>
              </div>
            )}
          </div>
        )}
      </>
    )
  }

  function renderEnterForm() {
    return (
      <>
        <div style={{ borderBottom: '2px solid #000', padding: '8px 12px' }}>
          <div style={{ fontFamily: 'var(--font-title)', fontWeight: 900, fontSize: 14, letterSpacing: '0.1em' }}>{t('ENTER THE CIRCLE')}</div>
        </div>
        <div style={{ padding: '12px 12px 10px' }}>
          <div style={dividerStyle} />
          <div style={{ ...rowStyle, alignItems: 'flex-start', marginBottom: 12 }}>
            <span style={{ ...labelStyle, paddingTop: 6 }}>{t('INVITE LINK')}</span>
            <textarea
              style={{
                ...inputStyle,
                minHeight: 64,
                resize: 'vertical',
                fontFamily: 'var(--font-mono)',
                fontSize: 10,
                textTransform: 'none',
              } as React.CSSProperties}
              value={inviteUri}
              onChange={e => setInviteUri(e.target.value)}
              placeholder={t('PASTE URI')}
              autoFocus
            />
          </div>

          {error && (
            <div style={{ fontFamily: 'var(--font-mono)', fontSize: 10, color: '#000', background: '#fff', border: '1px solid #000', padding: '4px 8px', marginBottom: 8, fontWeight: 700 }}>
              {error}
            </div>
          )}

          <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 6 }}>
            <button style={btnPrimary} onClick={handleJoinCircle} disabled={loading}>
              {loading ? '...' : t('JOIN')}
            </button>
            <button style={btnSecondary} onClick={handleBack} disabled={loading}>{t('BACK')}</button>
          </div>
        </div>
      </>
    )
  }

  function renderMnemonicBackup() {
    return (
      <>
        <div style={{ borderBottom: '2px solid #000', padding: '8px 12px' }}>
          <div style={{ fontFamily: 'var(--font-title)', fontWeight: 900, fontSize: 14, letterSpacing: '0.1em' }}>{t('SAVE YOUR RECOVERY PHRASE')}</div>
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
          <button style={btnPrimary} onClick={handleMnemonicConfirmed} disabled={loading}>
            {loading ? t('CREATING…') : t('I HAVE SAVED IT')}
          </button>
        </div>
      </>
    )
  }

  // ── JSX ───────────────────────────────────────────────────────────────────

  // The ritual scene is drawn for white paper (the canvas multiplies onto it),
  // so the landing stays light whatever theme the app shell uses.
  return (
    <div data-theme="light" style={{ display: 'contents', colorScheme: 'light' }}>
      {/* Dithered obelisk canvas — full screen, behind everything */}
      {/* Solid background to hide the app shell while it loads underneath */}
      <div id="landing-solid-bg" style={{ position: 'fixed', inset: 0, zIndex: 4999, background: '#fff', transition: 'opacity 800ms ease' }} />
      <div style={{ position: 'fixed', inset: 0, zIndex: 5000, pointerEvents: 'none' }}>
        <div ref={mountRef} className="ritual-canvas" style={{ mixBlendMode: 'multiply', width: '100%', height: '100%' }} />
      </div>

      {/* UI overlay — hidden once eruption begins */}
      <div className="scroll-region"
        style={{
          position: 'fixed',
          top: '50%',
          left: 'max(10%, calc(50vw - 400px))', // Ensures it stays left but doesn't get pushed off on tiny screens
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
          {uiState === 'init-form' && (
            <CreateCircleForm
              name={circleName}
              onNameChange={setCircleName}
              onCreate={handleCreateCircle}
              onBack={handleBack}
              error={error}
              loading={loading}
            />
          )}
          {uiState === 'enter-form' && renderEnterForm()}
          {uiState === 'mnemonic-backup' && renderMnemonicBackup()}
          {uiState === 'onboard' && <OnboardingSetup circleId={entry?.circleId} onDone={() => void finishEntry()} />}
        </div>
        {uiState === 'setup' && <ProjectLinks className="landing-project-links" />}
      </div>
    </div>
  )
}
