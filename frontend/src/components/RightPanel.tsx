import { ConfirmDialog, DialogBackdrop, DialogHead } from './ui/Dialog'
import HalftoneButton from './ui/HalftoneButton'
import ActionMenu, { type MenuAnchor } from './ui/ActionMenu'
import { importWorkspaceFiles } from '../lib/workspaceUpload'
import { X, Laptop, UserPlus, FilePlus, Search, ChevronRight, Settings2, MoreHorizontal, Upload, Copy, Pencil, Trash2, PanelLeftOpen, History, ChevronLeft } from 'lucide-react'
import CircleMembership from './CircleMembership'
import LeaveCircleDialog from './LeaveCircleDialog'
import DeviceSettings from './DeviceSettings'
import InviteLink from './InviteLink'
import { OwnDevicesInvite } from './MyDevices'
import { ConstellationDevicePanel } from './ConstellationHome'
import { useState, useEffect, useRef, useCallback, useMemo, type CSSProperties } from 'react'
import type { Presence, Task, Member, PendingEntry, Proposal, InviteConnectivity } from '../types'
import { getWho, getTasks, getFiles, createFile, renameFile, deleteFile, eventStream, inviteCircle, getMembers, getPending, approveMember, rejectMember, removeMember, enableCircle, disableCircle, leaveCircle, getProposals, getExecutions } from '../api'
import ProposalsTab from './ProposalsTab'
import TasksTab from './TasksTab'
import { useChannels } from '../context/ChannelContext'
import { FileQuickView, type FileViewMode } from './FileQuickView'
import { useApp } from '../context/AppContext'
import { shortenAgentId, peerLabel } from '../lib/displayName'
import { brokenAgents, healthKey, type BrokenAgent } from '../lib/agentHealth'
import AgentFixBadge from './AgentFixBadge'
import { OPEN_CIRCLE_SETTINGS_EVENT } from './ExecutionStatus'
import AgentIcon from './AgentIcon'
import MembersSummary from './MembersSummary'
import UserAvatar from './UserAvatar'
import { resolveUserIdentity, sortedOwnersFromMembers } from '../lib/userIdentity'
import { useT, msg, t as translate } from '../i18n'

interface Props {
  activityRef?: (element: HTMLDivElement | null) => void
  onFileSelect: (path: string | null, mode?: FileViewMode) => void
  selectedFile: string | null
  activeTab: RightPanelTab
  onClose: () => void
  selectedDeviceKey?: string | null
  onSelectDevice?: (deviceKey: string) => void
}

export type RightPanelTab = 'devices' | 'members' | 'activity' | 'tasks' | 'workspace'
type WorkspaceView = 'files' | 'history'

const PRESENCE_LABELS: Record<string, string> = { online: msg('online'), idle: msg('idle'), stale: msg('stale'), offline: msg('offline') }

function age(isoStr: string) {
  const secs = Math.floor((Date.now() - new Date(isoStr).getTime()) / 1000)
  if (secs < 60) return translate('just now')
  if (secs < 3600) return translate('{n}m ago', { n: Math.floor(secs / 60) })
  return translate('{n}h ago', { n: Math.floor(secs / 3600) })
}


