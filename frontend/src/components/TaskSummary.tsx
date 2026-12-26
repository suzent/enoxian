import type { Task } from '../types'
import { getLocale, useT } from '../i18n'
import { DotBar } from './DotStatus'

const DAYS = 7, ROWS = 5

/** Tasks finished on each of the last seven days, today last. */
export function doneByDay(tasks: readonly Task[], today = new Date()): { day: Date; count: number }[] {
  return Array.from({ length: DAYS }, (_, i) => {
    const day = new Date(today.getFullYear(), today.getMonth(), today.getDate() - (DAYS - 1) + i)
    return { day, count: tasks.filter(task => task.status === 'done' && new Date(task.updated_at).toDateString() === day.toDateString()).length }
  })
}

interface Props {
  tasks: Task[]
  /** Tasks an agent is working on now, and how many agents that is. */
  running: number
  agents: number
  /** Tasks still to do. */
  open: number
  /** Steps done over steps planned across running tasks, 0 to 1. */
  progress?: number
}

/** Head of the tasks panel: what runs now, and what got finished this week as one block of dots per task. */
export default function TaskSummary({ tasks, running, agents, open, progress }: Props) {
  const t = useT()
  const live = running > 0, week = doneByDay(tasks), most = Math.max(...week.map(d => d.count))
  const total = week.reduce((sum, d) => sum + d.count, 0), scale = Math.max(1, most / ROWS)
  const name = (day: Date, weekday: 'narrow' | 'long') => day.toLocaleDateString(getLocale(), { weekday })
  return (
    <section className="task-overview">
      <p className={`hero__label${live ? ' is-live' : ''}`}>{live ? t('RUNNING · {n} AGENTS', { n: agents }) : t('NO TASK RUNNING')}</p>
      <h3 className="hero__title">
        {live ? t('{n} tasks in progress', { n: running }) : open ? t('{n} tasks to do', { n: open }) : t('Nothing left to do')}
      </h3>
      {live && progress !== undefined && (
        <div className="hero__meter"><DotBar value={progress} thick live /><span>{Math.round(progress * 100)}%</span></div>
      )}
      {total > 0 && (
        <div className="task-week">
          <p>{t('Done in 7 days')}<b>{total}</b></p>
          <ol>
            {week.map(({ day, count }, i) => (
              <li key={i} className={i === DAYS - 1 ? 'is-today' : undefined} title={`${name(day, 'long')} · ${count}`}>
                <span aria-hidden="true">{Array.from({ length: Math.ceil(count / scale) }, (_, n) => <i key={n} />)}</span>
                <small>{i === DAYS - 1 ? t('Today') : name(day, 'narrow')}</small>
                <span className="sr-only">{count}</span>
              </li>
            ))}
          </ol>
        </div>
      )}
    </section>
  )
}
