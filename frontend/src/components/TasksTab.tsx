import { useEffect, useMemo, useRef, useState, type FormEvent, type MouseEvent } from 'react'
import type { ChatActivity, Member, RunProgress, Task } from '../types'
import { assignTask, claimTask, createTask, doneTask, eventStream, getChatActivity, reopenTask } from '../api'
import { peerLabel, shortenAgentId } from '../lib/displayName'
import AgentIcon from './AgentIcon'
import { useT, t as translate } from '../i18n'

interface Props {
  circleId: string
  channelId?: string | null
  tasks: Task[]
  members: Member[]
  selfAgentId: string
  onChanged: () => void
}

interface ResolvedActor {
  label: string
  device?: string
  isAgent: boolean
  isSelf: boolean
  display: string
}

interface AssignOption {
  key: string
  agentId: string
  peerId: string
  label: string
  device?: string
  isAgent: boolean
  isSelf: boolean
}

type ViewFilter = 'active' | 'live' | 'done'

const STALE_MS = 24 * 60 * 60 * 1000
const RECENT_DONE_MS = 24 * 60 * 60 * 1000
const RECENT_DONE_PREVIEW = 3
const RECENT_DONE_STORAGE_KEY = 'enoxian.tasks.recentDoneOpen'
const UNDO_TOAST_MS = 5_000

function isWithinRecentDone(isoStr: string): boolean {
  const ts = new Date(isoStr).getTime()
  return Number.isFinite(ts) && Date.now() - ts <= RECENT_DONE_MS
}

function readRecentDoneOpen(): boolean {
  try {
    const raw = window.localStorage.getItem(RECENT_DONE_STORAGE_KEY)
    return raw === null ? true : raw === '1'
  } catch {
    return true
  }
}

function shortAge(isoStr: string): string {
  const secs = Math.max(0, Math.floor((Date.now() - new Date(isoStr).getTime()) / 1000))
  if (secs < 60) return translate('now')
  if (secs < 3600) return translate('{n}m', { n: Math.floor(secs / 60) })
  if (secs < 86_400) return translate('{n}h', { n: Math.floor(secs / 3600) })
  return translate('{n}d', { n: Math.floor(secs / 86_400) })
}

function isStale(isoStr: string): boolean {
  const ms = Date.now() - new Date(isoStr).getTime()
  return Number.isFinite(ms) && ms >= STALE_MS
}

function formatRunProgress(progress?: RunProgress | null): { text: string; step?: string } {
  if (!progress) return { text: translate('working…') }
  const step = progress.plan_total > 0 ? `${progress.plan_done}/${progress.plan_total}` : undefined
  if (progress.tool) {
    const detail = progress.tool.path || progress.tool.program || progress.tool.kind
    const prefix = progress.tool.kind && progress.tool.kind !== detail ? `${progress.tool.kind} · ` : ''
    return { text: `${prefix}${detail}`, step }
  }
  if (progress.plan_step?.trim()) {
    return { text: progress.plan_step.trim(), step }
  }
  return { text: translate('working…'), step }
}

export function resolveTaskActor(
  agentId: string | null | undefined,
  peerId: string | null | undefined,
  members: Member[],
  selfAgentId: string,
  selfPeerId?: string,
): ResolvedActor {
  const raw = agentId?.trim() || 'unknown'
  const member =
    (peerId ? members.find(m => m.peer_id === peerId) : undefined)
    ?? members.find(m => m.agent_id === raw)
  const isSelf = Boolean(
    agentId
    && selfAgentId
    && agentId === selfAgentId
    && (!peerId || !selfPeerId || peerId === selfPeerId),
  )

  if (member) {
    if (raw === member.agent_id) {
      const label = peerLabel(member.owner, member.agent_id)
      const device = member.device_label?.trim() || undefined
      return {
        label,
        device,
        isAgent: false,
        isSelf,
        display: device ? `${label} @ ${device}` : label,
      }
    }
    const device = member.device_label?.trim() || peerLabel(member.owner, member.agent_id)
    return {
      label: raw,
      device,
      isAgent: true,
      isSelf,
      display: device ? `${raw} @ ${device}` : raw,
    }
  }

  const label = shortenAgentId(raw)
  return {
    label,
    isAgent: false,
    isSelf,
    display: label,
  }
}

