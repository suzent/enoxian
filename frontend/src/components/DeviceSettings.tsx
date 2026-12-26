import { lazy, Suspense, useState, useEffect, useCallback, useRef, type ReactNode } from 'react'
import { Bot, Palette, Users, SlidersHorizontal } from 'lucide-react'
import type { AgentConfigView, AgentPlugin, ConnectivitySettings, DiscoveredAgent } from '../types'
import type { IdentityInfo } from '../api'
import { getAgentConfigFor, getAgentPlugins, discoverAgents, installAgentPlugin, uninstallAgentPlugin, refreshAgentRegistry, setEngagement, addAgent, removeAgent, getConnectivitySettings, setForceRelay, getIdentity, setIdentity } from '../api'
import { useApp } from '../context/AppContext'
import SegmentedTabs, { type SegmentedTabOption } from './ui/SegmentedTabs'
import EngagementSettings, { type Patch } from './EngagementSettings'
import DeviceIdentity from './DeviceIdentity'
import IdentityNavItem from './IdentityNavItem'
import { MyDevicesList } from './MyDevices'
import Dialog, { ConfirmDialog } from './ui/Dialog'
import ProjectLinks from './ProjectLinks'
import Select from './ui/Select'
import AgentAuthentication, { useAgentAuthentication } from './AgentAuthentication'
import AgentCards from './AgentCards'
import WardenSettings from './WardenSettings'
import RecommendedSetup from './RecommendedSetup'
import AgentRegistry from './AgentRegistry'
import { isListedPlugin } from '../lib/agentPlugins'
import type { InstallPluginOptions } from '../api'
import AgentIcon from './AgentIcon'
import { useT, tx, t as translate } from '../i18n'
import AppearanceSettings from './AppearanceSettings'
import LanguageSettings from './LanguageSettings'
import LaunchRevealSettings from './LaunchRevealSettings'
import { celestialDigest } from './identity/celestialAvatar'

const CelestialRevealOverlay = lazy(() => import('./CelestialRevealOverlay'))

type SettingsTab = 'device' | 'agents' | 'behaviour' | 'appearance' | 'membership'

const settingsTabs = (): readonly SegmentedTabOption<SettingsTab>[] => [
  { value: 'agents', content: <><Bot size={14} aria-hidden="true" />{translate('Agents')}</> },
  { value: 'behaviour', content: <><SlidersHorizontal size={14} aria-hidden="true" />{translate('Behaviour')}</> },
  { value: 'appearance', content: <><Palette size={14} aria-hidden="true" />{translate('Appearance')}</> },
  { value: 'membership', content: <><Users size={14} aria-hidden="true" />{translate('Membership')}</> },
]

/** `relay.enoxian.com` for `https://relay.enoxian.com/`. */
function relayHost(url: string): string {
  try {
    return new URL(url).host.replace(/\.$/, '')
  } catch {
    return url
  }
}

interface Props {
  onClose: () => void
  circleId?: string
  membership?: ReactNode
  /** Open a shared-folder file in the editor, closing settings. */
  onOpenFile?: (path: string) => void
  /** Open on the Agents tab, scrolled to this agent's card and marked. */
  focusAgent?: string
}

/**
 * Device settings — view and edit this device's agent config
 * (~/.enoxian/agents.toml) over the loopback API. Edits this machine's own
 * config only; never synced. Switching to `push` (which lets a chat mention run
 * a local process) is gated behind a confirm; adding/removing agents is
 * ordinary launcher config. See docs/concepts/proposals.md.
 */
