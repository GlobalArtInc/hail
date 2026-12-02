# Hail stage 1 mockups

Clickable static mockups of the two stage 1 interfaces: the admin console (SERVER §9, ROADMAP S13a and
S13b) and the macOS app (DESIGN §6, ROADMAP D1 to D7). They are for review before implementation; no
product code depends on them.

- [`DESIGN-SYSTEM.md`](DESIGN-SYSTEM.md): typefaces, colour tokens with the contrast table, type and
  spacing scales, controls, states, icons, motion, translation and accessibility rules.
- [`mockups/index.html`](mockups/index.html): index of every page and state.

## How to open

Double-click `mockups/index.html`. Everything works offline from the file system: plain HTML and CSS, no
external fonts, images, scripts or CDNs. Chrome, Safari and Firefox from 2024 on are fine (the theme
uses CSS `light-dark()` and `:has()`).

Every page has a **Mockup controls** button in the bottom-right corner (not part of the design):

- **Theme**: System, Light or Dark. Pure CSS; the choice is remembered between pages.
- **Server reports `dev_mode: true`**: shows the development-mode banners and tags on every screen.
- **State**: switches the page between its variants (empty, loading, error, dialogs and so on).

The same can be set in the address: `?state=empty`, `?theme=dark`, `?dev=1`; `?shot=1` hides the
controls for screenshots. The only script, `mockups/mock.js`, applies these parameters; without it a
page shows its default state.

