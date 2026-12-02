# Hail design system (stage 1)

One visual language for the admin console (web) and the Hail app (macOS first, iOS next). Tokens live in
[`mockups/tokens.css`](mockups/tokens.css); shared components in
[`mockups/components.css`](mockups/components.css). Implementations copy the token names, not the mockup
markup.

## 1. Principles

1. **Readable at 1× pixel density.** Data is never smaller than 14 px; body text is 15 px or more.
   Secondary text passes WCAG AA (4.5:1) in both themes. Check every screen at device pixel ratio 1.
2. **State is never told by colour alone.** A status dot always has a word next to it; missed calls
   have an icon, colour and the word "Missed"; the menu bar icon changes shape.
3. **Honest about security.** Where a setting is applied by the app (policies) or a secret can outlive
   a revocation (static SIP passwords), the screen says so in plain words.
4. **Development mode is impossible to miss** on every screen of both products (§9).
5. **Native first on macOS.** System font, system window chrome and native menus; the app does not
   imitate any other product.

## 2. Typefaces

**System fonts only** (`system-ui`, which is SF Pro on macOS and the platform UI font elsewhere): zero
bytes to ship, works offline, best hinting at 1× and full Cyrillic and CJK coverage without licence work.

| Token | Stack | Use |
|---|---|---|
| `--font-sans` | `system-ui, -apple-system, "Segoe UI", Roboto, "Noto Sans", "Helvetica Neue", Arial, sans-serif` | Everything |
| `--font-mono` | `ui-monospace, "SF Mono", Menlo, Consolas, "DejaVu Sans Mono", monospace` | SIP addresses, host names, IDs, policy keys, pins, audit codes |

Numbers that change or line up (timers, counts, dates in tables) use `font-variant-numeric: tabular-nums`.
Inter and IBM Plex Sans were considered and rejected: both must be bundled and neither is better than
SF Pro on a Mac.

## 3. Type scale

| Token | Size | Weight | Use |
|---|---|---|---|
| `--text-counter` | 13 px | 700 | Numeric counters (missed calls, voicemail) and the tiny `DEV` tag on the menu bar icon. Nothing else |
| `--text-data` | 14 px | 400–600 | Table cells, list secondary lines, field labels, hints, badges, captions, sidebar captions |
| `--text-body` | 15 px | 400–600 | Body text, buttons, inputs, navigation, list primary lines |
| `--text-body-lg` | 16 px | 500 | Large buttons |
| `--text-lead` | 17 px | 600 | Card and section titles |
| `--text-title-3` | 20 px | 600 | Dialog titles, incoming caller name |
| `--text-title-2` | 24 px | 600 | Page titles |
| `--text-title-1` | 28 px | 400–600 | Caller name in a call, keypad digits, overview numbers |
| `--text-display` | 34 px | 500 | Dialled number |

Line height 1.45 for text, 1.25 for titles. A literal `font-size` in px outside `tokens.css` is a review
finding. Native macOS menus (the status menu, the app menu) take their size from the system and cannot
be enlarged by the app; the mockups draw them at 15 px.

## 4. Colour

Every colour is a token defined once with `light-dark()`. The theme follows the system
(`color-scheme: light dark`); `:root[data-theme="light|dark"]` forces one. The console offers
"Appearance: follow system / light / dark" in the user menu; the app follows macOS.

| Token | Light | Dark | Role |
|---|---|---|---|
| `--color-bg` | #F4F5F8 | #101217 | Page and window background |
| `--color-surface` | #FFFFFF | #181B21 | Cards, tables, dialogs, window content |
| `--color-surface-2` | #ECEEF2 | #21252D | Table headers, keypad keys, segmented control track |
| `--color-sidebar` | #E6E8EE | #1C1F26 | Console sidebar, app sidebar, settings list |
| `--color-text` | #15171C | #ECEEF3 | Primary text |
| `--color-text-2` | #4B5262 | #A7AEBB | Secondary text, hints, placeholders |
| `--color-text-disabled` | #8C93A1 | #646B78 | Disabled controls only (exempt from AA by WCAG; kept ≥ 3:1) |
| `--color-border` | #D7DBE2 | #30353F | Dividers, card borders |
| `--color-border-strong` | #7C8596 | #6E7787 | Input and button borders (≥ 3:1) |
| `--color-accent` | #3E40C4 | #A9ABFF | Links, active navigation, accent icons |
| `--color-accent-solid` | #4245CF | #4C50D6 | Primary buttons, switches on, active tab marker |
| `--color-accent-soft` | #E8E8FB | #262857 | Selected rows, info banners, avatar background |
| `--color-success` / `-solid` / `-soft` | #17703F / #1C7D47 / #E3F4EA | #5CCB8A / #1C7D47 / #173323 | Registered, success; Call and Answer buttons |
| `--color-warning` / `-soft` | #8A5300 / #FDF1DC | #E8B04B / #3A2C12 | Held call, unencrypted, needs attention |
| `--color-danger` / `-solid` / `-soft` | #B4232F / #C42A37 / #FBE7E9 | #FF8C95 / #C42A37 / #3F1A1F | Errors, missed calls, End call, destructive actions |
| `--color-dev` | #A3121F | #A3121F | Development-mode banner and `DEV` tag only |
| `--color-focus` | #3E40C4 | #A9ABFF | Focus ring |

