import { useT } from '../i18n'
import CircleMark from './CircleMark'

/** Head of the members panel: the Circle's mark with its people in orbit, and who is here now. */
export default function MembersSummary({ circleId, people, devices, online }: { circleId: string; people: boolean[]; devices: number; online: number }) {
  const t = useT()
  return (
    <section className="hero">
      <CircleMark circleId={circleId} people={people} />
      <div className="hero__copy">
        <p className="hero__label">{t('{online} / {total} ONLINE', { online, total: devices })}</p>
        <h3 className="hero__title">{t('{people} people, {devices} devices', { people: people.length, devices })}</h3>
      </div>
    </section>
  )
}