export default function RightPanel({ activityRef, onFileSelect, selectedFile, activeTab, onClose, selectedDeviceKey, onSelectDevice }: Props) {
  const t = useT()
  const { activeCircleId, circles, reloadCircles, status } = useApp()
  const { channel: activeChannelId } = useChannels()
  const [membershipBusy, setMembershipBusy] = useState(false)
  const [membershipError, setMembershipError] = useState<string | null>(null)
  const [settingsCircleId, setSettingsCircleId] = useState<string | null>(null)
  const [presence, setPresence] = useState<Presence[]>([])
  const [tasks, setTasks] = useState<Task[]>([])
  const [files, setFiles] = useState<string[]>([])
  const [members, setMembers] = useState<Member[]>([])
  // Agents broken on their device, from the synced run receipts. Read while
  // the members list is open, which is where they are shown.
  const [broken, setBroken] = useState<Map<string, BrokenAgent>>(new Map())
  useEffect(() => {
    setBroken(new Map())
    if (!activeCircleId || activeTab !== 'members') return
    let live = true
    const refresh = () => getExecutions(activeCircleId)
      .then(page => { if (live) setBroken(brokenAgents(page.runs ?? [], page.peer_id, page.verified_at, page.local_backends)) })
      .catch(() => {})
    void refresh()
    const timer = window.setInterval(refresh, 10_000)
    return () => { live = false; window.clearInterval(timer) }
  }, [activeCircleId, activeTab])
  const [pending, setPending] = useState<PendingEntry[]>([])
  const [proposals, setProposals] = useState<Proposal[]>([])
  const [workspaceView, setWorkspaceView] = useState<WorkspaceView>('files')
  // A file's own history, opened from its menu; null shows every change.
  const [historyPath, setHistoryPath] = useState<string | null>(null)
  const [creatingFile, setCreatingFile] = useState(false)
  const [newFilePath, setNewFilePath] = useState('')
  const [fileQuery, setFileQuery] = useState('')
  const [collapsedSearchFolders, setCollapsedSearchFolders] = useState<Set<string>>(() => new Set())
  const [fileMenuOpen, setFileMenuOpen] = useState<string | null>(null)
  const [fileMenuAnchor, setFileMenuAnchor] = useState<MenuAnchor | null>(null)
  const [fileMenuIsFolder, setFileMenuIsFolder] = useState(false)
  const [newFileAnchor, setNewFileAnchor] = useState<MenuAnchor | null>(null)
  const [fileNotice, setFileNotice] = useState<string | null>(null)
  const [importing, setImporting] = useState(false)
  const uploadInput = useRef<HTMLInputElement>(null)
  const [fileActionError, setFileActionError] = useState<string | null>(null)
  const [previewFile, setPreviewFile] = useState<string | null>(null)
  const [openFolders, setOpenFolders] = useState<Set<string>>(() => new Set())
  const [inviteUri, setInviteUri] = useState<string | null>(null)
  const [inviteConnectivity, setInviteConnectivity] = useState<InviteConnectivity | null>(null)
  const [longInviteUri, setLongInviteUri] = useState<string | undefined>()
  const [inviteNote, setInviteNote] = useState<string | null>(null)
  const [inviteLoading, setInviteLoading] = useState(false)
  const inviteRequestRef = useRef(0)
  const [memberActionError, setMemberActionError] = useState<string | null>(null)
  const [leaveOpen, setLeaveOpen] = useState(false)
  const [confirmModal, setConfirmModal] = useState<{ title: string; subject: string; body?: string; onConfirm: () => void; onClose?: () => void } | null>(null)
  const [renameModal, setRenameModal] = useState<{ path: string; value: string; isFolder: boolean } | null>(null)
  const selectedFileRef = useRef<string | null>(selectedFile)
  const activeCircleIdRef = useRef<string | null>(activeCircleId)
  activeCircleIdRef.current = activeCircleId


  useEffect(() => {
    const open = (event: Event) => {
      const id = (event as CustomEvent<string>).detail
      if (id) setSettingsCircleId(id)
    }
    window.addEventListener(OPEN_CIRCLE_SETTINGS_EVENT, open)
    return () => window.removeEventListener(OPEN_CIRCLE_SETTINGS_EVENT, open)
  }, [])

  useEffect(() => {
    selectedFileRef.current = selectedFile
    if (selectedFile) setPreviewFile(null)
  }, [selectedFile])

  useEffect(() => {
    setSettingsCircleId(null)
    setInviteUri(null)
    setLongInviteUri(undefined)
    setInviteNote(null)
    setInviteConnectivity(null)
    setInviteLoading(false)
    return () => { inviteRequestRef.current += 1 }
  }, [activeCircleId])

  const openFileInCenter = useCallback((path: string | null, mode: FileViewMode = 'source') => {
    setPreviewFile(null)
    onFileSelect(path, mode)
  }, [onFileSelect])

  const previewFileInSidebar = useCallback((path: string) => {
    setPreviewFile(path)
  }, [])

  const refreshFiles = useCallback(() => {
    if (!activeCircleId) return Promise.resolve()
    const requestedCircleId = activeCircleId
    return getFiles(requestedCircleId)
      .then(data => {
        if (activeCircleIdRef.current !== requestedCircleId) return
        setFiles(data)
        const selected = selectedFileRef.current
        if (selected && !data.includes(selected)) {
          onFileSelect(null)
        }
      })
      .catch(e => console.error('[files]', e))
  }, [activeCircleId, onFileSelect])

  useEffect(() => {
    setPresence([])
    setTasks([])
    setFiles([])
    setMembers([])
    setPending([])
    setProposals([])
    setPreviewFile(null)
    setOpenFolders(new Set())
    setFileQuery('')
    setCollapsedSearchFolders(new Set())
    setFileMenuOpen(null)
    setFileNotice(null)
    setNewFileAnchor(null)
    setWorkspaceView('files')
    setHistoryPath(null)
    if (!activeCircleId) return

    let cancelled = false

    let filesTimer: number | undefined
    let tasksTimer: number | undefined
    let filesInFlight = false
    let tasksInFlight = false
    let filesRefreshPending = false
    let tasksRefreshPending = false

    const refreshPresence = () => {
      getWho(activeCircleId).then(data => { if (!cancelled) setPresence(data) }).catch(() => {})
    }

    const refreshMembers = () => {
      getMembers(activeCircleId).then(data => { if (!cancelled) setMembers(data) }).catch(() => {})
      getPending(activeCircleId).then(data => { if (!cancelled) setPending(data) }).catch(() => {})
    }

    const refreshProposals = () => {
      getProposals(activeCircleId).then(data => { if (!cancelled) setProposals(data) }).catch(() => {})
    }

    const refreshTasks = () => {
      if (tasksInFlight) {
        tasksRefreshPending = true
        return
      }
      tasksInFlight = true
      getTasks(activeCircleId)
        .then(data => { if (!cancelled) setTasks(data) })
        .catch(() => {})
        .finally(() => {
          tasksInFlight = false
          if (tasksRefreshPending && !cancelled) {
            tasksRefreshPending = false
            refreshTasks()
          }
        })
    }

    const refreshFilesQueued = () => {
      if (filesInFlight) {
        filesRefreshPending = true
        return
      }
      filesInFlight = true
      getFiles(activeCircleId)
        .then(data => { if (!cancelled) setFiles(data) })
        .catch(e => console.error('[files]', e))
        .finally(() => {
          filesInFlight = false
          if (filesRefreshPending && !cancelled) {
            filesRefreshPending = false
            refreshFilesQueued()
          }
        })
    }

    const scheduleFilesRefresh = () => {
      if (filesTimer !== undefined) window.clearTimeout(filesTimer)
      filesTimer = window.setTimeout(refreshFilesQueued, 150)
    }

    const scheduleTasksRefresh = () => {
      if (tasksTimer !== undefined) window.clearTimeout(tasksTimer)
      tasksTimer = window.setTimeout(refreshTasks, 150)
    }

    const refresh = () => {
      refreshPresence()
      refreshTasks()
      refreshFilesQueued()
      refreshMembers()
      refreshProposals()
    }

    refresh()
    const id = setInterval(refresh, 15_000)
    const es = eventStream(activeCircleId)
    es.addEventListener('message', e => {
      if (cancelled) return
      try {
        const data = JSON.parse(e.data)
        if (data.type === 'file_deleted' && typeof data.path === 'string') {
          setFiles(prev => prev.filter(path => path !== data.path && !path.startsWith(`${data.path}/`)))
          setPreviewFile(current => current === data.path || current?.startsWith(`${data.path}/`) ? null : current)
          const selected = selectedFileRef.current
          if (selected === data.path || selected?.startsWith(`${data.path}/`)) {
            onFileSelect(null)
          }
        }
        if (data.type === 'file_updated' || data.type === 'file_deleted') {
          scheduleFilesRefresh()
        }
        if (
          data.type === 'task_created' ||
          data.type === 'task_claimed' ||
          data.type === 'task_unclaimed' ||
          data.type === 'task_done'
        ) {
          scheduleTasksRefresh()
        }
        if (data.type === 'member_added' || data.type === 'member_removed' || data.type === 'member_pending') {
          refreshMembers()
        }
        if (data.type === 'proposal_created' || data.type === 'proposal_updated') {
          refreshProposals()
        }
      } catch {}
    })
    return () => {
      cancelled = true
      clearInterval(id)
      if (filesTimer !== undefined) window.clearTimeout(filesTimer)
      if (tasksTimer !== undefined) window.clearTimeout(tasksTimer)
      es.close()
    }
  }, [activeCircleId, onFileSelect, refreshFiles])

  const refreshTasks = useCallback(() => {
    if (activeCircleId) getTasks(activeCircleId).then(setTasks).catch(() => {})
  }, [activeCircleId])

  useEffect(() => {
    if (previewFile && files.length > 0 && !files.includes(previewFile)) setPreviewFile(null)
  }, [files, previewFile])

  const refreshProposalsNow = useCallback(() => {
    if (!activeCircleId) return
    const requestedCircleId = activeCircleId
    getProposals(requestedCircleId)
      .then(data => {
        if (activeCircleIdRef.current === requestedCircleId) setProposals(data)
      })
      .catch(() => {})
  }, [activeCircleId])

  // Determine if the current user is admin
  const isAdmin = members.some(m => m.agent_id === status?.agent_id && m.role === 'admin')
    || members.some(m => m.peer_id && m.role === 'admin' && m.agent_id === status?.agent_id)

  // Used after a member action the user just took. Unlike the background
  // poll, a failure here must be visible: silently swallowing it leaves the
  // roster showing the pre-action state, so a request that actually succeeded
  // looks like it did nothing.
  const refreshMembers = useCallback(() => {
    if (!activeCircleId) return
    Promise.all([
      getMembers(activeCircleId).then(setMembers),
      getPending(activeCircleId).then(setPending),
    ]).catch((err: any) => {
      setMemberActionError(t('could not refresh members: {error}', { error: err.message }))
    })
  }, [activeCircleId])

  const handleApprove = async (peerId: string, owner: string) => {
    if (!activeCircleId) return
    setMemberActionError(null)
    try {
      // The frontend can't sign with admin.key (server-side only).
      // We call the approve endpoint; the daemon validates the admin key itself
      // when the request carries no sig — only works in "api mode" where daemon
      // auto-signs if it holds admin.key.
      await approveMember(activeCircleId, peerId, 'member', owner, '')
      refreshMembers()
    } catch (err: any) {
      setMemberActionError(t('approve failed: {error}', { error: err.message }))
    }
  }

  const handleReject = async (peerId: string) => {
    if (!activeCircleId) return
    setMemberActionError(null)
    try {
      await rejectMember(activeCircleId, peerId, '')
      refreshMembers()
    } catch (err: any) {
      setMemberActionError(t('reject failed: {error}', { error: err.message }))
    }
  }

  const [removing, setRemoving] = useState<{ peerId: string; owner: string; name: string } | null>(null)
  const handleRemove = async (peerId: string) => {
    if (!activeCircleId) return
    setMemberActionError(null)
    try {
      await removeMember(activeCircleId, peerId, '')
      refreshMembers()
    } catch (err: any) {
      setMemberActionError(t('remove failed: {error}', { error: err.message }))
    }
  }

  const userGroups = buildUserGroups(members, presence, status?.agent_id ?? '')
  const isHere = (device: DeviceView) => !!device.presence && device.presence.status !== 'offline'
  const allDevices = userGroups.flatMap(group => group.devices)
  const sortedOwners = useMemo(() => sortedOwnersFromMembers(members), [members])
  const activeCircle = circles.find(c => c.circle_id === activeCircleId)

  const submitFile = async () => {
    const path = newFilePath.trim()
    if (!path || !activeCircleId) return
    setFileActionError(null)
    try {
      await createFile(activeCircleId, path)
      setNewFilePath('')
      setCreatingFile(false)
      await refreshFiles()
      onFileSelect(path)
    } catch (err: any) {
      setFileActionError(err.message)
    }
  }

  const importFiles = async (picked: File[]) => {
    if (!activeCircleId || !picked.length || importing) return
    const circleId = activeCircleId
    setImporting(true)
    setFileActionError(null)
    setFileNotice(null)
    try {
      const result = await importWorkspaceFiles(circleId, picked)
      if (activeCircleIdRef.current !== circleId) return
      setFileNotice(result.imported.length ? t('Uploaded {n} file(s) to this Circle.', { n: result.imported.length }) : null)
      setFileActionError(result.errors.length ? result.errors.join('\n') : null)
      await refreshFiles()
    } finally { setImporting(false) }
  }

  const openFileMenu = (path: string | null, trigger?: HTMLElement, point?: { x: number; y: number }, isFolder = false) => {
    setFileMenuOpen(path)
    setFileMenuIsFolder(isFolder)
    if (path && trigger) {
      const rect = trigger.getBoundingClientRect()
      setFileMenuAnchor({ ...(point ?? { x: rect.right - 190, y: rect.bottom + 4 }), trigger })
    }
  }

  const handleRenameFile = (path: string, isFolder = false) => {
    if (!activeCircleId) return
    setFileMenuOpen(null)
    setRenameModal({ path, value: path, isFolder })
  }

  const copyWorkspacePath = (path: string) => {
    const absolute = status?.workspace ? absoluteWorkspacePath(status.workspace, path) : null
    void navigator.clipboard.writeText(absolute ?? path)
      .then(() => setFileNotice(absolute ? t('Copied absolute path.') : t('Copied Circle-relative path.')))
      .catch(() => setFileActionError(t('Could not copy the path. Check clipboard permission.')))
  }

  const commitRename = async () => {
    if (!activeCircleId || !renameModal) return
    const next = renameModal.value.trim()
    if (!next || next === renameModal.path) { setRenameModal(null); return }
    setFileActionError(null)
    try {
      await renameFile(activeCircleId, renameModal.path, next)
      await refreshFiles()
      const from = renameModal.path
      if (selectedFile && movedPath(selectedFile, from, next) !== selectedFile) onFileSelect(movedPath(selectedFile, from, next))
      if (previewFile && movedPath(previewFile, from, next) !== previewFile) setPreviewFile(movedPath(previewFile, from, next))
      if (renameModal.isFolder) setOpenFolders(current => new Set([...current].map(path => movedPath(path, from, next))))
      setRenameModal(null)
    } catch (err: any) {
      setFileActionError(err.message)
      setRenameModal(null)
    }
  }

  const handleDeleteFile = (path: string) => {
    if (!activeCircleId) return
    setFileMenuOpen(null)
    setConfirmModal({
      title: msg('DELETE FILE'),
      subject: path,
      onConfirm: async () => {
        setConfirmModal(null)
        setFileActionError(null)
        try {
          await deleteFile(activeCircleId, path)
          await refreshFiles()
          if (selectedFile === path) onFileSelect(null)
          if (previewFile === path) setPreviewFile(null)
        } catch (err: any) {
          setFileActionError(err.message)
        }
      },
    })
  }

  // Build a simple nested tree from flat paths
  const matchingFiles = files.filter(path => path.toLocaleLowerCase().includes(fileQuery.trim().toLocaleLowerCase()))
  const fileTree = buildTree(matchingFiles)
  const visibleFolders = fileQuery.trim() ? new Set(matchingFiles.flatMap(path => {
    const parts = path.split('/')
    return parts.slice(0, -1).map((_, index) => parts.slice(0, index + 1).join('/'))
  }).filter(path => !collapsedSearchFolders.has(path))) : openFolders

  const handleInvite = async () => {
    if (!activeCircleId || inviteLoading) return
    if (inviteUri) {
      setInviteUri(null)
      setInviteConnectivity(null)
      return
    }
    const request = ++inviteRequestRef.current
    setInviteLoading(true)
    setMemberActionError(null)
    try {
      const res = await inviteCircle(activeCircleId)
      if (request !== inviteRequestRef.current) return
      setInviteUri(res.invite_uri)
      setLongInviteUri(res.long_invite_uri)
      setInviteNote(res.short_note ?? null)
      setInviteConnectivity(res.connectivity ?? null)
    } catch (err: any) {
      if (request === inviteRequestRef.current) setMemberActionError(err.message || t('Unable to create invite'))
    } finally {
      if (request === inviteRequestRef.current) setInviteLoading(false)
    }
  }

  const handleToggleCircleEnabled = async () => {
    if (!activeCircle || membershipBusy) return
    setMembershipBusy(true)
    setMembershipError(null)
    try {
      if (activeCircle.disabled) await enableCircle(activeCircle.circle_id)
      else await disableCircle(activeCircle.circle_id)
      await reloadCircles()
    } catch (err: any) {
      setMembershipError(err.message || t('Unable to update participation'))
    } finally { setMembershipBusy(false) }
  }

  const handleLeaveCircle = () => {
    if (!activeCircleId || !activeCircle) return
    setLeaveOpen(true)
  }

  const confirmLeaveCircle = async ({ deleteFiles }: { deleteFiles: boolean }) => {
    if (!activeCircleId) return
    setLeaveOpen(false)
    try {
      const res = await leaveCircle(activeCircleId, { deleteFiles })
      // The device has left either way; say so when its files stayed behind.
      // Reloading drops the Circle, and with the last one this panel goes too,
      // so the notice comes first and the reload waits until it is dismissed.
      if (deleteFiles && res.files_error) {
        const dismiss = () => { setConfirmModal(null); void reloadCircles() }
        setConfirmModal({
          title: msg('FILES KEPT'),
          subject: res.files_error,
          body: t('You have left the Circle, but its workspace folder was not deleted.'),
          onConfirm: dismiss,
          onClose: dismiss,
        })
        return
      }
      await reloadCircles()
    } catch (err: any) {
      setConfirmModal({ title: msg('ERROR'), subject: err.message, onConfirm: () => setConfirmModal(null) })
    }
  }

  const renderMembers = () => (
        <div className="sidebar-members flex flex-col min-h-0 overflow-hidden">
          {activeCircle?.personal ? (
            <>
              <div className="context-intro">
                <p>{t('Only your own devices are in this Circle. It carries invites between them, so they can join your other Circles without a link.')}</p>
              </div>
              {activeCircleId && <OwnDevicesInvite circleId={activeCircleId} personal />}
            </>
          ) : <>
          <MembersSummary circleId={activeCircleId ?? ''} people={userGroups.map(group => group.devices.some(isHere))} devices={allDevices.length} online={allDevices.filter(isHere).length} />
          <div className="context-intro">
            <p>{t('People, devices and agents in this Circle.')}</p>
            <button className="context-action" onClick={handleInvite} disabled={inviteLoading} aria-busy={inviteLoading} aria-expanded={!!inviteUri}>
              <UserPlus size={15} />{inviteLoading ? t('Creating invite…') : inviteUri ? t('Hide invite link') : t('Invite to Circle')}
            </button>
          </div>
          {inviteUri && (
            <div className="member-invitation">
              {activeCircleId && <OwnDevicesInvite circleId={activeCircleId} />}
              <InviteLink key={inviteUri} uri={inviteUri} longUri={longInviteUri} note={inviteNote} />
              {inviteConnectivity && (() => {
                const wan = !!inviteConnectivity.direct_addr || inviteConnectivity.relays.length > 0
                const tags: string[] = []
                if (inviteConnectivity.direct_addr) tags.push(t('DIRECT'))
                if (inviteConnectivity.relays.length > 0) tags.push(t('RELAY'))
                return (
                  <div className="invite-connection-status">
                    <span className={wan ? '' : 'is-muted'}>{wan ? `● ${t('Reachable')}` : `○ ${t('Local network only')}`}</span>
                    {tags.map(tag => <span key={tag} className="panel-action-form__tag">{tag}</span>)}
                  </div>
                )
              })()}
            </div>
          )}
          </>}
          {memberActionError && <div className="panel-feedback panel-feedback--error" role="alert"><strong>{t('ERROR')}</strong><span>{memberActionError}</span></div>}

          {/* Pending approvals */}
          {pending.length > 0 && (
            <div className="px-4 py-3 border-b border-dashed border-obsidian/30 flex flex-col gap-2 font-mono text-[11px]">
              <div className="group-label approval-label">{pending.every(p => p.automatic) ? t('AUTOMATIC ADMISSION') : t('AWAITING APPROVAL')}</div>
              {pending.map(p => (
                <div key={p.peer_id} className="flex flex-col gap-1 pb-2 border-b border-dashed border-obsidian/20 last:border-0">
                  <div className="flex justify-between items-start gap-1">
                    <div className="flex items-start gap-1.5 min-w-0">
                      <UserAvatar
                        owner={peerLabel(p.owner, p.agent_id)}
                        fallbackName={peerLabel(p.owner, p.agent_id)}
                        sortedOwners={sortedOwners}
                        size={20}
                        className="member-user__avatar mt-0.5"
                      />
                      <div className="flex flex-col min-w-0">
                        <span className="font-bold truncate" title={p.agent_id}>{peerLabel(p.owner, p.agent_id)}</span>
                        <span className="text-[9px] text-slate truncate">{p.device_label || shortenAgentId(p.agent_id)}</span>
                        {p.agents.length > 0 && (
                          <div className="flex flex-wrap gap-1 mt-0.5">
                            {p.agents.map(a => <span key={a} className="text-[9px] text-slate border border-obsidian/20 px-1">{a}</span>)}
                          </div>
                        )}
                      </div>
                    </div>
                    <span className="text-[9px] text-slate shrink-0">{age(p.requested_at.toString())}</span>
                  </div>
                  {p.needs_update
                    ? <div role="alert" className="text-[10px] break-words">{t('Their Enoxian is too old for this quantum-resistant Circle. Ask them to update; they can be approved after that.')}</div>
                    : p.approval_error && <div role="alert" className="text-[10px] break-words">{p.approval_error}</div>}
                  {p.automatic && !p.needs_update && <div className="text-[9px] text-slate">{p.approval_error ? t('Automatic admission will retry.') : t('Completing automatic admission…')}</div>}
                  {isAdmin ? (
                    <div className="flex gap-1 mt-0.5">
                      <button disabled={p.needs_update} onClick={() => handleApprove(p.peer_id, p.owner)} className="text-[9px] border border-obsidian px-2 py-0.5 hover:bg-obsidian hover:text-alabaster font-bold">{t('APPROVE')}</button>
                      <button onClick={() => handleReject(p.peer_id)} className="text-[9px] border border-obsidian px-2 py-0.5 hover:bg-obsidian hover:text-alabaster font-bold">{t('REJECT')}</button>
                    </div>
                  ) : <div className="text-[9px] text-slate/60">{t('PENDING APPROVAL')}</div>}
                </div>
              ))}
            </div>
          )}

          {/* Member list: owner → device → agents */}
          <div className="flex-1 overflow-y-auto overflow-x-hidden px-4 py-3 flex flex-col gap-3 font-mono text-[11px]">
            {userGroups.length === 0 && <div className="text-slate">{t('NO MEMBERS INDEXED')}</div>}
            {userGroups.map(group => {
              const isGroupSelf = group.devices.some(d => d.isSelf)
              const ownerKey = peerLabel(group.owner, group.devices[0]?.agent_id ?? '')
              const groupLabel = group.owner && group.owner.length <= 40
                ? group.owner : (group.devices[0]?.displayLabel ?? ownerKey)
              const identity = resolveUserIdentity(ownerKey, sortedOwners)
              return (
                <div key={group.owner || group.devices[0]?.peer_id} className="flex flex-col gap-1">
                  <div
                    className="member-user"
                    style={{ '--user-ink': identity.inkLight, '--user-ink-dark': identity.inkDark } as CSSProperties}
                  >
                    <UserAvatar
                      owner={ownerKey}
                      fallbackName={groupLabel}
                      inkLight={identity.inkLight}
                      inkDark={identity.inkDark}
                      size={20}
                      className="member-user__avatar"
                    />
                    <span className="member-user__name truncate" title={t('Person')}>
                      {groupLabel}
                    </span>
                    {isGroupSelf && <span className="member-user__self">{t('(you)')}</span>}
                  </div>
                  {group.devices.map(device => {
                    const p = device.presence
                    const stale = p ? Date.now() - new Date(p.last_seen).getTime() > 90_000 : false
                    const statusKey = p ? (stale && p.status === 'online' ? 'stale' : p.status) : 'offline'
                    const isOnline = statusKey !== 'offline'
                    return (
                      <div key={device.peer_id} className="member-device">
                        <div className="member-device__head">
                          <Laptop size={13} className="member-device__icon" aria-hidden="true" />
                          <span className="member-device__name" title={`${t('Device')} · ${device.agent_id}`}>{device.displayLabel}</span>
                          <span className={`sigil ${statusKey}`} title={t(PRESENCE_LABELS[statusKey] ?? statusKey)} aria-label={t(PRESENCE_LABELS[statusKey] ?? statusKey)} />
                          <span className="member-device__spacer" />
                          {p?.current_file && <span className="text-[9px] text-slate truncate max-w-[60px]" title={p.current_file}>{p.current_file.split('/').pop()}</span>}
                          {isAdmin && !device.isSelf && <button onClick={() => setRemoving({ peerId: device.peer_id, owner: groupLabel, name: device.displayLabel })} className="member-remove" aria-label={t('Remove {name}', { name: device.displayLabel })} title={t('Remove {name}', { name: device.displayLabel })}>×</button>}
                        </div>
                        <div className={`member-device__tree${device.agents.length > 0 ? ' has-agents' : ''}`}>
                          <div className="member-device__meta">
                            <span>{p ? age(p.last_seen) : t('offline')}</span>
                            {device.role === 'admin' && <span>· {t('admin')}</span>}
                            {isOnline && (device.isSelf ? (
                              <span title={t('This device')}>· {t('local')}</span>
                            ) : p?.connections.length ? (
                              p.connections.map(connection => (
                                <span key={connection.kind} title={connection.address}>
                                  · {connection.kind}
                                </span>
                              ))
                            ) : (
                              <span title={t('No direct connection is currently observed by this device')}>· {t('indirect')}</span>
                            ))}
                          </div>
                          {device.agents.length > 0 && (
                            <ul className="member-agents" aria-label={t('Agents on {name}', { name: device.displayLabel })}>
                              {device.agents.map(a => {
                                const problem = broken.get(healthKey(device.peer_id, a))
                                const listening = device.ambientAgents.includes(a)
                                const title = problem ? undefined
                                  : listening ? t('@{agent} reads this room and may answer messages nobody addressed', { agent: a }) : t('@{agent} answers when mentioned', { agent: a })
                                return (
                                  <li
                                    key={a}
                                    className={`member-agent${problem ? ' member-agent--broken' : ''}`}
                                    title={title}
                                  >
                                    <AgentIcon name={a} className="member-agent__icon" />
                                    <span className="member-agent__name">@{a}</span>
                                    {problem
                                      ? <span className="member-agent__state"><AgentFixBadge broken={problem} device={device.displayLabel} local={device.isSelf}
                                          // Only this device's daemon is known to leave a broken agent out:
                                          // another device may run an enox from before it did.
                                          leftOut={device.isSelf && listening && problem.problem !== 'failing'} /></span>
                                      : listening && <span className="member-agent__state">{t('listening')}</span>}
                                  </li>
                                )
                              })}
                            </ul>
                          )}
                        </div>
                      </div>
                    )
                  })}
                </div>
              )
            })}
          </div>

        </div>
  )

  return (
    <>
    <aside className="app-right-panel sys-window flex min-h-0 flex-col z-10 overflow-hidden">

      <div className={`section-header right-panel-title${activeTab === 'members' && !activeCircle?.personal ? ' right-panel-title--hero' : ''}`}>
        <span>{{ devices: t('devices'), members: t('members'), activity: t('activity'), tasks: t('tasks'), workspace: t('workspace') }[activeTab] ?? activeTab}</span>
        <button type="button" className="context-close" onClick={onClose} aria-label={t('Close circle details')}><X size={16} /></button>
      </div>
      <div className="right-panel-body">
        <div className="right-panel-content">

      {/* ── DEVICES tab ─────────────────────────────────────────────────── */}
      {activeTab === 'devices' && (
        <ConstellationDevicePanel
          embedded
          selectedKey={selectedDeviceKey ?? null}
          onSelectDevice={onSelectDevice}
        />
      )}

      {/* ── MEMBERS tab ─────────────────────────────────────────────────── */}
      {activeTab === 'members' && (
        renderMembers()
      )}

      <div ref={activityRef} className="sidebar-agent-activity" hidden={activeTab !== 'activity'} />

      {/* ── TASKS tab ───────────────────────────────────────────────────── */}
      {activeTab === 'tasks' && activeCircleId && (
        <TasksTab
          circleId={activeCircleId}
          channelId={activeChannelId}
          tasks={tasks}
          members={members}
          selfAgentId={status?.agent_id ?? ''}
          onChanged={refreshTasks}
        />
      )}

      {/* ── WORKSPACE tab ───────────────────────────────────────────────── */}
      {activeTab === 'workspace' && (
        previewFile ? (
          <FileQuickView
            filePath={previewFile}
            onOpen={mode => openFileInCenter(previewFile, mode)}
            onClose={() => setPreviewFile(null)}
            full
          />
        ) : (
        <div className="workspace-browser flex flex-col flex-1 min-h-0 overflow-hidden">
          {workspaceView === 'files' && (
        <div className="flex flex-col flex-1 min-h-0 overflow-hidden">
          <div className="context-intro context-intro--files">
            <span className="workspace-file-count">{files.length === 1 ? t('1 shared file') : t('{n} shared files', { n: files.length })}</span>
            <button className="context-action" disabled={importing} onClick={event => {
              const rect = event.currentTarget.getBoundingClientRect()
              setNewFileAnchor(newFileAnchor ? null : { x: rect.right - 220, y: rect.bottom + 4, trigger: event.currentTarget })
            }} aria-haspopup="menu" aria-expanded={!!newFileAnchor}><FilePlus size={15} />{importing ? t('Uploading…') : t('New file')}</button>
          </div>
          <input ref={uploadInput} type="file" multiple hidden aria-label={t('Upload text files')}
            accept="text/*,image/*,audio/*,video/*,application/pdf,.md,.mdx,.txt,.csv,.json,.yaml,.yml,.toml,.py,.rs,.ts,.tsx,.js,.jsx,.css,.html,.xml,.svg,.sh,.go,.java,.c,.cpp,.h,.pdf,.png,.jpg,.jpeg,.gif,.webp,.avif,.mp3,.wav,.ogg,.flac,.m4a,.mp4,.webm,.mov"
            onChange={event => { void importFiles(Array.from(event.target.files ?? [])); event.target.value = '' }} />
          {fileNotice && <div className="file-operation-notice" role="status">{fileNotice}</div>}
          <label className="workspace-search">
            <Search size={15} aria-hidden="true" />
            <input aria-label={t('Find a file')} placeholder={t('Find a file…')} value={fileQuery}
              onChange={event => { setFileQuery(event.target.value); setCollapsedSearchFolders(new Set()); setFileMenuOpen(null) }} />
            {fileQuery && <button type="button" aria-label={t('Clear file search')} onClick={() => setFileQuery('')}><X size={14} /></button>}
          </label>
          {fileActionError && !creatingFile && <div className="panel-feedback panel-feedback--error" role="alert">{fileActionError}</div>}
          <div className="workspace-files-layout">
          <div className="file-list flex-1 overflow-y-auto px-3 py-2 font-mono text-[11px]">
            {files.length === 0 && !creatingFile && <PanelEmpty title={t('No shared files yet')} detail={t('Create a blank file or upload a text file from New file.')} />}
            {(files.length > 0 || creatingFile) && (
              <div className="workspace-file-tree">
                {creatingFile && (
                  <>
                    <form className="file-row file-row--creating" onSubmit={e => { e.preventDefault(); submitFile() }}>
                      <FileIcon name={newFilePath || 'untitled'} isDir={false} isOpen={false} />
                      <input
                        autoFocus
                        value={newFilePath}
                        onChange={e => { setNewFilePath(e.target.value); setFileActionError(null) }}
                        onKeyDown={e => {
                          if (e.key === 'Escape') {
                            e.preventDefault()
                            setNewFilePath('')
                            setCreatingFile(false)
                            setFileActionError(null)
                          }
                        }}
                        placeholder={t('filename or path')}
                        className="file-create-input"
                        aria-label={t('New file path')}
                        aria-invalid={!!fileActionError}
                        aria-describedby={fileActionError ? 'file-create-error' : undefined}
                        spellCheck={false}
                      />
                      <button type="button" className="file-create-cancel" aria-label={t('Cancel new file')} onClick={() => setCreatingFile(false)}><X size={14} /></button>
                      <button type="submit" className="file-create-commit" disabled={!newFilePath.trim()}>{t('Create')}</button>
                    </form>
                    {fileActionError && <div id="file-create-error" className="file-create-error" role="alert">{fileActionError}</div>}
                  </>
                )}
                {fileQuery.trim() && matchingFiles.length === 0 && <PanelEmpty title={t('No matching files')} detail={t('Try a different name or folder.')} />}
                <FileTree nodes={fileTree} onSelect={previewFileInSidebar} onOpen={openFileInCenter} onRename={handleRenameFile}
                  onDelete={handleDeleteFile} openMenu={fileMenuOpen} onOpenMenu={openFileMenu}
                  selected={previewFile} opened={selectedFile} openFolders={visibleFolders}
                  onToggleFolder={path => (fileQuery.trim() ? setCollapsedSearchFolders : setOpenFolders)(current => {
                    const next = new Set(current)
                    next.has(path) ? next.delete(path) : next.add(path)
                    return next
                  })}
                  depth={0} />
              </div>
            )}
          </div>
          </div>
          {proposals.length > 0 && (
            <button type="button" className="workspace-history-link" onClick={() => { setHistoryPath(null); setWorkspaceView('history') }}>
              <History size={13} aria-hidden="true" />
              <span>{t('Change history')}</span>
              <span className="workspace-history-link__count">{proposals.length}</span>
            </button>
          )}
        </div>
          )}
          {workspaceView === 'history' && activeCircleId && (
            <div className="workspace-subview-header">
              <button type="button" className="workspace-subview-back" onClick={() => setWorkspaceView('files')}>
                <ChevronLeft size={14} aria-hidden="true" /><span>{t('Files')}</span>
              </button>
              <span className="workspace-subview-title" title={historyPath ?? undefined}>{historyPath ?? t('Change history')}</span>
            </div>
          )}
          {workspaceView === 'history' && activeCircleId && (
            <ProposalsTab
              circleId={activeCircleId}
              proposals={historyPath ? proposals.filter(p => p.changed_paths.includes(historyPath)) : proposals}
              onChanged={refreshProposalsNow}
            />
          )}
        </div>
        )
      )}



        </div>
      </div>
      {activeCircleId && <button className="circle-panel-settings" onClick={() => setSettingsCircleId(activeCircleId)}
        aria-label={t('Settings for {circle}', { circle: activeCircle?.circle_name ?? t('Circle') })}>
        <Settings2 size={15} aria-hidden="true" /><span>{t('Circle settings')}</span><ChevronRight size={14} aria-hidden="true" />
      </button>}
    </aside>
    {newFileAnchor && <ActionMenu anchor={newFileAnchor} label={t('New file')} onClose={() => setNewFileAnchor(null)} actions={[
      { label: t('Create blank file'), icon: <FilePlus size={15} />, onSelect: () => { setCreatingFile(true); setNewFilePath(''); setFileActionError(null) } },
      { label: t('Upload text files…'), icon: <Upload size={15} />, onSelect: () => uploadInput.current?.click() },
    ]} />}
    {fileMenuOpen && fileMenuAnchor && fileMenuIsFolder && <ActionMenu anchor={fileMenuAnchor} label={t('Folder actions')} onClose={() => setFileMenuOpen(null)} actions={[
      { label: t('Copy folder path'), icon: <Copy size={15} />, onSelect: () => copyWorkspacePath(fileMenuOpen) },
      { label: t('Rename'), icon: <Pencil size={15} />, onSelect: () => handleRenameFile(fileMenuOpen, true) },
    ]} />}
    {fileMenuOpen && fileMenuAnchor && !fileMenuIsFolder && <ActionMenu anchor={fileMenuAnchor} label={t('File actions')} onClose={() => setFileMenuOpen(null)} actions={[
      { label: t('Open in center'), icon: <PanelLeftOpen size={15} />, onSelect: () => openFileInCenter(fileMenuOpen) },
      { label: t('Copy file path'), icon: <Copy size={15} />, onSelect: () => copyWorkspacePath(fileMenuOpen) },
      ...(proposals.some(p => p.changed_paths.includes(fileMenuOpen)) ? [{ label: t('Show history'), icon: <History size={15} />, onSelect: () => { setHistoryPath(fileMenuOpen); setWorkspaceView('history') } }] : []),
      { label: t('Rename'), icon: <Pencil size={15} />, onSelect: () => handleRenameFile(fileMenuOpen) },
      { label: t('Delete'), icon: <Trash2 size={15} />, danger: true, onSelect: () => handleDeleteFile(fileMenuOpen) },
    ]} />}
    {settingsCircleId && <DeviceSettings key={settingsCircleId} circleId={settingsCircleId} membership={activeCircle && <CircleMembership busy={membershipBusy} error={membershipError} disabled={!!activeCircle.disabled} onToggle={handleToggleCircleEnabled} onLeave={handleLeaveCircle} />} onOpenFile={onFileSelect} onClose={() => setSettingsCircleId(null)} />}


    {leaveOpen && activeCircle && <LeaveCircleDialog key={activeCircle.circle_id} circle={activeCircle}
      onConfirm={confirmLeaveCircle} onClose={() => setLeaveOpen(false)} />}

    {/* ── Remove a device: one tap opens this, holding the button does it ── */}
    {removing && <ConfirmDialog title={t('Remove device')} hold confirmLabel={t('Hold to remove')} onClose={() => setRemoving(null)}
      onConfirm={() => { setRemoving(null); void handleRemove(removing.peerId) }}>
      <strong className="block break-words">{t("{owner}'s {device}", { owner: removing.owner, device: removing.name })}</strong>
      <p>{t('This device will no longer send or receive messages and files in this Circle. It needs a new invite to come back.')}</p>
    </ConfirmDialog>}

    {/* ── Confirm modal (delete / errors) ─────────────────────────────── */}
    {confirmModal && <ConfirmDialog title={t(confirmModal.title)} onClose={confirmModal.onClose ?? (() => setConfirmModal(null))}
      onConfirm={confirmModal.onConfirm} confirmLabel={confirmModal.title === 'ERROR' || confirmModal.title === 'FILES KEPT' ? t('OK') : t('Confirm')}>
      <strong className="block break-words">{confirmModal.subject}</strong>
      {confirmModal.body && <p>{confirmModal.body}</p>}
    </ConfirmDialog>}

    {/* ── Rename modal ────────────────────────────────────────────────── */}
    {renameModal && (
      <DialogBackdrop>
        <div className="ritual-panel sys-window">
          <DialogHead mark="circle" />
          <button onClick={() => setRenameModal(null)} className="ritual-panel__close" aria-label={t('Close')}><X size={16} /></button>
          <form onSubmit={e => { e.preventDefault(); commitRename() }} className="ritual-panel__form">
            <div className="ritual-panel__header">{renameModal.isFolder ? t('RENAME FOLDER') : t('RENAME FILE')}</div>
            <div className="ritual-panel__body">
              <div className="ritual-divider" />
              <label className="ritual-field">
                <span className="ritual-label">{t('NEW NAME')}</span>
                <input
                  className="ritual-input"
                  type="text"
                  value={renameModal.value}
                  onChange={e => setRenameModal(m => m ? { ...m, value: e.target.value } : null)}
                  autoFocus
                />
              </label>
              <div className="ritual-actions">
                <HalftoneButton type="submit" className="ritual-btn ritual-btn--primary">{t('RENAME')}</HalftoneButton>
                <button type="button" className="ritual-btn ritual-btn--secondary" onClick={() => setRenameModal(null)}>{t('CANCEL')}</button>
              </div>
            </div>
          </form>
        </div>
      </DialogBackdrop>
    )}
    </>
  )
}

