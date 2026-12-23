import { beforeEach, describe, expect, it } from 'vitest'
import {
  consumeLaunchRevealSession,
  isLaunchRevealEnabled,
  markLaunchRevealShown,
  setLaunchRevealEnabled,
} from '../launchReveal'

describe('launchReveal preferences', () => {
  beforeEach(() => {
    localStorage.clear()
    sessionStorage.clear()
  })

  it('is enabled by default and fires at most once per tab session', () => {
    expect(isLaunchRevealEnabled()).toBe(true)
    expect(consumeLaunchRevealSession()).toBe(true)
    expect(consumeLaunchRevealSession()).toBe(false)
  })

  it('respects opt-out preference persisted in localStorage', () => {
    setLaunchRevealEnabled(false)
    expect(isLaunchRevealEnabled()).toBe(false)
    expect(consumeLaunchRevealSession()).toBe(false)

    setLaunchRevealEnabled(true)
    expect(isLaunchRevealEnabled()).toBe(true)
    expect(consumeLaunchRevealSession()).toBe(true)
  })

  it('suppresses launch reveal after LandingPage already played the full arrival', () => {
    markLaunchRevealShown()
    expect(consumeLaunchRevealSession()).toBe(false)
  })
})
