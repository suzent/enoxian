import { describe, expect, it } from 'vitest'
// @ts-expect-error a build-time plugin in plain JavaScript
import { specificity, splitIs } from '../../postcss-split-is.js'

const total = (list: string[]) => list.map(s => specificity(s).join())

describe('splitIs', () => {
  it('gives each branch its own selector', () => {
    expect(splitIs(':root :is(.a, .b):hover')).toEqual([':root .a:hover', ':root .b:hover'])
  })
  it('keeps every branch as specific as the list was', () => {
    for (const s of [':root :is(.a, button)', ':root :is(.a, .b .c)::before', 'x:is(a:hover, #b)', ':root :is(.a, .b) :is(input:not([type="a,b"]), select):not(.q *)']) {
      expect(new Set(total(splitIs(s)))).toEqual(new Set(total([s])))
    }
  })
  it('names the ancestors when the last compound matches anything', () => {
    expect(splitIs(':root :is(.a, .b) *:not(input)')).toEqual([':root .a *:not(input)', ':root .b *:not(input)'])
  })
  it('leaves a list inside another function alone', () => {
    expect(splitIs('.a:not(:is(.b, .c))')).toEqual(['.a:not(:is(.b, .c))'])
  })
})
