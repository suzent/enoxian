import { describe, expect, it, vi, beforeEach } from 'vitest'
import userEvent from '@testing-library/user-event'
import { render, screen, fireEvent, waitFor, cleanup } from '@testing-library/react'

const getWarden = vi.fn()
const setWardenConfig = vi.fn(async () => ({ ok: true }))
const setWardenKey = vi.fn(async () => ({ key_hint: '••••abcd' }))
const setWardenSpec = vi.fn(async () => ({ spec: {} }))
const resetWardenSpec = vi.fn()
const testWarden = vi.fn()
vi.mock('../../api', () => ({ getWarden, setWardenConfig, setWardenKey, setWardenSpec, resetWardenSpec, testWarden }))

const { default: WardenSettings, describeDecision } = await import('../WardenSettings')

const view = (decider: string, keyHint: string | null = null) => ({
  mode: 'off',
  config: { decider, timeout_secs: 3 },
  problem: decider === 'builtin:rules' || keyHint ? null : 'no API key is set',
  kinds: [
    { id: 'builtin:rules', name: 'Built-in rules', description: 'No model.', protocol: 'rules', needs_key: false, builtin: true, fields: {} },
    { id: 'openai-compatible', name: 'OpenAI-compatible', description: 'Any endpoint.', protocol: 'openai_chat',
      needs_key: true, builtin: true, fields: {}, key_hint: keyHint },
  ],
  spec_toml: 'version = "builtin-1"\n',
  spec: { version: 'builtin-1', modes: ['single', 'vote'], admit_threshold: 0.5, lambda: 0.05 },
  spec_source: { kind: 'default' },
})

const decision = {
  choice: { admit: true, mode: 'vote', listeners: 2, max_listeners: 3, agents: ['claude', 'codex'] },
  decider: 'openai-compatible', spec_version: 'builtin-1', p_admit: 0.91,
  p_success: { single: 0.5, vote: 0.8 }, scores: { single: 0.45, vote: 0.68 },
  reason: 'vote p=0.80', latency_ms: 120, cost_usd: 0.0004,
}

