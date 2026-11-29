export type UserShape =
  | 'diamond'
  | 'triangle-up'
  | 'square'
  | 'circle'
  | 'triangle-down'
  | 'diamond-hollow'
  | 'square-hollow'
  | 'circle-hollow'
  | 'cross'
  | 'hexagon'

export interface MineralInk {
  name: string
  light: string
  dark: string
}

/**
 * 9 low-saturation archival fountain-pen inks (Obsidian + 8 mineral inks).
 */
export const USER_INKS: readonly MineralInk[] = [
  { name: 'obsidian',   light: 'var(--fg-obsidian)', dark: 'var(--fg-obsidian)' },
  { name: 'terracotta', light: '#8f3d27',            dark: '#e08b72' },
  { name: 'prussian',   light: '#2b547e',            dark: '#7aa7d6' },
  { name: 'cypress',    light: '#2b6146',            dark: '#73b893' },
  { name: 'damson',     light: '#6b3b70',            dark: '#c48bc9' },
  { name: 'umber',      light: '#7a531c',            dark: '#d4a862' },
  { name: 'petrol',     light: '#1f5e6b',            dark: '#6cb8c7' },
  { name: 'carmine',    light: '#85314b',            dark: '#db819b' },
  { name: 'indigo',     light: '#43487a',            dark: '#969cd6' },
] as const

/**
 * 10 primary geometric shapes.
 * Because `gcd(9, 10) = 1` (coprime), slot `0..89` maps to `9 × 10 = 90`
 * completely unique `(ink, shape)` pairs.
 */
export const USER_SHAPES: readonly UserShape[] = [
  'diamond',
  'triangle-up',
  'square',
  'circle',
  'triangle-down',
  'diamond-hollow',
  'square-hollow',
  'circle-hollow',
  'cross',
  'hexagon',
] as const

export const USER_COMBINATION_COUNT = USER_INKS.length * USER_SHAPES.length // 90

export interface UserVisualIdentity {
  shape: UserShape
  inkLight: string
  inkDark: string
}

/** FNV-1a + Murmur3 fmix32 avalanche so even short handles disperse evenly across 0..89. */
export function hashOwnerSlot(owner: string): number {
  let h = 2166136261
  for (const ch of owner.toLowerCase().trim()) {
    h = Math.imul(h ^ ch.charCodeAt(0), 16777619) >>> 0
  }
  h ^= h >>> 16
  h = Math.imul(h, 0x85ebca6b) >>> 0
  h ^= h >>> 13
  h = Math.imul(h, 0xc2b2ae35) >>> 0
  h ^= h >>> 16
  return (h >>> 0) % USER_COMBINATION_COUNT
}

/**
 * Globally deterministic `(shape, ink)` dual-encoded identity for any user.
 *
 * Every user maps directly from their `owner` handle (`hashOwnerSlot(owner)`),
 * so every participant sees the exact same color and shape for the same person
 * across all devices and all Circles. Only if two owners in `sortedOwners`
 * collide on the exact same 1-in-90 slot does the later owner step to `(s + 1) % 90`.
 */
export function resolveUserIdentity(
  owner: string,
  sortedOwners: readonly string[] = [],
): UserVisualIdentity {
  const normalized = owner.toLowerCase().trim()
  let slot = hashOwnerSlot(normalized)

  if (sortedOwners.length > 1 && sortedOwners.includes(normalized)) {
    const taken = new Set<number>()
    for (const memberOwner of sortedOwners) {
      let s = hashOwnerSlot(memberOwner)
      if (taken.size < USER_COMBINATION_COUNT) {
        while (taken.has(s)) s = (s + 1) % USER_COMBINATION_COUNT
      }
      if (memberOwner === normalized) {
        slot = s
        break
      }
      taken.add(s)
    }
  }

  const ink = USER_INKS[slot % USER_INKS.length]
  const shape = USER_SHAPES[slot % USER_SHAPES.length]
  return {
    shape,
    inkLight: ink.light,
    inkDark: ink.dark,
  }
}