The accent is an indigo ("iris") chosen to stay clear of the telephony semantics: green means answer
or registered, red means end, error or development mode. No other hue carries meaning.

**Server branding.** Discovery may send `branding.accent`. The app and the console use it only for
`--color-accent-solid` and `--color-accent`, and only if white on it and it on `--color-surface` both
reach 4.5:1 in the current theme; otherwise they keep the Hail accent. Branding never changes the
success, warning, danger or development colours.

### Contrast, checked

WCAG 2.2 relative-luminance ratios, computed from the values in `tokens.css`. Text needs 4.5:1, borders
and focus rings 3:1. Every pair passes in both themes.

| Foreground → background | Used for | Light | Dark |
|---|---|---|---|
| `text` → `bg` | Body text | #15171C on #F4F5F8: **16.45** | #ECEEF3 on #101217: **16.14** |
| `text` → `surface` | Body text on cards | #15171C on #FFFFFF: **17.93** | #ECEEF3 on #181B21: **14.86** |
| `text` → `sidebar` | Sidebar items | #15171C on #E6E8EE: **14.64** | #ECEEF3 on #1C1F26: **14.21** |
| `text-2` → `bg` | Secondary text | #4B5262 on #F4F5F8: **7.18** | #A7AEBB on #101217: **8.40** |
| `text-2` → `surface` | Secondary text on cards, hints | #4B5262 on #FFFFFF: **7.83** | #A7AEBB on #181B21: **7.73** |
| `text-2` → `surface-2` | Table headers, key letters, placeholders | #4B5262 on #ECEEF2: **6.74** | #A7AEBB on #21252D: **6.89** |
| `text-2` → `sidebar` | Sidebar captions, account status | #4B5262 on #E6E8EE: **6.39** | #A7AEBB on #1C1F26: **7.39** |
| `accent` → `surface` | Links, active nav item | #3E40C4 on #FFFFFF: **7.68** | #A9ABFF on #181B21: **8.18** |
| `accent` → `accent-soft` | Selected item, accent badges | #3E40C4 on #E8E8FB: **6.35** | #A9ABFF on #262857: **6.53** |
| `on-solid` → `accent-solid` | Primary button | #FFFFFF on #4245CF: **7.04** | #FFFFFF on #4C50D6: **6.13** |
| `on-solid` → `accent-solid-hover` | Primary button, hover | #FFFFFF on #3538B8: **8.72** | #FFFFFF on #5C60E3: **4.96** |
| `on-solid` → `success-solid` | Call and answer buttons | #FFFFFF on #1C7D47: **5.15** | #FFFFFF on #1C7D47: **5.15** |
| `on-solid` → `danger-solid` | End call, destructive buttons | #FFFFFF on #C42A37: **5.62** | #FFFFFF on #C42A37: **5.62** |
| `on-solid` → `dev` | Development banner | #FFFFFF on #A3121F: **7.88** | #FFFFFF on #A3121F: **7.88** |
| `success` → `surface` | Success text | #17703F on #FFFFFF: **6.13** | #5CCB8A on #181B21: **8.51** |
| `success` → `success-soft` | Success badge | #17703F on #E3F4EA: **5.37** | #5CCB8A on #173323: **6.76** |
| `warning` → `surface` | Warning text | #8A5300 on #FFFFFF: **6.33** | #E8B04B on #181B21: **8.82** |
| `warning` → `warning-soft` | Warning badge and banner icon | #8A5300 on #FDF1DC: **5.66** | #E8B04B on #3A2C12: **6.94** |
| `danger` → `surface` | Error text | #B4232F on #FFFFFF: **6.52** | #FF8C95 on #181B21: **7.75** |
| `danger` → `danger-soft` | Error badge | #B4232F on #FBE7E9: **5.50** | #FF8C95 on #3F1A1F: **6.84** |
| `text` → `danger-soft` | Text in error banner | #15171C on #FBE7E9: **15.12** | #ECEEF3 on #3F1A1F: **13.12** |
| `text` → `warning-soft` | Text in warning banner | #15171C on #FDF1DC: **16.05** | #ECEEF3 on #3A2C12: **11.68** |
| `text` → `accent-soft` | Text in info banner | #15171C on #E8E8FB: **14.83** | #ECEEF3 on #262857: **11.87** |
| `border-strong` → `surface` | Input borders (non-text, 3:1) | #7C8596 on #FFFFFF: **3.72** | #6E7787 on #181B21: **3.82** |
| `focus` → `surface` | Focus ring (non-text, 3:1) | #3E40C4 on #FFFFFF: **7.68** | #A9ABFF on #181B21: **8.18** |
| `focus` → `bg` | Focus ring on page background | #3E40C4 on #F4F5F8: **7.04** | #A9ABFF on #101217: **8.88** |

