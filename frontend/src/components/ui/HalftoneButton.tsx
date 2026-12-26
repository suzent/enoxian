import { useEffect, useRef, type ButtonHTMLAttributes } from 'react'
import { halftoneButton, type HalftoneButton as Halftone } from '../../lib/halftoneButton'

interface Props extends ButtonHTMLAttributes<HTMLButtonElement> {
  /** The action is running: the button stays filled. */
  busy?: boolean
  /** A quiet dotted frame that never fills, for a control that shows work in progress. */
  frame?: boolean
  /** Draw the dots. Off, this is a plain button. */
  dots?: boolean
}

/** The one main action of a dialog. Everything else is a plain button. */
export default function HalftoneButton({ busy = false, frame = false, dots = true, className = '', children, ...props }: Props) {
  const button = useRef<HTMLButtonElement>(null), canvas = useRef<HTMLCanvasElement>(null), halftone = useRef<Halftone>(null)
  useEffect(() => {
    if (!dots || !button.current || !canvas.current) return
    const drawing = halftone.current = halftoneButton(button.current, canvas.current, { frame })
    return () => { drawing.dispose(); halftone.current = null }
  }, [dots, frame])
  useEffect(() => { halftone.current?.setBusy(busy) }, [busy, dots, children])
  return (
    <button ref={button} type="button" {...props} aria-busy={busy || undefined} className={`${dots ? 'halftone ' : ''}${className}`}>
      {dots && <canvas ref={canvas} className="halftone-dots" aria-hidden="true" />}
      {children}
    </button>
  )
}
