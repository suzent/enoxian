import { useState, useEffect, useCallback, useRef, type ReactNode } from 'react'
import { Bot, RadioTower, Laptop, Users, SlidersHorizontal } from 'lucide-react'
import type { AgentConfigView, AgentPlugin, ConnectivitySettings, DiscoveredAgent } from '../types'
import type { IdentityInfo } from '../api'
import { getAgentConfigFor, getAgentPlugins, discoverAgents, installAgentPlugin, uninstallAgentPlugin, refreshAgentRegistry, setEngagement, addAgent, removeAgent, getConnectivitySettings, setForceRelay, getIdentity, setIdentity } from '../api'
import { useApp } from '../context/AppContext'
import SegmentedTabs, { type SegmentedTabOption } from './ui/SegmentedTabs'
import EngagementSettings, { type Patch } from './EngagementSettings'
import DeviceIdentity from './DeviceIdentity'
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

type SettingsTab = 'device' | 'agents' | 'behaviour' | 'connectivity' | 'membership'

const SETTINGS_TABS: readonly SegmentedTabOption<SettingsTab>[] = [
  { value: 'device', content: <><Laptop size={14} aria-hidden="true" />Device</> },
  { value: 'agents', content: <><Bot size={14} aria-hidden="true" />Agents</> },
  { value: 'behaviour', content: <><SlidersHorizontal size={14} aria-hidden="true" />Behaviour</> },
  { value: 'membership', content: <><Users size={14} aria-hidden="true" />Membership</> },
  { value: 'connectivity', content: <><RadioTower size={14} aria-hidden="true" />Connectivity</> },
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
  const { circles } = useApp()
  const activeCircleId = circleId ?? null
  const scope = circleId ? 'circle' : 'global'
  const [activeTab, setActiveTab] = useState<SettingsTab>(focusAgent ? 'agents' : 'behaviour')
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
      if (activeTab === 'connectivity' && activeCircleId) {
        const next = await getConnectivitySettings(activeCircleId)
        if (request === requestId.current) setConnectivity(next)
      } else if (activeTab === 'device') {
        const next = await getIdentity()
        if (request === requestId.current) setIdentityState(next)
      } else if (activeTab === 'agents' || activeTab === 'behaviour') {
        const next = await getAgentConfigFor(activeCircleId)
        if (request !== requestId.current) return
        setCfg(next)
        if (activeTab === 'agents') {
          const [adapters, discovered] = await Promise.all([getAgentPlugins(), discoverAgents()])
          if (request !== requestId.current) return
          setPlugins(adapters.plugins)
          setKnown(discovered.agents)
        }
      }
    } catch (e) {
      if (request === requestId.current) setError(e instanceof Error ? e.message : 'Unable to load settings')
    }
  }, [activeCircleId, activeTab])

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
      setError(e instanceof Error ? e.message : 'Unable to save settings')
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
    {!globalOpen && <Dialog onClose={() => navigate(onClose)} className="device-settings-panel"
      title={scope === 'global' ? 'Global settings' : 'Circle settings'} >
        <div className="settings-layout">
          <aside className="settings-sidebar">
            <div className="settings-context">
              <span>{scope === 'global' ? 'GLOBAL SETTINGS' : 'CIRCLE SETTINGS'}</span>
              <strong>{scope === 'global' ? 'This device' : activeCircle?.circle_name ?? 'Circle'}</strong>
            </div>
          <SegmentedTabs
            className="settings-tabs"
            ariaLabel="Settings sections"
            orientation="vertical"
            value={activeTab}
            onChange={tab => navigate(() => { setIdentityDirty(false); setWardenDirty(false); setShowAdd(false); setName(''); setCommand(''); setActiveTab(tab) })}
            options={SETTINGS_TABS.filter(tab => scope === 'global' ? tab.value !== 'connectivity' && tab.value !== 'membership' : tab.value === 'behaviour' || tab.value === 'connectivity' || (tab.value === 'membership' && !!membership))}
          />
          <ProjectLinks className="settings-sidebar__links" />
          </aside>
          <div className="ritual-panel__body settings-panel-body flex flex-col gap-4">
          <header className="settings-section-heading">
            <div className="settings-section-heading__row">
              <div>
                <span className="settings-section-heading__scope">{scope === 'global' ? 'THIS DEVICE · GLOBAL' : `THIS DEVICE IN ${activeCircle?.circle_name ?? 'CIRCLE'}`}</span>
                <h2>{{ device: 'Device identity', agents: 'Your agents', behaviour: 'Agent behaviour', membership: 'Circle membership', connectivity: 'Connectivity' }[activeTab]}</h2>
                <p>{{ device: 'How you and this machine appear to others.', agents: 'Agents on this machine, available in every Circle.', behaviour: scope === 'global' ? 'Set how agents respond across all Circles.' : 'Tailor how agents respond in this Circle.', membership: 'Pause participation or leave this Circle on this device.', connectivity: 'How this device connects to this Circle.' }[activeTab]}</p>
              </div>
              {activeTab === 'behaviour' && scope === 'global' && (
                <button type="button" className="enox-btn settings-recommended-btn" disabled={busy} onClick={() => setRecommending(true)}>
                  RECOMMENDED SETTINGS…
                </button>
              )}
            </div>
          </header>
          {activeTab === 'membership' && membership}
          {error && (
            <div className="file-error" role="alert">
              <div>{error}</div>
              <button type="button" className="enox-btn mt-2 text-[9px] px-2 py-1 min-h-0" onClick={refresh}>
                TRY AGAIN
              </button>
            </div>
          )}
          {activeTab === 'device' && !identity && !error && (
            <div className="text-slate font-mono text-[11px]">Loading…</div>
          )}

          {activeTab === 'device' && identity && (
            <DeviceIdentity
              identity={identity}
              addressedAs={cfg?.circle?.addressed_as}
              circleName={activeCircle?.circle_name}
              configPath={cfg?.config_path}
              busy={busy}
              onDirtyChange={setIdentityDirty}
              onSave={async patch => { if (await run(() => setIdentity(patch))) setIdentityDirty(false) }}
            />
          )}

          {(activeTab === 'agents' || activeTab === 'behaviour') && !cfg && !error && <div className="text-slate font-mono text-[11px]">Loading…</div>}

          {activeTab === 'behaviour' && cfg && (
            <>
                <section className="settings-scope">
                {scope === 'circle' && <p className="settings-scope__note">
                  Only affects this device; never shared with the Circle. Unset options use your global defaults.
                </p>}
                {scope === 'global' && <div className="settings-option-group settings-concurrency">
                  <div>
                    <div className="engagement-row__label">Agents running at once on this device</div>
                    <span className="block text-slate text-[12px]">Extra runs wait; applies on restart.</span>
                  </div>
                  <Select aria-label="Agents running at once on this device" disabled={busy} value={String(cfg.max_concurrent_runs ?? 4)}
                    onChange={value => void run(() => setEngagement({ max_concurrent_runs: Number(value) }))}
                    options={[1, 2, 4, 8, 16, 32].map(n => ({ value: String(n), label: n === 1 ? '1 (serial)' : String(n) }))} />
                </div>}
                {scope === 'circle' && !activeCircleId ? null : (
                  <EngagementSettings
                    agentNames={cfg.agents.map(a => a.name)}
                    global={cfg.global_settings}
                    circle={cfg.circle}
                    scope={scope}
                    busy={busy || wardenBusy}
                    onChange={applyEngagement}
                    onConfigureGlobal={() => navigate(() => setGlobalOpen(true))}
                    wardenSettings={scope === 'global' ? <WardenSettings onDirtyChange={setWardenDirty} onBusyChange={setWardenBusy} /> : undefined}
                  />
                )}
              </section>
              {scope === 'circle' && activeCircleId && (
                <AgentCards circleId={activeCircleId}
                  onOpenFile={onOpenFile && (path => { onOpenFile(path); onClose() })} />
              )}

            </>
          )}

          {activeTab === 'agents' && auth.error && <p role="alert" className="text-[11px] font-mono">{auth.error}</p>}
          {activeTab === 'agents' && cfg && (
            <>
              {listedPlugins.length > 0 && (
                <section>
                  <div className="flex items-baseline justify-between border-b border-obsidian pb-1 mb-1">
                    <span className="font-mono text-[11px] font-bold">AGENT ADAPTERS</span>
                    {/* Only npm adapters are pinned; a native plugin is whatever
                        CLI the user installed, so do not claim otherwise. */}
                    <span className="font-mono text-[8px] text-slate">
                      {listedPlugins.every(p => p.kind === 'npm') ? 'LOCAL · PINNED' : 'LOCAL'}
                    </span>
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
                        ? plugin.legacy_configured ? 'Migrate' : 'Repair' : null
                      const status = runtimeMissing
                        ? `${plugin.runtime_program || 'Product'} CLI missing`
                        : nodeMissing
                          ? plugin.node_runtime_version
                            ? `Node.js ${plugin.node_runtime_version} is too old · requires 22+ with npm`
                            : 'Node.js 22+ with npm required'
                        : uvMissing
                          ? 'uv required'
                        : ready
                        ? 'Ready'
                        : plugin.legacy_configured
                          ? 'Runtime download · migrate'
                          : enabled
                            ? 'Needs repair'
                            : plugin.state === 'ready' || native ? 'Off'
                              : fromRegistry ? 'Off · downloads the pinned release when turned on'
                              : 'Off · downloads a pinned adapter when turned on'
                      return (
                      <div key={plugin.id} className={`agent-card${focusAgent?.toLowerCase() === plugin.agent.toLowerCase() ? ' agent-card--focus' : ''}`} data-agent={plugin.agent.toLowerCase()}>
                        <div className="agent-card__name">
                          <AgentIcon name={plugin.agent} id={plugin.registry?.icon ? plugin.id : undefined} size={13} />
                          @{plugin.agent}
                          <span title={plugin.runtime_program ? (native
                            ? `Runs your installed ${plugin.runtime_program} CLI, which speaks ACP itself. Nothing is downloaded.`
                            : `Runs your installed ${plugin.runtime_program} CLI through a pinned adapter. Its login and settings stay yours.`) : undefined}>
                            {plugin.version ? `v${plugin.version}` : 'native ACP'}</span>
                          {fromRegistry && <span className="agent-card__badge" title={plugin.registry
                            ? `${plugin.registry.name} from the ACP Registry${plugin.registry.license ? ` · ${plugin.registry.license}` : ''}`
                            : 'From the ACP Registry'}>REGISTRY</span>}
                        </div>
                        {/* A ready agent's status line is its sign-in state. */}
                        {ready ? (
                          <AgentAuthentication agent={plugin.agent} state={auth.states[plugin.agent]}
                            pending={auth.pending[plugin.agent]} onAction={auth.act} onAutoCheck={auth.autoCheck} />
                        ) : (
                          <>
                            <div className="agent-card__status">{installing ? 'Preparing…' : status}</div>
                            {fix && (
                              <div className="agent-card__actions">
                                <button type="button" className="agent-btn" disabled={busy}
                                  onClick={() => installPlugin(plugin)}>{fix.toUpperCase()}</button>
                              </div>
                            )}
                          </>
                        )}
                        {plugin.update_version && enabled && !installing && (
                          <div className="agent-card__actions">
                            <button type="button" className="agent-btn" disabled={busy}
                              title={`Install v${plugin.update_version} from the ACP Registry`}
                              onClick={() => plugin.update_verified === false
                                ? setUnverifiedUpdate(plugin)
                                : installPlugin(plugin, { upgrade: true })}>
                              UPDATE v{plugin.update_version}</button>
                          </div>
                        )}
                        <button type="button" role="switch" aria-checked={enabled || installing}
                          aria-label={`Enable @${plugin.agent}`}
                          title={prerequisitesMissing && !enabled ? 'Install the missing prerequisite first'
                            : native ? `Uses your installed ${plugin.runtime_program || 'CLI'}; nothing is downloaded`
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
                                Install <code>{plugin.runtime_program}</code>
                                {plugin.install_url ? <> from <a href={plugin.install_url} target="_blank" rel="noreferrer">{new URL(plugin.install_url).host}</a></> : ''}
                                . This updates when you come back.
                              </>
                            ) : (
                              <>
                                Install the official {plugin.runtime_program || 'product'} CLI and authenticate it
                                {plugin.runtime_login_command ? <> with <code>{plugin.runtime_login_command}</code></> : ''}.
                              </>
                            )}
                          </p>
                        )}
                        {nodeMissing && (
                          <p className="agent-card__note">
                            Install Node.js 22+ with npm from{' '}
                            <a href="https://nodejs.org/en/download" target="_blank" rel="noreferrer">nodejs.org</a>, then restart Enoxian.
                          </p>
                        )}
                        {uvMissing && (
                          <p className="agent-card__note">
                            Install uv from{' '}
                            <a href="https://docs.astral.sh/uv/" target="_blank" rel="noreferrer">docs.astral.sh/uv</a>, then come back.
                          </p>
                        )}
                        {installing && (
                          <div className="agent-card__progress h-1 overflow-hidden bg-obsidian/10" role="progressbar" aria-label={`Installing @${plugin.agent}`}>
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
                <summary className="cursor-pointer text-[10px] font-bold select-none">ADVANCED</summary>
                <div className="mt-3 flex flex-col gap-3">
                  <div className="flex items-center justify-between">
                    <span className="text-[9px] font-bold text-slate">CUSTOM AGENTS</span>
                    <button
                      onClick={() => setShowAdd(v => !v)}
                      className="text-[10px] font-bold px-1 border border-obsidian hover:bg-obsidian hover:text-alabaster"
                      title={showAdd ? 'Cancel' : 'Add a custom agent'}
                    >{showAdd ? '×' : '+'}</button>
                  </div>

                  {showAdd && (
                    <div className="border border-dashed border-obsidian/50 p-2 flex flex-col gap-2 text-[11px]">
                      <input
                        autoFocus value={name} onChange={e => setName(e.target.value)}
                        aria-label="Agent name" placeholder="agent name"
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
                        aria-label="Executable and arguments" placeholder="executable and arguments"
                        className="border border-obsidian px-2 py-1 text-[11px] focus:outline-none focus:bg-obsidian/5"
                      />
                      <button onClick={submitAdd} disabled={busy} className="enox-btn self-start text-[9px] px-2 py-1 min-h-0 disabled:opacity-50">ADD</button>
                    </div>
                  )}

                  {customAgents.map(agent => {
                    const about = known.find(k => k.name === agent.name)?.about
                    // The backend already probes command[0]; a configured agent
                    // whose program is gone would fail at launch, so say so here
                    // rather than at mention time.
                    const health = agent.status === 'ready'
                      ? agent.backend_status === 'offline'
                        ? { label: 'OFFLINE', ready: false, detail: 'Backend is not running on this device — start it to connect', title: 'Local backend service is not answering its health check' }
                        : { label: 'INSTALLED', ready: true, detail: about, title: 'command[0] resolves on this machine' }
                      : agent.status === 'runtime_download'
                        ? { label: 'DOWNLOADS', ready: false, detail: 'Runs a package manager on first use · migrate to a pinned adapter', title: 'This agent cannot start until its command resolves' }
                        : { label: 'MISSING', ready: false, detail: `${agent.command[0] || 'Command'} not found on PATH`, title: 'This agent cannot start until its command resolves' }
                    return (
                    <div key={agent.name} data-agent={agent.name.toLowerCase()} className={`flex items-start justify-between gap-2 border-b border-obsidian/20 pb-2 text-[10px]${focusAgent?.toLowerCase() === agent.name.toLowerCase() ? ' agent-card--focus' : ''}`}>
                      <div className="min-w-0">
                        <div className="font-bold">@{agent.name} <span className="text-[8px] text-slate">{agent.driver.toUpperCase()}</span></div>
                        {health.detail && (
                          <div className={`text-[9px] mt-0.5 ${health.ready ? 'text-obsidian' : 'text-slate'}`}>{health.detail}</div>
                        )}
                        <div className="text-[8px] text-slate truncate" title={agent.command.join(' ')}>{agent.command.join(' ')}</div>
                        {health.ready && agent.driver === 'acp' && <AgentAuthentication agent={agent.name} state={auth.states[agent.name]}
                          pending={auth.pending[agent.name]} onAction={auth.act} onAutoCheck={auth.autoCheck} />}
                      </div>
                      <div className="flex items-center gap-2 shrink-0">
                        <span
                          className={`text-[8px] font-bold px-1.5 py-0.5 ${health.ready ? 'bg-obsidian text-alabaster' : 'border border-obsidian/40 text-slate'}`}
                          title={health.title}
                        >{health.label}</span>
                        <button onClick={() => run(() => removeAgent(agent.name))} disabled={busy} className="settings-secondary-action" aria-label={`Disable @${agent.name}`}>Disable</button>
                      </div>
                    </div>
                    )
                  })}
                  {customAgents.length === 0 && !showAdd && (
                    <div className="text-[9px] text-slate">No custom agents.</div>
                  )}

                  <div>
                    <div className="text-[9px] font-bold text-slate mb-1">CONFIG FILE</div>
                    <code className="block text-[9px] border border-obsidian/40 px-2 py-1 bg-white break-all normal-case">
                      {cfg.config_path || '~/.enoxian/agents.toml'}
                    </code>
                  </div>
                </div>
              </details>
            </>
          )}

          {activeTab === 'connectivity' && !activeCircleId && (
            <div className="settings-empty">Open a Circle to view its connection settings.</div>
          )}

          {activeTab === 'connectivity' && activeCircleId && !connectivity && !error && (
            <div className="text-slate font-mono text-[11px]">Loading…</div>
          )}

          {activeTab === 'connectivity' && activeCircleId && connectivity && (
            <div className="settings-connectivity">
              <div className="settings-connectivity__circle">
                <span>CURRENT CIRCLE</span>
                <strong>{activeCircle?.circle_name ?? activeCircleId ?? 'NONE'}</strong>
              </div>
              {/* Routing is per Circle and stored on this device, the same
                  shape as the per-Circle engagement overrides. Saying so keeps
                  the two consistent — and stops "force relay" reading like
                  something the whole Circle is switched to. */}
              <div className="settings-scope__note">
                Only for <strong>{activeCircle?.circle_name ?? 'this Circle'}</strong> on this device; never shared with the Circle.
              </div>

              {/* Members connect directly where the network allows and through
                  one of these relays otherwise; each device homes on the
                  nearest. */}
              <div className="settings-connectivity__availability" aria-label="Relays">
                {connectivity.relays.length === 0 && (
                  <span><i aria-hidden="true" /> NO RELAYS</span>
                )}
                {connectivity.relays.map(url => (
                  <span key={url} className="is-ready" title={url}>
                    <i aria-hidden="true" /> {relayHost(url)}
                  </span>
                ))}
              </div>

              <section className="settings-connectivity__mode">
                <div>
                  <div className="settings-connectivity__title">
                    FORCE RELAY
                    <span>DIAGNOSTIC</span>
                  </div>
                  <div className="settings-connectivity__status">
                    {busy ? 'RESTARTING CIRCLE…' : connectivity.force_relay ? 'RELAY ONLY' : 'AUTOMATIC ROUTING'}
                  </div>
                </div>
                <button
                  type="button"
                  role="switch"
                  aria-checked={connectivity.force_relay}
                  aria-label="Force relay"
                  disabled={busy || !activeCircleId}
                  className={`settings-switch${connectivity.force_relay ? ' is-on' : ''}`}
                  onClick={toggleForceRelay}
                >
                  <span aria-hidden="true" />
                </button>
              </section>
            </div>
          )}
          </div>
        </div>
      {activeTab !== 'membership' && <div className="settings-save-status" role="status">{busy || wardenBusy ? 'Saving changes…' : wardenDirty ? 'Unsaved Warden changes · Use Save in the edited section.' : saved && !error ? 'Changes saved' : {
        device: '',
        agents: '',
        behaviour: 'Changes save automatically, except where a section has its own Save.',
        connectivity: 'Routing changes restart this Circle on this device.',
      }[activeTab]}</div>}
    </Dialog>}
    {globalOpen && <DeviceSettings onClose={() => { setGlobalOpen(false); void refresh() }} />}
    {recommending && <RecommendedSetup onClose={applied => {
      setRecommending(false)
      if (applied) { setSaved(true); void refresh() }
    }} />}
    {unverifiedUpdate && <ConfirmDialog title={`Update @${unverifiedUpdate.agent} to v${unverifiedUpdate.update_version}?`}
      confirmLabel="Update unverified"
      onClose={() => setUnverifiedUpdate(null)}
      onConfirm={() => {
        const plugin = unverifiedUpdate
        setUnverifiedUpdate(null)
        void installPlugin(plugin, { upgrade: true, allow_unverified: true })
      }}>
      <p role="alert"><strong>Its publisher gives no checksum for this release</strong>, so Enoxian cannot verify the download.</p>
    </ConfirmDialog>}
    {discard &&<ConfirmDialog title="Discard unsaved changes?" confirmLabel="Discard changes"
      onClose={() => setDiscard(null)} onConfirm={() => { const action = discard; setDiscard(null); setIdentityDirty(false); action() }}>
      Your unsaved entries will be lost. Saved settings are kept.
    </ConfirmDialog>}
    </>
  )
}
