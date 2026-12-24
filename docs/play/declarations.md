# Google Play Console: App content declarations for Hail Softphone

Package `dev.globalart.hail`. Proposed answers for every item under App content, each with the file that justifies it. Marks used in the last column:

- **PROPOSED**: follows directly from the code, enter it as written. Re-read the question in the Console, because wording changes.
- **OWNER ONLY**: a legal, commercial or risk decision that the publisher must make. A recommendation is given, but nobody else may decide it.

Facts about the app that every answer relies on (all from `apps/android`):

- Permissions in `AndroidManifest.xml`: `INTERNET`, `ACCESS_NETWORK_STATE`, `RECORD_AUDIO`, `MODIFY_AUDIO_SETTINGS`. Nothing else. No ad permission, no `AD_ID`, no foreground service, no contacts, location, storage or camera permission.
- No third-party SDK: `build.sh` compiles `Main.java` with `javac` against `android.jar` and links one Rust library (`hail_ffi`). There is no Gradle dependency list.
- The app connects only to the SIP server the user types in (and to DNS). It has no sign-in to a Hail server: `Main.java` sends `signin_skip` as soon as the core reports "no session".
- Accounts are manual (`manual_create` in `Main.java`). SIP passwords live in memory only: on Android the core's secret store resolves to the ephemeral backend (`crates/hail-core/src/secrets/open.rs`, no store for `target_os = "android"`), and `apps/android/README.md` says so.
- Contacts and favourites are saved by the user in app-private `SharedPreferences` (`Main.java`, `save()`). `android:allowBackup="false"`.
- Call history, account metadata and a redacted log are in `getNoBackupFilesDir()` (`Main.java` `start()`; `crates/hail-core/migrations/`).

## 0. Before the first upload (findings that block or delay the release)

| Item | Finding | Evidence |
|---|---|---|
| Target API level | Google Play requires new apps and updates to target Android 16 (API 36) since 2026-08-31. The manifest says `targetSdkVersion` 35, and `bundle.sh`, `build.sh` and `google-play.yml` use platform and build-tools 35. Move to 36 before uploading, then test the Android 16 behaviour changes. No exemption for the internal track is documented, so plan as if it applies to every track. | `apps/android/AndroidManifest.xml`; `apps/android/build.sh`; support.google.com/googleplay/android-developer/answer/11926878 |
| Privacy policy in the app | Play requires the policy link in the Console and also inside the app. `Main.java` has no such link. Add one, for example on the Accounts screen, before a release that is checked by policy review. Needs a code change by an executor. | `apps/android/Main.java` `accounts()` |
| Interface language | The whole interface is Russian. The English listing says so. Reviewers who do not read Russian need the label map in section 2. | `apps/android/Main.java` |
| 16 KB pages | The Rust library links with `max-page-size=16384` and `bundle.sh` uses `zipalign -P 16`. Confirm with the Console warning or an alignment check after the first build. | `apps/android/native.sh`, `apps/android/build.sh` |
| First bundle | The Publishing API cannot create the first release of a new app. The first AAB must be uploaded by hand in the Console. With `upload=true` the workflow saves `target/Hail.aab` as an artifact before the Google auth step, so it can be downloaded and uploaded. | `.github/workflows/google-play.yml` |
| Draft app and release status | `publish.py` sends status `completed`. Reports say a Draft app only accepts `draft` releases, so expect this to fail until the app has left Draft. The internal track may have to be addressed as `qa` instead of `internal`. | `apps/android/publish.py` |
| Privacy policy before upload | Bundles that request `RECORD_AUDIO` have been reported rejected until a privacy policy URL is entered. Enter it first. | Section 1 |
| Closed test before production | If the account was created after 2023-11-13, production needs a closed test with at least 12 testers opted in for 14 days. Internal testing does not count. Whether this account is affected is **OWNER ONLY** to check on the Console dashboard. | support.google.com/googleplay/android-developer/answer/14151465 |
| Version name | `android:versionName` is `0.1.0-test` and `bundle.sh` does not change it, so testers see that. Acceptable for internal testing. | `apps/android/AndroidManifest.xml` |

## 1. Privacy policy

| Field | Proposed answer | Evidence | Mark |
|---|---|---|---|
| Privacy policy URL | `https://github.com/GlobalArtInc/hail/blob/main/docs/PRIVACY.md` | `docs/PRIVACY.md`. The file must be on `main` and public before the URL is saved. A rendered Markdown page in a public repository satisfies "active, public, not a PDF, not editable". Acceptance is up to the reviewer. A GitHub Pages copy is the safer alternative. | PROPOSED |
| Developer name in the policy | "GlobalArt". It must match the developer name shown on the store listing. | `docs/PRIVACY.md` | OWNER ONLY (confirm the name) |

## 2. App access

