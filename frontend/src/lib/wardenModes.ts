import { msg, t } from '../i18n'

export const wardenModes = {
  single: { label: msg('Solo reply'), description: msg('One agent answers the message.') },
  room: { label: msg('Group discussion'), description: msg('Agents can read replies already posted and add their own perspectives.') },
  vote: { label: msg('Answer independently, post one'), description: msg('Agents answer separately, and Warden compares their conclusions and publishes one answer.') },
} as const

export function modeLabel(mode: string) {
  return Object.prototype.hasOwnProperty.call(wardenModes, mode) ? t(wardenModes[mode as keyof typeof wardenModes].label) : mode
}