function StatusRing({ status, live }: { status: Task['status']; live: boolean }) {
  if (status === 'done') {
    return (
      <svg className="task-ring task-ring--done" width="15" height="15" viewBox="0 0 16 16" fill="none" aria-hidden="true">
        <circle className="task-ring__bg" cx="8" cy="8" r="6.2" fill="currentColor" fillOpacity="0.14" />
        <path
          d="M5.2 8.2 7.1 10 10.9 6"
          stroke="currentColor"
          strokeWidth="1.5"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
      </svg>
    )
  }
  if (live) {
    return (
      <svg className="task-ring task-ring--live" width="15" height="15" viewBox="0 0 16 16" fill="none" aria-hidden="true">
        <circle className="task-ring__circle" cx="8" cy="8" r="6" stroke="var(--accent-ok)" strokeWidth="1.5" fill="var(--accent-ok)" fillOpacity="0" />
        <path className="task-ring__marker" d="M8 4a4 4 0 0 1 4 4H8V4Z" fill="var(--accent-ok)" />
        <path
          className="task-ring__hover-check"
          d="M5.2 8.2 7.1 10 10.9 6"
          stroke="var(--accent-ok)"
          strokeWidth="1.5"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
      </svg>
    )
  }
  if (status === 'claimed') {
    return (
      <svg className="task-ring task-ring--claimed" width="15" height="15" viewBox="0 0 16 16" fill="none" aria-hidden="true">
        <circle className="task-ring__circle" cx="8" cy="8" r="6" stroke="currentColor" strokeWidth="1.4" strokeOpacity="0.7" fill="currentColor" fillOpacity="0" />
        <path className="task-ring__marker" d="M8 2a6 6 0 0 1 0 12V2Z" fill="currentColor" fillOpacity="0.28" />
        <path
          className="task-ring__hover-check"
          d="M5.2 8.2 7.1 10 10.9 6"
          stroke="currentColor"
          strokeWidth="1.5"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
      </svg>
    )
  }
  return (
    <svg className="task-ring task-ring--open" width="15" height="15" viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <circle className="task-ring__circle" cx="8" cy="8" r="6" stroke="currentColor" strokeWidth="1.4" strokeOpacity="0.4" fill="currentColor" fillOpacity="0" />
      <path
        className="task-ring__hover-check"
        d="M5.2 8.2 7.1 10 10.9 6"
        stroke="currentColor"
        strokeWidth="1.5"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  )
}