| Field | Proposed answer | Evidence | Mark |
|---|---|---|---|
| Is any functionality restricted? | Yes. All calling needs a SIP account. | `Main.java` `dial()` opens the account form when no account exists. | PROPOSED |
| Credentials | A working test SIP account the owner creates. Provide: server host and port, user name, authentication user name if different, password, transport, SRTP mode, and a number to call (an echo or announcement number). They must always work, be reusable, and not depend on location or time. Let the server accept registrations from any IP, because reviewers connect from unknown addresses. | Google's sign-in details policy, support.google.com/googleplay/android-developer/answer/15748846 | OWNER ONLY (the account and its secrets). Do not commit them. |
| Any other access needed | Microphone permission, granted at the first call. | `Main.java` `mic()` | PROPOSED |

Instructions for the Console field (English; replace the angle brackets):

```
Hail Softphone is a SIP client. It needs a SIP account, and the interface is in Russian. Use the test account below.

1. Open the app. Tap the button at the top left, "＋ Аккаунт" (Add account).
2. In the "SIP-аккаунт" form fill in: "Название линии" (line name) = Test; "SIP-номер" (SIP user name) = <username>; "Сервер" (server) = <host>; "Пароль" (password) = <password>; "Логин авторизации" (authentication user) = <auth user, or leave empty>; "Порт" (port) = <port, or leave empty>; "Транспорт" (transport) = <tls>; "Шифрование SRTP" = <required>. Tap "Сохранить" (Save).
3. When registration succeeds, the button at the top left shows a green dot and the line name.
4. Stay on the "Набор" (Dial pad) tab. Dial <test number> and tap the green "Вызов" (Call) button. Allow microphone access when Android asks. The call starts after you allow it.
5. During the call you can use "Микрофон" (mute), "Клавиши" (DTMF keypad), "Динамик" (speaker), "Удержание" (hold), "Добавить" (second call) and "Перевести" (transfer). The red button ends the call.
6. Other tabs: "Избранное" (favourites), "Недавние" (recent calls), "Контакты" (contacts). The gear icon opens "Аккаунты" (accounts) and "Не беспокоить" (Do not disturb).
7. The password is kept in memory only. If the app is restarted, open the account and enter the password again.
Test credentials are valid at all times and are not tied to a location.
```

Test number: <test number>. Expected result: <what the reviewer hears>.

## 3. Ads

| Field | Proposed answer | Evidence | Mark |
|---|---|---|---|
| Does the app contain ads? | No | No ad SDK and no ad permission: `AndroidManifest.xml`, `apps/android/build.sh` | PROPOSED |

## 4. Content rating (IARC questionnaire)

The Console asks for a contact e-mail and a category first.

| Question | Proposed answer | Evidence | Mark |
|---|---|---|---|
| Category | "Utility, Productivity, Communication, or Other" (use the closest label if the wording differs) | `docs/play/listing.md` | PROPOSED |
| Violence, blood, sexual content, nudity, profanity, crude humour, controlled substances, gambling, horror | No to all | The app has no content of its own: `Main.java` is a dial pad, contacts and call controls. | PROPOSED |
| User-generated content | No. Users cannot post content that others browse. | `Main.java` | PROPOSED |
| Can users interact or exchange information? | Yes, by voice calls to whatever number the user dials. No chat, no file or media exchange. Recommended to answer Yes, since the app is a calling tool. This usually adds the "Users Interact" notice and does not raise the age band. | `Main.java` `dial()`, `active()` | OWNER ONLY |
| Shares the user's location | No | No location permission or code | PROPOSED |
| Digital purchases | No | No billing library | PROPOSED |
| Unrestricted web access or browser | No | No `WebView` or browser intent in `Main.java` | PROPOSED |
| News or other categories | No | | PROPOSED |

Expected result: the lowest age band (Everyone or its regional equivalent), possibly with the interaction notice. Verify in the Console result page. If the band is higher than expected, the questionnaire was answered differently from this table.

## 5. Target audience and content

| Field | Proposed answer | Evidence | Mark |
|---|---|---|---|
| Target age groups | 18 and over only | `README.md` calls Hail a business softphone. | OWNER ONLY (proposal) |
| Does the app appeal to children | No | | OWNER ONLY (proposal) |
| Teacher Approved or Designed for Families | Not applicable | | PROPOSED |

Choosing any age group under 18 triggers the Families policy requirements. Avoid it.

## 6. Data safety

Form sections in Console order. Definitions below follow Google's wording as of the research date. Re-read the help text in the Console before submitting.

Important background for the owner: the publisher receives nothing from the app. All data leaves the phone for the SIP server that the user types in, which the publisher neither runs nor controls. Whether that counts as "collected" under Google's definition (data transmitted off the device) is not settled by a source I could verify, and a wrong "No" is a policy violation while a wrong "Yes" is only cautious. So the form below is written conservatively (Option A). Option B is the minimal form. **The choice between A and B is OWNER ONLY.**

Internal-testing-only apps are exempt from the form, but it is mandatory for closed, open and production tracks, so fill it now.

### 6.1 Data collection and security