## 5. Space, layout, radii, elevation

Spacing is a 4 px scale: `--space-1` 4, `-2` 8, `-3` 12, `-4` 16, `-5` 20, `-6` 24, `-8` 32, `-10` 40,
`-12` 48, `-16` 64.

| Token | Value | Use |
|---|---|---|
| `--radius-sm` | 6 px | Segments, keyboard keys, small tags |
| `--radius-md` | 8 px | Buttons, inputs, list rows, menus |
| `--radius-lg` | 12 px | Cards, tables, macOS windows, sheets |
| `--radius-xl` | 16 px | Dialogs, incoming-call panel |
| `--radius-full` | 999 px | Badges, chips, avatars, call buttons |
| `--shadow-sm` / `-md` / `-lg` | 1, 4, 12 px blur | Selected nav item / raised card / dialogs and popovers |
| `--shadow-window` | hairline + 22 px blur | macOS windows in mockups (the real shadow comes from the system) |

**Console layout.** Top bar 60 px; sidebar 252 px; content padding 24/32 px, readable width up to
1240 px. Breakpoints: below 1200 px, list-plus-panel pages stack the panel under the list; below
1024 px the sidebar becomes a drawer behind a menu button; below 720 px tables become cards (one block
per row, label and value per line), toolbars and page actions go full width, padding drops to 16 px.
Checked at 1440 and 390 px.

**App windows.**

| Window | Size | Notes |
|---|---|---|
| Main | 920 × 640 default, 380 × 560 minimum | Below 640 px wide: sidebar becomes a bottom tab bar (Keypad, Favourites, Recents, Directory), voicemail and settings move to the title bar, accounts collapse into one status line |
| Sign-in | 480 × 680, fixed | Separate window on first run and after sign-out |
| Settings | 760 × 640, fixed | Toolbar tabs: Accounts, Audio, About |
| Incoming call | 400 × 152 each, floating, non-activating | Top-right of the screen with the pointer; several stack downward |
| Call diagnostics | 720 × 860, resizable, min 560 × 480 | Scrolls when smaller |

## 6. Controls

| Token | Value | Use |
|---|---|---|
| `--control-h-sm` | 32 px | Row actions, popup buttons in dense places |
| `--control-h` | 36 px | Default buttons, inputs, selects |
| `--control-h-lg` | 44 px | Primary action on sign-in pages, tabs; minimum target on narrow console |
| Keypad key | 72 px (68 px narrow, 64 px in-call DTMF) | Circle; digit 28 px, letters 14 px |
| Call control | 60 px circle + 14 px label | Mute, Keypad, Hold, Transfer, Add call, Audio, End |
| Call button | 64 px circle | Green; End is the same size in red |
| Switch | 40 × 24 px | Boolean settings; never for destructive actions |

Buttons: primary (accent solid), default (bordered), ghost, danger (solid red, only in a confirmation),
danger-ghost (red text, opens a confirmation), success (call or answer only). One primary button per
view or dialog.

## 7. States

| State | Rule |
|---|---|
| Hover | `--color-hover` overlay (5–6 %); solid buttons darken one step |
| Pressed | `--color-pressed` overlay; toggles with `aria-pressed="true"` invert (call controls) |
| Focus | 2 px `--color-focus` outline, 2 px offset, on `:focus-visible` only; inputs use offset 0 plus focus-coloured border. Never removed |
| Disabled | `--color-text-disabled` on `--color-surface-2`, `cursor: not-allowed`; a hint or tooltip says why (for example "The last enabled method can't be turned off") |
| Error (field) | 2 px danger border, `aria-invalid="true"`, message with icon below the field linked by `aria-describedby`; a form-level banner lists the fields with links |
| Selected | `--color-selected` background; `aria-selected` / `aria-current` |
| Loading | Lists and tables: skeleton rows plus a visually hidden `role="status"` text. Actions: spinner inside the button, button disabled, `aria-busy="true"` |
| Empty | Icon in a 56 px circle, one-line title, one sentence of what to do, one action |
| Error (page) | Same shape as empty, red icon; says that nothing was changed, shows `code` and request ID from the problem details (SERVER C-1), "Try again" |
| Offline / unreachable | App: banner at the top of the pane; telephony keeps working with the cached profile and the banner says so |

