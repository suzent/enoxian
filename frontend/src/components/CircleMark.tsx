import { useEffect, useRef } from 'react'
import { circleHalftone } from '../lib/circleHalftone'

interface Props {
  /** Null for a Circle still to be made: an empty ring. */
  circleId: string | null
  /** One entry per member: whether they are online. */
  people: boolean[]
  /** Pulses travel along the orbit while work runs. */
  running?: boolean
  /** The people in red: what the dialog does cannot be undone. */
  danger?: boolean
}

/** The Circle's own mark with its members in orbit: green is online, hollow grey is not. */
export default function CircleMark({ circleId, people, running, danger }: Props) {
  const canvas = useRef<HTMLCanvasElement>(null)
  const key = people.map(Number).join('')
  useEffect(() => canvas.current
    ? circleHalftone(canvas.current, { id: circleId, members: [...key].map(c => c === '1'), running, danger })
    : undefined, [circleId, key, running, danger])
  return <canvas ref={canvas} className="dot-circle" aria-hidden="true" />
}
