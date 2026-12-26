# Web UI design standard

The rules every screen of the web app follows, so new screens look like the old
ones. The source of truth for values is `frontend/src/styles/globals.css` (tokens
at the top) and the shared button block at the end of
`frontend/src/styles/settings.css`. This page says which token or class to use and
when.

The look is modern paper with one dithered material: rounded cards that rest on a
quiet ground, hairline rules, one sans, and dots only where they mean something.

## Where dots go

Dots are the accent, so they stay rare. They appear in these places and nowhere
else:

| Place | Component |
| --- | --- |
| Behind a dialog, opening from the middle of the screen | `DialogBackdrop` (`lib/dialogField.ts`) |
| The Circle's mark with its people in orbit | `CircleMark` (`lib/circleHalftone.ts`) |
| Progress meters and task status | `DotBar`, `DotStatus` |
| The one main action of a dialog or of onboarding | `HalftoneButton` |
| The "working" button in the Circle header | `HalftoneButton` with `frame` |
| The last step of something that cannot be undone | `HoldButton` |
| Messages still loading: lines of dots with a wave of ink running through them | `.chat-loading` |
| A Circle or channel name, for a moment, when it is picked | `RippleText`, `AsciiReel` |

The page itself is bare: no dot pattern behind content or text. The star map, the
obelisk and the identity reveal keep their own drawing.

## Type

| Use | Font token | Examples |
| --- | --- | --- |
| Everything people read or click | `--sans` (Inter with CJK fallbacks) | Messages, buttons, titles, settings |
| Machine values and short status labels | `--code` (JetBrains Mono) | Ids, times, code, "RUNNING · 2 AGENTS", dialog actions |

`--font-body`, `--font-title` and `--font-mono` all point at `--sans`. Never write a
font stack by hand.

Text is sentence case with no letter spacing. Spaced capitals are kept for the
status line at the top of a panel and for the actions at the foot of a dialog.

| Size | Typical use |
| --- | --- |
| 11–12px | Times, counts, status labels |
| 12.5–13.5px | Controls, secondary text, lists |
| 14–14.5px | Messages, inputs, row titles |
| 15–17px | Panel and dialog titles |
| 19–21px | Page titles |

## Colour

Paint only with theme tokens, so dark mode works without extra rules. Never use a
raw `#000`, `#fff`, `bg-white` or a Tailwind palette colour such as `text-red-900`.

| Token | Use |
| --- | --- |
| `--fg-obsidian` / `--ink` | Main text |
| `--fg-slate`, `--faint` | Secondary text and inactive labels; the quietest labels |
| `--acc`, `--acc-deep`, `--on-acc` | Accent fill, its hover, and text on it |
| `--acc-wash`, `--acc-text` | Selected backgrounds and accent-coloured words |
| `--on-ink` | Text on an ink fill |
| `--surface-panel` | Panels, dialogs, controls |
| `--bg-alabaster`, `--surface-sunken` | Page ground, sidebars, inset areas |
| `--surface-hover`, `--control-hover-wash` | Hover backgrounds |
| `--line`, `--line-2` | Hairline dividers; the edge of an input |
| `--wash` | Selected and grouped backgrounds |
| `--accent-amber` | Something needs attention now (a failure since last success) |
| `--accent-danger` | Destructive actions and errors |
| `--accent-ok` / `--ok` | Online, success |

For a translucent ink, use `rgb(var(--ink-rgb) / 0.08)`. Tailwind `text-obsidian`,
`text-slate` and `bg-alabaster` already follow the theme.

The accent follows the colourway the person picked in Settings → Appearance (Ink,
Rust or Indigo, `lib/tone.ts`). In Ink the accent is black on light and near-white on
dark, so text on an accent fill must use `--on-acc`, never white.

Check every new screen in both themes and at least two colourways.

## Shape and spacing

- Corners are round: panels 16px, dialogs and message boxes 14–16px, cards 12px,
  buttons and inputs 8–9px. `globals.css` still resets every radius with
  `!important`, so a radius needs `!important` too.
- Panels inset their content **20px** from the sides.
- Panels carry `--card`; menus and dialogs float with `--pop`. Neither has a border.
- Motion: `--control-motion` (180ms ease) for hover and state changes.
- Reduced motion: every animation stops when the system asks for it. `dither.css`
  turns off CSS animations and transitions; anything drawn or animated from
  JavaScript checks `prefersCalm()` (`lib/halftone.ts`) and goes straight to its
  final state.
