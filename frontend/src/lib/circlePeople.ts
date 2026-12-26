import { useSyncExternalStore } from 'react'

/** The Circle on screen and its people (one entry each: are they online), for the mark that dialogs open with. */
export interface CirclePeople { circleId: string | null; people: boolean[] }

let current: CirclePeople = { circleId: null, people: [] }
const listeners = new Set<() => void>()

export function setCirclePeople(next: CirclePeople) {
  if (next.circleId === current.circleId && next.people.join() === current.people.join()) return
  current = next
  listeners.forEach(listener => listener())
}
const subscribe = (listener: () => void) => { listeners.add(listener); return () => { listeners.delete(listener) } }
export const useCirclePeople = () => useSyncExternalStore(subscribe, () => current)
