import { describe, it, expect } from 'vitest'
import { render, screen } from '@testing-library/react'
import ProjectLinks, { ENOXIAN_GITHUB_URL, ENOXIAN_WEBSITE_URL } from '../ProjectLinks'

describe('ProjectLinks', () => {
  it('links to the website and the GitHub repo in a new tab', () => {
    render(<ProjectLinks />)
    const site = screen.getByRole('link', { name: /enoxian\.com/ })
    const star = screen.getByRole('link', { name: /star on github/i })
    expect(site.getAttribute('href')).toBe(ENOXIAN_WEBSITE_URL)
    expect(star.getAttribute('href')).toBe(ENOXIAN_GITHUB_URL)
    for (const link of [site, star]) {
      expect(link.getAttribute('target')).toBe('_blank')
      expect(link.getAttribute('rel')).toContain('noopener')
    }
  })
})
