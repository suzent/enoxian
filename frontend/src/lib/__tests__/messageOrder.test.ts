import { describe, expect, it } from 'vitest'
import { insertByTime } from '../messageOrder'

describe('insertByTime', () => {
  it('keeps arrival order for messages sent in the same second', () => {
    let list: { id: string; ts: number }[] = []
    for (const id of ['m1', 'zz', 'aa', 'm4']) list = insertByTime(list, { id, ts: 100 })
    expect(list.map(m => m.id)).toEqual(['m1', 'zz', 'aa', 'm4'])
  })

  it('places a late, older message before newer ones', () => {
    let list = [{ id: 'a', ts: 1 }, { id: 'c', ts: 3 }]
    list = insertByTime(list, { id: 'b', ts: 2 })
    list = insertByTime(list, { id: 'a2', ts: 1 })
    expect(list.map(m => m.id)).toEqual(['a', 'a2', 'b', 'c'])
  })

  it('does not change the list it was given', () => {
    const list = [{ ts: 1 }]
    insertByTime(list, { ts: 0 })
    expect(list).toEqual([{ ts: 1 }])
  })
})
