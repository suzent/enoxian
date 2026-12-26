import { useEffect, useId, useLayoutEffect, useRef, type ReactNode } from 'react'
import { X } from 'lucide-react'
import { createPortal } from 'react-dom'
import { useT } from '../../i18n'
import { useCirclePeople } from '../../lib/circlePeople'
import { layDialogField } from '../../lib/dialogField'
import CircleMark from '../CircleMark'
import HalftoneButton from './HalftoneButton'
import HoldButton from './HoldButton'

const stack: symbol[] = []
let rootBefore: { element: HTMLElement; inert: boolean } | null = null
const focusable = 'button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), a[href], [tabindex="0"]'

/** What a dialog opens with: the Circle on screen, an empty ring for one still to be made, or nothing. */
export type DialogMark = 'circle' | 'new' | 'none'

export function DialogHead({ mark, danger }: { mark: DialogMark; danger?: boolean }) {
  const { circleId, people } = useCirclePeople()
  if (mark === 'none') return null
  const known = mark === 'circle' && circleId
  return <CircleMark circleId={known ? circleId : null} people={known && people.length ? people : [true]} danger={danger} />
}

/** The backdrop every dialog sits on, with the dot field behind it. */
export function DialogBackdrop({ children, onClick }: { children: ReactNode; onClick?: () => void }) {
  const backdrop = useRef<HTMLDivElement>(null)
  useLayoutEffect(() => backdrop.current ? layDialogField(backdrop.current) : undefined, [])
  return <div ref={backdrop} className="ritual-modal-backdrop" onClick={event => { if (event.target === event.currentTarget) onClick?.() }}>{children}</div>
}

/** Shared modal behavior, including nested confirmations and focus restoration. */
export default function Dialog({ title, children, onClose, className = '', mark = 'circle', danger }: {
  title: string; children: ReactNode; onClose: () => void; className?: string; mark?: DialogMark; danger?: boolean
}) {
  const t = useT()
  const panel = useRef<HTMLDivElement>(null)
  const close = useRef(onClose)
  close.current = onClose
  const titleId = useId()
  useEffect(() => {
    const entry = Symbol()
    if (stack.length === 0) {
      const root = document.getElementById('root')
      if (root) { rootBefore = { element: root, inert: root.inert }; root.inert = true }
    }
    stack.push(entry)
    // Portaled menus stay interactive; the app and any underlying dialog do not.
    const background = [...document.querySelectorAll<HTMLElement>('[role="dialog"]')]
      .filter((el): el is HTMLElement => !!el && el !== panel.current && !el.contains(panel.current))
    const inertBefore = background.map(el => el.inert)
    background.forEach(el => { el.inert = true })
    const previous = document.activeElement as HTMLElement | null
    panel.current?.focus()
    const keydown = (event: KeyboardEvent) => {
      if (stack[stack.length - 1] !== entry || event.defaultPrevented) return
      if (event.key === 'Escape') {
        event.preventDefault()
        event.stopPropagation()
        close.current()
      }
      if (event.key === 'Tab') {
        const items = Array.from(panel.current?.querySelectorAll<HTMLElement>(focusable) ?? [])
          .filter(el => !el.closest('[hidden]') && el.getClientRects().length > 0)
        const first = items[0], last = items[items.length - 1]
        if (!first) { event.preventDefault(); panel.current?.focus(); return }
        if (event.shiftKey && (document.activeElement === first || document.activeElement === panel.current)) {
          event.preventDefault(); last?.focus()
        } else if (!event.shiftKey && (document.activeElement === last || !panel.current?.contains(document.activeElement))) {
          event.preventDefault(); first.focus()
        }
      }
    }
    document.addEventListener('keydown', keydown)
    return () => {
      stack.splice(stack.indexOf(entry), 1)
      document.removeEventListener('keydown', keydown)
      if (stack.length === 0 && rootBefore) { rootBefore.element.inert = rootBefore.inert; rootBefore = null }
      background.forEach((el, index) => { el.inert = inertBefore[index] })
      if (previous?.isConnected) previous.focus()
    }
  }, [])
  return createPortal(
    <DialogBackdrop onClick={onClose}>
      <div ref={panel} role="dialog" aria-modal="true" aria-labelledby={titleId} tabIndex={-1}
        className={`ritual-panel sys-window ${className}`}>
        <DialogHead mark={mark} danger={danger} />
        <button type="button" onClick={onClose} className="ritual-panel__close" aria-label={t('Close')}><X size={16} /></button>
        <div id={titleId} className="ritual-panel__header">{title}</div>
        {children}
      </div>
    </DialogBackdrop>, document.body,
  )
}

export function ConfirmDialog({ title, children, onConfirm, onClose, confirmLabel, confirmDisabled = false, hold, danger }: {
  title: string; children: ReactNode; onConfirm: () => void; onClose: () => void; confirmLabel?: string; confirmDisabled?: boolean
  /** Ask for a press and hold: only for what cannot be undone. */
  hold?: boolean
  danger?: boolean
}) {
  const t = useT()
  return <Dialog title={title} onClose={onClose} className="settings-confirm" danger={danger || hold}>
    <div className="ritual-panel__body">
      <div className="settings-confirm__copy">{children}</div>
      <div className="ritual-actions">
        <button type="button" className="ritual-btn ritual-btn--secondary" onClick={onClose}>{t('Cancel')}</button>
        {hold
          ? <HoldButton className="ritual-btn ritual-btn--primary" onConfirm={onConfirm} disabled={confirmDisabled} label={confirmLabel ?? t('Hold to continue')} />
          : <HalftoneButton className="ritual-btn ritual-btn--primary" onClick={onConfirm} disabled={confirmDisabled}>{confirmLabel ?? t('Continue')}</HalftoneButton>}
      </div>
    </div>
  </Dialog>
}
