export const wardenModes = {
  single: { label: 'Solo reply', description: 'One agent answers the message.' },
  room: { label: 'Group discussion', description: 'Agents can read replies already posted and add their own perspectives.' },
  vote: { label: 'Answer independently, post one', description: 'Agents answer separately, and Warden compares their conclusions and publishes one answer.' },
} as const

export function modeLabel(mode: string) {
  return Object.prototype.hasOwnProperty.call(wardenModes, mode) ? wardenModes[mode as keyof typeof wardenModes].label : mode
}
