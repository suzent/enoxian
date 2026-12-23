import { useCallback, useEffect, useState } from 'react'
import { Check, Laptop } from 'lucide-react'
import { cancelDeviceOffer, getMyDevices, offerCircleToDevice, type MyDevice, type MyDevices as Devices } from '../api'
import { msg, t as translate, useT } from '../i18n'

export const PRESET_LABELS: Record<string, string> = {
  full: msg('Full control'),
  chat: msg('Chat only'),
  read: msg('Read only'),
}

export function seen(iso: string | null): string {
  if (!iso) return translate('not seen in your Circles')
  const secs = Math.floor((Date.now() - new Date(iso).getTime()) / 1000)
  if (secs < 60) return translate('seen just now')
  if (secs < 3600) return translate('seen {n}m ago', { n: Math.floor(secs / 60) })
  if (secs < 86400) return translate('seen {n}h ago', { n: Math.floor(secs / 3600) })
  return translate('seen {n}d ago', { n: Math.floor(secs / 86400) })
}

/** Load the user's devices, and again after `reload`. */
export function useMyDevices() {
  const [data, setData] = useState<Devices | null>(null)
  const [error, setError] = useState<string | null>(null)
  const reload = useCallback(async () => {
    try {
      setData(await getMyDevices())
      setError(null)
    } catch (e: any) {
      setError(e?.message ?? String(e))
    }
  }, [])
  useEffect(() => {
    void reload()
    const timer = window.setInterval(() => { void reload() }, 15_000)
    return () => window.clearInterval(timer)
  }, [reload])
  return { data, error, reload }
}

export function Presence({ device }: { device: MyDevice }) {
  const t = useT()
  return <span className={`sigil ${device.online ? 'online' : 'offline'}`}
    aria-label={device.online ? t('online') : t('offline')} />
}

/** Every device of the user's identity, for the identity page in settings. */
export function MyDevicesList() {
  const t = useT()
  const { data, error } = useMyDevices()
  if (error) return null
  if (!data || data.devices.length === 0) return null
  return (
    <section className="settings-option-group my-devices" aria-label={t('My devices')}>
      <div className="my-devices__head">
        <strong>{t('My devices')}</strong>
        <span>{t('{count} devices', { count: data.devices.length })}</span>
      </div>
      <p className="my-devices__desc">{t('They all use this identity. A change made on one reaches the others.')}</p>
      <ul className="my-devices__list">
        {data.devices.map(d => {
          const inCircles = d.circles.length
          const where = inCircles === 0
            ? t('in none of your Circles here')
            : inCircles === 1 ? t('in 1 Circle') : t('in {n} Circles', { n: inCircles })
          return (
            <li key={d.device_key}>
              <Laptop size={15} className="my-devices__icon" aria-hidden="true" />
              <span className="my-devices__who">
                <span className="my-devices__name">
                  {d.name || d.fingerprint}
                  {d.this_device && <em>{t('This computer')}</em>}
                </span>
                <span className="my-devices__meta">
                  <Presence device={d} />
                  {d.online ? t('online') : seen(d.last_seen)} · {where}
                </span>
              </span>
              <span className="my-devices__tag">{t(PRESET_LABELS[d.preset] ?? d.preset)}</span>
            </li>
          )
        })}
      </ul>
      <p className="my-devices__foot">{t('To add a computer, install enoxian on it and run enox link on this one.')}</p>
    </section>
  )
}

/** The user's other devices, each brought into `circleId` with one click. */
export function OwnDevicesInvite({ circleId, personal = false }: { circleId: string; personal?: boolean }) {
  const t = useT()
  const { data, reload } = useMyDevices()
  const [busy, setBusy] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  // In the personal Circle the member list already shows the devices in it.
  const others = data?.devices.filter(d => !d.this_device && !(personal && d.circles.includes(circleId))) ?? []
  if (others.length === 0) return null

  const act = async (device: MyDevice, cancel: boolean) => {
    setBusy(device.device_key)
    setError(null)
    try {
      if (cancel) await cancelDeviceOffer(device.device_key, circleId)
      else await offerCircleToDevice(device.device_key, circleId)
      await reload()
    } catch (e: any) {
      setError(e?.message ?? String(e))
    } finally {
      setBusy(null)
    }
  }

  const section = (
    <section className="own-devices invite-card" aria-label={t('My devices')}>
      <div className="invite-card__heading">
        <Laptop size={16} aria-hidden="true" />
        <strong>{t('My devices')}</strong>
      </div>
      <p className="invite-card__description">{t('Your own devices join directly: no link to share.')}</p>
      <ul>
        {others.map(d => {
          const inHere = d.circles.includes(circleId)
          const pending = d.pending_circles.includes(circleId)
          return (
            <li key={d.device_key} className={inHere ? 'is-in' : ''}>
              <span className="own-devices__who">
                <span className="own-devices__name">{d.name || d.fingerprint}</span>
                <span className="own-devices__meta"><Presence device={d} />{d.online ? t('online') : seen(d.last_seen)}</span>
                {pending && <span className="own-devices__meta own-devices__sent">{t('Sent. It joins when it comes online.')}</span>}
                {!inHere && !pending && !d.reachable && (
                  <span className="own-devices__meta">{t('Not reachable yet. It may need to update or come online. Send it an invite link meanwhile.')}</span>
                )}
              </span>
              {inHere ? (
                <span className="own-devices__state"><Check size={13} aria-hidden="true" />{t('In this Circle')}</span>
              ) : pending ? (
                <button type="button" className="own-devices__undo" disabled={busy === d.device_key}
                  onClick={() => act(d, true)}>{t('Undo')}</button>
              ) : d.reachable ? (
                <button type="button" className="own-devices__add" disabled={busy === d.device_key}
                  onClick={() => act(d, false)}>{busy === d.device_key ? t('Sending…') : t('Add to Circle')}</button>
              ) : null}
            </li>
          )
        })}
      </ul>
      {error && <p className="invite-card__error" role="alert">{error}</p>}
      {!personal && <div className="own-devices__divider">{t('Invite someone else')}</div>}
    </section>
  )
  // Elsewhere it sits in the invitation box with the link.
  return personal ? <div className="member-invitation">{section}</div> : section
}
