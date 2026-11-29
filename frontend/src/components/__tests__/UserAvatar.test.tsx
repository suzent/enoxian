import { render } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import UserAvatar from '../UserAvatar'
import { USER_SHAPES, resolveUserIdentity } from '../../lib/userIdentity'

describe('UserAvatar', () => {
  it('renders every one of the 10 geometric contour shapes with centered initials', () => {
    for (const shape of USER_SHAPES) {
      const { container, unmount } = render(
        <UserAvatar
          owner="suzy"
          shape={shape}
          inkLight="#2b547e"
          inkDark="#7aa7d6"
          size={30}
        />,
      )
      const root = container.querySelector('.user-avatar') as HTMLElement
      expect(root).not.toBeNull()
      expect(root.getAttribute('data-shape')).toBe(shape)
      expect(root.querySelector('svg.user-avatar__frame')?.firstElementChild).not.toBeNull()
      expect(root.textContent).toBe('SU')
      if (shape.endsWith('-hollow')) {
        expect(root.classList.contains('user-avatar--hollow')).toBe(true)
      }
      unmount()
    }
  })

  it('automatically resolves the deterministic owner identity when shape/ink are omitted', () => {
    const expected = resolveUserIdentity('ness-su')
    const { container } = render(<UserAvatar owner="ness-su" size={20} />)
    const root = container.querySelector('.user-avatar') as HTMLElement
    expect(root.getAttribute('data-shape')).toBe(expected.shape)
    expect(root.style.getPropertyValue('--user-ink')).toBe(expected.inkLight)
    expect(root.style.getPropertyValue('--user-ink-dark')).toBe(expected.inkDark)
    expect(root.textContent).toBe('NS')
  })
})