export default function TasksTab({ circleId, channelId, tasks, members, selfAgentId, onChanged }: Props) {
  const t = useT()
  const [filter, setFilter] = useState<ViewFilter>('active')
  const [quickTitle, setQuickTitle] = useState('')
  const [submitting, setSubmitting] = useState(false)
  const [busyTaskId, setBusyTaskId] = useState<string | null>(null)
  const [actionError, setActionError] = useState<string | null>(null)
  const [expandedId, setExpandedId] = useState<string | null>(null)
  const [staleOpen, setStaleOpen] = useState(false)
  const [recentOpen, setRecentOpen] = useState<boolean>(() => readRecentDoneOpen())
  const [recentShowAll, setRecentShowAll] = useState(false)
  const [undoToast, setUndoToast] = useState<{ taskId: string; title: string } | null>(null)
  const undoTimerRef = useRef<number | null>(null)
  const [subDrafts, setSubDrafts] = useState<Record<string, string>>({})
  const [addingSubFor, setAddingSubFor] = useState<string | null>(null)
  const [assignMenu, setAssignMenu] = useState<{ taskId: string; top: number } | null>(null)
  const [activities, setActivities] = useState<ChatActivity[]>([])
  const [startingTasks, setStartingTasks] = useState<Record<string, number>>({})
  const rootRef = useRef<HTMLDivElement>(null)

  const clearUndoToast = () => {
    if (undoTimerRef.current !== null) {
      window.clearTimeout(undoTimerRef.current)
      undoTimerRef.current = null
    }
    setUndoToast(null)
  }

  const showUndoToast = (taskId: string, title: string) => {
    if (undoTimerRef.current !== null) {
      window.clearTimeout(undoTimerRef.current)
    }
    setUndoToast({ taskId, title })
    undoTimerRef.current = window.setTimeout(() => {
      undoTimerRef.current = null
      setUndoToast(null)
    }, UNDO_TOAST_MS)
  }

  useEffect(() => () => {
    if (undoTimerRef.current !== null) window.clearTimeout(undoTimerRef.current)
  }, [])

  useEffect(() => {
    setFilter('active')
    setQuickTitle('')
    setActionError(null)
    setExpandedId(null)
    setStaleOpen(false)
    setRecentShowAll(false)
    clearUndoToast()
    setSubDrafts({})
    setAddingSubFor(null)
    setAssignMenu(null)
    setActivities([])
    setStartingTasks({})
  }, [circleId])

  useEffect(() => {
    let live = true
    const refreshActivities = () => {
      getChatActivity(circleId)
        .then(data => { if (live) setActivities(Array.isArray(data) ? data : []) })
        .catch(() => {})
    }
    refreshActivities()
    const es = eventStream(circleId)
    es.addEventListener('message', event => {
      if (!live) return
      try {
        const data = JSON.parse(event.data)
        if (data.type === 'chat_activity_changed' && data.activity) {
          const act = data.activity as ChatActivity
          const nowSecs = Math.floor(Date.now() / 1000)
          setActivities(prev => {
            const without = prev.filter(item => item.activity_id !== act.activity_id && item.expires_at > nowSecs)
            return act.expires_at > nowSecs ? [...without, act] : without
          })
          if (act.task_id) {
            const tid = act.task_id
            setStartingTasks(prev => {
              if (!(tid in prev)) return prev
              const next = { ...prev }
              delete next[tid]
              return next
            })
          }
        }
      } catch {}
    })
    const timer = window.setInterval(() => {
      refreshActivities()
      const now = Date.now()
      setStartingTasks(prev => {
        const entries = Object.entries(prev).filter(([, until]) => until > now)
        return entries.length === Object.keys(prev).length ? prev : Object.fromEntries(entries)
      })
    }, 10_000)
    return () => {
      live = false
      es.close()
      window.clearInterval(timer)
    }
  }, [circleId])

  useEffect(() => {
    if (!assignMenu) return
    const onPointerDown = (event: globalThis.MouseEvent) => {
      const target = event.target as HTMLElement | null
      if (!target?.closest('.task-assign-popover')) {
        setAssignMenu(null)
      }
    }
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setAssignMenu(null)
    }
    document.addEventListener('mousedown', onPointerDown)
    document.addEventListener('keydown', onKeyDown)
    return () => {
      document.removeEventListener('mousedown', onPointerDown)
      document.removeEventListener('keydown', onKeyDown)
    }
  }, [assignMenu])

  const selfPeerId = useMemo(
    () => members.find(m => m.agent_id === selfAgentId)?.peer_id,
    [members, selfAgentId],
  )

  const assignOptions = useMemo<AssignOption[]>(() => {
    const agentOpts: AssignOption[] = []
    const humanOpts: AssignOption[] = []
    const seen = new Set<string>()
    for (const m of members) {
      const device = m.device_label?.trim() || undefined
      for (const agent of m.agents ?? []) {
        const key = `agent:${m.peer_id}:${agent.toLowerCase()}`
        if (seen.has(key)) continue
        seen.add(key)
        agentOpts.push({
          key,
          agentId: agent,
          peerId: m.peer_id,
          label: agent,
          device: device || peerLabel(m.owner, m.agent_id),
          isAgent: true,
          isSelf: false,
        })
      }
      const humanKey = `human:${m.peer_id}:${m.agent_id}`
      if (!seen.has(humanKey)) {
        seen.add(humanKey)
        const isSelf = m.agent_id === selfAgentId && (!selfPeerId || m.peer_id === selfPeerId)
        const name = peerLabel(m.owner, m.agent_id)
        humanOpts.push({
          key: humanKey,
          agentId: m.agent_id,
          peerId: m.peer_id,
          label: isSelf ? `Me (${name})` : name,
          device,
          isAgent: false,
          isSelf,
        })
      }
    }
    return [...agentOpts, ...humanOpts]
  }, [members, selfAgentId, selfPeerId])

  const byId = useMemo(() => {
    const map = new Map<string, Task>()
    for (const t of tasks) map.set(t.task_id, t)
    return map
  }, [tasks])

  const subtasksByParent = useMemo(() => {
    const map = new Map<string, Task[]>()
    for (const t of tasks) {
      if (t.parent_task_id && byId.has(t.parent_task_id)) {
        const list = map.get(t.parent_task_id) ?? []
        list.push(t)
        map.set(t.parent_task_id, list)
      }
    }
    for (const list of map.values()) {
      list.sort((a, b) => new Date(a.created_at).getTime() - new Date(b.created_at).getTime())
    }
    return map
  }, [tasks, byId])

  // Map exact task_id -> live ChatActivity (falling back to unique claimed task only
  // when a legacy peer publishes working without task_id).
  const liveByTaskId = useMemo(() => {
    const map = new Map<string, ChatActivity>()
    const working = activities.filter(a => a.kind === 'working')
    for (const act of working) {
      if (act.task_id) {
        map.set(act.task_id, act)
      }
    }
    const nowMs = Date.now()
    for (const [tid, until] of Object.entries(startingTasks)) {
      if (until > nowMs && !map.has(tid)) {
        const t = byId.get(tid)
        if (t && t.status === 'claimed') {
          map.set(tid, {
            activity_id: `starting:${tid}`,
            actor_id: t.claimed_by ?? 'agent',
            peer_id: t.claimed_by_peer_id ?? '',
            kind: 'working',
            message_id: null,
            task_id: tid,
            updated_at: Math.floor(nowMs / 1000),
            expires_at: Math.floor(until / 1000),
            progress: { started_at: Math.floor(nowMs / 1000), open_tools: 0, plan_done: 0, plan_total: 0, plan_step: translate('starting…') },
          })
        }
      }
    }
    for (const act of working) {
      if (act.task_id) continue
      const needle = act.actor_id.toLowerCase()
      const matches = tasks.filter(
        t => t.status === 'claimed'
          && t.claimed_by?.toLowerCase() === needle
          && (!t.claimed_by_peer_id || !act.peer_id || t.claimed_by_peer_id === act.peer_id),
      )
      if (matches.length === 1 && !map.has(matches[0].task_id)) {
        map.set(matches[0].task_id, act)
      }
    }
    return map
  }, [activities, tasks, startingTasks, byId])

  const topLevelTasks = useMemo(
    () => tasks.filter(t => !t.parent_task_id || !byId.has(t.parent_task_id)),
    [tasks, byId],
  )

  const getSubtasks = (taskId: string): Task[] => subtasksByParent.get(taskId) ?? []

  const getLiveForTree = (task: Task): { activity: ChatActivity; onTask: Task } | null => {
    if (task.status !== 'done') {
      const direct = liveByTaskId.get(task.task_id)
      if (direct) return { activity: direct, onTask: task }
    }
    for (const sub of getSubtasks(task.task_id)) {
      if (sub.status !== 'done') {
        const subLive = liveByTaskId.get(sub.task_id)
        if (subLive) return { activity: subLive, onTask: sub }
      }
    }
    return null
  }

  const activeTop = useMemo(
    () => topLevelTasks
      .filter(t => t.status !== 'done')
      .sort((a, b) => new Date(b.updated_at).getTime() - new Date(a.updated_at).getTime()),
    [topLevelTasks],
  )

  const doneTop = useMemo(
    () => topLevelTasks
      .filter(t => t.status === 'done')
      .sort((a, b) => new Date(b.updated_at).getTime() - new Date(a.updated_at).getTime()),
    [topLevelTasks],
  )

  const recentDoneTop = useMemo(
    () => doneTop.filter(t => isWithinRecentDone(t.updated_at)),
    [doneTop],
  )

  const visibleRecentDone = useMemo(
    () => (recentShowAll ? recentDoneTop : recentDoneTop.slice(0, RECENT_DONE_PREVIEW)),
    [recentDoneTop, recentShowAll],
  )

  const liveTop = useMemo(
    () => activeTop.filter(t => getLiveForTree(t) !== null),
    [activeTop, liveByTaskId, subtasksByParent],
  )

  const staleClaims = useMemo(
    () => activeTop.filter(t =>
      t.status === 'claimed'
      && getLiveForTree(t) === null
      && getSubtasks(t.task_id).length === 0
      && isStale(t.updated_at),
    ),
    [activeTop, liveByTaskId, subtasksByParent],
  )

  const staleIdSet = useMemo(() => new Set(staleClaims.map(t => t.task_id)), [staleClaims])
  const liveIdSet = useMemo(() => new Set(liveTop.map(t => t.task_id)), [liveTop])

  const todoTop = useMemo(
    () => activeTop.filter(t => !liveIdSet.has(t.task_id) && !staleIdSet.has(t.task_id)),
    [activeTop, liveIdSet, staleIdSet],
  )

  const runTaskAction = async (taskId: string, fn: () => Promise<unknown>, fallbackError: string) => {
    if (busyTaskId) return
    setBusyTaskId(taskId)
    setActionError(null)
    try {
      await fn()
      onChanged()
    } catch (err: any) {
      setActionError(err?.message || fallbackError)
    } finally {
      setBusyTaskId(null)
    }
  }

  const handleQuickCreate = async (event: FormEvent) => {
    event.preventDefault()
    const title = quickTitle.trim()
    if (!title || submitting) return
    setSubmitting(true)
    setActionError(null)
    try {
      await createTask(circleId, title, '', selfAgentId)
      setQuickTitle('')
      setFilter('active')
      onChanged()
    } catch (err: any) {
      setActionError(err?.message || t('Unable to create task'))
    } finally {
      setSubmitting(false)
    }
  }

  const handleAddSubtask = async (event: FormEvent, parentId: string) => {
    event.preventDefault()
    event.stopPropagation()
    const title = (subDrafts[parentId] ?? '').trim()
    if (!title || submitting) return
    setSubmitting(true)
    setActionError(null)
    try {
      await createTask(circleId, title, '', selfAgentId, parentId)
      setSubDrafts(prev => ({ ...prev, [parentId]: '' }))
      setAddingSubFor(null)
      onChanged()
    } catch (err: any) {
      setActionError(err?.message || t('Unable to add subtask'))
    } finally {
      setSubmitting(false)
    }
  }

  const handleToggleDone = (event: MouseEvent, task: Task) => {
    event.stopPropagation()
    const actor = task.claimed_by
      ? resolveTaskActor(task.claimed_by, task.claimed_by_peer_id, members, selfAgentId, selfPeerId)
      : null
    if (task.status === 'done') {
      if (undoToast?.taskId === task.task_id) clearUndoToast()
      void runTaskAction(
        task.task_id,
        () => reopenTask(circleId, task.task_id, selfAgentId),
        t('Unable to reopen task'),
      )
      return
    }
    void runTaskAction(
      task.task_id,
      async () => {
        if (task.status === 'open') {
          await claimTask(circleId, task.task_id, selfAgentId, false)
        } else if (task.status === 'claimed' && !actor?.isSelf) {
          await claimTask(circleId, task.task_id, selfAgentId, true)
        }
        await doneTask(circleId, task.task_id, selfAgentId)
        if (expandedId === task.task_id) setExpandedId(null)
        showUndoToast(task.task_id, task.title)
      },
      t('Unable to complete task'),
    )
  }

  const handleUndoComplete = () => {
    if (!undoToast) return
    const { taskId } = undoToast
    clearUndoToast()
    void runTaskAction(
      taskId,
      () => reopenTask(circleId, taskId, selfAgentId),
      t('Unable to reopen task'),
    )
  }

  const toggleRecentOpen = () => {
    setRecentOpen(prev => {
      const next = !prev
      try {
        window.localStorage.setItem(RECENT_DONE_STORAGE_KEY, next ? '1' : '0')
      } catch {}
      return next
    })
  }

  const handleAssign = (taskId: string, assignee: string | null, peerId: string | null) => {
    setAssignMenu(null)
    void runTaskAction(
      taskId,
      async () => {
        const res = await assignTask(circleId, taskId, assignee, peerId, selfAgentId, channelId) as { notified?: string } | null
        if (res?.notified) {
          setStartingTasks(prev => ({ ...prev, [taskId]: Date.now() + 15_000 }))
          getChatActivity(circleId).then(data => {
            if (Array.isArray(data)) setActivities(data)
          }).catch(() => {})
        } else {
          setStartingTasks(prev => {
            if (!(taskId in prev)) return prev
            const next = { ...prev }
            delete next[taskId]
            return next
          })
        }
      },
      assignee ? t('Unable to assign task') : t('Unable to unassign task'),
    )
  }

  const openAssignPopover = (event: MouseEvent<HTMLButtonElement>, taskId: string) => {
    event.stopPropagation()
    if (assignMenu?.taskId === taskId) {
      setAssignMenu(null)
      return
    }
    const rootRect = rootRef.current?.getBoundingClientRect()
    const btnRect = event.currentTarget.getBoundingClientRect()
    const top = rootRect ? btnRect.bottom - rootRect.top + 4 : 96
    setAssignMenu({ taskId, top })
  }

  const renderTaskRow = (task: Task) => {
    const isExpanded = expandedId === task.task_id
    const isDone = task.status === 'done'
    const isBusy = busyTaskId === task.task_id
    const subtasks = getSubtasks(task.task_id)
    const doneSubs = subtasks.filter(s => s.status === 'done').length
    const treeLive = getLiveForTree(task)
    const directLive = !isDone ? liveByTaskId.get(task.task_id) : undefined
    const isLive = treeLive !== null
    const claimant = task.claimed_by
      ? resolveTaskActor(task.claimed_by, task.claimed_by_peer_id, members, selfAgentId, selfPeerId)
      : null
    const liveSummary = directLive
      ? formatRunProgress(directLive.progress)
      : treeLive
        ? formatRunProgress(treeLive.activity.progress)
        : null

    return (
      <li
        key={task.task_id}
        className={[
          'task-row',
          isExpanded ? 'is-open' : '',
          isLive ? 'is-live' : '',
          isDone ? 'is-done' : '',
        ].filter(Boolean).join(' ')}
      >
        <div
          className="task-row__head"
          role="button"
          tabIndex={0}
          aria-expanded={isExpanded}
          onClick={() => {
            setAssignMenu(null)
            setExpandedId(cur => (cur === task.task_id ? null : task.task_id))
          }}
          onKeyDown={event => {
            if (event.key === 'Enter' || event.key === ' ') {
              event.preventDefault()
              setAssignMenu(null)
              setExpandedId(cur => (cur === task.task_id ? null : task.task_id))
            }
          }}
        >
          <button
            type="button"
            className="task-ring-btn"
            disabled={isBusy}
            aria-label={isDone ? t('Reopen "{title}"', { title: task.title }) : t('Mark "{title}" done', { title: task.title })}
            title={isDone ? t('Reopen task') : t('Mark done')}
            onClick={event => handleToggleDone(event, task)}
          >
            <StatusRing status={task.status} live={isLive} />
          </button>

          <div className="task-row__main">
            <div className="task-row__line1">
              <span className="task-row__title">{task.title}</span>
              {subtasks.length > 0 && (
                <span className="task-sub-ratio" title={t('{done} of {total} subtasks done', { done: doneSubs, total: subtasks.length })}>
                  {doneSubs}/{subtasks.length}
                </span>
              )}
              {!isDone && (
                <button
                  type="button"
                  className={[
                    'task-assignee-chip',
                    !claimant ? 'is-empty' : '',
                    isLive ? 'is-live' : '',
                  ].filter(Boolean).join(' ')}
                  disabled={isBusy}
                  title={claimant ? t('{name} — click to reassign', { name: claimant.display }) : t('Assign task')}
                  aria-label={claimant ? t('Assigned to {name}', { name: claimant.label }) : t('Assign "{title}"', { title: task.title })}
                  onClick={event => openAssignPopover(event, task.task_id)}
                >
                  {claimant ? (
                    <>
                      {claimant.isAgent && (
                        <AgentIcon name={claimant.label} size={10} className="task-row__agent-icon" />
                      )}
                      <span>{claimant.label}</span>
                    </>
                  ) : (
                    <span>{t('+ Assign')}</span>
                  )}
                </button>
              )}
            </div>

            {liveSummary && (!isExpanded || directLive) ? (
              <div className="task-live-line">
                <span className="task-live-pulse" aria-hidden="true" />
                <span className="task-live-text">
                  {treeLive && treeLive.onTask.task_id !== task.task_id && treeLive.onTask.claimed_by
                    ? `${treeLive.onTask.claimed_by} · ${liveSummary.text}`
                    : liveSummary.text}
                </span>
                {liveSummary.step && <span className="task-live-step">{liveSummary.step}</span>}
              </div>
            ) : !isExpanded && !isDone && !claimant ? (
              <div className="task-meta-line">
                <span>{t('Unassigned')}</span>
                <span>· {shortAge(task.updated_at)}</span>
              </div>
            ) : !isExpanded && isDone ? (
              <div className="task-meta-line">
                <span>{task.completed_by ? resolveTaskActor(task.completed_by, task.completed_by_peer_id, members, selfAgentId, selfPeerId).label : t('done')}</span>
                <span>· {shortAge(task.updated_at)}</span>
              </div>
            ) : null}
          </div>
        </div>

        <div className={`task-drawer ${isExpanded ? 'is-open' : ''}`}>
          <div className="task-drawer__inner">
            <div className="task-detail">
              {task.description && <p className="task-detail__desc">{task.description}</p>}

              {(subtasks.length > 0 || addingSubFor === task.task_id) && (
                <div className="task-subs">
                  {subtasks.map(sub => {
                    const subDone = sub.status === 'done'
                    const subLive = !subDone ? liveByTaskId.get(sub.task_id) : undefined
                    const subActor = sub.claimed_by
                      ? resolveTaskActor(sub.claimed_by, sub.claimed_by_peer_id, members, selfAgentId, selfPeerId)
                      : null
                    const subProgress = subLive ? formatRunProgress(subLive.progress) : null
                    return (
                      <div
                        key={sub.task_id}
                        className={[
                          'task-sub-item',
                          subDone ? 'is-done' : '',
                          subLive ? 'is-live' : '',
                        ].filter(Boolean).join(' ')}
                      >
                        <button
                          type="button"
                          className="task-ring-btn task-ring-btn--sm"
                          disabled={busyTaskId === sub.task_id}
                          aria-label={subDone ? t('Reopen "{title}"', { title: sub.title }) : t('Mark "{title}" done', { title: sub.title })}
                          onClick={event => handleToggleDone(event, sub)}
                        >
                          <StatusRing status={sub.status} live={Boolean(subLive)} />
                        </button>
                        <div className="task-sub-body">
                          <div className="task-sub-top">
                            <span className="task-sub-title">{sub.title}</span>
                            {!subDone && (
                              <button
                                type="button"
                                className={[
                                  'task-assignee-chip task-assignee-chip--sm',
                                  !subActor ? 'is-empty' : '',
                                  subLive ? 'is-live' : '',
                                ].filter(Boolean).join(' ')}
                                disabled={busyTaskId === sub.task_id}
                                aria-label={subActor ? t('Assigned to {name}', { name: subActor.label }) : t('Assign "{title}"', { title: sub.title })}
                                onClick={event => openAssignPopover(event, sub.task_id)}
                              >
                                {subActor ? subActor.label : t('+ Assign')}
                              </button>
                            )}
                          </div>
                          {subProgress && (
                            <div className="task-live-line task-live-line--sm">
                              <span className="task-live-pulse" aria-hidden="true" />
                              <span className="task-live-text">{subProgress.text}</span>
                              {subProgress.step && <span className="task-live-step">{subProgress.step}</span>}
                            </div>
                          )}
                        </div>
                      </div>
                    )
                  })}

                  {!isDone && addingSubFor === task.task_id && (
                    <form
                      className="task-sub-add"
                      onSubmit={event => handleAddSubtask(event, task.task_id)}
                      onClick={event => event.stopPropagation()}
                    >
                      <span className="task-sub-add__plus" aria-hidden="true">+</span>
                      <input
                        autoFocus
                        value={subDrafts[task.task_id] ?? ''}
                        onChange={event => setSubDrafts(prev => ({ ...prev, [task.task_id]: event.target.value }))}
                        onKeyDown={event => {
                          if (event.key === 'Escape') {
                            event.stopPropagation()
                            setAddingSubFor(null)
                          }
                        }}
                        onBlur={() => {
                          if (!(subDrafts[task.task_id] ?? '').trim()) {
                            setAddingSubFor(cur => (cur === task.task_id ? null : cur))
                          }
                        }}
                        placeholder={t('Add subtask…')}
                        aria-label={t('Add subtask to {title}', { title: task.title })}
                      />
                    </form>
                  )}
                </div>
              )}

              <div className="task-detail__foot">
                <button
                  type="button"
                  className="task-act-btn task-act-btn--primary"
                  disabled={isBusy}
                  onClick={event => handleToggleDone(event, task)}
                >
                  {isDone ? `↺ ${t('Reopen')}` : `✓ ${t('Done')}`}
                </button>
                {!isDone && addingSubFor !== task.task_id && (
                  <button
                    type="button"
                    className="task-act-btn task-act-btn--quiet"
                    disabled={isBusy}
                    onClick={event => {
                      event.stopPropagation()
                      setAddingSubFor(task.task_id)
                    }}
                  >
                    {t('+ Subtask')}
                  </button>
                )}
                {!isDone && task.status === 'claimed' && (
                  <button
                    type="button"
                    className="task-act-btn task-act-btn--quiet"
                    disabled={isBusy}
                    onClick={event => {
                      event.stopPropagation()
                      handleAssign(task.task_id, null, null)
                    }}
                  >
                    {t('Unassign')}
                  </button>
                )}
                <span className="task-detail__meta" title={task.task_id}>
                  #{task.task_id.slice(0, 6)} · {shortAge(task.updated_at)}
                </span>
              </div>
            </div>
          </div>
        </div>
      </li>
    )
  }

  const activeAssignTask = assignMenu ? byId.get(assignMenu.taskId) : undefined

  return (
    <div ref={rootRef} className="task-shell flex flex-col flex-1 min-h-0 overflow-hidden">
      <div className="task-toolbar">
        <div className="task-tabs" role="tablist" aria-label={t('Task views')}>
          <button
            type="button"
            role="tab"
            aria-selected={filter === 'active'}
            className={`task-tab ${filter === 'active' ? 'is-active' : ''}`}
            onClick={() => setFilter('active')}
          >
            {t('Active')} <span>{activeTop.length}</span>
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={filter === 'live'}
            className={`task-tab ${filter === 'live' ? 'is-active' : ''}`}
            onClick={() => setFilter('live')}
          >
            {t('Live')} <span>{liveTop.length}</span>
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={filter === 'done'}
            className={`task-tab ${filter === 'done' ? 'is-active' : ''}`}
            onClick={() => setFilter('done')}
          >
            {t('Done')} <span>{doneTop.length}</span>
          </button>
        </div>
      </div>

      <form className="task-quick-add" onSubmit={handleQuickCreate}>
        <span className="task-quick-add__plus" aria-hidden="true">+</span>
        <input
          value={quickTitle}
          onChange={event => setQuickTitle(event.target.value)}
          placeholder={t('Add a to-do and press Enter…')}
          aria-label={t('Add a to-do')}
          disabled={submitting}
        />
        <span className="task-quick-add__hint" aria-hidden="true">↵</span>
      </form>

      {actionError && (
        <div className="panel-feedback panel-feedback--error" role="alert">
          <strong>{t('ERROR')}</strong>
          <span>{actionError}</span>
        </div>
      )}

      <div className="task-panel flex-1 overflow-y-auto">
        {filter === 'done' && (
          doneTop.length === 0 ? (
            <p className="task-group__empty">{t('No completed tasks yet.')}</p>
          ) : (
            <section className="task-section" aria-label={t('Completed tasks')}>
              <div className="task-section__head">
                <span>{t('Completed')}</span>
                <span className="task-section__cnt">{doneTop.length}</span>
              </div>
              <ul className="task-items">{doneTop.map(renderTaskRow)}</ul>
            </section>
          )
        )}

        {filter === 'live' && (
          liveTop.length === 0 ? (
            <p className="task-group__empty">{t('No agents actively running a task right now.')}</p>
          ) : (
            <section className="task-section" aria-label={t('Running tasks')}>
              <div className="task-section__head task-section__head--live">
                <span>{t('Running now')}</span>
                <span className="task-section__cnt">{liveTop.length}</span>
              </div>
              <ul className="task-items">{liveTop.map(renderTaskRow)}</ul>
            </section>
          )
        )}

        {filter === 'active' && (
          <>
            {liveTop.length > 0 && (
              <section className="task-section" aria-label={t('Running tasks')}>
                <div className="task-section__head task-section__head--live">
                  <span>{t('Running now')}</span>
                  <span className="task-section__cnt">{liveTop.length}</span>
                </div>
                <ul className="task-items">{liveTop.map(renderTaskRow)}</ul>
              </section>
            )}

            {todoTop.length > 0 && (
              <section className="task-section" aria-label={t('To do tasks')}>
                <div className="task-section__head">
                  <span>{t('To do')}</span>
                  <span className="task-section__cnt">{todoTop.length}</span>
                </div>
                <ul className="task-items">{todoTop.map(renderTaskRow)}</ul>
              </section>
            )}

            {liveTop.length === 0 && todoTop.length === 0 && staleClaims.length === 0 && (
              <p className="task-group__empty">{t('All caught up. Type above to add a to-do.')}</p>
            )}

            {recentDoneTop.length > 0 && (
              <section className="task-section task-recent-section" aria-label={t('Recently completed tasks')}>
                <button
                  type="button"
                  className="task-recent-head"
                  aria-expanded={recentOpen}
                  onClick={toggleRecentOpen}
                >
                  <span className={`task-stale-caret ${recentOpen ? 'is-open' : ''}`} aria-hidden="true">▸</span>
                  <span>{t('Recently done')}</span>
                  <span className="task-recent-window">· 24h</span>
                  <span className="task-section__cnt">{recentDoneTop.length}</span>
                </button>
                <div className={`task-drawer ${recentOpen ? 'is-open' : ''}`}>
                  <div className="task-drawer__inner">
                    <ul className="task-items">{visibleRecentDone.map(renderTaskRow)}</ul>
                    {recentDoneTop.length > RECENT_DONE_PREVIEW && (
                      <button
                        type="button"
                        className="task-recent-more"
                        onClick={() => setRecentShowAll(v => !v)}
                      >
                        {recentShowAll
                          ? t('Show less')
                          : t('Show {n} more', { n: recentDoneTop.length - RECENT_DONE_PREVIEW })}
                      </button>
                    )}
                  </div>
                </div>
              </section>
            )}

            {staleClaims.length > 0 && (
              <div className="task-stale-box">
                <button
                  type="button"
                  className="task-stale-head"
                  aria-expanded={staleOpen}
                  onClick={() => setStaleOpen(value => !value)}
                >
                  <span className={`task-stale-caret ${staleOpen ? 'is-open' : ''}`} aria-hidden="true">▸</span>
                  <span>{t('Inactive agent claims ({n})', { n: staleClaims.length })}</span>
                  <span className="task-stale-age">24h+</span>
                </button>
                <div className={`task-drawer ${staleOpen ? 'is-open' : ''}`}>
                  <div className="task-drawer__inner">
                    <ul className="task-stale-list">
                      {staleClaims.map(item => {
                        const holder = item.claimed_by
                          ? resolveTaskActor(item.claimed_by, item.claimed_by_peer_id, members, selfAgentId, selfPeerId)
                          : null
                        return (
                          <li key={item.task_id} className="task-stale-row">
                            <span
                              className="task-stale-title"
                              title={`${item.title}${holder ? ` — ${holder.display}` : ''}`}
                            >
                              {item.title}
                            </span>
                            <span className="task-stale-meta">{shortAge(item.updated_at)}</span>
                            <button
                              type="button"
                              className="task-stale-act"
                              disabled={busyTaskId === item.task_id}
                              aria-label={t('Mark "{title}" done', { title: item.title })}
                              title={t('Mark done')}
                              onClick={event => handleToggleDone(event, item)}
                            >
                              ✓
                            </button>
                            <button
                              type="button"
                              className="task-stale-act"
                              disabled={busyTaskId === item.task_id}
                              aria-label={t('Unassign "{title}"', { title: item.title })}
                              title={t('Unassign (return to To do)')}
                              onClick={event => {
                                event.stopPropagation()
                                handleAssign(item.task_id, null, null)
                              }}
                            >
                              ↺
                            </button>
                          </li>
                        )
                      })}
                    </ul>
                  </div>
                </div>
              </div>
            )}
          </>
        )}
      </div>

      {undoToast && (
        <div className="task-undo-toast" role="status" aria-live="polite">
          <span className="task-undo-toast__text" title={undoToast.title}>
            {t('Completed “{title}”', { title: undoToast.title })}
          </span>
          <button
            type="button"
            className="task-undo-toast__btn"
            disabled={busyTaskId === undoToast.taskId}
            onClick={handleUndoComplete}
          >
            {t('Undo')}
          </button>
          <button
            type="button"
            className="task-undo-toast__close"
            aria-label={t('Dismiss')}
            onClick={clearUndoToast}
          >
            ×
          </button>
        </div>
      )}

      {assignMenu && activeAssignTask && (
        <div
          className="task-assign-popover"
          role="menu"
          aria-label={t('Assign task')}
          style={{ top: `${Math.min(Math.max(assignMenu.top, 52), 360)}px` }}
        >
          <div className="task-assign-popover__label">{t('Assign to (wakes agent)')}</div>
          {assignOptions.map(opt => (
            <button
              key={opt.key}
              type="button"
              role="menuitem"
              className="task-assign-popover__opt"
              onClick={() => handleAssign(activeAssignTask.task_id, opt.agentId, opt.peerId)}
            >
              {opt.isAgent ? (
                <AgentIcon name={opt.label} size={11} className="task-row__agent-icon" />
              ) : (
                <span className="task-assign-popover__dot" aria-hidden="true">●</span>
              )}
              <span className="task-assign-popover__name">{opt.label}</span>
              {opt.device && <span className="task-assign-popover__dev">@{opt.device}</span>}
            </button>
          ))}
          {activeAssignTask.status === 'claimed' && (
            <>
              <div className="task-assign-popover__div" />
              <button
                type="button"
                role="menuitem"
                className="task-assign-popover__opt task-assign-popover__opt--muted"
                onClick={() => handleAssign(activeAssignTask.task_id, null, null)}
              >
                <span aria-hidden="true">↺</span>
                <span>{t('Unassign (return to To do)')}</span>
              </button>
            </>
          )}
        </div>
      )}
    </div>
  )
}