To see the narrow console, make the browser window 390 px wide (or use the browser's device mode); the
sidebar turns into a drawer behind the menu button and tables turn into cards. macOS windows are drawn
at their real sizes, with the narrow main window as a `compact` state.

## Files

| Path | What it is |
|---|---|
| `mockups/tokens.css` | Design tokens: colours (light and dark through `light-dark()`), type, space, radii, shadows, controls, motion |
| `mockups/components.css` | Shared components: buttons, fields, switches, segmented controls, badges, banners, tables, lists, dialogs, skeletons, empty and error states |
| `mockups/console/console.css` | Console layout: top bar, sidebar and drawer, page header, forms, policy rows, responsive tables |
| `mockups/macos/macos.css` | App windows: title bar, sidebar, keypad, call view, sheets, incoming panel, settings, diagnostics, menu bar |
| `mockups/mock.css`, `mockups/mock.js` | Mockup controls only (theme, development mode, state); not part of the product |
| `mockups/strings.en.json` | Every i18n key used on the pages with its English text |
| `mockups/console/*.html` | 12 console pages |
| `mockups/macos/*.html` | 12 app pages |

Shared parts (top bar, sidebar, window frames) are repeated in each page on purpose, so that every
file opens on its own without a build step.

## Pages and states

### Admin console

| Page | States (`?state=`) |
|---|---|
| [Sign-in page (server-hosted)](mockups/console/login.html) | `default`, `error` wrong password, `locked` locked out, `change` forced password change, `loading` submitting, `unavailable` server busy |
| [Overview](mockups/console/overview.html) | `default`, `empty` fresh install with a setup checklist, `loading`, `error` |
| [Users](mockups/console/users.html) | `default`, `empty`, `loading`, `error`, `create` add-user dialog with a validation error, `noresults` no search results |
| [User card](mockups/console/user.html) | `default`, `disable` confirmation, `disabled` disabled user, `reset` reset password, `reset-done` one-time password shown once, `loading`, `empty` not found, `error` |
| [Groups](mockups/console/groups.html) | `default`, `empty`, `loading`, `error`, `create` new group, `delete` confirmation |
| [SIP servers](mockups/console/sip-servers.html) | `default`, `empty`, `loading`, `error` |
| [SIP server form](mockups/console/sip-server.html) | `default` edit, `new` empty form, `invalid` field errors, `error` save failed, `loading` |
| [SIP accounts and assignments](mockups/console/accounts.html) | `default`, `empty`, `loading`, `error`, `password` replace password (write-only) |
| [Sign-in methods](mockups/console/methods.html) | `default`, `empty` no method enabled, `loading`, `error` |
| [Policies](mockups/console/policies.html) | `default` organisation layer, `group` group layer, `user` user layer, `empty` no overrides, `loading`, `error` |
| [Devices](mockups/console/devices.html) | `default`, `empty`, `loading`, `error`, `revoke` confirmation, `revoked` after revoke |
| [Audit log](mockups/console/audit.html) | `default` with an expanded change diff, `empty` no matches, `loading`, `error` |

Every console page also has the development-mode banner (Mockup controls) and the 390 px layout.

### macOS app

| Page | States (`?state=`) |
|---|---|
| [First run and sign-in](mockups/macos/signin.html) | `default` address or e-mail, `resolving`, `notfound` server not found, `tls` untrusted certificate, `offline`, `update` server needs a newer app, `methods` method list with an unsupported method greyed out, `challenge` password step, `challenge-error` wrong password, `locked` account locked, `change` new-password step, `otp` one-time-code step, `newer` unknown step kind, `browser` waiting for the browser, `provisioning` setting up |
| [Main window: keypad and app states](mockups/macos/main-keypad.html) | `default` typing with matches, `idle`, `offline` no network, `unreachable` server unreachable (calls still work), `update` an account needs a newer app, `failed` registration failed, `revoked` signed out by the administrator, `noaccounts`, `compact` narrow window |
| [Main window: favourites](mockups/macos/main-favourites.html) | `default`, `empty` |
| [Main window: recents (history)](mockups/macos/main-recents.html) | `default`, `missed` filter, `empty`, `compact` narrow window |
| [Main window: directory](mockups/macos/main-directory.html) | `default`, `search`, `loading`, `noresults`, `error`, `offline` |
| [Active call and transfer](mockups/macos/call.html) | `default` one call, `ringing` outgoing, `two` second line on hold, `keypad` DTMF, `transfer` transfer sheet, `consult` talk-first transfer, `reconnecting` network change, `insecure` unencrypted call, `compact` narrow window |
| [Incoming call window](mockups/macos/incoming.html) | `default` idle, `waiting` during a call (hold and answer), `stacked` two calls at once |
| [Settings: accounts](mockups/macos/settings-accounts.html) | `default` provisioned account (locked), `manual` personal account (editable), `add` add personal account with a validation error, `denied` personal accounts off by policy, `update` account needs a newer app, `signedout` without a server |
| [Settings: audio](mockups/macos/settings-audio.html) | `default` with level meter, `testing` test tone playing, `denied` no microphone permission |
| [Settings: about and updates](mockups/macos/settings-about.html) | `default` up to date, `checking`, `available` update ready, `required` update required |
| [Call diagnostics](mockups/macos/diagnostics.html) | `default` live call, `poor` poor network, `idle` no call, `exported` export done |
| [Menu bar item](mockups/macos/menubar.html) | `default` registered, `unregistered`, `offline`, `update` required; plus a legend of the four icon shapes |

Conference (stage 3) is not drawn.

## Decisions taken in these mockups

1. **Console navigation**: one left sidebar grouped as People (Users, Groups), Telephony (SIP servers,
   SIP accounts), Access (Sign-in methods, Policies, Devices), Records (Audit log), with Overview on
   top. No organisation switcher (SERVER S-ADR-7). Below 1024 px it becomes a drawer.
2. **Lists with a side panel** for groups and SIP accounts (edit without leaving the list); a full page
   for SIP servers, because the form is long and grouped in six sections with a hint under every field.
3. **Assignments** are edited on the account (who gets it, with a position) and seen on the user card
   (the user's accounts in app order with move up and down). Position is the `Assignment.order` field.
4. **Policies** show one table per layer with columns Setting, Value, Source, Lower layers (lock).
   Inherited values are dashed and read-only until "Override"; values locked above show a lock and
   say who locked them. A banner on the page says the app applies policies and the PBX enforces
   (DESIGN principle 2).
5. **Secrets are write-only** in the console: SIP passwords show only "Stored · changed on"; a one-time
   user password is shown once. Disable-user and revoke-device confirmations say that a static PBX
   password copied from a device keeps working until it is changed on the PBX (SERVER S-ADR-4).
6. **App main window**: a sidebar (Keypad, Favourites, Recents, Directory, Voicemail with counters) and
   an account status list at its bottom; the keypad field also searches the directory and recents.
   Below 640 px wide the same content uses a bottom tab bar.
7. **Calls live in the main window**: line cards on top (the one you hear has the accent outline), the
   focused call in the middle, one row of controls with End call last. An "On call" button stays at
   the top of the sidebar while you browse other sections.
8. **Transfer** is one sheet with two buttons: "Transfer now" (blind) and "Talk first" (attended,
   default), then a bar with "Complete transfer" and "Cancel transfer".
9. **Incoming call**: a separate floating, non-activating panel per call at the top right; during a call
   the answer button becomes "Hold and answer".
10. **Sign-in** always shows the server's domain in a chip once it is known; challenge fields and their
    labels come from the server and are drawn generically, including a one-time-code example for later
    servers and the "needs a newer Hail" path for unknown steps.
11. **Settings** has three tabs in stage 1, as in ROADMAP D4: Accounts, Audio, About. Provisioned
    accounts show a lock and "Managed by Example Corp"; only ringing preferences are editable.
12. **Development mode**: red banner in every console page and every app window, `DEV` tags on the
    incoming panel and menu bar icon (DESIGN-SYSTEM §9).

## Open questions for the owner

1. **Accent colour and mark.** Default: indigo `#4245CF` (dark `#4C50D6`) and the placeholder "h" mark
   until the trademark search; the final logo is a separate task. Alternative: give a brand colour now.
2. **Server branding in the app.** Default: a server's `branding.accent` replaces the accent only when it
   passes the contrast check, and never the status colours. Alternative: ignore branding in stage 1.
3. **Where an active call lives.** Default: inside the main window (one place for lines, transfer and
   history). Alternative: a separate call window that can float over other apps.
4. **Answering from the keyboard.** Default: the incoming panel never steals focus and has no global
   shortcut in stage 1 (global hotkeys are a stage 3 feature). Alternative: a configurable global
   "answer" shortcut now.
5. **Settings scope in stage 1.** Default: Accounts, Audio, About, as in ROADMAP D4. Alternative: add a
   General tab now with language, launch at login and Do Not Disturb, which DESIGN §6 lists for
   settings.

## Checks done on these files

- Screenshots of key pages in both themes at 1440 and 390 px (console) and at window sizes (app),
  taken with headless Chromium at device pixel ratio 1.
- Contrast of every text and control pair: table in DESIGN-SYSTEM §4, all pass AA in both themes.
- No literal font sizes outside `tokens.css`; the smallest token used for text other than counters is
  14 px.
- No external URLs: the only `https://` strings are the invalid input example and its error message on
  the SIP server form.
- Keyboard: skip link, visible focus ring, tab order checked on the console and the app keypad.

## Screenshots

`screenshots/` holds PNG captures of the key screens in both themes (console at 1440 and 390 px, macOS windows at their real size), the empty, loading and error states, and three overview sheets (`sheet1.png` to `sheet3.png`).
