# Hail console

The administrator web console of the Hail server (SERVER §9): React 19, TypeScript and Vite. The
server embeds the built files and serves them under `/console/`.

The screens follow the approved mockups in `docs/design/` (tokens and components in `src/design/`). The data
layer is written against the draft contract `docs/design/ADMIN-API.md`; until the server implements it
the console runs on a mock of that API.

## Commands

| Command                                     | What it does                                                     |
| ------------------------------------------- | ---------------------------------------------------------------- |
| `pnpm --filter @hail/console dev`           | Dev server at `http://localhost:5173/console/` with the mock API |
| `pnpm --filter @hail/console build`         | Type-check and build into `console/dist`                         |
| `pnpm lint`, `pnpm typecheck`, `pnpm test`  | Checks run by CI (from the repository root)                      |
| `pnpm --filter @hail/console contract:sync` | Copy `src/api/contract.ts` into ADMIN-API.md                     |

## Mock or HTTP

`VITE_HAIL_API=mock|http` selects the implementation of `AdminApi`. Without it, `dev` uses the mock and a
production build uses HTTP.

- `mock` (`src/api/mock`): deterministic example organisation (12 users, 5 groups, 3 SIP servers, 14
  accounts, 6 devices, 200 audit entries), latency, pagination, search, validation, ETags and Problem errors.
  Secrets are never stored. Scenarios switch with `?state=empty|loading|error|save_error` or the Developer
  panel (bottom right, visible only in `dev` with the mock). `?dev=1` shows the dev-mode banner,
  `?state=error|locked|change|loading|unavailable` on `/login` shows the sign-in variants. Sign in with any
  user name and a password other than `wrong`; a name containing `locked`, `change` or `unavailable` shows
  that outcome.
- `http` (`src/api/http`): `fetch` to `/api/v1/admin/...` with the session cookie, `X-CSRF-Token` on unsafe
  methods, `If-Match` on edits, `Idempotency-Key` on creations, problem details turned into `ApiError`.
  Sign-in is a redirect to the server's own page, so the console never handles a password.

## Layout

```
src/api         contract.ts (types of the contract), adminApi.ts (interface), mock/, http/
src/app         providers (API, session, theme), shell, guards, developer panel
src/components  design-system components (Button, Dialog, DataTable, ...)
src/design      tokens.css, components.css, console.css, app.css
src/i18n        en.json, ru.json, t(), ICU subset (parameters and plurals), locale state
src/pages       one file per screen
src/validation  rules shared by the forms and the mock server
```

## Language

English and Russian. The first visit follows the browser language; the choice in the account menu is kept
in `localStorage` (`hail-console-locale`) next to the theme, and nothing else is stored in the browser. Both
catalogues have the same keys and placeholders (a test checks it); Russian plurals use `one`, `few`, `many`
and `other`. Switching the language remounts every screen: unsaved form input and open dialogs (including
a one-time password still on screen) are dropped and the data is fetched again.

Rules: no comments, no inline types, every user-facing string is an i18n key, no external fonts or CDNs;
tests in `src/**/*.test.ts(x)` enforce the mechanical ones.
