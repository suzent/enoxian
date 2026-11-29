import { describe, expect, it } from 'vitest'
import {
  USER_COMBINATION_COUNT,
  resolveUserIdentity,
} from '../userIdentity'

describe('userIdentity', () => {
  it('assigns the exact same color and shape to a user across Circles and viewers', () => {
    const a = resolveUserIdentity('suzy', ['alice', 'suzy'])
    const b = resolveUserIdentity('suzy', ['bob', 'suzy', 'zoe'])
    const solo = resolveUserIdentity('suzy')
    expect(a).toEqual(solo)
    expect(b).toEqual(solo)
  })

  it('produces 90 unique coprime (ink, shape) combinations and resolves exact 1-in-90 collisions', () => {
    expect(USER_COMBINATION_COUNT).toBe(90)
    const owners = Array.from({ length: 90 }, (_, i) => `user-${String(i).padStart(2, '0')}`).sort()
    const assigned = owners.map(u => resolveUserIdentity(u, owners))
    const pairs = new Set(assigned.map(a => `${a.inkLight}|${a.shape}`))
    expect(pairs.size).toBe(90)
  })
})
