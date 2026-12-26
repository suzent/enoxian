/**
 * Splits `:is(a, b)` in the last compound of a selector into one selector per
 * branch, without changing what matches or how strongly.
 *
 * Browsers file each rule under the class, tag or id its last compound names,
 * so an element is only tested against rules that could apply. A list inside
 * `:is()` names nothing in particular, so the rule is tested against every
 * element on the page. With hundreds of such rules one style pass took several
 * times longer, which showed as a stutter on every Circle switch.
 */

/** Splits at a top-level comma, ignoring those inside brackets and strings. */
function splitList(text) {
  const parts = []
  let depth = 0, quote = '', from = 0
  for (let i = 0; i < text.length; i++) {
    const c = text[i]
    if (c === '\\') i++
    else if (quote) { if (c === quote) quote = '' }
    else if (c === '"' || c === "'") quote = c
    else if (c === '(' || c === '[') depth++
    else if (c === ')' || c === ']') depth--
    else if (c === ',' && !depth) { parts.push(text.slice(from, i)); from = i + 1 }
  }
  return [...parts, text.slice(from)].map(part => part.trim())
}

/** Index just past the bracket that closes the one at `open`. */
function closing(text, open) {
  let depth = 0, quote = ''
  for (let i = open; i < text.length; i++) {
    const c = text[i]
    if (c === '\\') i++
    else if (quote) { if (c === quote) quote = '' }
    else if (c === '"' || c === "'") quote = c
    else if (c === '(' || c === '[') depth++
    else if ((c === ')' || c === ']') && !--depth) return i + 1
  }
  return -1
}

/** Where the last compound starts: just past the last top-level combinator. */
function lastCompound(selector) {
  let start = 0
  for (let i = 0; i < selector.length; i++) {
    const c = selector[i]
    if (c === '\\') i++
    else if (c === '(' || c === '[') i = closing(selector, i) - 1
    else if (/[\s>+~]/.test(c)) start = i + 1
  }
  return start
}

const count = (text, bracket) => text.split(bracket).length - 1
const nested = (selector, at) => count(selector.slice(0, at), '(') > count(selector.slice(0, at), ')')

const heavier = (a, b) => (a[0] - b[0] || a[1] - b[1] || a[2] - b[2]) >= 0 ? a : b

/** Specificity as [ids, classes, tags], or null for syntax this does not read. */
export function specificity(selector) {
  let total = [0, 0, 0], i = 0
  while (i < selector.length) {
    const rest = selector.slice(i)
    let m
    if (rest[0] === '[') { total[1]++; i = closing(selector, i) } else if ((m = /^(::?)([\w-]+)(\()?/.exec(rest))) {
      const end = m[3] ? closing(selector, i + m[0].length - 1) : i + m[0].length
      const inner = m[3] ? selector.slice(i + m[0].length, end - 1) : ''
      if (m[1] === '::') { if (m[3]) return null; total[2]++ }
      else if (['is', 'not', 'has'].includes(m[2])) {
        const list = splitList(inner).map(specificity)
        if (list.includes(null)) return null
        total = total.map((n, k) => n + list.reduce(heavier)[k])
      } else if (/^nth-(last-)?child$/.test(m[2]) && / of /.test(inner)) return null
      else if (m[2] !== 'where') total[1]++
      i = end
    } else if ((m = /^#(?:\\.|[\w-])+/.exec(rest))) { total[0]++; i += m[0].length }
    else if ((m = /^\.(?:\\.|[\w-]|[^\0-\x7f])+/.exec(rest))) { total[1]++; i += m[0].length }
    else if ((m = /^[a-zA-Z_][\w-]*/.exec(rest))) { total[2]++; i += m[0].length }
    else if (/^[\s>+~*]/.test(rest)) i++
    else return null
  }
  return total
}

export function splitIs(selector) {
  const last = lastCompound(selector)
  // A last compound that names nothing (`*`, `:not(input)`) still goes to every
  // element, but one ancestor named outright lets most be dismissed at once.
  const start = /^(\*|:not\()/.test(selector.slice(last)) && !selector.includes(':is(', last) ? 0 : last
  const at = selector.indexOf(':is(', start)
  // An `:is()` nested in another function belongs to that function.
  if (at < 0 || nested(selector, at)) return [selector]
  const end = closing(selector, at + 3)
  const branches = splitList(selector.slice(at + 4, end - 1))
  const weights = branches.map(specificity)
  if (branches.length < 2 || weights.includes(null)) return [selector]
  const top = weights.reduce(heavier)
  const before = selector.slice(0, at), after = selector.slice(end)
  return branches.flatMap((branch, n) => {
    const plain = lastCompound(branch) === 0
    const same = weights[n].every((v, k) => v === top[k])
    // `:is()` counts as its heaviest branch, so a lighter one is topped up with
    // `:not()` of a name nothing carries.
    const pad = same ? '' : ':not(#_)'.repeat(top[0]) + ':not(._)'.repeat(top[1]) + ':not(_)'.repeat(top[2])
    const joins = plain && (/^$|[\s>+~]$/.test(before) || /^[.#[:]/.test(branch)) && !/^\w/.test(after)
    const one = same ? joins ? branch : `:is(${branch})` : `:where(${branch})${pad}`
    return splitIs(before + one + after)
  })
}

const plugin = () => ({
  postcssPlugin: 'split-is',
  OnceExit(root) {
    root.walkRules(rule => {
      if (!rule.selector.includes(':is(') || rule.parent?.name?.endsWith('keyframes')) return
      const seen = [...new Set(rule.selectors.flatMap(splitIs))]
      if (seen.length > rule.selectors.length) rule.selectors = seen
    })
  },
})
plugin.postcss = true
export default plugin
