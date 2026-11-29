import { describe, expect, it } from 'vitest'
import {
  USER_COMBINATION_COUNT,
  resolveUserIdentity,
  sortedOwnersFromMembers,
  userInitials,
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

  it('derives clean 1-2 glyph initials across Latin, multi-part, and CJK handles', () => {
    expect(userInitials('suzy')).toBe('SU')
    expect(userInitials('ness-su')).toBe('NS')
    expect(userInitials('alice.smith')).toBe('AS')
    expect(userInitials('池一舟')).toBe('池')
    expect(userInitials('池 一舟')).toBe('池')
    expect(userInitials('   ')).toBe('·')
  })

  it('normalizes empty and overlong owners identically via sortedOwnersFromMembers', () => {
    const owners = sortedOwnersFromMembers([
      { owner: '', agent_id: 'anon-AbCdEfGhIjKlMnOp' },
      { owner: 'x'.repeat(50), agent_id: 'long-1234567890abcdef' },
      { owner: 'Suzy', agent_id: 'suzy-mac' },
    ])
    expect(owners).toContain('suzy')
    expect(owners).toHaveLength(3)
    expect(owners.every(o => o.length > 0 && o.length <= 40)).toBe(true)
  })
})
