import { describe, expect, it } from 'vitest'
import { render } from '@testing-library/react'
import UserAvatar from '../UserAvatar'
import { resolveUserIdentity } from '../../lib/userIdentity'

const avatar = (node: React.ReactNode) => render(<>{node}</>).container.querySelector('.user-avatar') as HTMLElement

describe('UserAvatar', () => {
  it('shows one initial in the ink the owner resolves to', () => {
    const root = avatar(<UserAvatar owner="ness-su" size={20} />)
    const { inkLight, inkDark } = resolveUserIdentity('ness-su')
    expect(root.textContent).toBe('N')
    expect(root.style.getPropertyValue('--user-ink')).toBe(inkLight)
    expect(root.style.getPropertyValue('--user-ink-dark')).toBe(inkDark)
    expect(root.style.getPropertyValue('--user-avatar-size')).toBe('20px')
  })

  it('keeps the ink the caller already resolved', () => {
    const root = avatar(<UserAvatar owner="ness-su" inkLight="#123456" inkDark="#abcdef" />)
    expect(root.style.getPropertyValue('--user-ink')).toBe('#123456')
  })
})
