import { describe, expect, it } from 'vitest'
import { explainFailure } from '../failureText'
import { classifyFailure } from '../agentHealth'

describe('explainFailure', () => {
  it('says an agent that quit while starting in plain words, keeping the raw error', () => {
    const raw = 'ACP handshake failed: agent closed the connection during `initialize`'
    const failure = explainFailure(raw)!
    expect(failure.summary).toBe('quit while starting')
    expect(failure.hint).toMatch(/installed and signed in/)
    expect(failure.problem).toBeNull()
    expect(failure.raw).toBe(raw)
  })

  it('names the problem when the agent said why it quit', () => {
    const closed = (hint: string) => `ACP handshake failed: agent closed the connection during \`initialize\` (exit code 1; it said: ${hint})`
    expect(explainFailure(closed('not logged in'))!.problem).toBe('sign_in')
    expect(explainFailure(closed('not logged in'))!.summary).toBe('needs to sign in again')
    expect(explainFailure(closed('a program it needs is missing'))!.problem).toBe('missing')
    expect(explainFailure(closed('needs a newer node.js'))!.summary).toBe('needs a newer Node.js')
    expect(classifyFailure(closed('backend is not running'))).toBe('offline')
  })

  it('tells a crash mid-reply, a slow start and a version mismatch apart', () => {
    expect(explainFailure('ACP prompt turn failed: agent closed the connection during `session/prompt`')!.summary).toBe('stopped partway through')
    expect(explainFailure('ACP handshake failed: ACP `session/new` timed out after 45 seconds')!.summary).toBe('took too long to start')
    expect(explainFailure('ACP handshake failed: Unsupported ACP protocol version')!.summary).toBe("doesn't match this version of enox")
  })

  it("keeps anything else in the agent's own words, without the wrappers", () => {
    expect(explainFailure('ACP prompt turn failed: ACP request failed (code -32603): Internal error: model overloaded')!.summary).toBe('model overloaded')
    expect(explainFailure('')).toBeNull()
    expect(explainFailure(null)).toBeNull()
  })
})
