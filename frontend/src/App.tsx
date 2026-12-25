import { useState, useCallback, useEffect, useRef, lazy, Suspense } from 'react'
import type { CSSProperties, PointerEvent as ReactPointerEvent } from 'react'
import { AppProvider } from './context/AppContext'
import { ChannelProvider, useChannels } from './context/ChannelContext'
import ConstellationHome from './components/ConstellationHome'
import { DmProvider, useDm } from './context/DmContext'
import DirectMessagePanel from './components/DirectMessagePanel'
import ChatPanel from './components/ChatPanel'
import type { FileViewMode } from './components/FileQuickView'
import RightPanel, { type RightPanelTab } from './components/RightPanel'
import CircleSidebar from './components/CircleSidebar'
import SidebarToggles from './components/SidebarToggles'
import LandingPage from './components/LandingPage'
import RecommendedSetup from './components/RecommendedSetup'
import RitualTransition, { type RitualMode } from './components/RitualTransition'
import DeviceSettings from './components/DeviceSettings'
import { OPEN_AGENT_SETTINGS } from './lib/openAgentSettings'
import { consumeLaunchRevealSession, markLaunchRevealShown } from './lib/launchReveal'
import { celestialDigest } from './components/identity/celestialAvatar'
import { useApp } from './context/AppContext'
import { getIdentity, leaveCircle } from './api'
import { useT } from './i18n'
import { Trash2 } from 'lucide-react'
import './styles/globals.css'
import './styles/settings.css'

const CelestialRevealOverlay = lazy(() => import('./components/CelestialRevealOverlay'))
// CodeMirror and its language grammars are half of the app's JavaScript; load
// them when a file is first opened, not on every start.
const EditorPanel = lazy(() => import('./components/EditorPanel'))

type MobileDrawer = 'circles' | 'info' | null

const LAYOUT_PREFERENCES_KEY = 'enoxian.layout.v4'

interface LayoutPreferences {
  leftPanelOpen: boolean
  leftPanelWidth: number
  rightPanelOpen: boolean
  rightPanelTab: RightPanelTab
  rightPanelWidth: number
}

const DEFAULT_LAYOUT_PREFERENCES: LayoutPreferences = {
  leftPanelOpen: true,
  leftPanelWidth: 220,
  rightPanelOpen: false,
  rightPanelTab: 'members',
  rightPanelWidth: 300,
}

function loadLayoutPreferences(): LayoutPreferences {
  try {
    const saved = JSON.parse(localStorage.getItem(LAYOUT_PREFERENCES_KEY) ?? '{}')
    const tabs: RightPanelTab[] = ['devices', 'members', 'activity', 'tasks', 'workspace']
    const savedTab = saved.rightPanelTab === 'files' || saved.rightPanelTab === 'changes'
      ? 'workspace'
      : saved.rightPanelTab
    return {
      leftPanelOpen: saved.leftPanelOpen !== false,
      leftPanelWidth: Math.min(360, Math.max(220, Number(saved.leftPanelWidth) || 220)),
      rightPanelOpen: saved.rightPanelOpen === true,
      rightPanelTab: tabs.includes(savedTab) ? savedTab : 'members',
      rightPanelWidth: Math.min(560, Math.max(280, Number(saved.rightPanelWidth) || 300)),
    }
  } catch {
    return DEFAULT_LAYOUT_PREFERENCES
  }
}

