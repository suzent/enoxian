import AgentIcon from './AgentIcon'

/**
 * Chat gutter mark for an agent: renders the agent's bare SVG (from the ACP
 * Registry or built-in icons, falling back to a clean bot glyph) centered in
 * the gutter column without an outer box frame.
 */
export default function AgentAvatar({ identity }: { identity: string }) {
  return (
    <span className="agent-avatar" aria-hidden="true">
      <AgentIcon name={identity} size={18} className="agent-avatar__logo" />
    </span>
  )
}
