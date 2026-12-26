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
import HalftoneButton from './ui/HalftoneButton'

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

  /** The same card as every dialog: a title, a line of help, fields, and the actions flush along the foot. */
  function renderCard() {
    const link = uiState === 'link-form', words = uiState === 'mnemonic-backup'
    const named = !isEditingIdentity && !!userName
    const enter = (e: React.KeyboardEvent) => { if (e.key === 'Enter' && !loading) void handleCreateOrEnterIdentity() }
    const fail = error && <p className="onb__error" role="alert">{error}{words && <><br />{t('Your words are still above — save them, then try again.')}</>}</p>
    return (
      <div className={`onb__card sys-window${words ? ' onb__card--words' : ''}`}>
        <div className="onb__brand">
          <img src={BRAND_LOGO_SRC} alt="" width={20} height={20} /><b>enoxian</b>
          {uiState === 'setup' && <LanguageSwitch className="ml-auto" />}
        </div>
        <h1>{link ? t('LINK EXISTING IDENTITY') : words ? t('SAVE YOUR RECOVERY PHRASE') : t('CLAIM YOUR IDENTITY')}</h1>
        {link && <p>{t('PAIR: run')} <code>enox link</code> {t('on your other device, then run its 4-word code here.')}</p>}
        {words && <p>{t('WRITE THESE WORDS AND KEEP THEM SAFE.')} {t('YOU NEED THESE WORDS TO LINK OTHER DEVICES.')}</p>}
        {uiState === 'setup' && (named
          ? <div className="onb__who"><span><b>{userName}</b><small>{deviceLabel}</small></span><button type="button" onClick={() => setIsEditingIdentity(true)}>{t('EDIT')}</button></div>
          : <>
            <label>{t('USER NAME')}<input type="text" value={userName} autoFocus={!userName} onChange={e => setUserName(e.target.value)} onKeyDown={enter} /></label>
            <label>{t('DEVICE')}<input type="text" value={deviceLabel} onChange={e => setDeviceLabel(e.target.value)} onKeyDown={enter} /></label>
            {userName && hasUserKey && <button type="button" className="onb__save" onClick={async () => { await saveIdentityIfNeeded(); setIsEditingIdentity(false) }}>{t('SAVE')}</button>}
          </>)}
        {link && <>
          <h2>{t('OR RECOVER WITH 24-WORD PHRASE')}</h2>
          <label>{t('USER NAME')}<input type="text" value={linkHandle} autoFocus={!linkHandle} onChange={e => setLinkHandle(e.target.value)} /></label>
          <label>{t('MNEMONIC')}<textarea value={linkMnemonic} rows={3} autoFocus={!!linkHandle} placeholder={t('24 WORDS')} onChange={e => setLinkMnemonic(e.target.value)} /></label>
        </>}
        {words && (mnemonic ? <ol className="onb__words">{mnemonic.trim().split(/\s+/).map((word, i) => <li key={i}>{word}</li>)}</ol> : <p>{t('(GENERATING...)')}</p>)}
        {fail}
        <div className="onb__foot">
          {link && <button type="button" disabled={loading} onClick={handleBack}>{t('BACK')}</button>}
          {uiState === 'setup' && !hasUserKey && <button type="button" disabled={loading} onClick={() => {
            setError('')
            if (userName.trim() && !linkHandle) setLinkHandle(userName.trim())
            setUIState('link-form')
          }}>{t('LINK EXISTING IDENTITY')}</button>}
          <HalftoneButton className="is-primary" busy={loading} disabled={loading} onClick={() => void (link ? handleLinkDevice() : words ? handleMnemonicConfirmed() : handleCreateOrEnterIdentity())}>
            {loading ? (words ? t('ENTERING…') : '…') : link ? t('LINK DEVICE') : words ? t('I HAVE SAVED IT') : hasUserKey ? t('ENTER MY CONSTELLATION') : t('CREATE IDENTITY')}
          </HalftoneButton>
        </div>
      </div>
    )
  }

  // The ritual scene is drawn for white paper (the canvas multiplies onto it),
  // so the landing stays light whatever theme the app shell uses.
  return (
    <div data-theme="light" className={`onb${isLeaving ? ' is-leaving' : ''}`}>
      <div ref={mountRef} className="ritual-canvas onb__scene" />
      <div className="onb__side scroll-region">
        {renderCard()}
        {uiState === 'setup' && <ProjectLinks className="landing-project-links" />}
      </div>
    </div>
  )
}