## 8. Icons

Icons follow the **Lucide** set (ISC licence) by name; the implementation imports Lucide components
or its SVG files from the package, never copied from another product. The mockups draw simplified
24 × 24 stroke icons inline (1.75 px stroke, round caps) so they work offline without assets.

| Meaning | Lucide name | Meaning | Lucide name |
|---|---|---|---|
| Call | `phone` | End call | `phone-off` |
| Mute | `mic-off` | Hold | `pause` |
| Keypad | `grid-3x3` | Transfer | `arrow-right-left` |
| Add call | `plus` | Audio device | `headphones` / `volume-2` |
| Incoming / outgoing | `arrow-down-left` / `arrow-up-right` | Voicemail | `voicemail` |
| Favourites | `star` | Recents | `clock` |
| Directory | `book-user` | Do not disturb | `bell-off` |
| Users / groups | `user` / `users` | SIP server | `server` |
| SIP account | `contact-round` | Sign-in methods | `key-round` |
| Policies | `sliders-vertical` | Devices | `laptop` |
| Audit log | `file-text` | Overview | `layout-dashboard` |
| Locked / managed | `lock` | Not encrypted | `lock-open` |
| Warning / error | `triangle-alert` / `circle-alert` | No network | `wifi-off` |
| Diagnostics | `activity` | Export | `download` |

Sizes: 16 px in dense rows and badges, 20 px default, 24 px in call controls. Icons next to text are
`aria-hidden`; icon-only buttons carry an `aria-label` from an i18n key.

**Menu bar icon.** A template image (one colour, the system tints it). State is told by shape: filled
handset = all accounts registered; outline = an account is not registered; crossed = no network;
outline with a dot = update required. A small `DEV` tag is added when the server is in development mode.

**Logo.** The mockups use a placeholder mark (an "h" with a call-out arc in an accent square). The
final logo waits for the trademark search (FEATURES, ROADMAP §5).

## 9. Development-mode indicator

Shown whenever discovery reports `dev_mode: true` (SERVER §4). It cannot be dismissed.

- Console: red banner above the top bar on every page, including the server-hosted sign-in page,
  sticky while scrolling; `DEV` badge in the top bar; "Mode: Development" on Overview;
  `dev_mode_enabled` rows in the audit log carry the same badge.
- App: red strip under the title bar of every window (sign-in, main, settings, diagnostics); `DEV` tag
  on incoming-call panels and on the menu bar icon; a "Development server" line in the status menu.

## 10. Motion

Durations `--duration-fast` 120 ms (hover, switch) and `--duration` 200 ms (drawer, sheet); easing
`--ease`. Nothing loops except loading indicators. With `prefers-reduced-motion: reduce` every
transition and animation is effectively off, skeletons stop pulsing and spinners turn into a static
ring. Incoming calls are announced by sound and the panel, never by shaking or flashing.

## 11. Text and translation

- Every visible string comes from an i18n key; translations come from OwnLate. Keys: `console.<area>.<item>`,
  `app.<area>.<item>`, shared `common.<item>`. The mockups mark each string with `data-i18n` and list all
  keys with their English text in [`mockups/strings.en.json`](mockups/strings.en.json).
- Placeholders use ICU syntax (`{name}`, `{count}`); counts use ICU plural rules in the implementation.
  No string is built by concatenation.
- Not keyed: user data (names, numbers, addresses) and text the server sends already localised
  (challenge field labels, `message`, `error.message`, `error_description`, method labels).
- Layouts allow 35 % longer text: buttons size to content, labels wrap, nothing is truncated without a
  tooltip.
- Dates and times follow the user's locale; the audit log states the time zone.

## 12. Accessibility checklist

- Logical tab order equals visual order; console pages start with "Skip to content".
- Dialogs: `role="dialog"` or `alertdialog` for destructive confirmations, focus moves to the safe
  button (Cancel), Esc closes, focus returns to the trigger.
- Banners that appear after an action use `role="status"`; blocking errors use `role="alert"`.
- Level meters use `role="meter"`; the call timer uses `role="timer"`.
- Targets at least 32 px on desktop and 44 px on narrow console layouts.
- Incoming-call panels take keyboard focus only when clicked, so typing in another app never answers
  a call; once focused, Tab moves between Decline and Answer.
