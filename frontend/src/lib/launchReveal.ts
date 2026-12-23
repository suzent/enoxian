/**
 * Browser preference and per-session guard for the lightweight HD celestial
 * identity reveal shown on app launch (uses pure Canvas 2D, never three.js).
 */
const PREF_KEY = 'enoxian.launchReveal'
const SESSION_KEY = 'enoxian.launchRevealShown'

export function isLaunchRevealEnabled(): boolean {
  try {
    return localStorage.getItem(PREF_KEY) !== 'off'
  } catch {
    return true
  }
}

export function setLaunchRevealEnabled(enabled: boolean): void {
  try {
    if (enabled) localStorage.removeItem(PREF_KEY)
    else localStorage.setItem(PREF_KEY, 'off')
  } catch {}
}

/** Mark the reveal as already shown in this browser tab session. */
export function markLaunchRevealShown(): void {
  try {
    sessionStorage.setItem(SESSION_KEY, '1')
  } catch {}
}

/** Returns true at most once per tab session when the preference is enabled. */
export function consumeLaunchRevealSession(): boolean {
  if (!isLaunchRevealEnabled()) return false
  try {
    if (sessionStorage.getItem(SESSION_KEY) === '1') return false
    sessionStorage.setItem(SESSION_KEY, '1')
    return true
  } catch {
    return false
  }
}