- Scrollbars: one global style in `globals.css`. Do not set `scrollbar-width` or
  `scrollbar-color` on an element; in Chrome that brings back the system's own.
- Switching Circles: the sidebar carries it. The white card and its ink bar
  slide to the Circle (280ms), its name passes through dots (`RippleText`), its
  channels follow, and the header mark builds up from dots; the messages only
  settle in (200ms). Switching channels has no such effect.
- My constellation: picking it in the sidebar sends its icon's stars out from the middle
  one and a wave of dots across the row (`ConstellationIcon`, 760ms). On opening, the mark gathers from dots and the devices light up in
  turn (650ms); a picked star sends out a ring of dots (700ms). The drawing at rest is
  not changed by any of these.
- Canvas cost: do not fade a page-sized canvas through a gradient or a compositing mode
  each frame; it drops frames. Clip, or fade each drawn piece with `globalAlpha`.
- Style cost: avoid `:has()`, `[class*=]` followed by a descendant, and other
  selectors that make one class change restyle the whole page. `:is(a, b)` is
  fine: `postcss-split-is.js` splits it at build time.
- Icons: lucide-react, 14–16px next to text, in the text colour.

## Buttons

Three levels, so the most important action stands out. Don't write a new button style.

| Level | Use | Looks like |
| --- | --- | --- |
| Main action: `HalftoneButton` with `ritual-btn--primary` | One per dialog or onboarding step | Accent words over fine dots; dots gather under the pointer and fill the button when pressed |
| Filled: `task-act-btn--primary`, `onboard-btn--primary`, the send button | Ordinary main actions on a page | Accent fill; hover only deepens it |
| Quiet: `enox-btn`, `ritual-btn--secondary`, `onboard-btn--ghost`, `agent-btn` | Everything else | Hairline edge or plain words with a light wash on hover |

For something that cannot be undone, show a quiet control first and put a
`HoldButton` in the dialog it opens (`<ConfirmDialog hold>`). Never put a hold button
or a red button in a list.

Button labels are short verbs. Dialog actions show in caps through CSS, so write them in
sentence case in the code ("Leave Circle…", not "LEAVE CIRCLE…").

## Dialogs

Use `Dialog` or `ConfirmDialog` from `components/ui/Dialog.tsx`. Don't build a
backdrop by hand; a dialog that needs its own markup uses `DialogBackdrop` and
`DialogHead`. A small dialog opens with a Circle mark (`mark`: the Circle on screen,
`new` for one still to be made, or `none`), and its actions sit flush along the foot:
secondary on the left, main on the right.

## Sidebar

- The open Circle rests on a white card with an ink bar at its left edge; in dark
  mode the card is a lighter grey. There is one card, and it slides between rows.
- The open channel has a quiet grey fill, no edge and no bar, so it reads as part
  of the Circle above it.
- Other rows are plain words, with a light wash under the pointer.

## Panels

- **Title bar:** `section-header right-panel-title`, X on the right. Members and Tasks open with a
  summary (`MembersSummary`, `TaskSummary`).
- **Filters inside a panel** (Tasks: Active / Live / Done, Activity: Now / All /
  Failed): `task-tab`. A raised white block marks the one that is on, a
  dim count after the label, no icons.
- **Empty states:** one sans 13px line in `--fg-slate` ("All caught up…",
  "Nothing running"), with an optional text link under it.

## Notices

- **Something went wrong now** (a failed turn, a broken agent): amber, with what
  to do.
- **Standing setup that explains why nothing happens** (pull mode, no listeners):
  one quiet line with a small amber icon under the filters. **Why?** unfolds the
  reasons and a link to the setting. Don't stack amber blocks for configuration.
- Write notices in plain words. Raw errors go under Details.

## Text and language

- Every visible string goes through `t()` / `msg()` and gets a Chinese entry in
  `frontend/src/i18n/zh.ts` (a test fails if one is missing).
- Write for people, not for the code: "Agents here only answer an @mention", not
  "ambient list empty".

## Checklist for a new screen

1. Fonts: `--sans` for reading and clicking, `--code` for machine values.
2. Dots only in the places listed above, and one main action per dialog.
3. Colours: tokens only. Looks right in light and dark, and in more than one colourway.
4. Buttons, dialogs and panel filters use the shared components and classes.
5. Rounded corners from the scale, 20px panel inset, no hard frames.
6. Every string has a Chinese translation.
7. Screenshot it next to an existing screen and compare before opening the PR.
