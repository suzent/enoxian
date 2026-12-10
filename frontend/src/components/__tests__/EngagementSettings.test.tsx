/**
 * Engagement settings at two scopes.
 *
 * The thing worth testing is the scoping: an inherited setting must be
 * visibly inherited, and editing it must write to the scope you are looking
 * at — changing the wrong scope is the failure this UI exists to prevent.
 */
import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest'
import { render, screen, fireEvent } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import EngagementSettings from '../EngagementSettings'
import type { CircleSettingsView, SettingsView } from '../../types'

const GLOBAL: SettingsView = {
  reaction: 'push',
  engagement_window_secs: 180,
  ambient: [],
  max_relay_turns: 20,
}

function circle(over: CircleSettingsView['overrides'] = {}): CircleSettingsView {
  return {
    circle_id: 'c1',
    overrides: over,
    effective: { ...GLOBAL, ...over },
  }
}

let confirmSpy: ReturnType<typeof vi.spyOn>
beforeEach(() => { confirmSpy = vi.spyOn(window, 'confirm').mockReturnValue(true) })
afterEach(() => { confirmSpy.mockRestore() })

describe('global scope', () => {
  it('shows no inherit badges — there is nothing above it', () => {
    render(
      <EngagementSettings agentNames={['claude']} global={GLOBAL} circle={null}
        scope="global" busy={false} onChange={vi.fn()} />,
    )
    expect(screen.queryByText('Using default')).toBeNull()
    expect(screen.queryByRole('button', { name: 'Use default' })).toBeNull()
  })

  it('edits write to the global scope', async () => {
    const onChange = vi.fn()
    render(
      <EngagementSettings agentNames={['claude']} global={GLOBAL} circle={null}
        scope="global" busy={false} onChange={onChange} />,
    )
    // One change event: the input is controlled and this parent does not feed
    // the new value back, so typing would assert on intermediate states.
    fireEvent.change(screen.getByLabelText('Maximum agent turns in one chain'), {
      target: { value: '6' },
    })
    expect(onChange).not.toHaveBeenCalled()
    fireEvent.blur(screen.getByLabelText('Maximum agent turns in one chain'))
    expect(onChange).toHaveBeenLastCalledWith({ max_relay_turns: 6 })
  })
})

describe('circle scope', () => {
  it('marks a setting the Circle does not override, while still showing its value', () => {
    render(
      <EngagementSettings agentNames={['claude']} global={GLOBAL} circle={circle()}
        scope="circle" busy={false} onChange={vi.fn()} />,
    )
    // Eight generic settings plus the explicit Warden scope indicator.
    expect(screen.getAllByText('Using default')).toHaveLength(8)
    // And the inherited value is visible, not hidden.
    expect(screen.getByLabelText('Follow-up window in seconds')).toHaveValue(180)
  })

  it('offers a reset only for settings this Circle actually overrides', () => {
    render(
      <EngagementSettings agentNames={['claude']} global={GLOBAL}
        circle={circle({ engagement_window_secs: 0 })}
        scope="circle" busy={false} onChange={vi.fn()} />,
    )
    expect(screen.getAllByRole('button', { name: 'Use default' })).toHaveLength(1)
    expect(screen.getAllByText('Using default')).toHaveLength(7)
  })

  it('reset clears the override rather than writing a value', async () => {
    // null is "inherit again"; 0 would be "override with off". Collapsing them
    // would quietly pin the Circle to whatever it happened to show.
    const onChange = vi.fn()
    render(
      <EngagementSettings agentNames={['claude']} global={GLOBAL}
        circle={circle({ engagement_window_secs: 0 })}
        scope="circle" busy={false} onChange={onChange} />,
    )
    await userEvent.click(screen.getByRole('button', { name: 'Use default' }))
    expect(onChange).toHaveBeenCalledWith({ engagement_window_secs: null })
  })

  it('shows the Circle value where it differs from global', () => {
    render(
      <EngagementSettings agentNames={['claude']} global={GLOBAL}
        circle={circle({ engagement_window_secs: 0 })}
        scope="circle" busy={false} onChange={vi.fn()} />,
    )
    expect(screen.getByLabelText('Follow-up window in seconds')).toHaveValue(0)
    expect(screen.getByText(/Use Reply on an agent’s message/)).toBeTruthy()
  })
})

