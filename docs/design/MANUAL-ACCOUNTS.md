# Hail manual accounts (C8)

`hail_core::accounts` keeps the SIP accounts a user types in by hand and decides, from the server policy
`manual_accounts`, whether they may run. `ManualAccounts::start(core, engine, secrets, config)` loads the
stored accounts and spawns one task on the core runtime; one `ManualAccounts` runs per core. The app hands it the same `AccountEngine` the
provisioning sync uses and an `auth::SecretStore`; it never touches SQLite or the password itself.

## Storage

- Rows live in the `manual_account` table of the core database: random 128-bit hex id, label, display
  name, user part, authentication user, domain, port, transport and SRTP mode. Rows are validated again on
  load; a row that no longer passes is skipped and counted in `AccountsSnapshot::problems`.
- The password goes to the secret store as `SecretKind::ManualPassword` with the account id as subject
  (the issuer part of the key is the fixed word `local`, which no issuer URL can equal). It is never
  written to SQLite, logs, `Debug` output or error texts.
- At most `MAX_MANUAL_ACCOUNTS` (32) accounts exist.

## Input rules

Domain: ASCII host name (labels of letters, digits and hyphen, 63 characters at most, no leading or
trailing hyphen, a non-numeric last label) or an IP literal, 253 bytes at most, stored in lower case.
User part: `[A-Za-z0-9._~+*-]`, 64 bytes at most. Authentication user: printable ASCII without space, `"`
and `\`, 128 bytes at most. Label and display name: 64 characters, trimmed, no control, line-separator
or direction characters. Port: 1 to 65535. Password: 1 to 256 bytes without control characters. Create
needs a password; update replaces every field (an absent label falls back to the domain) and keeps the
stored password when none is given.

## Engine keys and identity

A manual account is registered under the key `manual:<id>`. Provisioned account ids match
`[A-Za-z0-9._~-]{1,128}`, so a manual key never equals a provisioned key even when the plain ids are
equal. The API of manual accounts looks ids up in the manual table only; an id of a provisioned account is
`NotFound`.

## Access

`ManualAccess` is the one input that decides what runs:

| Value | Meaning | Manual accounts |
|---|---|---|
| `Unresolved` | the app has not said how it runs yet (start-up default) | off |
| `Standalone` | no session, no organisation | on |
| `Pending` | signed in, policy not known yet (no cache, server not answered) | off |
| `Allow` | policy `allow`, or the key absent | on |
| `Deny` | policy `deny`, or an unknown value | off |
| `AllowDomains(list)` | policy `allow_domains` and `manual_account_domains` | only domains in the list (exact, case-insensitive) |

The app calls `standalone()` when no session exists and `follow(&provisioning)` right after
`Provisioning::start`. After `follow` the access comes from the provisioning actor: `Pending` from the
start, the cached or fetched profile as soon as one is loaded (not after the line sync ends), and
`Standalone` once the wipe of a sign-out or revocation has finished. A dropped or shut down
`Provisioning` keeps the last access, so a restart never opens a window. A restart under `deny` therefore
starts `Unresolved`, becomes `Pending` and then `Deny` from the cache without registering anything.

Accounts the access does not permit are removed from the engine; their rows and passwords stay. While
they are off, create, update and delete refuse with `Forbidden`. A change of access preempts a line that
is still being registered; `ENGINE_APPLY_TIMEOUT` (10 seconds) and `ENGINE_REMOVE_TIMEOUT` bound the
engine calls. A line the engine refused, did not register in time or did not remove is retried with the
backoff of `ManualConfig`.

## Snapshot and events

`ManualAccounts::snapshot()` lists the provisioned accounts of the followed provisioning first
(`origin: Provisioned`, `locked: true`) and then the manual ones (`origin: Manual`, `locked: false`).
A manual account the access does not permit has `status: DisabledByPolicy`, no label and no details; the
UI hides it (`AccountEntry::visible`). `CoreEvent::AccountsChanged` is raised when the manual accounts,
their line states or the access change; provisioned changes still raise `ProvisioningChanged`.

## Not covered

- The engine adapter, the settings screen (D4) and the mapping of `Line` onto engine settings.
- `srtp_required` and `allowed_codecs` of the profile do not apply to manual lines.
- Organisation domain rules beyond the exact list (wildcards, suffixes) are not defined by the server.
- A line that lost its password in the secret store shows `NoCredentials` and is not retried by timer.
