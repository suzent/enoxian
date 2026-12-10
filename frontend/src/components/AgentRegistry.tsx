import { useState } from 'react'
import type { AgentPlugin } from '../types'
import { ConfirmDialog } from './ui/Dialog'
import { availableRegistryPlugins, pluginSource } from '../lib/agentPlugins'
import AgentIcon from './AgentIcon'
import { useT, tx, t as translate } from '../i18n'

interface Props {
  plugins: AgentPlugin[]
  busy: boolean
  installing: string | null
  /** Handles already configured on this device, including custom agents. */
  takenHandles?: string[]
  onInstall: (plugin: AgentPlugin, options: { handle?: string; allow_unverified?: boolean }) => void
  onRefresh: () => void
}

const HANDLE = /^[A-Za-z0-9._-]+$/

/** What stops this device from running a plugin, if anything. */
function missingRuntime(p: AgentPlugin): string | null {
  if (p.requires_node && !p.node_runtime_installed) return translate('Needs Node.js 22+ with npm')
  if (p.requires_uv && !p.uv_installed) return translate('Needs uv')
  return null
}

/**
 * Agents from the public ACP Registry that this device does not have yet.
 *
 * Adding one is an explicit install of third-party code, so it goes through a
 * confirmation that says what will be downloaded, from where, and under which
 * licence — and lets the user pick the @handle it answers to.
 */
export default function AgentRegistry({ plugins, busy, installing, takenHandles = [], onInstall, onRefresh }: Props) {
  const t = useT()
  const [query, setQuery] = useState('')
  const [pending, setPending] = useState<AgentPlugin | null>(null)
  const [handle, setHandle] = useState('')
  const all = availableRegistryPlugins(plugins)
  const shown = availableRegistryPlugins(plugins, query)
  const taken = new Set([
    ...plugins.filter(p => p.origin !== 'registry' || p.configured).map(p => p.agent),
    ...takenHandles,
  ])

  const open = (p: AgentPlugin) => { setPending(p); setHandle(p.agent) }
  const handleError = !pending ? null
    : !HANDLE.test(handle.trim().replace(/^@/, '')) ? t('Use letters, digits, ".", "_" or "-".')
      : taken.has(handle.trim().replace(/^@/, '')) ? t('@{handle} is already in use on this device.', { handle: handle.trim().replace(/^@/, '') })
        : null

  return (
    <details className="agent-registry font-mono border-t border-obsidian/30 pt-2">
      <summary className="cursor-pointer text-[10px] font-bold select-none">
        {t('ACP REGISTRY')} <span className="text-slate font-normal">· {t('{n} more agents', { n: all.length })}</span>
      </summary>
      <div className="mt-3 flex flex-col gap-2">
        <div className="flex items-center gap-2">
          <input value={query} onChange={e => setQuery(e.target.value)}
            aria-label={t('Search the ACP Registry')} placeholder={t('search agents')}
            className="flex-1 border border-obsidian px-2 py-1 text-[11px] focus:outline-none focus:bg-obsidian/5" />
          <button type="button" className="agent-btn" disabled={busy} onClick={onRefresh}
            title={t('Fetch the current registry index')}>{t('REFRESH')}</button>
        </div>
        <p className="text-[9px] text-slate">
          {tx('Published by third parties through the {link}. Each is pinned to the version you add; nothing downloads when it is mentioned.', { link: <a href="https://github.com/agentclientprotocol/registry" target="_blank" rel="noreferrer" className="underline">ACP Registry</a> })}
        </p>
        {all.length === 0 && (
          <div className="text-[9px] text-slate">{t('The registry has not been fetched yet. Refresh to try again.')}</div>
        )}
        {all.length > 0 && shown.length === 0 && (
          <div className="text-[9px] text-slate">{t('No registry agent matches “{query}”.', { query })}</div>
        )}
        <div className="divide-y divide-obsidian/20">
          {shown.map(p => {
            const runtime = missingRuntime(p)
            const isInstalling = installing === p.id
            return (
              <div key={p.id} className="agent-card agent-registry__item">
                <div className="agent-card__name">
                  {p.registry?.icon && <AgentIcon name={p.agent} id={p.id} size={14} className="agent-registry__icon" />}
                  {p.registry?.name ?? p.id}
                  <span>@{p.agent} · v{p.version}</span>
                </div>
                <div className="agent-card__status" title={p.about}>
                  {p.about}
                  <span className="agent-registry__meta">
                    {pluginSource(p)}{p.registry?.license ? ` · ${p.registry.license}` : ''}
                  </span>
                </div>
                <div className="agent-card__actions">
                  <button type="button" className="agent-btn" disabled={busy || !!installing || !!runtime}
                    title={runtime ?? t('Add @{agent}', { agent: p.agent })} aria-label={t('Add {name}', { name: p.registry?.name ?? p.id })}
                    onClick={() => open(p)}>{isInstalling ? t('ADDING…') : t('ADD')}</button>
                </div>
                {runtime && <p className="agent-card__note">{runtime}{p.requires_uv
                  ? <> — {tx('install it from {link}.', { link: <a href="https://docs.astral.sh/uv/" target="_blank" rel="noreferrer">docs.astral.sh/uv</a> })}</>
                  : <> — {tx('install it from {link}.', { link: <a href="https://nodejs.org/en/download" target="_blank" rel="noreferrer">nodejs.org</a> })}</>}</p>}
                {isInstalling && (
                  <div className="agent-card__progress h-1 overflow-hidden bg-obsidian/10" role="progressbar" aria-label={t('Installing {name}', { name: p.registry?.name ?? p.id })}>
                    <div className="h-full w-2/3 bg-obsidian animate-pulse" />
                  </div>
                )}
              </div>
            )
          })}
        </div>
      </div>

      {pending && (
        <ConfirmDialog title={t('Add {name}?', { name: pending.registry?.name ?? pending.id })}
          confirmLabel={pending.verified === false ? t('Add unverified') : t('Add agent')}
          onClose={() => setPending(null)}
          onConfirm={() => {
            if (handleError) return
            const chosen = handle.trim().replace(/^@/, '')
            onInstall(pending, {
              ...(chosen !== pending.agent ? { handle: chosen } : {}),
              ...(pending.verified === false ? { allow_unverified: true } : {}),
            })
            setPending(null)
          }}>
          <p>{t('This downloads third-party code from the ACP Registry and runs it when the agent is mentioned.')}</p>
          <dl className="agent-registry__facts">
            <dt>{t('Version')}</dt><dd>v{pending.version}</dd>
            <dt>{t('Source')}</dt><dd>{pluginSource(pending)}</dd>
            {pending.registry?.license && <><dt>{t('License')}</dt><dd>{pending.registry.license}</dd></>}
            {(pending.registry?.repository || pending.registry?.website) && <>
              <dt>{t('Project')}</dt>
              <dd><a href={pending.registry.repository || pending.registry.website} target="_blank" rel="noreferrer">
                {pending.registry.repository || pending.registry.website}</a></dd>
            </>}
          </dl>
          {pending.verified === false && (
            <p role="alert"><strong>{t('Its publisher gives no checksum for this release')}</strong>{t(', so Enoxian cannot verify the download.')}</p>
          )}
          <label className="agent-registry__handle">
            {t('Mention it as')}
            <input value={handle} onChange={e => setHandle(e.target.value)} aria-label={t('Handle')}
              aria-invalid={!!handleError} />
          </label>
          {handleError && <p role="alert" className="agent-registry__error">{handleError}</p>}
        </ConfirmDialog>
      )}
    </details>
  )
}
