# Web UI design standard

The rules every screen of the web app follows, so new screens look like the old
ones. The source of truth for values is `frontend/src/styles/globals.css` (tokens
at the top) and the shared button block at the end of
`frontend/src/styles/settings.css`. This page says which token or class to use and
when.

The look is ink on paper: square corners, hairline rules, few colours, and two
typefaces with clear jobs.

## The one rule

**Mono for what you click or what names a region. Sans for what you read. Cinzel
only for names.**

| Use | Font token | Examples |
| --- | --- | --- |
| Controls and region labels | `--font-mono` (JetBrains Mono) | Buttons, panel and dialog titles, field labels, badges, ids, code |
| Anything people read or type | `--font-body` (system sans with CJK fallbacks) | Messages, the message box, descriptions, settings rows, notices, empty states |
| Names | `--font-title` (Cinzel) | The enoxian wordmark, the Circle name in the header, onboarding step titles |

Never write a font stack by hand. Use the three tokens. In Tailwind, `font-mono`
and `font-sans` map to the same tokens.

## Type scale

Use only these sizes: **9, 10, 11, 12, 13, 14, 18, 22, 24 px**. No fractional sizes
(no 10.5 or 12.5) and nothing below 9px for text.

| Size | Typical use |
| --- | --- |
| 9–10px | Mono caps metadata: counts, timestamps, small badges |
| 11px (`--ui-tiny`) | Buttons, panel and dialog titles (mono caps), field labels |
| 12px | Secondary reading text: hints, notices, filter labels |
| 13px (`--ui-small`) | Body text: messages, the message box, descriptions, empty states |
| 14px (`--ui-font`) | Settings row labels, emphasised body |
| 18–24px | Page titles (settings section heading) |

Mono caps text gets `letter-spacing: .06em`–`.08em`. Sans text gets none.

## Colour

Paint only with theme tokens, so dark mode works without extra rules. Never use a
raw `#000`, `#fff`, `bg-white` or a Tailwind palette colour such as `text-red-900`.

| Token | Use |
| --- | --- |
| `--fg-obsidian` / `--ink` | Main text, borders that frame a control, filled buttons |
| `--fg-slate` | Secondary text, hints, inactive labels |
| `--on-ink` | Text on an ink fill |
| `--surface-panel` | Panels, dialogs, controls |
| `--bg-alabaster`, `--surface-sunken` | Page ground, sidebars, inset areas |
| `--surface-hover`, `--control-hover-wash` | Hover backgrounds |
| `--border-soft`, or `color-mix(in srgb, var(--fg-obsidian) 14%, transparent)` | Hairline dividers |
| `--accent-amber` | Something needs attention now (a failure since last success) |
| `--accent-danger` | Destructive actions and errors |
| `--accent-ok` | Online, success |

For a translucent ink, use `rgb(var(--ink-rgb) / 0.08)`. Tailwind `text-obsidian`,
`text-slate` and `bg-alabaster` already follow the theme.

Check every new screen in both themes (sun/moon toggle in the Circle sidebar).

## Shape and spacing

- Corners are square everywhere (`border-radius: 0` is forced globally). Round
  only true dots and avatars.
- Panels inset their content **16px** from the sides.
- Elevation is only for things that float: menus use `--shadow-menu`, dialogs
  `--shadow-dialog`. Panels in the layout carry no shadow; their borders frame them.
- Motion: `--control-motion` (180ms ease) for hover and state changes.
- Icons: lucide-react, 14–16px next to text, in the text colour.

## Buttons

Use the shared classes. Don't write a new button style.

| Kind | Class | Looks like |
| --- | --- | --- |
| Default | `enox-btn` (or `ritual-btn--secondary` in dialogs) | 1px ink frame, mono caps 11px, 30px tall; fills with ink on hover |
| Primary | `ritual-btn--primary`, `onboard-btn--primary` | Ink fill. One per dialog or section |
| Ghost | `onboard-btn--ghost`, `task-act-btn--quiet` | No frame: slate text with a light wash on hover, for skip and optional steps. No dashed frames |
| Danger | `membership-action__button--leave` | Red frame and text; fills red on hover |
| Compact (inside a row) | `agent-btn`, `task-act-btn` | 26px tall, 10px text |
| Text link | `agent-activity__section-link` | Underlined body text, for "All →", "Why?", "Change in settings →" |

Button labels are short verbs. They show in caps through CSS, so write them in
sentence case in the code ("Leave Circle…", not "LEAVE CIRCLE…").

## Dialogs

Use `Dialog` or `ConfirmDialog` from `components/ui/Dialog.tsx`. Don't build a
backdrop by hand. The title bar matches the right panel's title: mono caps 11px,
a hairline under it, and a quiet X to close. Put actions at the bottom: secondary
on the left, primary on the right.

## Panels

- **Title bar:** `section-header right-panel-title`, mono caps, X on the right.
- **Filters inside a panel** (Tasks: Active / Live / Done, Activity: Now / All /
  Failed): `task-tab`. Sans 12px, a soft grey block marks the one that is on, a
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

1. Fonts: only the three tokens, used by the one rule above.
2. Sizes: on the scale, no fractional px.
3. Colours: tokens only. Looks right in light and dark.
4. Buttons, dialogs and panel filters use the shared classes.
5. Square corners, 16px panel inset, shadows only on floating things.
6. Every string has a Chinese translation.
7. Screenshot it next to an existing screen and compare before opening the PR.
