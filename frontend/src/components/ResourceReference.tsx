import { useEffect, useRef, useState } from 'react'
import { getFiles, getTasks } from '../api'
import { useApp } from '../context/AppContext'
import { FileQuickView } from './FileQuickView'
import type { Task } from '../types'
import { useT } from '../i18n'

export default function ResourceReference({ reference, onClose }: { reference: string; onClose: () => void }) {
  const t = useT()
  const { activeCircleId } = useApp()
  const dialog = useRef<HTMLDialogElement>(null)
  const [task, setTask] = useState<Task>()
  const [path, setPath] = useState('')
  const [message, setMessage] = useState(() => t('Loading…'))
  useEffect(() => { dialog.current?.showModal() }, [])
  useEffect(() => {
    if (!activeCircleId) return
    let current = true
    async function load(id: string) {
      try {
        const key = decodeURIComponent(reference.slice(reference.indexOf(':') + 1))
        if (reference.startsWith('file:')) {
          if (!(await getFiles(id)).includes(key)) throw new Error()
          if (current) setPath(key)
        } else {
          const found = (await getTasks(id)).find(t => t.task_id === key)
          if (!found) throw new Error()
          if (current) setTask(found)
        }
      } catch { if (current) setMessage(t('This reference is unavailable in this Circle.')) }
    }
    void load(activeCircleId)
    return () => { current = false }
  }, [reference, activeCircleId])
  return <dialog ref={dialog} className="composer-detail" aria-label={t('Circle reference')} onCancel={onClose}>
    <button autoFocus className="enox-btn" onClick={onClose}>{t('Close')}</button>
    {task ? <><h3>{task.title}</h3><small>{task.status} · {task.task_id}</small><p>{task.description}</p></>
      : path ? <FileQuickView full filePath={path} onClose={onClose} /> : <p role="status">{message}</p>}
  </dialog>
}
