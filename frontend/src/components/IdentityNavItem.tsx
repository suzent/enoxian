import { Fingerprint } from 'lucide-react'
import type { IdentityInfo } from '../api'
import { useT } from '../i18n'
import IdentityAvatar from './identity/IdentityAvatar'
import { identityName } from '../lib/identityName'

interface Props {
  identity: IdentityInfo | null
  active: boolean
  onSelect: () => void
}

/** The first row of the settings sidebar, as in Suzent: avatar, name, "Sovereign identity". */
export default function IdentityNavItem({ identity, active, onSelect }: Props) {
  const t = useT()
  const name = identityName(identity)
  return (
    <button type="button" className={`settings-identity-nav${active ? ' is-active' : ''}`}
      aria-current={active ? 'page' : undefined} onClick={onSelect}>
      {identity?.user_pubkey_hex ? (
        <IdentityAvatar userKey={identity.user_pubkey_hex} size={36} />
      ) : (
        <span className="settings-identity-nav__placeholder" aria-hidden="true"><Fingerprint size={18} /></span>
      )}
      <span className="settings-identity-nav__copy">
        <strong>{name ?? t('Set up your identity')}</strong>
        <small>{t('Sovereign identity')}</small>
      </span>
    </button>
  )
}