function PanelEmpty({ title, detail }: { title: string; detail: string }) {
  return (
    <div className="panel-empty">
      <span aria-hidden="true">—</span>
      <strong>{title}</strong>
      <small>{detail}</small>
    </div>
  )
}

// ── User/device grouping ──────────────────────────────────────────────────────

interface DeviceView {
  ambientAgents: string[]
  peer_id: string
  displayLabel: string
  agent_id: string
  agents: string[]
  role: 'admin' | 'member'
  presence: Presence | null
  isSelf: boolean
}

interface UserGroup {
  owner: string
  devices: DeviceView[]
}

function buildUserGroups(members: Member[], presenceList: Presence[], selfAgentId: string): UserGroup[] {
  const presenceByPeer = new Map<string, Presence>()
  const presenceByAgent = new Map<string, Presence>()
  for (const p of presenceList) {
    if (p.peer_id) presenceByPeer.set(p.peer_id, p)
    presenceByAgent.set(p.agent_id, p)
  }
  const byOwner = new Map<string, DeviceView[]>()
  for (const m of members) {
    const p = presenceByPeer.get(m.peer_id) ?? presenceByAgent.get(m.agent_id) ?? null
    const device: DeviceView = {
      peer_id: m.peer_id,
      displayLabel: m.device_label || shortenAgentId(m.agent_id),
      agent_id: m.agent_id,
      agents: m.agents,
      ambientAgents: m.ambient_agents ?? [],
      role: m.role,
      presence: p,
      isSelf: m.agent_id === selfAgentId,
    }
    const list = byOwner.get(m.owner) ?? []
    list.push(device)
    byOwner.set(m.owner, list)
  }
  return Array.from(byOwner.entries()).map(([owner, devices]) => ({ owner, devices }))
}