describe('scrying the room', () => {
  it('lists one switch per configured agent, off by default', () => {
    render(
      <EngagementSettings agentNames={['claude', 'codex']} global={GLOBAL} circle={null}
        scope="global" busy={false} onChange={vi.fn()} />,
    )
    expect(screen.getByRole('checkbox', { name: '@claude' })).not.toBeChecked()
    expect(screen.getByRole('checkbox', { name: '@codex' })).not.toBeChecked()
  })

  it('asks before sending every message to a provider', async () => {
    const onChange = vi.fn()
    render(
      <EngagementSettings agentNames={['claude']} global={GLOBAL} circle={null}
        scope="global" busy={false} onChange={onChange} />,
    )
    await userEvent.click(screen.getByRole('checkbox', { name: '@claude' }))
    expect(screen.getByRole('dialog')).toHaveTextContent(/sent to this agent’s model provider/)
    expect(onChange).not.toHaveBeenCalled()
    await userEvent.click(screen.getByRole('button', { name: 'Enable' }))
    expect(onChange).toHaveBeenCalledWith({ ambient: ['claude'] })
  })

  it('changes nothing when that question is declined', async () => {
    const onChange = vi.fn()
    render(
      <EngagementSettings agentNames={['claude']} global={GLOBAL} circle={null}
        scope="global" busy={false} onChange={onChange} />,
    )
    await userEvent.click(screen.getByRole('checkbox', { name: '@claude' }))
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(onChange).not.toHaveBeenCalled()
  })

  it('turning one off keeps the others, and does not ask', async () => {
    const onChange = vi.fn()
    render(
      <EngagementSettings agentNames={['claude', 'codex']}
        global={{ ...GLOBAL, ambient: ['claude', 'codex'] }} circle={null}
        scope="global" busy={false} onChange={onChange} />,
    )
    await userEvent.click(screen.getByRole('checkbox', { name: '@claude' }))
    expect(confirmSpy).not.toHaveBeenCalled()
    expect(onChange).toHaveBeenCalledWith({ ambient: ['codex'] })
  })
})

describe('hand-offs', () => {
  it('has no opt-in switch — only a limit on how far a chain runs', () => {
    render(
      <EngagementSettings agentNames={['claude']} global={GLOBAL} circle={null}
        scope="global" busy={false} onChange={vi.fn()} />,
    )
    expect(screen.queryByText(/accepts hand-offs/i)).toBeNull()
    expect(screen.getByLabelText('Maximum agent turns in one chain')).toHaveValue(20)
    expect(screen.getByText(/Agents may hand work to each other/)).toBeTruthy()
  })
})

it('is inert while a save is in flight', async () => {
  const onChange = vi.fn()
  render(
    <EngagementSettings agentNames={['claude']} global={GLOBAL} circle={null}
      scope="global" busy onChange={onChange} />,
  )
  await userEvent.click(screen.getByRole('checkbox', { name: '@claude' }))
  expect(onChange).not.toHaveBeenCalled()
})



describe('listener rotation', () => {
  it('edits count and variable-count mode independently at Circle scope', async () => {
    const onChange = vi.fn()
    render(<EngagementSettings agentNames={['claude', 'codex']} global={GLOBAL}
      circle={circle()} scope="circle" busy={false} onChange={onChange} />)
    await userEvent.click(screen.getByText('Advanced'))
    fireEvent.change(screen.getByLabelText('Listeners per message'), { target: { value: '2' } })
    fireEvent.blur(screen.getByLabelText('Listeners per message'))
    expect(onChange).toHaveBeenLastCalledWith({ ambient_responders: 2 })
    await userEvent.click(screen.getByLabelText('Vary the number of listeners'))
    expect(onChange).toHaveBeenLastCalledWith({ ambient_rotate_count: true })
  })
})

