import { render, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const getAgentIcons = vi.fn(async () => ({ icons: { claude: 'claude-acp', suzent: 'suzent', broken: 'gone' } }))
vi.mock('../../api', () => ({
  getAgentIcons,
  agentIconUrl: (id: string) => `/api/agent-icons/${id}.svg`,
}))

// jsdom never loads images; this one loads every icon but `gone`.
class FakeImage {
  onload: (() => void) | null = null
  onerror: (() => void) | null = null
  set src(url: string) {
    setTimeout(() => (url.includes('/gone.') ? this.onerror?.() : this.onload?.()))
  }
}

describe('AgentIcon', () => {
  beforeEach(() => { vi.stubGlobal('Image', FakeImage) })
  afterEach(() => { vi.unstubAllGlobals() })

  it('shows a handle’s registry logo as a mask, including device-qualified labels', async () => {
    const { default: AgentIcon } = await import('../AgentIcon')
    const { default: AgentAvatar } = await import('../AgentAvatar')
    const { container } = render(
      <>
        <AgentIcon name="@Claude" />
        <AgentIcon name="suzent on macbook-pro" />
        <AgentIcon name="suzy@macbook-pro › suzent" />
        <AgentIcon name="suzy/macbook-pro/claude" />
        <AgentAvatar identity="suzent" />
      </>,
    )
    await waitFor(() => expect(container.querySelectorAll('.agent-icon')).toHaveLength(5))
    const icons = Array.from(container.querySelectorAll<HTMLElement>('.agent-icon'))
    expect(icons.map(el => el.dataset.icon)).toEqual(['claude-acp', 'suzent', 'suzent', 'claude-acp', 'suzent'])
    expect(icons[0].getAttribute('style')).toContain('/api/agent-icons/claude-acp.svg')
  })

  it('keeps the generic bot for unknown handles and icons that fail to load', async () => {
    const { default: AgentIcon } = await import('../AgentIcon')
    const { container } = render(<><AgentIcon name="my-own-agent" /><AgentIcon name="broken" /></>)
    await new Promise(resolve => setTimeout(resolve, 20))
    expect(container.querySelector('.agent-icon')).toBeNull()
    expect(container.querySelectorAll('svg.lucide-bot')).toHaveLength(2)
  })
})