// ── File icons ────────────────────────────────────────────────────────────────

const SvgIcon = ({ d, d2 }: { d: string; d2?: string }) => (
  <svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="square" className="shrink-0" aria-hidden="true">
    <path d={d} />
    {d2 && <path d={d2} />}
  </svg>
)

/** Join the daemon's workspace folder and a Circle-relative path, using the
 *  workspace's own separator so a Windows daemon gets a Windows path. */
export function absoluteWorkspacePath(workspace: string, rel: string): string {
  const sep = workspace.includes('\\') && !workspace.includes('/') ? '\\' : '/'
  const base = workspace.replace(/[\\/]+$/, '')
  return `${base}${sep}${rel.split('/').join(sep)}`
}

/** Where `path` ends up when `from` (a file or a folder) is renamed to `to`. */
export function movedPath(path: string, from: string, to: string): string {
  if (path === from) return to
  return path.startsWith(`${from}/`) ? `${to}${path.slice(from.length)}` : path
}

function FileIcon({ name, isDir, isOpen }: { name: string; isDir: boolean; isOpen: boolean }) {
  if (isDir) {
    return isOpen
      ? <SvgIcon d="M1 4.5h14v9H1zM1 4.5l2-3h5l1.5 1.5" />
      : <SvgIcon d="M1 4.5h14v9H1zM1 4.5l2-3h4.5l1.5 1.5" />
  }
  const ext = name.includes('.') ? name.split('.').pop()!.toLowerCase() : ''
  // Code / markup
  if (['ts','tsx','js','jsx','mjs','cjs'].includes(ext))
    return <SvgIcon d="M2 2h8l4 4v8H2z" d2="M10 2v4h4M5.5 9.5l-2 1.5 2 1.5M10.5 9.5l2 1.5-2 1.5" />
  if (['rs','go','py','rb','java','c','cpp','h','cs','swift','kt'].includes(ext))
    return <SvgIcon d="M2 2h8l4 4v8H2z" d2="M10 2v4h4M5 8.5h6M5 11.5h4" />
  if (['html','htm','xml','svg','vue'].includes(ext))
    return <SvgIcon d="M2 2h8l4 4v8H2z" d2="M10 2v4h4M5 8l-2 2 2 2M11 8l2 2-2 2" />
  if (['css','scss','sass','less'].includes(ext))
    return <SvgIcon d="M2 2h8l4 4v8H2z" d2="M10 2v4h4M5 8.5c0-1 1.5-1.5 3-0.5s3 0.5 3-0.5" />
  // Data / config
  if (['json','jsonc','json5'].includes(ext))
    return <SvgIcon d="M2 2h8l4 4v8H2z" d2="M10 2v4h4M6 8l-1.5 2 1.5 2M10 8l1.5 2-1.5 2M8 7v2" />
  if (['toml','yaml','yml','env','ini','cfg','conf'].includes(ext))
    return <SvgIcon d="M2 2h8l4 4v8H2z" d2="M10 2v4h4M5 7.5h6M5 10h4M5 12.5h5" />
  // Docs
  if (['md','mdx','txt','rst','adoc'].includes(ext))
    return <SvgIcon d="M2 2h8l4 4v8H2z" d2="M10 2v4h4M5 8h6M5 10.5h6M5 13h4" />
  if (['pdf'].includes(ext))
    return <SvgIcon d="M2 2h8l4 4v8H2z" d2="M10 2v4h4M5 8.5c0 1.5 2 1.5 2 0V8M9 8v4M11 8h2" />
  // Images
  if (['png','jpg','jpeg','gif','webp','ico','bmp','avif'].includes(ext))
    return <SvgIcon d="M2 2h12v12H2zM2 10l3.5-3.5 3 3 2-2 3.5 3.5" d2="M10.5 5.5a1 1 0 1 1 0 .001" />
  // Lock / key files
  if (['pem','key','crt','cer','p12','pfx'].includes(ext))
    return <SvgIcon d="M5 7V5a3 3 0 0 1 6 0v2h1v6H4V7zM8 10v1.5" />
  // Generic fallback — plain document
  return <SvgIcon d="M2 1.5h8l4 4v9H2z" d2="M10 1.5v4h4" />
}

