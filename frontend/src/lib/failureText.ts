import { msg } from '../i18n'
import { classifyFailure, PROBLEM_LONG, type AgentProblem } from './agentHealth'

/**
 * A failed turn's error, said so that someone who has never heard of ACP knows
 * what happened and what to do. The agent's own words stay available, behind
 * "Details", for whoever is fixing it.
 *
 * `problem` is set for failures that are the agent's rather than the
 * message's (see `classifyFailure`): those are said the way the Activity
 * timeline says them, "unavailable: needs to sign in again".
 */
export interface FailureText {
  /** A few words, after the agent's name: "quit while starting". */
  summary: string
  /** What to do about it, as a sentence. */
  hint?: string
  problem: AgentProblem | null
  /** The error as the device reported it. */
  raw: string
}

const HINT: Record<Exclude<AgentProblem, 'failing'>, string> = {
  sign_in: msg('Its sign-in has expired or was never finished. Sign in again in Global settings → Agents on the device it runs on.'),
  missing: msg('Its program is missing or broken on the device it runs on. Reinstall it in Global settings → Agents there.'),
  limited: msg('It works again once the limit resets, or with another account or model.'),
  offline: msg('Start it on the device it runs on, then try again.'),
}

/** Wrappers that say where an error passed through, not what it was. */
const NOISE = [
  /^ACP handshake failed:\s*/i,
  /^ACP prompt turn failed:\s*/i,
  /^Could not restore ACP session; the saved conversation was not replaced:\s*/i,
  /^ACP request failed \(code -?\d+\):\s*/i,
  /^Internal error:\s*/i,
]

function strip(detail: string): string {
  let text = detail.trim()
  for (let changed = true; changed;) {
    changed = false
    for (const pattern of NOISE) {
      const next = text.replace(pattern, '')
      if (next !== text) { text = next; changed = true }
    }
  }
  return text
}

export function explainFailure(detail?: string | null): FailureText | null {
  const raw = detail?.trim()
  if (!raw) return null
  const text = raw.toLowerCase()
  const problem = classifyFailure(raw)
  if (problem === 'missing' && text.includes('needs a newer node.js')) {
    return { summary: msg('needs a newer Node.js'), hint: msg('Install Node.js 22 or later on the device it runs on, then try again.'), problem, raw }
  }
  if (problem && problem !== 'failing') {
    return { summary: PROBLEM_LONG[problem], hint: HINT[problem], problem, raw }
  }
  const closed = /closed the connection during `([^`]+)`/.exec(raw)
  if (closed) {
    const starting = closed[1] !== 'session/prompt'
    return starting
      ? { summary: msg('quit while starting'), hint: msg('Try again. If it keeps happening, check on the device it runs on that it is installed and signed in.'), problem: null, raw }
      : { summary: msg('stopped partway through'), hint: msg('Its program quit before it finished. Try again.'), problem: null, raw }
  }
  if (/ACP `[^`]+` timed out after/.test(raw)) {
    return { summary: msg('took too long to start'), hint: msg('Try again. If it keeps happening, restart enox on the device it runs on.'), problem: null, raw }
  }
  if (text.includes('unsupported acp protocol version')) {
    return { summary: msg("doesn't match this version of enox"), hint: msg('Update the agent and enox to their latest versions.'), problem: null, raw }
  }
  // Anything else is the agent's or the model's own words: keep them, without
  // the wrappers around them.
  return { summary: strip(raw), problem: null, raw }
}