describe('WardenSettings', () => {
  beforeEach(() => { cleanup(); vi.clearAllMocks() })

  it('chooses a decider, and takes a key it never shows again', async () => {
    getWarden.mockResolvedValueOnce(view('builtin:rules')).mockResolvedValue(view('openai-compatible'))
    render(<WardenSettings />)
    await userEvent.click(await screen.findByRole('radio', { name: /Other provider/ }))
    await waitFor(() => expect(setWardenConfig).toHaveBeenCalledWith({ decider: 'openai-compatible' }))
    expect(await screen.findByRole('alert')).toBeTruthy()
    expect(screen.getByText(/no API key is set/)).toBeTruthy()

    const input = await screen.findByLabelText('API key') as HTMLInputElement
    expect(input.type).toBe('password')
    expect(screen.getByText(/subscription login does not work here/)).toBeTruthy()
    expect(screen.getByText(/Set its endpoint and model under Connection details/)).toBeTruthy()
    fireEvent.change(input, { target: { value: 'sk-secret' } })
    fireEvent.click(screen.getByRole('button', { name: 'Save key' }))
    await waitFor(() => expect(setWardenKey).toHaveBeenCalledWith('openai-compatible', 'sk-secret'))
    await waitFor(() => expect((screen.getByLabelText('API key') as HTMLInputElement).value).toBe(''))
  })

  it('tries a sample message and shows what the warden would do', async () => {
    getWarden.mockResolvedValue(view('openai-compatible', '••••abcd'))
    testWarden.mockResolvedValue({ decision, questions: ['admit', 'agent', 'success:single', 'success:vote'], input: '' })
    render(<WardenSettings circleId="c1" />)
    fireEvent.change(await screen.findByLabelText('Sample message'), { target: { value: 'Is this true?' } })
    fireEvent.click(screen.getByRole('button', { name: 'Test decision' }))
    await waitFor(() => expect(testWarden).toHaveBeenCalledWith('Is this true?', 'c1', false))
    expect(await screen.findByText(/Answer independently, post one, 2–3 voters/)).toBeTruthy()
    expect(screen.getByText(/Needs an answer: 91%/)).toBeTruthy()
  })

  it('lets agents\' own messages reach the warden', async () => {
    getWarden.mockResolvedValue(view('builtin:rules'))
    render(<WardenSettings />)
    fireEvent.click(await screen.findByRole('checkbox', { name: "Agents' messages too" }))
    await waitFor(() => expect(setWardenConfig).toHaveBeenCalledWith({ agent_messages: true }))
  })

  it('warns that agents\' messages need a decider', async () => {
    getWarden.mockResolvedValue({ ...view('builtin:rules'), config: { decider: 'builtin:rules', timeout_secs: 5, agent_messages: true } })
    render(<WardenSettings />)
    expect(await screen.findByText(/Needs a working decision model/)).toBeTruthy()
  })

  it('saves display choices using the existing policy mode IDs', async () => {
    getWarden.mockResolvedValue(view('builtin:rules'))
    render(<WardenSettings />)
    expect(await screen.findByRole('checkbox', { name: 'Solo reply' })).toBeChecked()
    expect(screen.getByRole('checkbox', { name: 'Answer independently, post one' })).toBeChecked()
    await userEvent.click(screen.getByRole('checkbox', { name: 'Multi-agent reply' }))
    expect(setWardenSpec).toHaveBeenCalledWith(view('builtin:rules').spec_toml, ['single', 'vote', 'room'])
  })

  it('applies an edited spec', async () => {
    getWarden.mockResolvedValue(view('builtin:rules'))
    render(<WardenSettings />)
    await userEvent.click(await screen.findByText('Edit policy file'))
    const spec = await screen.findByLabelText('Warden spec')
    fireEvent.change(spec, { target: { value: 'version = "mine"\n' } })
    fireEvent.click(screen.getByRole('button', { name: 'Apply policy' }))
    await waitFor(() => expect(setWardenSpec).toHaveBeenCalledWith('version = "mine"\n'))
  })

  it('keeps connection and policy drafts when testing or saving a key', async () => {
    getWarden.mockResolvedValue(view('openai-compatible'))
    testWarden.mockResolvedValue({ decision, questions: [] })
    const dirty = vi.fn()
    render(<WardenSettings onDirtyChange={dirty} />)
    fireEvent.change(await screen.findByLabelText('Endpoint'), { target: { value: 'http://my-proxy:4000' } })
    await userEvent.click(screen.getByText('Edit policy file'))
    fireEvent.change(screen.getByLabelText('Warden spec'), { target: { value: 'version = "draft"' } })
    fireEvent.change(screen.getByLabelText('Sample message'), { target: { value: 'Test only' } })
    fireEvent.click(screen.getByRole('button', { name: 'Test decision' }))
    await screen.findByText(/Answer independently, post one, 2–3 voters/)
    expect(getWarden).toHaveBeenCalledTimes(1)
    fireEvent.change(screen.getByLabelText('API key'), { target: { value: 'test-secret' } })
    fireEvent.click(screen.getByRole('button', { name: 'Save key' }))
    await screen.findByText('Key saved on this device.')
    expect(screen.getByLabelText('Endpoint')).toHaveValue('http://my-proxy:4000')
    expect(screen.getByLabelText('Warden spec')).toHaveValue('version = "draft"')
    expect(dirty).toHaveBeenLastCalledWith(true)
  })

  it('retries initial loading failures', async () => {
    getWarden.mockRejectedValueOnce(new Error('Temporarily offline')).mockResolvedValue(view('builtin:rules'))
    render(<WardenSettings />)
    fireEvent.click(await screen.findByRole('button', { name: 'Try again' }))
    expect(await screen.findByRole('radiogroup', { name: 'Decider' })).toBeTruthy()
    expect(screen.queryByText('Temporarily offline')).toBeNull()
  })

  it('confirms policy reset and preserves edits when cancelled', async () => {
    getWarden.mockResolvedValue({ ...view('builtin:rules'), spec_source: { kind: 'file' } })
    render(<WardenSettings />)
    await userEvent.click(await screen.findByText('Edit policy file'))
    fireEvent.change(screen.getByLabelText('Warden spec'), { target: { value: 'unsaved policy' } })
    fireEvent.click(screen.getByRole('button', { name: 'Reset to built-in' }))
    expect(resetWardenSpec).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(screen.getByLabelText('Warden spec')).toHaveValue('unsaved policy')
  })
})

describe('describeDecision', () => {
  it('says who answers, or that nobody does', () => {
    expect(describeDecision({ ...decision, choice: { ...decision.choice, mode: 'single', listeners: 1, max_listeners: 1 } } as never))
      .toBe('Solo reply (claude) — vote p=0.80')
    expect(describeDecision({ ...decision, reason: 'no reply needed', choice: { ...decision.choice, admit: false, mode: null } } as never))
      .toBe('nobody answers — no reply needed')
  })
})
