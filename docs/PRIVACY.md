# Hail privacy policy

Effective date: 2026-12-24

This is the privacy policy of Hail and of the Hail Softphone app on Google Play. It covers the Android app, the iPhone app, the desktop app and the self-hosted Hail server, all published as open source in the repository [GlobalArtInc/hail](https://github.com/GlobalArtInc/hail) by GlobalArt ("we", "the publisher").

## In short

- Hail is a softphone. It places and receives calls through a SIP server that you or your organisation choose. We do not sell or offer a public calling service. We run a Hail server only for our own organisation: if your account was issued on it, we are its operator and the Hail server section below applies to us.
- We do not collect your data. The apps send nothing to the publisher: no analytics, no crash reports, no advertising, no tracking, no accounts with us.
- What the apps handle goes to the SIP server you configure, or stays on your device. This policy lists exactly what.
- If your organisation runs a Hail server, that organisation, not the publisher, controls the data on it.

## Who is responsible for what

| Party | Role |
|---|---|
| The publisher (GlobalArt) | Writes and distributes the apps and the server software. Receives no data from the apps. Has no access to any Hail server or SIP server run by others. |
| You or your organisation, as operator of a SIP server or Hail server | Decides what is stored on that server, for how long, and who can read it. Its privacy policy applies to that data. |
| Your telephone carrier or SIP provider | Sees the calls routed through it under its own terms. |

## Android app (Hail Softphone)

The Android app is a manual SIP client. It does not sign in to a Hail server, it has no account with the publisher, and it does not register for push notifications. While the app is open, an incoming call is shown on screen, plays the system ringtone and vibrates, following the ringer mode of the phone; a second call during a conversation is signalled by a call waiting tone instead. There is no notification yet.

**Permissions.** The app requests four permissions:

- `INTERNET`: to reach your SIP server.
- `RECORD_AUDIO`: to capture your voice during a call. Android asks for it when you place or answer your first call. If you refuse, calls cannot be made.
- `MODIFY_AUDIO_SETTINGS`: to switch the speaker and the call audio mode.
- `VIBRATE`: to vibrate for an incoming call.

The app does not read your device address book, location, photos, files, device identifiers or advertising ID.

**What is sent, and to whom.** Everything below goes only to the SIP server and the call partner you chose, never to the publisher:

- SIP account details you typed: user name, authentication user name, server address and port, and a password used for digest authentication when registering. The transport (TLS, TCP, UDP) and media encryption (SRTP) are your choice. New accounts default to TLS with SRTP required. If you select UDP or TCP, neither signalling nor audio is encrypted. With TLS, the audio is unencrypted when SRTP is off and may be when it is optional.
- The number or SIP address you dial, and the caller identity of incoming calls.
- Your voice during a call, as audio packets.
- Network details inherent to the protocol, such as your IP address.

The server name you typed is looked up by the resolver of the device, which follows your network and your Private DNS setting.

**What is stored on the device.** All of it sits in the app's private storage, excluded from Android cloud backup (`allowBackup` is off):

- SIP account settings (everything above except the password), in a local database.
- Contacts and favourites that you enter yourself, in the app's private preferences.
- Call history: number or address, display name, direction, start time, duration and outcome. The app keeps at most 10,000 entries and at most 365 days.
- The selected line.
- A copy of the system root certificates, used by the SIP engine.
- A technical log file with at most 4 MiB, plus one rotated copy. The core removes known secret patterns such as passwords and authentication headers before writing it. It stays on the device. The Android app has no function to export or upload it.

**Passwords.** The Android app keeps SIP passwords in memory only. They are not written to disk, and you enter them again after the app process restarts.

**Deletion.** Deleting an account or a contact in the app removes it from the device. Call history is pruned automatically as stated above and can be removed by clearing the app's storage in Android settings (Settings, Apps, Hail Softphone, Storage, Clear data) or by uninstalling the app. The publisher holds none of this data, so there is nothing to request from us.

## iPhone app

The iPhone app can run in two modes: with a Hail server (you enter the server address and sign in) or with SIP accounts typed in by hand.

- **Microphone and local network.** The microphone is used for calls. The local network permission lets the app reach phone systems on your network.
- **Hail server mode.** The app contacts only the server address you entered, over HTTPS. It discovers the server's sign-in methods, signs you in through the system browser, and receives a profile with your SIP accounts. It tells the server a description of the device: platform, app and core versions, device model and operating system version. It fetches user pictures and the directory from that server.
- **Storage.** Settings, history and manual account metadata are in the app's local database. Sign-in tokens and SIP passwords are in the iOS Keychain, readable only after first unlock and never synchronised to other devices.
- **Recents.** Calls appear in the system Phone app's Recents only if you switch on "Show Hail calls in iPhone Recents" in Settings, Privacy. It is off by default. When on, iCloud may copy those entries to your other Apple devices.
- **Clear history.** Settings, Privacy has a "Clear history" command. It removes the history on the iPhone and changes nothing on the server.
- **Apple privacy manifest.** The app declares that it does not track you and collects no data types. It declares use of file timestamps, disk space and user defaults APIs for its own function.
- The app does not read your contacts and does not register for push notifications.

## Desktop app

The desktop app (Tauri, built on the same core) works like the iPhone app: Hail server sign-in or manual SIP accounts, local history, microphone for calls. Secrets go to the operating system's secret store (macOS Keychain or the Linux Secret Service). When none is available, secrets are kept in memory only and you sign in again after each start. The app does not send usage statistics to the publisher.

## Hail server (self-hosted)

The Hail server is software that an organisation runs on its own infrastructure. The publisher has no access to it. Its operator decides how it is configured. According to its documented data model it can hold:

- users: e-mail address, display name, status, groups, attributes and password hashes (Argon2id) where the server's own sign-in is used;
- SIP server profiles and SIP accounts, with their secrets encrypted under the operator's key;
- devices: platform, app and core versions, model, operating system version, last seen time;
- sessions and refresh families, signing keys and authorisation codes;
- an append-only audit log of sign-ins, device changes, credential deliveries and administrative changes;
- directory entries, and user pictures: uploaded by an administrator or, if the operator switches it on, fetched from Gravatar.

**Gravatar.** It is off by default. When the operator turns it on, the server sends the SHA-256 hash of each active user's e-mail address, with the server's IP address, to gravatar.com (Automattic). The apps never contact Gravatar themselves.

**Push.** The server contains an optional sender for Apple push notifications, which the operator configures with its own Apple credentials. The apps in this repository do not register for push notifications at this time. We will update this policy before that changes.

Users of an organisation's server should ask that organisation about retention, access and deletion on the server.

## Sharing, selling and advertising

We do not sell or share personal data, we show no advertisements, and we use no advertising identifiers, analytics or tracking libraries. The only recipients of data from the apps are the servers you configure; the DNS servers of your network, or the private DNS provider you configured, answer the lookups of their names.

## Security

Connections to a Hail server use HTTPS. SIP over TLS validates the server certificate against the operating system's trusted certificate authorities. Secrets are kept in the platform secret store or in memory as described above. Logs are redacted before being written. No measure is perfect, and a call over UDP, TCP or without SRTP is not protected on the network.

## Children

Hail is a business telephony tool and is not directed to children. We do not knowingly collect data from children, because we do not collect data from anyone.

## Changes

We will publish changes to this file in the repository, with a new effective date. Its history is visible in Git.

## Contact

Open an issue at [github.com/GlobalArtInc/hail/issues](https://github.com/GlobalArtInc/hail/issues) with the label "privacy" if the label exists, or the word "privacy" in the title. Issues are public, so never post passwords, phone numbers or other personal data there. For a matter that must stay private, state that in the issue without details and we will arrange a private channel.