function Layout() {
  const { activeCircleId, circles, circlesLoaded, circlesError, status, reloadCircles } = useApp()
  const t = useT()
  const { home } = useChannels()

  const [activityContainer, setActivityContainer] = useState<HTMLDivElement | null>(null)
  const [selectedFile, setSelectedFile] = useState<string | null>(null)
  // A private conversation shows in place of the room. The room's panel stays
  // mounted underneath so its stream and drafts carry on.
  const { open: openDm } = useDm()
  const showingDm = !!openDm && !selectedFile
  const [selectedDeviceKey, setSelectedDeviceKey] = useState<string | null>(null)
  const [fileMode, setFileMode] = useState<FileViewMode>('source')
  const [ritual, setRitual] = useState<{ mode: RitualMode; label?: string; circleId: string } | null>(null)
  // One agent's settings, opened from a "⚠ sign-in" badge anywhere.
  const [agentSettings, setAgentSettings] = useState<string | null>(null)
  useEffect(() => {
    const open = (event: Event) => setAgentSettings((event as CustomEvent<string>).detail)
    window.addEventListener(OPEN_AGENT_SETTINGS, open)
    return () => window.removeEventListener(OPEN_AGENT_SETTINGS, open)
  }, [])
  const [showLanding, setShowLanding] = useState(false)
  const [launchSplash, setLaunchSplash] = useState<{ digest: Uint8Array; name?: string | null } | null>(null)
  const launchSplashChecked = useRef(false)
  const [recommendedAsked, setRecommendedAsked] = useState(false)
  const closeRecommended = useCallback(() => setRecommendedAsked(true), [])
  const [revealing, setRevealing] = useState(false)
  const [layoutPreferences, setLayoutPreferences] = useState(loadLayoutPreferences)
  const [mobileDrawer, setMobileDrawer] = useState<MobileDrawer>(null)
  const [compactLayout, setCompactLayout] = useState(() => window.matchMedia('(max-width: 960px)').matches)
  const [confirmRemovedLeave, setConfirmRemovedLeave] = useState(false)
  const [removedLeaveBusy, setRemovedLeaveBusy] = useState(false)
  const [removedLeaveError, setRemovedLeaveError] = useState<string | null>(null)

  const handleEntered = useCallback((circleId?: string, label?: string) => {
    markLaunchRevealShown()
    launchSplashChecked.current = true
    setShowLanding(false)
    setRevealing(true)
    if (circleId && label) setRitual({ mode: 'enter', circleId, label })
  }, [])

  useEffect(() => {
    if (!circlesLoaded) return
    if (circles.length === 0) {
      setShowLanding(true)
    } else if (!revealing) {
      setShowLanding(false)
    }
  }, [circlesLoaded, circles.length])

  // Returning users get a brief, zero-three.js HD celestial identity reveal
  // once per fresh app session (skippable on click/key, toggleable in Settings).
  useEffect(() => {
    if (!circlesLoaded || circles.length === 0 || showLanding || revealing || launchSplashChecked.current) return
    launchSplashChecked.current = true
    if (window.matchMedia?.('(prefers-reduced-motion: reduce)').matches || document.hidden) return
    if (!consumeLaunchRevealSession()) return
    let cancelled = false
    getIdentity()
      .then(async info => {
        const key = info.user_pubkey_hex?.trim().toLowerCase()
        if (cancelled || !key || !globalThis.crypto?.subtle) return
        const digest = await celestialDigest(key)
        if (!cancelled) {
          setLaunchSplash({ digest, name: info.roster?.profile_name || info.user_handle })
        }
      })
      .catch(() => {})
    return () => { cancelled = true }
  }, [circlesLoaded, circles.length, showLanding, revealing])

  const activeCircle = circles.find(c => c.circle_id === activeCircleId)
  const isVoid = activeCircle?.disabled ?? false

  useEffect(() => {
    setSelectedFile(null)
    setConfirmRemovedLeave(false)
    setRemovedLeaveBusy(false)
    setRemovedLeaveError(null)
    if (!activeCircle?.personal) {
      setLayoutPreferences(current => current.rightPanelTab === 'devices' ? { ...current, rightPanelTab: 'members' } : current)
    }
  }, [activeCircleId, activeCircle?.personal])

  useEffect(() => {
    if (selectedFile) setMobileDrawer(null)
  }, [selectedFile])

  useEffect(() => {
    const timer = window.setTimeout(() => {
      try { localStorage.setItem(LAYOUT_PREFERENCES_KEY, JSON.stringify(layoutPreferences)) } catch {}
    }, 200)
    return () => window.clearTimeout(timer)
  }, [layoutPreferences])

  useEffect(() => {
    const query = window.matchMedia('(max-width: 960px)')
    const update = () => setCompactLayout(query.matches)
    update()
    query.addEventListener('change', update)
    return () => query.removeEventListener('change', update)
  }, [])

  useEffect(() => {
    if (!mobileDrawer) return
    const closeOnEscape = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !event.defaultPrevented) setMobileDrawer(null)
    }
    window.addEventListener('keydown', closeOnEscape)
    return () => window.removeEventListener('keydown', closeOnEscape)
  }, [mobileDrawer])

  const onFileSelect = useCallback((path: string | null, mode: FileViewMode = 'source') => {
    setFileMode(mode)
    setSelectedFile(path)
  }, [])

  const toggle = (drawer: MobileDrawer) =>
    setMobileDrawer(d => d === drawer ? null : drawer)

  const openCircleDetails = (tab: RightPanelTab) => {
    setLayoutPreferences(current => ({ ...current, rightPanelOpen: current.rightPanelTab !== tab || !current.rightPanelOpen, rightPanelTab: tab }))
    if (compactLayout) setMobileDrawer(current => current === 'info' && layoutPreferences.rightPanelTab === tab ? null : 'info')
  }

  const selectConstellationDevice = useCallback((deviceKey: string) => {
    setSelectedDeviceKey(deviceKey)
    setLayoutPreferences(current => ({ ...current, rightPanelOpen: true, rightPanelTab: 'devices' }))
    if (compactLayout) setMobileDrawer('info')
  }, [compactLayout])

  const toggleInfo = () => {
    if (window.matchMedia('(max-width: 960px)').matches) {
      toggle('info')
      return
    }
    setMobileDrawer(null)
    setLayoutPreferences(current => ({
      ...current,
      rightPanelOpen: !current.rightPanelOpen,
    }))
  }

  const toggleCircles = () => {
    if (window.matchMedia('(max-width: 960px)').matches) {
      toggle('circles')
      return
    }
    setMobileDrawer(null)
    setLayoutPreferences(current => ({
      ...current,
      leftPanelOpen: !current.leftPanelOpen,
    }))
  }

  const shellRef = useRef<HTMLDivElement>(null)
  const resizeCleanup = useRef<(() => void) | null>(null)
  useEffect(() => () => resizeCleanup.current?.(), [])

  const panelWidthLimit = (side: 'left' | 'right') => {
    const left = side === 'left'
    const otherOpen = left ? layoutPreferences.rightPanelOpen : layoutPreferences.leftPanelOpen
    const other = otherOpen ? shellRef.current?.querySelector(left ? '.app-right-panel' : '.app-circles-sidebar') : null
    const available = window.innerWidth - (other?.getBoundingClientRect().width ?? 0) - 360
    return left ? Math.max(220, Math.min(360, available, window.innerWidth - 640))
      : Math.max(280, Math.min(560, available))
  }
  const commitPanelWidth = (side: 'left' | 'right', width: number) => {
    const key = side === 'left' ? 'leftPanelWidth' : 'rightPanelWidth'
    setLayoutPreferences(current => current[key] === width ? current : { ...current, [key]: width })
  }
  const resizeLeftPanel = (width: number) => commitPanelWidth('left', Math.min(panelWidthLimit('left'), Math.max(220, width)))
  const resizeRightPanel = (width: number) => commitPanelWidth('right', Math.min(panelWidthLimit('right'), Math.max(280, width)))

  const startPanelResize = (event: ReactPointerEvent<HTMLDivElement>, side: 'left' | 'right') => {
    if (!event.isPrimary || event.button !== 0) return
    event.preventDefault()
    resizeCleanup.current?.()
    const handle = event.currentTarget
    const shell = shellRef.current
    const panel = shell?.querySelector(side === 'left' ? '.app-circles-sidebar' : '.app-right-panel')
    if (!shell || !panel) return
    const widthProperty = `--${side}-panel-width`
    const savedWidth = side === 'left' ? layoutPreferences.leftPanelWidth : layoutPreferences.rightPanelWidth
    const startWidth = panel.getBoundingClientRect().width
    const minimum = side === 'left' ? 220 : 280
    const maximum = panelWidthLimit(side)
    const direction = side === 'left' ? 1 : -1
    const startX = event.clientX
    const pointerId = event.pointerId
    handle.setPointerCapture(pointerId)
    document.body.classList.add('is-resizing-sidebar')
    handle.classList.add('is-dragging')
    const widthAt = (x: number) => Math.min(maximum, Math.max(minimum, startWidth + (x - startX) * direction))
    let frame = 0
    let previewWidth = startWidth
    const move = (next: PointerEvent) => {
      if (next.pointerId !== pointerId) return
      previewWidth = widthAt(next.clientX)
      if (!frame) frame = requestAnimationFrame(() => {
        frame = 0
        shell.style.setProperty(widthProperty, `${previewWidth}px`)
        handle.setAttribute('aria-valuenow', String(previewWidth))
      })
    }
    const finish = (end: PointerEvent) => {
      if (end.pointerId !== pointerId) return
      cleanup()
      if (end.type === 'pointerup') commitPanelWidth(side, widthAt(end.clientX))
    }
    const cleanup = () => {
      cancelAnimationFrame(frame)
      shell.style.setProperty(widthProperty, `${savedWidth}px`)
      handle.setAttribute('aria-valuenow', String(savedWidth))
      handle.classList.remove('is-dragging')
      document.body.classList.remove('is-resizing-sidebar')
      handle.removeEventListener('pointermove', move)
      handle.removeEventListener('pointerup', finish)
      handle.removeEventListener('pointercancel', finish)
      handle.removeEventListener('lostpointercapture', finish)
      window.removeEventListener('blur', cleanup)
      window.removeEventListener('resize', cleanup)
      if (handle.hasPointerCapture(pointerId)) handle.releasePointerCapture(pointerId)
      resizeCleanup.current = null
    }
    resizeCleanup.current = cleanup
    handle.addEventListener('pointermove', move)
    handle.addEventListener('pointerup', finish)
    handle.addEventListener('pointercancel', finish)
    handle.addEventListener('lostpointercapture', finish)
    window.addEventListener('blur', cleanup)
    window.addEventListener('resize', cleanup)
  }

  const handleRemovedLeave = async () => {
    if (!activeCircleId || removedLeaveBusy) return
    if (!confirmRemovedLeave) {
      setConfirmRemovedLeave(true)
      setRemovedLeaveError(null)
      return
    }
    setRemovedLeaveBusy(true)
    setRemovedLeaveError(null)
    try {
      await leaveCircle(activeCircleId)
      await reloadCircles()
    } catch (error) {
      setRemovedLeaveError(error instanceof Error ? error.message : t('Unable to remove Circle'))
      setRemovedLeaveBusy(false)
    }
  }

  return (
    <>
      <RitualTransition ritual={ritual} onComplete={() => setRitual(null)} />

      {circlesLoaded && circlesError && circles.length === 0 && (
        <main className="fixed inset-0 z-20 grid place-items-center bg-alabaster p-6">
          <div className="sys-window max-w-md p-6 text-center font-mono">
            <strong className="block text-sm">{t('ENOXIAN IS NOT RESPONDING')}</strong>
            <p className="my-3 text-[11px] text-slate">{circlesError}</p>
            <button type="button" className="enox-btn px-3 py-2 text-[10px]" onClick={reloadCircles}>
              {t('TRY AGAIN')}
            </button>
          </div>
        </main>
      )}

      {launchSplash && (
        <Suspense fallback={null}>
          <CelestialRevealOverlay
            digest={launchSplash.digest}
            name={launchSplash.name}
            mode="splash"
            onDone={() => setLaunchSplash(null)}
          />
        </Suspense>
      )}

      {showLanding && !circlesError && <LandingPage onEntered={handleEntered} />}

      {circles.length > 0 && !showLanding && !revealing && !ritual && !launchSplash && !recommendedAsked && (
        <RecommendedSetup auto circleId={activeCircleId} onClose={closeRecommended} />
      )}

      {revealing && (
        <div className="app-reveal-overlay" onAnimationEnd={() => setRevealing(false)} />
      )}

      {circles.length > 0 && (
        <div
          ref={shellRef}
          className={`app-shell relative z-10 grid drawer-${mobileDrawer ?? 'none'}${layoutPreferences.leftPanelOpen ? ' left-panel-open' : ''}${layoutPreferences.rightPanelOpen ? ' right-panel-open' : ''}${isVoid ? ' app-shell--void' : ''}`}
          style={{
            '--left-panel-width': `${layoutPreferences.leftPanelWidth}px`,
            '--right-panel-width': `${layoutPreferences.rightPanelWidth}px`,
          } as CSSProperties}
        >
          <SidebarToggles
            circlesOpen={compactLayout ? mobileDrawer === 'circles' : layoutPreferences.leftPanelOpen}
            infoOpen={compactLayout ? mobileDrawer === 'info' : layoutPreferences.rightPanelOpen}
            onToggleCircles={toggleCircles}
            onToggleInfo={toggleInfo}
          />

          {status?.removed && (
            <div className="circle-removed-notice" role="alert">
              <strong>{t('ACCESS REVOKED')}</strong>
              <span>{t('This device was removed from {circle}.', { circle: activeCircle?.circle_name ?? t('this Circle') })}</span>
              <small>{t('Circle sync and member actions are disabled. Existing local files remain on this device.')}</small>
              {confirmRemovedLeave ? (
                <div className="circle-removed-notice__confirm">
                  <small>{t('This removes the Circle configuration from this device. Workspace files are untouched.')}</small>
                  <div>
                    <button
                      type="button"
                      onClick={() => setConfirmRemovedLeave(false)}
                      disabled={removedLeaveBusy}
                      className="circle-removed-notice__cancel"
                    >
                      {t('CANCEL')}
                    </button>
                    <button
                      type="button"
                      onClick={handleRemovedLeave}
                      disabled={removedLeaveBusy}
                      className="circle-removed-notice__remove"
                    >
                      <Trash2 size={14} aria-hidden="true" />
                      {removedLeaveBusy ? t('REMOVING...') : t('REMOVE')}
                    </button>
                  </div>
                </div>
              ) : (
                <button
                  type="button"
                  onClick={handleRemovedLeave}
                  className="circle-removed-notice__remove"
                >
                  <Trash2 size={14} aria-hidden="true" />
                  {t('REMOVE FROM THIS DEVICE')}
                </button>
              )}
              {removedLeaveError && <small className="circle-removed-notice__error">{removedLeaveError}</small>}
            </div>
          )}

          <CircleSidebar
            onRitual={(mode, label, circleId) => setRitual({ mode, label, circleId })}
          />

          <div
            className="left-panel-resizer"
            role="separator"
            aria-label={t('Resize circles sidebar')}
            aria-orientation="vertical"
            aria-valuemin={220}
            aria-valuemax={360}
            aria-valuenow={layoutPreferences.leftPanelWidth}
            tabIndex={0}
            onPointerDown={event => startPanelResize(event, 'left')}
            onKeyDown={event => {
              if (event.key === 'ArrowLeft') { event.preventDefault(); resizeLeftPanel(layoutPreferences.leftPanelWidth - 20) }
              if (event.key === 'ArrowRight') { event.preventDefault(); resizeLeftPanel(layoutPreferences.leftPanelWidth + 20) }
              if (event.key === 'Home') { event.preventDefault(); resizeLeftPanel(220) }
              if (event.key === 'End') { event.preventDefault(); resizeLeftPanel(360) }
            }}
          />

          <div className="desktop-chat">
            {!compactLayout && (
              <>
                <div className={`workspace-view workspace-view--chat${selectedFile || showingDm ? '' : ' is-active'}`} aria-hidden={!!selectedFile || showingDm}>
                  <ChatPanel activeDetail={(compactLayout ? mobileDrawer === 'info' : layoutPreferences.rightPanelOpen) ? layoutPreferences.rightPanelTab : null} onOpenCircleDetails={openCircleDetails} onActivityNavigate={() => { setSelectedFile(null); setMobileDrawer(null) }} activityContainer={activityContainer} variant="main" hideActiveCircleGlyph={!!ritual} home={home ? <ConstellationHome externalInspector selectedDeviceKey={layoutPreferences.rightPanelOpen && layoutPreferences.rightPanelTab === 'devices' ? selectedDeviceKey : null} onSelectDevice={selectConstellationDevice} /> : undefined} />
                </div>
                {selectedFile && (
                  <div key={selectedFile} className="workspace-view workspace-view--file is-active">
                    <Suspense fallback={null}><EditorPanel filePath={selectedFile} initialMode={fileMode} onBack={() => setSelectedFile(null)} /></Suspense>
                  </div>
                )}
                {showingDm && (
                  <div className="workspace-view workspace-view--dm is-active">
                    <DirectMessagePanel />
                  </div>
                )}
              </>
            )}
          </div>

          <div
            className="right-panel-resizer"
            role="separator"
            aria-label={t('Resize workspace sidebar')}
            aria-orientation="vertical"
            aria-valuemin={280}
            aria-valuemax={560}
            aria-valuenow={layoutPreferences.rightPanelWidth}
            tabIndex={0}
            onPointerDown={event => startPanelResize(event, 'right')}
            onKeyDown={event => {
              if (event.key === 'ArrowLeft') { event.preventDefault(); resizeRightPanel(layoutPreferences.rightPanelWidth + 20) }
              if (event.key === 'ArrowRight') { event.preventDefault(); resizeRightPanel(layoutPreferences.rightPanelWidth - 20) }
              if (event.key === 'Home') { event.preventDefault(); resizeRightPanel(280) }
              if (event.key === 'End') { event.preventDefault(); resizeRightPanel(560) }
            }}
          />

          <RightPanel
            activityRef={setActivityContainer}
            onFileSelect={onFileSelect}
            selectedFile={selectedFile}
            activeTab={layoutPreferences.rightPanelTab}
            onClose={toggleInfo}
            selectedDeviceKey={selectedDeviceKey}
            onSelectDevice={setSelectedDeviceKey}
          />

          <div className="mobile-main-area">
            <div className="mobile-main">
              {compactLayout && (
                <>
                  <div className={`workspace-view workspace-view--chat${selectedFile || showingDm ? '' : ' is-active'}`} aria-hidden={!!selectedFile || showingDm}>
                    <ChatPanel activeDetail={(compactLayout ? mobileDrawer === 'info' : layoutPreferences.rightPanelOpen) ? layoutPreferences.rightPanelTab : null} onOpenCircleDetails={openCircleDetails} onActivityNavigate={() => { setSelectedFile(null); setMobileDrawer(null) }} activityContainer={activityContainer} variant="main" hideActiveCircleGlyph={!!ritual} home={home ? <ConstellationHome externalInspector selectedDeviceKey={(mobileDrawer === 'info') && layoutPreferences.rightPanelTab === 'devices' ? selectedDeviceKey : null} onSelectDevice={selectConstellationDevice} /> : undefined} />
                  </div>
                  {selectedFile && (
                    <div key={selectedFile} className="workspace-view workspace-view--file is-active">
                      <Suspense fallback={null}><EditorPanel filePath={selectedFile} initialMode={fileMode} onBack={() => setSelectedFile(null)} /></Suspense>
                    </div>
                  )}
                  {showingDm && (
                    <div className="workspace-view workspace-view--dm is-active">
                      <DirectMessagePanel />
                    </div>
                  )}
                </>
              )}
            </div>
            <div className={`mobile-drawer mobile-drawer--left${mobileDrawer === 'circles' ? ' open' : ''}`}>
              <CircleSidebar
                onRitual={(mode, label, circleId) => { setRitual({ mode, label, circleId }); setMobileDrawer(null) }}
                onNavigate={() => setMobileDrawer(null)}
                  />
            </div>
          </div>
        </div>
      )}
      {agentSettings && <DeviceSettings key={agentSettings} focusAgent={agentSettings} onClose={() => setAgentSettings(null)} />}
    </>
  )
}

export default function App() {
  return (
    <AppProvider>
      <ChannelProvider>
        <DmProvider>
          <Layout />
        </DmProvider>
      </ChannelProvider>
    </AppProvider>
  )
}