export default function DeviceSettings({ onClose, circleId, membership, onOpenFile, focusAgent }: Props) {
  const t = useT()
  const { circles } = useApp()
  const activeCircleId = circleId ?? null
  const scope = circleId ? 'circle' : 'global'
  const [activeTab, setActiveTab] = useState<SettingsTab>(focusAgent ? 'agents' : 'behaviour')
  const [previewReveal, setPreviewReveal] = useState<{ digest: Uint8Array; name?: string | null } | null>(null)
  const auth = useAgentAuthentication(activeTab === 'agents', activeCircleId)
  // Bring the agent asked about into view once its card has rendered.
  const focused = useRef(false)
  useEffect(() => {
    if (!focusAgent || focused.current || activeTab !== 'agents') return
    const card = document.querySelector(`[data-agent="${CSS.escape(focusAgent.toLowerCase())}"]`)
    if (!card) return
    focused.current = true
    card.scrollIntoView({ block: 'center' })
  })
  const [cfg, setCfg] = useState<AgentConfigView | null>(null)
  const [plugins, setPlugins] = useState<AgentPlugin[] | null>(null)
  const [known, setKnown] = useState<DiscoveredAgent[]>([])
  const [connectivity, setConnectivity] = useState<ConnectivitySettings | null>(null)
  const [identity, setIdentityState] = useState<IdentityInfo | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [installingPlugin, setInstallingPlugin] = useState<string | null>(null)
  const [unverifiedUpdate, setUnverifiedUpdate] = useState<AgentPlugin | null>(null)

  const [saved, setSaved] = useState(false)
  const [identityDirty, setIdentityDirty] = useState(false)
  const [wardenDirty, setWardenDirty] = useState(false)
  const [wardenBusy, setWardenBusy] = useState(false)
  const [discard, setDiscard] = useState<(() => void) | null>(null)
  const [globalOpen, setGlobalOpen] = useState(false)
  const [recommending, setRecommending] = useState(false)
  const requestId = useRef(0)
  const mutationBusy = useRef(false)

  // Add-agent form state.
  const [showAdd, setShowAdd] = useState(false)
  const [name, setName] = useState('')
  const [driver, setDriver] = useState<'acp' | 'argv'>('acp')
  const [command, setCommand] = useState('')

  const refresh = useCallback(async () => {
    const request = ++requestId.current
    setError(null)
    try {
      if (activeTab === 'device') {
        const next = await getIdentity()
        if (request === requestId.current) setIdentityState(next)
      } else if (activeTab === 'agents' || activeTab === 'behaviour') {
        const [next, routing] = await Promise.all([
          getAgentConfigFor(activeCircleId),
          // Routing is a diagnostic aside: its failure must not hide behaviour.
          activeTab === 'behaviour' && activeCircleId ? getConnectivitySettings(activeCircleId).catch(() => null) : Promise.resolve(null),
        ])
        if (request !== requestId.current) return
        setCfg(next)
        if (routing) setConnectivity(routing)
        if (activeTab === 'agents') {
          const [adapters, discovered] = await Promise.all([getAgentPlugins(), discoverAgents()])
          if (request !== requestId.current) return
          setPlugins(adapters.plugins)
          setKnown(discovered.agents)
        }
      }
    } catch (e) {
      if (request === requestId.current) setError(e instanceof Error ? e.message : t('Unable to load settings'))
    }
  }, [activeCircleId, activeTab])

  // The sidebar's identity row needs the identity whichever page is open.
  useEffect(() => {
    if (scope !== 'global') return
    let cancelled = false
    getIdentity().then(next => { if (!cancelled) setIdentityState(next) }).catch(() => {})
    return () => { cancelled = true }
  }, [scope])

  useEffect(() => {
    if (activeTab !== 'agents') return
    const onReturn = () => { if (document.visibilityState === 'visible') void refresh() }
    window.addEventListener('focus', onReturn)
    document.addEventListener('visibilitychange', onReturn)
    return () => { window.removeEventListener('focus', onReturn); document.removeEventListener('visibilitychange', onReturn) }
  }, [activeTab, refresh])
  useEffect(() => {
    void refresh()
    setSaved(false)
    return () => { requestId.current += 1 }
  }, [refresh])

  const run = async (fn: () => Promise<unknown>) => {
    if (mutationBusy.current) return false
    mutationBusy.current = true
    setBusy(true)
    setError(null)
    setSaved(false)
    try {
      await fn()
      await refresh()
      setSaved(true)
      return true
    } catch (e) {
      setError(e instanceof Error ? e.message : t('Unable to save settings'))
      return false
    } finally {
      mutationBusy.current = false
      setBusy(false)
    }
  }

  const navigate = (action: () => void) => {
    if (busy || wardenBusy) return
    if (wardenDirty || identityDirty || (showAdd && (name.trim() || command.trim()))) setDiscard(() => action)
    else action()
  }

  const toggleForceRelay = async () => {
    if (!activeCircleId || !connectivity || busy) return
    setBusy(true)
    setSaved(false)
    setError(null)
    try {
      const next = await setForceRelay(activeCircleId, !connectivity.force_relay)
      setConnectivity({ ...connectivity, ...next })
      setSaved(true)
    } catch (e: any) {
      setError(e.message)
      getConnectivitySettings(activeCircleId).then(setConnectivity).catch(() => {})
    } finally {
      setBusy(false)
    }
  }

  const installPlugin = async (plugin: AgentPlugin, options: InstallPluginOptions = {}) => {
    setInstallingPlugin(plugin.id)
    try {
      await run(() => installAgentPlugin(plugin.id, options))
    } finally {
      setInstallingPlugin(null)
    }
  }
  // A registry agent switched off is uninstalled: its files and pinned record
  // go too, so it returns to the registry list rather than lingering here.
  const disablePlugin = (plugin: AgentPlugin) => run(() => plugin.origin === 'registry'
    ? uninstallAgentPlugin(plugin.id)
    : removeAgent(plugin.agent))

  const submitAdd = () => {
    const parts = command.trim().split(/\s+/).filter(Boolean)
    if (!name.trim() || parts.length === 0) return
    run(() => addAgent(name.trim(), driver, parts)).then(success => {
      if (!success) return
      setName(''); setCommand(''); setDriver('acp'); setShowAdd(false)
    })
  }

  const applyEngagement = (patch: Patch) =>
    run(() => setEngagement({
      ...(scope === 'circle' && activeCircleId ? { circle_id: activeCircleId } : {}),
      ...patch,
    }))

  // Registry agents not on this device are browsed separately, and their
  // default handles must not hide a custom agent of the same name.
  const listedPlugins = (plugins || []).filter(isListedPlugin)
  const managedNames = new Set(listedPlugins.map(plugin => plugin.agent))
  const customAgents = cfg?.agents.filter(agent => !managedNames.has(agent.name)) || []
  const activeCircle = circles.find(circle => circle.circle_id === activeCircleId)

  return (
    <>
    {!globalOpen && <Dialog onClose={() => navigate(onClose)} className="device-settings-panel" mark="none"
      title={scope === 'global' ? t('Global settings') : t('Circle settings')} >
        <div className="settings-layout">
          <aside className="settings-sidebar">
            {scope === 'global' ? (
              <IdentityNavItem identity={identity} active={activeTab === 'device'}
                onSelect={() => navigate(() => { setWardenDirty(false); setShowAdd(false); setName(''); setCommand(''); setActiveTab('device') })} />
            ) : (
              <div className="settings-context">
                <span>{t('CIRCLE SETTINGS')}</span>
                <strong>{activeCircle?.circle_name ?? t('Circle')}</strong>
              </div>
            )}
          <SegmentedTabs
            className="settings-tabs"
            ariaLabel={t('Settings sections')}
            orientation="vertical"
            value={activeTab}
            onChange={tab => navigate(() => { setIdentityDirty(false); setWardenDirty(false); setShowAdd(false); setName(''); setCommand(''); setActiveTab(tab) })}
            options={settingsTabs().filter(tab => scope === 'global' ? tab.value !== 'membership' : tab.value === 'behaviour' || (tab.value === 'membership' && !!membership))}
          />
          <ProjectLinks className="settings-sidebar__links" />
          </aside>
          <div className="ritual-panel__body settings-panel-body flex flex-col gap-4">
          <header className="settings-section-heading">
            <div className="settings-section-heading__row">
              <div>
                <span className="settings-section-heading__scope">{scope === 'global' ? t('THIS DEVICE · GLOBAL') : t('THIS DEVICE IN {circle}', { circle: activeCircle?.circle_name ?? t('CIRCLE') })}</span>
                <h2>{{ device: t('Sovereign identity'), agents: t('Your agents'), behaviour: t('Agent behaviour'), appearance: t('Appearance'), membership: t('Circle membership') }[activeTab]}</h2>
                <p>{{ device: t('One identity you own, kept on your devices and shared by enoxian and Suzent.'), agents: t('Agents on this machine, available in every Circle.'), behaviour: scope === 'global' ? t('Set how agents respond across all Circles.') : t('Tailor how agents respond in this Circle.'), appearance: t('Pick a theme and colours. Changes apply right away.'), membership: t('Pause participation or leave this Circle on this device.') }[activeTab]}</p>
              </div>
              {activeTab === 'behaviour' && scope === 'global' && (
                <button type="button" className="enox-btn settings-recommended-btn" disabled={busy} onClick={() => setRecommending(true)}>
                  {t('RECOMMENDED SETTINGS…')}
                </button>
              )}
            </div>
          </header>
          {activeTab === 'membership' && membership}
          {activeTab === 'appearance' && <AppearanceSettings />}
          {error && (
            <div className="file-error" role="alert">
              <div>{error}</div>
              <button type="button" className="enox-btn mt-2 text-[9px] px-2 py-1 min-h-0" onClick={refresh}>
                {t('TRY AGAIN')}
              </button>
            </div>
          )}
          {activeTab === 'device' && !identity && !error && (
            <div className="text-slate font-mono text-[11px]">{t('Loading…')}</div>
          )}

          {activeTab === 'device' && identity && (
            <DeviceIdentity
              identity={identity}
              addressedAs={cfg?.circle?.addressed_as}
              circleName={activeCircle?.circle_name}
              busy={busy}
              onDirtyChange={setIdentityDirty}
              onSave={async patch => { if (await run(() => setIdentity(patch))) setIdentityDirty(false) }}
              devices={identity.has_user_key ? <MyDevicesList /> : null}
            />
          )}
          {activeTab === 'device' && scope === 'global' && (
            <>
              <LanguageSettings />
              <LaunchRevealSettings
                canPreview={!!identity?.user_pubkey_hex}
                onPreview={() => {
                  const key = identity?.user_pubkey_hex?.trim().toLowerCase()
                  if (!key || !globalThis.crypto?.subtle) return
                  void celestialDigest(key).then(digest => {
                    setPreviewReveal({ digest, name: identity?.roster?.profile_name || identity?.user_handle })
                  }).catch(() => {})
                }}
              />
            </>
          )}

          {(activeTab === 'agents' || activeTab === 'behaviour') && !cfg && !error && <div className="text-slate font-mono text-[11px]">{t('Loading…')}</div>}

          {activeTab === 'behaviour' && cfg && (
            <>
                <section className="settings-scope">
                {scope === 'circle' && <p className="settings-scope__note">
                  {t('Only affects this device; never shared with the Circle. Unset options use your global defaults.')}
                </p>}
                {scope === 'circle' && !activeCircleId ? null : (
                  <EngagementSettings
                    agentNames={cfg.agents.map(a => a.name)}
                    global={cfg.global_settings}
                    circle={cfg.circle}
                    scope={scope}
                    busy={busy || wardenBusy}
                    onChange={applyEngagement}
                    onConfigureGlobal={() => navigate(() => setGlobalOpen(true))}
                    advanced={scope === 'global' ? (
                      <div className="engagement-row">
                        <div className="engagement-row__label"><span>{t('Agents running at once on this device')}</span></div>
                        <div className="engagement-row__control">
                          <Select aria-label={t('Agents running at once on this device')} disabled={busy} value={String(cfg.max_concurrent_runs ?? 4)}
                            onChange={value => void run(() => setEngagement({ max_concurrent_runs: Number(value) }))}
                            options={[1, 2, 4, 8, 16, 32].map(n => ({ value: String(n), label: n === 1 ? t('1 (serial)') : String(n) }))} />
                        </div>
                        <div className="engagement-row__hint">{t('Extra runs wait; applies on restart.')}</div>
                      </div>
                    ) : undefined}
                    wardenSettings={scope === 'global' ? <WardenSettings onDirtyChange={setWardenDirty} onBusyChange={setWardenBusy} /> : undefined}
                  />
                )}
              </section>
              {scope === 'circle' && activeCircleId && (
                <AgentCards circleId={activeCircleId}
                  onOpenFile={onOpenFile && (path => { onOpenFile(path); onClose() })} />
              )}
              {scope === 'circle' && activeCircleId && connectivity && (
                <>
                {connectivity.post_quantum && connectivity.post_quantum.state !== 'no_group' && (
                  <section className="settings-option-group settings-pq" aria-label={t('Quantum-resistant encryption')}>
                    <div className="settings-connectivity__title">{t('Quantum-resistant encryption')}</div>
                    {connectivity.post_quantum.state === 'post_quantum' ? (
                      <div className="settings-pq__badge is-on">{t('QUANTUM-RESISTANT')}</div>
                    ) : (
                      <>
                        <div className="settings-pq__badge">{t('CLASSICAL')}</div>
                        <div className="engagement-row__hint">
                          {connectivity.post_quantum.waiting_for.length > 0
                            ? t('Switches over once every member runs an up-to-date Enoxian. Waiting for: {members}', { members: connectivity.post_quantum.waiting_for.join(', ') })
                            : t('Switches over automatically within a minute.')}
                        </div>
                      </>
                    )}
                  </section>
                )}
                <details className="settings-advanced settings-connectivity">
                  <summary>{t('Connection (diagnostic)')}</summary>
                  {/* Members connect directly where the network allows and
                      through one of these relays otherwise. Forcing the relay
                      is for testing; it applies to this Circle on this device. */}
                  <div className="settings-connectivity__availability" aria-label={t('Relays')}>
                    {connectivity.relays.length === 0 && (
                      <span><i aria-hidden="true" /> {t('NO RELAYS')}</span>
                    )}
                    {connectivity.relays.map(url => (
                      <span key={url} className="is-ready" title={url}>
                        <i aria-hidden="true" /> {relayHost(url)}
                      </span>
                    ))}
                  </div>
                  <section className="settings-connectivity__mode">
                    <div>
                      <div className="settings-connectivity__title">{t('Force relay')}</div>
                      <div className="settings-connectivity__status">
                        {busy ? t('RESTARTING CIRCLE…') : connectivity.force_relay ? t('RELAY ONLY') : t('AUTOMATIC ROUTING')}
                      </div>
                      <div className="engagement-row__hint">{t('For testing. Changing it restarts this Circle on this device.')}</div>
                    </div>
                    <button
                      type="button"
                      role="switch"
                      aria-checked={connectivity.force_relay}
                      aria-label={t('Force relay')}
                      disabled={busy || !activeCircleId}
                      className={`settings-switch${connectivity.force_relay ? ' is-on' : ''}`}
                      onClick={toggleForceRelay}
                    >
                      <span aria-hidden="true" />
                    </button>
                  </section>
                </details>
                </>
              )}

            </>
          )}

          {activeTab === 'agents' && auth.error && <p role="alert" className="text-[11px] font-mono">{auth.error}</p>}
          {activeTab === 'agents' && cfg && (
            <>
              {listedPlugins.length > 0 && (
                <section>
                  <div className="flex items-baseline justify-between border-b border-obsidian pb-1 mb-1">
                    <span className="font-mono text-[11px] font-bold">{t('AGENT ADAPTERS')}</span>
                  </div>
                  <div className="divide-y divide-obsidian/20">
                    {listedPlugins.map(plugin => {
                      const native = plugin.kind === 'native'
                      const fromRegistry = plugin.origin === 'registry'
                      const runtimeMissing = plugin.runtime_installed === false
                      // A native plugin never uses Node, so it must not be
                      // gated on a runtime it does not have.
                      const nodeMissing = plugin.requires_node && !plugin.node_runtime_installed
                      const uvMissing = !!plugin.requires_uv && !plugin.uv_installed
                      const prerequisitesMissing = runtimeMissing || nodeMissing || uvMissing
                      const ready = plugin.state === 'ready' && plugin.configured && !prerequisitesMissing
                      const installing = installingPlugin === plugin.id || plugin.state === 'installing'
                      // Nothing is downloaded for a native plugin: enabling it
                      // only writes the chat handle, so never say "install".
                      const enabled = !!(plugin.configured || plugin.legacy_configured)
                      // Enabled but not runnable for a reason turning it on
                      // again fixes: an old download to migrate, or a repair.
                      const fix = enabled && !ready && !prerequisitesMissing && !installing
                        ? plugin.legacy_configured ? t('Migrate') : t('Repair') : null
                      const status = runtimeMissing
                        ? t('{program} CLI missing', { program: plugin.runtime_program || 'Product' })
                        : nodeMissing
                          ? plugin.node_runtime_version
                            ? t('Node.js {version} is too old · requires 22+ with npm', { version: plugin.node_runtime_version })
                            : t('Node.js 22+ with npm required')
                        : uvMissing
                          ? t('uv required')
                        : ready
                        ? t('Ready')
                        : plugin.legacy_configured
                          ? t('Runtime download · migrate')
                          : enabled
                            ? t('Needs repair')
                            : plugin.state === 'ready' || native ? t('Off')
                              : fromRegistry ? t('Off · downloads the pinned release when turned on')
                              : t('Off · downloads a pinned adapter when turned on')
                      return (
                      <div key={plugin.id} className={`agent-card${focusAgent?.toLowerCase() === plugin.agent.toLowerCase() ? ' agent-card--focus' : ''}`} data-agent={plugin.agent.toLowerCase()}>
                        <div className="agent-card__name">
                          <AgentIcon name={plugin.agent} id={plugin.registry?.icon ? plugin.id : undefined} size={13} />
                          @{plugin.agent}
                          <span title={plugin.runtime_program ? (native
                            ? t('Runs your installed {program} CLI, which speaks ACP itself. Nothing is downloaded.', { program: plugin.runtime_program })
                            : t('Runs your installed {program} CLI through a pinned adapter. Its login and settings stay yours.', { program: plugin.runtime_program })) : undefined}>
                            {plugin.version ? `v${plugin.version}` : t('native ACP')}</span>
                        </div>
                        {/* A ready agent's status line is its sign-in state. */}
                        {ready ? (
                          <AgentAuthentication agent={plugin.agent} state={auth.states[plugin.agent]}
                            pending={auth.pending[plugin.agent]} onAction={auth.act} onAutoCheck={auth.autoCheck} />
                        ) : (
                          <>
                            <div className="agent-card__status">{installing ? t('Preparing…') : status}</div>
                            {fix && (
                              <div className="agent-card__actions">
                                <button type="button" className="agent-btn" disabled={busy}
                                  onClick={() => installPlugin(plugin)}>{fix === t('Migrate') ? t('MIGRATE') : t('REPAIR')}</button>
                              </div>
                            )}
                          </>
                        )}
                        {plugin.update_version && enabled && !installing && (
                          <div className="agent-card__actions">
                            <button type="button" className="agent-btn" disabled={busy}
                              title={t('Install v{version} from the ACP Registry', { version: plugin.update_version })}
                              onClick={() => plugin.update_verified === false
                                ? setUnverifiedUpdate(plugin)
                                : installPlugin(plugin, { upgrade: true })}>
                              {t('UPDATE v{version}', { version: plugin.update_version })}</button>
                          </div>
                        )}
                        <button type="button" role="switch" aria-checked={enabled || installing}
                          aria-label={t('Enable @{agent}', { agent: plugin.agent })}
                          title={prerequisitesMissing && !enabled ? t('Install the missing prerequisite first')
                            : native ? t('Uses your installed {program}; nothing is downloaded', { program: plugin.runtime_program || 'CLI' })
                            : `${plugin.package}@${plugin.version}`}
                          disabled={busy || installing || (prerequisitesMissing && !enabled)}
                          className={`settings-switch agent-card__extra${enabled || installing ? ' is-on' : ''}`}
                          onClick={() => enabled ? disablePlugin(plugin) : installPlugin(plugin)}>
                          <span aria-hidden="true" />
                        </button>
                        {runtimeMissing && (
                          <p className="agent-card__note">
                            {native ? (
                              <>
                                {plugin.install_url
                                  ? tx('Install {program} from {link}. This updates when you come back.', { program: <code>{plugin.runtime_program}</code>, link: <a href={plugin.install_url} target="_blank" rel="noreferrer">{new URL(plugin.install_url).host}</a> })
                                  : tx('Install {program}. This updates when you come back.', { program: <code>{plugin.runtime_program}</code> })}
                              </>
                            ) : (
                              <>
                                {plugin.runtime_login_command
                                  ? tx('Install the official {program} CLI and authenticate it with {command}.', { program: plugin.runtime_program || 'product', command: <code>{plugin.runtime_login_command}</code> })
                                  : t('Install the official {program} CLI and authenticate it.', { program: plugin.runtime_program || 'product' })}
                              </>
                            )}
                          </p>
                        )}
                        {nodeMissing && (
                          <p className="agent-card__note">
                            {tx('Install Node.js 22+ with npm from {link}, then restart Enoxian.', { link: <a href="https://nodejs.org/en/download" target="_blank" rel="noreferrer">nodejs.org</a> })}
                          </p>
                        )}
                        {uvMissing && (
                          <p className="agent-card__note">
                            {tx('Install uv from {link}, then come back.', { link: <a href="https://docs.astral.sh/uv/" target="_blank" rel="noreferrer">docs.astral.sh/uv</a> })}
                          </p>
                        )}
                        {installing && (
                          <div className="agent-card__progress h-1 overflow-hidden bg-obsidian/10" role="progressbar" aria-label={t('Installing @{agent}', { agent: plugin.agent })}>
                            <div className="h-full w-2/3 bg-obsidian animate-pulse" />
                          </div>
                        )}
                      </div>
                    )})}
                  </div>
                </section>
              )}

              {plugins && (
                <AgentRegistry plugins={plugins} busy={busy} installing={installingPlugin}
                  takenHandles={cfg.agents.map(agent => agent.name)}
                  onInstall={(plugin, options) => void installPlugin(plugin, options)}
                  onRefresh={() => void run(refreshAgentRegistry)} />
              )}

              <details className="font-mono border-t border-obsidian/30 pt-2">
                <summary className="cursor-pointer text-[10px] font-bold select-none">{t('ADVANCED')}</summary>
                <div className="mt-3 flex flex-col gap-3">
                  <div className="flex items-center justify-between">
                    <span className="text-[9px] font-bold text-slate">{t('CUSTOM AGENTS')}</span>
                    <button
                      onClick={() => setShowAdd(v => !v)}
                      className="text-[10px] font-bold px-1 border border-obsidian hover:bg-obsidian hover:text-alabaster"
                      title={showAdd ? t('Cancel') : t('Add a custom agent')}
                    >{showAdd ? '×' : '+'}</button>
                  </div>

                  {showAdd && (
                    <div className="border border-dashed border-obsidian/50 p-2 flex flex-col gap-2 text-[11px]">
                      <input
                        autoFocus value={name} onChange={e => setName(e.target.value)}
                        aria-label={t('Agent name')} placeholder={t('agent name')}
                        className="border border-obsidian px-2 py-1 text-[11px] focus:outline-none focus:bg-obsidian/5"
                      />
                      <div className="flex gap-2 items-center">
                        {(['acp', 'argv'] as const).map(d => (
                          <button key={d} onClick={() => setDriver(d)}
                            className={`text-[9px] font-bold px-2 py-0.5 border ${driver === d ? 'bg-obsidian text-alabaster border-obsidian' : 'border-obsidian/40 text-slate'}`}
                          >{d.toUpperCase()}</button>
                        ))}
                      </div>
                      <input
                        value={command} onChange={e => setCommand(e.target.value)}
                        onKeyDown={e => {
                          // Enter during an IME composition accepts a
                          // candidate; it must not submit the form.
                          const native = e.nativeEvent as KeyboardEvent
                          if (native.isComposing || native.keyCode === 229) return
                          if (e.key === 'Enter') submitAdd()
                        }}
                        aria-label={t('Executable and arguments')} placeholder={t('executable and arguments')}
                        className="border border-obsidian px-2 py-1 text-[11px] focus:outline-none focus:bg-obsidian/5"
                      />
                      <button onClick={submitAdd} disabled={busy} className="enox-btn self-start text-[9px] px-2 py-1 min-h-0 disabled:opacity-50">{t('ADD')}</button>
                    </div>
                  )}

                  {customAgents.map(agent => {
                    const about = known.find(k => k.name === agent.name)?.about
                    // The backend already probes command[0]; a configured agent
                    // whose program is gone would fail at launch, so say so here
                    // rather than at mention time.
                    const health = agent.status === 'ready'
                      ? agent.backend_status === 'offline'
                        ? { label: t('OFFLINE'), ready: false, detail: t('Backend is not running on this device — start it to connect'), title: t('Local backend service is not answering its health check') }
                        : { label: t('INSTALLED'), ready: true, detail: about, title: t('command[0] resolves on this machine') }
                      : agent.status === 'runtime_download'
                        ? { label: t('DOWNLOADS'), ready: false, detail: t('Runs a package manager on first use · migrate to a pinned adapter'), title: t('This agent cannot start until its command resolves') }
                        : { label: t('MISSING'), ready: false, detail: t('{command} not found on PATH', { command: agent.command[0] || 'Command' }), title: t('This agent cannot start until its command resolves') }
                    return (
                    <div key={agent.name} data-agent={agent.name.toLowerCase()} className={`flex items-start justify-between gap-2 border-b border-obsidian/20 pb-2 text-[10px]${focusAgent?.toLowerCase() === agent.name.toLowerCase() ? ' agent-card--focus' : ''}`}>
                      <div className="min-w-0">
                        <div className="font-bold">@{agent.name} <span className="text-[9px] text-slate">{agent.driver.toUpperCase()}</span></div>
                        {health.detail && (
                          <div className={`text-[9px] mt-0.5 ${health.ready ? 'text-obsidian' : 'text-slate'}`}>{health.detail}</div>
                        )}
                        <div className="text-[9px] text-slate truncate" title={agent.command.join(' ')}>{agent.command.join(' ')}</div>
                        {health.ready && agent.driver === 'acp' && <AgentAuthentication agent={agent.name} state={auth.states[agent.name]}
                          pending={auth.pending[agent.name]} onAction={auth.act} onAutoCheck={auth.autoCheck} />}
                      </div>
                      <div className="flex items-center gap-2 shrink-0">
                        <span
                          className={`text-[9px] font-bold px-1.5 py-0.5 ${health.ready ? 'bg-obsidian text-alabaster' : 'border border-obsidian/40 text-slate'}`}
                          title={health.title}
                        >{health.label}</span>
                        <button onClick={() => run(() => removeAgent(agent.name))} disabled={busy} className="settings-secondary-action" aria-label={t('Disable @{agent}', { agent: agent.name })}>{t('Disable')}</button>
                      </div>
                    </div>
                    )
                  })}
                  {customAgents.length === 0 && !showAdd && (
                    <div className="text-[9px] text-slate">{t('No custom agents.')}</div>
                  )}

                  <div>
                    <div className="text-[9px] font-bold text-slate mb-1">{t('CONFIG FILE')}</div>
                    <code className="block text-[9px] border border-obsidian/40 px-2 py-1 bg-[var(--surface-panel)] break-all normal-case">
                      {cfg.config_path || '~/.enoxian/agents.toml'}
                    </code>
                  </div>
                </div>
              </details>
            </>
          )}

          </div>
        </div>
      {activeTab !== 'membership' && activeTab !== 'appearance' && <div className="settings-save-status" role="status">{busy || wardenBusy ? t('Saving changes…') : wardenDirty ? t('Unsaved Warden changes · Use Save in the edited section.') : saved && !error ? t('Changes saved') : {
        device: '',
        agents: '',
        behaviour: t('Changes save automatically, except where a section has its own Save.'),
      }[activeTab]}</div>}
    </Dialog>}
    {globalOpen && <DeviceSettings onClose={() => { setGlobalOpen(false); void refresh() }} />}
    {recommending && <RecommendedSetup onClose={applied => {
      setRecommending(false)
      if (applied) { setSaved(true); void refresh() }
    }} />}
    {unverifiedUpdate && <ConfirmDialog title={t('Update @{agent} to v{version}?', { agent: unverifiedUpdate.agent, version: unverifiedUpdate.update_version ?? '' })}
      confirmLabel={t('Update unverified')}
      onClose={() => setUnverifiedUpdate(null)}
      onConfirm={() => {
        const plugin = unverifiedUpdate
        setUnverifiedUpdate(null)
        void installPlugin(plugin, { upgrade: true, allow_unverified: true })
      }}>
      <p role="alert"><strong>{t('Its publisher gives no checksum for this release')}</strong>{t(', so Enoxian cannot verify the download.')}</p>
    </ConfirmDialog>}
    {discard &&<ConfirmDialog title={t('Discard unsaved changes?')} confirmLabel={t('Discard changes')}
      onClose={() => setDiscard(null)} onConfirm={() => { const action = discard; setDiscard(null); setIdentityDirty(false); action() }}>
      {t('Your unsaved entries will be lost. Saved settings are kept.')}
    </ConfirmDialog>}
    {previewReveal && (
      <Suspense fallback={null}>
        <CelestialRevealOverlay
          digest={previewReveal.digest}
          name={previewReveal.name}
          mode="showcase"
          onDone={() => setPreviewReveal(null)}
        />
      </Suspense>
    )}
    </>
  )
}
