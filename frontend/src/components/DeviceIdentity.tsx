import { useEffect, useState, type ReactNode } from 'react'
import type { IdentityInfo } from '../api'
import type { AddressedAs } from '../types'
import { useT, tx } from '../i18n'
import IdentityAvatar from './identity/IdentityAvatar'
import { identityName } from '../lib/identityName'

interface Props {
  identity: IdentityInfo
  /** How the active Circle addresses this device, if there is one. */
  addressedAs?: AddressedAs | null
  /** Name of that Circle, for the label. */
  circleName?: string | null
  onDirtyChange?: (dirty: boolean) => void
  busy: boolean
  onSave: (patch: { device_label?: string; user_handle?: string }) => Promise<void>
  /** Shown under the identity card: the user's devices. */
  devices?: ReactNode
}

/**
 * Who this machine is.
 *
 * Two identities meet here and they are not the same, which is the thing this
 * component mostly exists to keep straight:
 *
 * - **device name** — local, and the middle segment of every handle addressing
 *   an agent here. Renaming it changes that handle everywhere.
 * - **your handle** — local too, but only used when you *create or join* a
 *   Circle. Your name inside a Circle you already joined is part of your
 *   membership there and does not change when you edit this.
 *
 * So the address shown is the one the Circle actually uses, read from its
 * roster, rather than one assembled from local fields. A handle that looks
 * authoritative and is wrong is the worst outcome: a mention to it fails
 * silently.
 */
export default function DeviceIdentity({
  identity, addressedAs, circleName, busy, onSave, onDirtyChange, devices: deviceList,
}: Props) {
  const t = useT()
  const [label, setLabel] = useState(identity.device_label)
  const [handle, setHandle] = useState(identity.user_handle ?? '')

  const labelChanged = label.trim() !== identity.device_label
  const handleChanged = handle.trim() !== (identity.user_handle ?? '')
  const dirty = (labelChanged || handleChanged) && label.trim().length > 0

  useEffect(() => { onDirtyChange?.(labelChanged || handleChanged) }, [labelChanged, handleChanged, onDirtyChange])

  const save = async () => {
    if (!dirty) return
    await onSave({
      ...(labelChanged ? { device_label: label.trim() } : {}),
      ...(handleChanged ? { user_handle: handle.trim() } : {}),
    })
  }

  // The owner segment comes from the Circle, never from the local handle. Only
  // the device segment previews the pending rename, because that one really
  // does follow this field.
  const owner = addressedAs?.owner
  const deviceSegment = label.trim() || 'device'

  const suzentState = identity.suzent?.state
  const devices = identity.roster?.devices ?? 0
  const suzentLine = suzentState === 'linked'
    ? devices > 1 ? t('Linked with Suzent · {count} devices', { count: devices }) : t('Linked with Suzent')
    : suzentState === 'pending' ? t('Waiting for Suzent to approve this computer')
    : suzentState === 'other_user' ? t('Suzent on this computer belongs to someone else')
    // Suzent may have approved and the answer still been refused here; say
    // why, rather than look as if nothing had happened.
    : suzentState === 'error' ? t('Could not link with Suzent: {reason}', { reason: identity.suzent?.message ?? t('unknown error') })
    : identity.has_user_key ? t('Not linked with Suzent on this computer')
    : t('Create or join an identity when you first enter a Circle.')

  return (
    <div className="device-identity">
      <section className="settings-option-group device-identity__card">
        {identity.user_pubkey_hex
          ? <IdentityAvatar userKey={identity.user_pubkey_hex} size={64} />
          : <span className="device-identity__avatar-empty" aria-hidden="true" />}
        <div className="device-identity__who">
          <strong>{identityName(identity) ?? t('No identity yet')}</strong>
          <span>{suzentLine}</span>
          {/* A version 1 roster signs with Ed25519 alone. Suzent moves it to
              Ed25519 + ML-DSA when asked; enoxian only reads the roster. */}
          {identity.roster && !identity.roster.post_quantum && (
            <span className="device-identity__pq-nudge">
              {t('This identity is not quantum-resistant yet. Upgrade it in Suzent to sign with ML-DSA as well.')}
            </span>
          )}
        </div>
      </section>
      {deviceList}
      <section className="settings-option-group">
        <div className="engagement-row">
          <div className="engagement-row__label"><span>{t('Device name')}</span></div>
          <div className="engagement-row__control device-identity__control">
            <input
              value={label}
              disabled={busy}
              onChange={e => setLabel(e.target.value)}
              placeholder="macbook-pro"
              aria-label={t('Device name')}
            />
          </div>
          <div className="engagement-row__hint">
            {owner ? (
              <>
                {circleName
                  ? tx('In {circle}, agents here are addressed as {address}.', { circle: <strong>{circleName}</strong>, address: <code>@{owner}/{deviceSegment}/agent</code> })
                  : tx('Agents here are addressed as {address}.', { address: <code>@{owner}/{deviceSegment}/agent</code> })}
                {labelChanged && ` ${t('Saving updates that for everyone.')}`}
              </>
            ) : (
              <>{tx('Addressed as {address}.', { address: <code>@{handle.trim() || 'you'}/{deviceSegment}/agent</code> })}</>
            )}
          </div>
        </div>

        <div className="engagement-row">
          <div className="engagement-row__label"><span>{t('Your handle')}</span></div>
          <div className="engagement-row__control device-identity__control">
            <input
              value={handle}
              disabled={busy}
              onChange={e => setHandle(e.target.value)}
              placeholder={t('your handle')}
              aria-label={t('User handle')}
            />
          </div>
          <div className="engagement-row__hint">
            {owner
              ? tx('Used when you create or join a Circle; existing Circles keep {owner}.', { owner: <strong>{owner}</strong> })
              : t('Used when you create or join a Circle; existing Circles keep your old handle.')}
          </div>
        </div>

        <div className="device-identity__footer">
          <button type="button" className="enox-btn" onClick={save} disabled={!dirty || busy}>
            {busy ? t('SAVING…') : t('SAVE')}
          </button>
        </div>
      </section>

    </div>
  )
}