| Question | Option A (recommended) | Option B | Evidence | Mark |
|---|---|---|---|---|
| Does your app collect or share any of the required user data types? | Yes | No | The app transmits user ID, dialled numbers and voice to the user's SIP server: `Main.java` `edit()`, `dial()`; `crates/hail-sip/src/engine.rs` | OWNER ONLY |
| Is all of the user data collected by your app encrypted in transit? | No. The user can pick UDP or TCP and SRTP "off" (`Main.java` `edit()` spinners). The defaults are TLS and SRTP required. | Not asked | `Main.java` `edit()`, `select()` | OWNER ONLY |
| Do you provide a way for users to request that their data be deleted? | Yes. The publisher holds none of it. The user deletes accounts and contacts in the app and removes the rest by clearing storage or uninstalling. Use the privacy policy URL as the link. | Not asked | `Main.java` (`manual_delete`, contact delete); `docs/PRIVACY.md` | OWNER ONLY |
| Account creation methods | None. The app does not create accounts. It stores credentials of an account that already exists on the user's own server. | same | `Main.java` `edit()` | PROPOSED |
| Independent security review | No | No | | PROPOSED |
| Committed to the Play Families Policy | No | No | | PROPOSED |

### 6.2 Data types (Option A)

Every category not listed here: answer No. Evidence for all of them is the permission list above and `Main.java`.

| Category | Type | Collected | Shared | Processed ephemerally | Required or optional | Purpose | Evidence |
|---|---|---|---|---|---|---|---|
| Personal info | User IDs | Yes: SIP user name and authentication user name, sent to the SIP server to register | No | Yes | Required | App functionality | `Main.java` `edit()`; `docs/design/MANUAL-ACCOUNTS.md` |
| Personal info | Phone number | Yes: numbers or addresses the user dials, caller identity on calls | No | Yes | Required | App functionality | `Main.java` `dial()`, `active()` |
| Audio | Voice or sound recordings | Yes: microphone audio streamed to the call partner during a call. The app records nothing to storage. | No | Yes | Required | App functionality | `Main.java` `mic()`; `AndroidManifest.xml` `RECORD_AUDIO` |

Notes on the rows:

- The SIP password is a credential, not a listed data type. It is used for digest authentication and is not stored (memory only). Mention it in the policy, which `docs/PRIVACY.md` does. No row is needed. If the Console asks where credentials belong, put them under "Personal info, User IDs".
- "Shared: No". The transfer goes to a destination that the user chose and typed, in order to perform the action the user asked for, and the publisher is not a party. Google's help text for "sharing" has an exception for user-initiated transfers. Confirm in the Console tooltip. If a reviewer disagrees, change to Yes for the three rows, which is the only edit needed. **OWNER ONLY.**
- "Processed ephemerally: Yes". The app keeps no copy of voice, and does not store the SIP password. It does keep dialled numbers in the local history, but only on the device. **OWNER ONLY.**
- Not collected, and why: Name and email (never requested). Address book (`READ_CONTACTS` absent; contacts exist only as entries the user typed in and are never transmitted). Location (no permission). Device or other IDs (none read). Diagnostics and crash logs (the core writes a redacted log file locally. The Android app has no export or upload function and no crash reporter). App interactions and search history (no analytics; contact search is local). Messages, photos, files, calendar, health, financial (no such feature).

### 6.3 Option B (not recommended)

All categories No, no encryption question, no deletion question. Supported only by the reading that data sent to a server chosen and operated by the user is not collection by the developer. If chosen, `docs/PRIVACY.md` still applies and must stay accurate.

## 7. Government apps

| Field | Proposed answer | Evidence | Mark |
|---|---|---|---|
| Is the app developed by or on behalf of a government? | No | Publisher is a private organisation, `README.md`. | OWNER ONLY (confirm) |

## 8. Financial features

| Field | Proposed answer | Evidence | Mark |
|---|---|---|---|
| Does the app provide financial features? | No. Select the option that states the app has no financial features, and certify it. | No billing, payments, loans or wallets: `Main.java`, `AndroidManifest.xml` | PROPOSED |

## 9. Health

| Field | Proposed answer | Evidence | Mark |
|---|---|---|---|
| Health apps declaration | The app has no health features. Select that option. | No health permission, Health Connect or health content | PROPOSED |

## 10. Other declarations the Console may show

| Declaration | Proposed answer | Evidence | Mark |
|---|---|---|---|
| Advertising ID | No. The app does not use it. | No `AD_ID` permission or ad SDK: `AndroidManifest.xml` | PROPOSED |
| News app | Not a news app | `listing.md` | PROPOSED |
| COVID-19 contact tracing or status | No | | PROPOSED |
| Sensitive permissions (permissions declaration form) | None needed. `RECORD_AUDIO` is a runtime permission and is not on the restricted list. There are no SMS, call log, background location or all-files permissions. | `AndroidManifest.xml` | PROPOSED |
| Foreground service types | None declared. The app has no service. | `AndroidManifest.xml` | PROPOSED |
| Account deletion URL | Not applicable. The app has no sign-up. Verify that the Console does not ask. | `Main.java` | PROPOSED |
| Free or paid, countries, pricing | Free, countries by owner | `listing.md` | OWNER ONLY |
| Export compliance and US laws | Answer in the Console. Encryption (TLS, SRTP) is used for communications. | `hail_ffi` links OpenSSL (`crates/hail-sip-sys/build.rs`) | OWNER ONLY |