describe('warden', () => {
  it('reveals configuration for active modes and preserves drafts when switched off', async () => {
    const props = { agentNames: [], circle: null, scope: 'global' as const, busy: false, onChange: vi.fn(),
      wardenSettings: <input aria-label="Policy draft" defaultValue="saved policy" /> }
    const { rerender } = render(<EngagementSettings {...props} global={{ ...GLOBAL, warden_mode: 'shadow' }} />)
    const details = screen.getByText('How Warden decides').closest('details')!
    expect(details).toHaveAttribute('open')
    fireEvent.change(screen.getByLabelText('Policy draft'), { target: { value: 'unsaved policy' } })
    rerender(<EngagementSettings {...props} global={{ ...GLOBAL, warden_mode: 'off' }} />)
    expect(details).not.toHaveAttribute('open')
    await userEvent.click(screen.getByText('How Warden decides'))
    expect(screen.getByLabelText('Policy draft')).toHaveValue('unsaved policy')
    rerender(<EngagementSettings {...props} global={{ ...GLOBAL, warden_mode: 'act' }} />)
    expect(details).toHaveAttribute('open')
  })

  it('offers only off and on, and shows shadow only while it is in force', async () => {
    const props = { agentNames: [], circle: null, scope: 'global' as const, busy: false, onChange: vi.fn() }
    const { rerender } = render(<EngagementSettings {...props} global={GLOBAL} />)
    expect(screen.queryByRole('radio', { name: 'Shadow' })).toBeNull()
    expect(screen.getAllByRole('radio')).toHaveLength(2)
    rerender(<EngagementSettings {...props} global={{ ...GLOBAL, warden_mode: 'shadow' }} />)
    expect(screen.getByRole('radio', { name: 'Shadow' })).toBeChecked()
  })

  it('distinguishes a Circle override from the global mode and restores inheritance', async () => {
    const onChange = vi.fn()
    const props = { agentNames: [], global: { ...GLOBAL, warden_mode: 'act' as const }, scope: 'circle' as const, busy: false, onChange }
    const { rerender } = render(<EngagementSettings {...props} circle={circle({ warden_mode: 'shadow' })} />)
    expect(screen.getByRole('radio', { name: 'Shadow' })).toBeChecked()
    expect(screen.getByText('Custom setting for this Circle')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'Use global setting (On)' }))
    expect(onChange).toHaveBeenCalledWith({ warden_mode: null })
    rerender(<EngagementSettings {...props} circle={{ circle_id: 'c1', overrides: {}, effective: props.global }} />)
    expect(screen.getByRole('radio', { name: 'On' })).toBeChecked()
    expect(screen.getByText('Using global setting · On')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /Use global setting/ })).toBeNull()
    rerender(<EngagementSettings {...props} circle={circle()} busy />)
    expect(screen.getByRole('radio', { name: 'On' })).toBeDisabled()
  })

  it('turns the warden on in the scope being edited, and hands it the listener count', async () => {
    const onChange = vi.fn()
    const { rerender } = render(
      <EngagementSettings agentNames={['claude']} global={GLOBAL} circle={circle()}
        scope="circle" busy={false} onChange={onChange} />,
    )
    await userEvent.click(screen.getByRole('radio', { name: 'On' }))
    expect(onChange).toHaveBeenCalledWith({ warden_mode: 'act' })

    rerender(
      <EngagementSettings agentNames={['claude']} global={GLOBAL}
        circle={circle({ warden_mode: 'act', ambient_responders: 3 })}
        scope="circle" busy={false} onChange={onChange} />,
    )
    await userEvent.click(screen.getByText('Advanced'))
    // The count becomes a ceiling, and rotation has nothing left to choose.
    expect(screen.getByText('Most listeners per message')).toBeTruthy()
    expect(screen.getByText(/chooses 1 to 3 listeners/)).toBeTruthy()
    expect((screen.getByRole('checkbox', { name: 'Vary the number of listeners' }) as HTMLInputElement).disabled).toBe(true)
  })
})
