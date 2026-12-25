/** Put a message into a list kept in time order, without reordering the rest.
 *
 *  Chat timestamps are whole seconds, so several messages often share one.
 *  Those keep the order they arrived in (the daemon sends its history in
 *  order), rather than an order picked by their random ids. Insertion walks
 *  back from the end, since new messages are almost always the newest. */
export function insertByTime<T extends { ts: number }>(list: readonly T[], item: T): T[] {
  let at = list.length
  while (at > 0 && list[at - 1].ts > item.ts) at--
  const next = list.slice()
  next.splice(at, 0, item)
  return next
}