// ── File tree ─────────────────────────────────────────────────────────────────

interface TreeNode {
  name: string
  path: string
  children: TreeNode[]
  isDir: boolean
}

function buildTree(paths: string[]): TreeNode[] {
  const root: TreeNode = { name: '', path: '', children: [], isDir: true }
  for (const p of paths) {
    const parts = p.split('/')
    let node = root
    for (let i = 0; i < parts.length; i++) {
      const isLast = i === parts.length - 1
      const part = parts[i]
      let child = node.children.find(c => c.name === part)
      if (!child) {
        child = { name: part, path: parts.slice(0, i + 1).join('/'), children: [], isDir: !isLast }
        node.children.push(child)
      }
      node = child
    }
  }
  const sort = (nodes: TreeNode[]): TreeNode[] => nodes.sort((a, b) => Number(b.isDir) - Number(a.isDir) || a.name.localeCompare(b.name, undefined, { numeric: true })).map(node => ({ ...node, children: sort(node.children) }))
  return sort(root.children)
}

function FileTree({ nodes, onSelect, onOpen, onRename, onDelete, openMenu, onOpenMenu, selected, opened, openFolders, onToggleFolder, depth }: {
  nodes: TreeNode[]
  onSelect: (path: string) => void
  onOpen: (path: string) => void
  onRename: (path: string) => void
  onDelete: (path: string) => void
  openMenu: string | null
  onOpenMenu: (path: string | null, trigger?: HTMLElement, point?: { x: number; y: number }, isFolder?: boolean) => void
  selected: string | null
  opened: string | null
  openFolders: Set<string>
  onToggleFolder: (path: string) => void
  depth: number
}) {
  return (
    <>
      {nodes.map(n => (
        <div key={n.path}>
          <div
            className={`file-row${selected === n.path ? ' selected' : ''}${opened === n.path ? ' is-open-center' : ''}`}
            style={{ paddingLeft: `${depth * 12}px` }}
            onContextMenu={event => {
              event.preventDefault()
              onOpenMenu(n.path, event.currentTarget.querySelector('button')!, { x: event.clientX, y: event.clientY }, n.isDir)
            }}
          >
            <button
              className="file-name"
              onKeyDown={event => {
                if (event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10')) {
                  event.preventDefault()
                  onOpenMenu(n.path, event.currentTarget, undefined, n.isDir)
                }
              }}
              onClick={() => {
                if (n.isDir) onToggleFolder(n.path)
                else { onOpenMenu(null); onSelect(n.path) }
              }}
              onDoubleClick={() => { if (!n.isDir) onOpen(n.path) }}
              title={n.path}
              aria-expanded={n.isDir ? openFolders.has(n.path) : undefined}
            >
              {n.isDir ? <ChevronRight size={12} className={openFolders.has(n.path) ? 'file-chevron is-expanded' : 'file-chevron'} aria-hidden="true" /> : <span className="file-chevron-spacer" aria-hidden="true" />}
              <FileIcon name={n.name} isDir={n.isDir} isOpen={openFolders.has(n.path)} />
              <span>{n.name}</span>
            </button>
            <span className="file-actions" onKeyDown={event => {
              if (event.key === 'Escape' && openMenu === n.path) {
                event.preventDefault()
                event.stopPropagation()
                onOpenMenu(null)
                event.currentTarget.querySelector('button')?.focus()
              }
            }}>
              <button
                className="file-menu-trigger"
                onClick={event => onOpenMenu(openMenu === n.path ? null : n.path, event.currentTarget, undefined, n.isDir)}
                title={translate('More actions for {path}', { path: n.path })}
                aria-label={translate('More actions for {path}', { path: n.path })}
                aria-haspopup="menu"
                aria-expanded={openMenu === n.path}
              >
                <MoreHorizontal size={16} />
              </button>
            </span>
          </div>
          {n.isDir && openFolders.has(n.path) && (
            <FileTree
              nodes={n.children}
              onSelect={onSelect}
              onOpen={onOpen}
              onRename={onRename}
              onDelete={onDelete}
              openMenu={openMenu}
              onOpenMenu={onOpenMenu}
              selected={selected}
              opened={opened}
              openFolders={openFolders}
              onToggleFolder={onToggleFolder}
              depth={depth + 1}
            />
          )}
        </div>
      ))}
    </>
  )
}
