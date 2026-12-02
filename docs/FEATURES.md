# Feature inventory

Working name of the product: **Hail** (trademark search not done yet; it must be cleared before the
first app-store submission, see ROADMAP §5). Hail is an original, open-source (MIT) implementation of
the feature set that commercial business softphones offer. Every organisation runs its own Hail
server. Hail does not reuse any vendor text, logo, UI asset or protocol extension. This file lists the
reference product's (Bria by CounterPath) features as research input and assigns each a priority for
Hail.

Research date: 2026-12-02. `softphone.com` refused the TLS handshake from the research environment,
so the vendor's `counterpath.com` and `docs.counterpath.com` pages were used instead. Later the same
day the owner's own Bria Solo account dashboard (`solo.softphone.com/dashboard`) was viewed in a
browser (source DASH below); it settles the account-settings model and is mapped field by field in
SERVER.md section 6.1.

## Sources

| Key | Source |
|---|---|
| CMP | counterpath.com/product-comparison: Solo / Teams / Enterprise comparison table (fetched) |
| SvR | "Bria Stretto vs Bria Retail", channel partner PDF, 2019-06-13 (fetched) |
| DUG | docs.counterpath.com Desktop user guide, introduction page (fetched) |
| PUSH | docs.counterpath.com "Bria Push Service", iOS user guide (fetched) |
| API | sourceforge.net/p/briaapi wiki, Desktop API overview (fetched) |
| ENT | counterpath.com/stretto, Enterprise and Stretto page (fetched) |
| SEC | Secondary: search-engine summaries of older guides (Bria 3.0 admin guide, iPhone v3 guide, Enterprise 6.5.5 guide). Treat as **unconfirmed** for current versions |
| REV | User reviews (Capterra, GetApp, App Store) via search summaries |
| DASH | Bria Solo account dashboard on a trial account, viewed first-hand 2026-12-02: Home, Voice and Video (service form, four tabs), Settings and Preferences (DTMF, codecs, devices), Download, Support, Subscription and Profile |

Priority, mapped to the stages in ROADMAP.md:
- **P0**: stage 1 (complete server + macOS client). Every later platform gets all P0 features when it
  ships (iOS in stage 2; Windows, Linux, Android in stage 3).
- **P1**: stage 2 or 3. Stage 2 is iOS with everything iOS needs (edge, push relay, TURN, network
  change); the note says "stage 2" where that applies. Everything else P1 is stage 3.
- **P2**: stage 4. **—**: out of scope.

## Editions of the reference product

| Edition | Positioning | Price (annual term) | Limits | Src |
|---|---|---|---|---|
| Solo | Individual softphone, bring your own SIP service | $2.95/user/month | 3 devices, 5 SIP accounts | CMP |
| Solo Free | Personal, non-commercial | free | 1 device, 1 account | SEC |
| Teams | Small teams; vendor-hosted messaging/presence service | $4.95/user/month | 3 devices, 5 SIP accounts | CMP |
| Teams Pro | Teams plus extras | $9.95 (third-party listing) | unconfirmed | SEC |
| Enterprise (Stretto) | Vendor cloud provisioning + analytics; via channel partners | on request | 4 devices, 5 SIP accounts | CMP, ENT |

Hail has no editions. Everything is open source; each organisation's own server replaces the vendor
cloud.

## 1. Accounts and lines

| Feature | Reference product | Src | Pri | Note for Hail |
|---|---|---|---|---|
| Multiple SIP accounts per client | All editions, up to 5 | CMP | P0 | No hard limit; provisioned plus manual |
| Multiple simultaneous calls (lines) | All | DUG | P0 | Stage 1: 2 active lines; stage 3: unlimited |
| Account login via provider (no SIP settings shown to user) | Enterprise | SvR, ENT | P0 | Core of Hail: server address + sign-in |
| Manual SIP account entry | Solo, Teams | CMP ("ITSP selection") | P0 | Allowed unless server policy forbids |
| Separate SIP identity per device of one user | Enterprise | SvR | P2 | Per-device credentials via PBX adapters |
| Shared/bridged line appearance | Windows only, old versions | SEC | P2 | unconfirmed for current versions |
| SIP settings kept in a server-side account and applied to every device | Solo (web dashboard) | DASH | P0 | The Hail model; changes apply live, not after a restart or re-login |
| Dial plan per service: filter and transform dialled numbers | Solo | DASH | P1 | Ordered rules in the SIP profile, SERVER 6.1 |
| Codec priority per context: desktop, mobile cellular, mobile Wi-Fi (max 5 audio) | Solo | DASH | P0 desktop, P1 mobile (stage 2) | Policy, SERVER 6.1 |
| Restricted SIP and RTP port ranges, custom DNS servers, force outbound proxy | Solo | DASH | P1 | Firewalled sites and split-horizon DNS |
| Device list with revoke (reference limit: 3 devices, unregister after 14 days) | Solo | DASH | P0 list and revoke | Limits optional, default off; no cooldown |

## 2. Calling

| Feature | Reference product | Src | Pri | Note for Hail |
|---|---|---|---|---|
| Hold / resume, mute, speakerphone, redial | All | DUG | P0 | |
| Blind transfer | All | CMP, DUG | P0 | REFER |
| Attended (consultative) transfer | All | DUG | P0 | REFER with Replaces |
| Call forwarding (client side) | All | DUG | P1 | Prefer PBX-side forwarding; client rule as fallback |
| Do not disturb | All | DUG | P0 | Local; reject with 486 |
| Call waiting | All | CMP | P0 | |
| Auto answer | All; remote control of auto answer in Enterprise | CMP, SvR | P1 | Header-triggered auto answer (intercom) as P1 |
| Anonymous calling | All | CMP | P1 | Privacy header / anonymous From |
| Call blocking | All | CMP | P1 | Local block list |
| Local audio conference | 6 parties audio, 5 video | DUG | P1 | 3-way in stage 3, N-way local mix later |
| DTMF RFC 2833/4733, SIP INFO, in-band | All | DUG | P0 | All three |
| Letters-to-digits in dialer | All | CMP | P0 | |
| Call recording (local) | All | CMP, DUG | P1 | Policy: allowed / forbidden / always |
| Call recording toggled by admin | Enterprise | SvR | P1 | Same policy object |
| Call monitoring (supervisor) | Enterprise, needs network support | SvR | — | PBX feature |
| Remote SIP call control | Enterprise | CMP | P2 | uaCSTA / Click-to-dial from server |
| SMS through mobile network | Enterprise, needs network support | SvR, CMP | P2 | SIP MESSAGE if PBX supports |

## 3. Audio and codecs

| Feature | Reference product | Src | Pri | Note for Hail |
|---|---|---|---|---|
| Opus | Desktop | DUG | P0 | BSD, bundled |
| G.722 | Desktop, mobile | DUG, SEC | P0 | Public-domain implementation |
| G.711 A-law / µ-law | All | DUG | P0 | |
| G.729A/B | Desktop; mobile as paid add-on | DUG, SEC | — | Patents expired 2017, but the only open implementation (bcg729) is GPL-3.0, which the MIT project cannot link. Leave transcoding to the PBX |
| GSM | Desktop | DUG | P2 | |
| iLBC | Mobile | SEC | P2 | BSD implementation exists |
| SILK, Speex | Desktop, mobile | DUG, SEC | — | Superseded by Opus |
| AEC, AGC, VAD | All | DUG | P0 | WebRTC APM on desktop, OS voice processing on mobile |
| Noise suppression | not stated | — | P0 | WebRTC APM NS |
| Automatic audio/video device detection | All | DUG | P0 | Hot-plug, switch mid-call |
| Separate ring device | unconfirmed | — | P0 | Ring on speakers, talk on headset |

## 4. Video and collaboration

| Feature | Reference product | Src | Pri | Note for Hail |
|---|---|---|---|---|
| Video calls up to 1080p | All | DUG, SvR | P1 | VP8 everywhere; H.264 via OS codec / Cisco binary |
| H.264, VP8 | Desktop | DUG | P1 | See DESIGN ADR-1 licensing |
| Hosted meeting room with screen sharing | Enterprise (vendor-hosted) | SvR | — | Not a softphone feature; integrate an external meeting service later |

## 5. Messaging and presence

| Feature | Reference product | Src | Pri | Note for Hail |
|---|---|---|---|---|
| IM and presence | Teams (hosted), Enterprise (Stretto) | CMP, DUG | P2 | Matrix, see SERVER S-ADR-6 |
| SIP SIMPLE presence/IM | Enterprise | CMP | — | Weak PBX support |
| Bring-your-own XMPP account | Enterprise | CMP, SvR | — | Matrix instead |
| Persistent chat rooms, message sync | Teams, Enterprise | CMP | P2 | Matrix gives both |
| File transfer | Teams, Enterprise | CMP | P2 | Matrix media |
| Busy lamp field (BLF) | Listed in briefs; mobile support unconfirmed | SEC | P1 | SUBSCRIBE dialog event package |

## 6. Contacts, directory, history

| Feature | Reference product | Src | Pri | Note for Hail |
|---|---|---|---|---|
| Call history | All | CMP, DUG | P0 | Local in stage 1, synced across devices in stage 3 |
| Contact list and favorites | All | DUG | P0 | Favorites = speed dial |
| Contact import/export | All | CMP | P1 | vCard |
| Outlook contacts and Office integration | Windows | CMP, DUG | P2 | Microsoft Graph, user-consented |
| macOS address book | Mac | CMP, DUG | P1 | Contacts framework |
| Google contacts | Desktop | CMP, SvR | P2 | People API, user-consented |
| LDAP / Active Directory | Enterprise | CMP, SvR | P1 | Server-side sync, clients never hold LDAP credentials |
| CardDAV | not stated | — | P1 | Server-side source |
| Organisation directory with extensions | Enterprise | SvR | P0 | Built from server users |
| Salesforce / CRM integration | Enterprise; extra charge in retail | SvR | P2 | Through local API |

## 7. Voicemail

| Feature | Reference product | Src | Pri | Note for Hail |
|---|---|---|---|---|
| Message-waiting indicator (MWI) | All | DUG, SvR | P0 | SUBSCRIBE message-summary |
| Voicemail retrieval (dial voicemail number) | All | CMP | P0 | Number from profile |
| Visual voicemail | not stated | — | P2 | Needs PBX API; adapter per PBX |

## 8. Desktop integration and devices

| Feature | Reference product | Src | Pri | Note for Hail |
|---|---|---|---|---|
| Click to dial, URI handling | All | CMP | P0 | `tel:`, `sip:`, `sips:`, `callto:` |
| Desktop API for third-party apps | Windows | API | P2 | Local authenticated WebSocket API |
| USB / Bluetooth headsets | All | SEC | P0 | As audio devices |
| Headset call control (HID hook switch, mute) | unconfirmed | — | P1 | USB HID Telephony page only, no vendor SDKs |
| Global hotkeys | unconfirmed | — | P1 | Answer, hang up, mute |
| Installer for mass deployment | Enterprise (MSI) | CMP | P0 | Stage 1: notarised DMG and PKG for macOS; MSI, deb/rpm, Flatpak with their platforms in stage 3 |
| UI languages (EN + 11) | All | DUG, SvR | P1 | Translations through OwnLate |
| Custom branding, web tabs | not in either column of SvR | SvR | P2 | Branding from server; no web tabs |

## 9. Security

| Feature | Reference product | Src | Pri | Note for Hail |
|---|---|---|---|---|
| SIP over TLS, TCP, UDP | All | CMP | P0 | TLS default |
| SRTP | All | CMP | P0 | SDES over TLS; DTLS-SRTP P1 |
| ZRTP | not stated | — | P2 | GNU ZRTP licence must be checked against the no-GPL-linking rule |
| Mutual TLS | Enterprise | CMP | P2 | Client certificate from server enrolment |
| Sign-in with username and password | all (vendor login) | SvR, ENT | P0 | The only method in stage 1; the method list contract is complete from stage 1 |
| SSO with corporate password | Enterprise | SvR | P1 | Stage 3: OIDC, Kerberos, LDAP bind, TOTP; no client change needed for OIDC, LDAP, TOTP |
| Public LDAP authentication | Enterprise | CMP | P1 | LDAP bind method |

## 10. Network

| Feature | Reference product | Src | Pri | Note for Hail |
|---|---|---|---|---|
| STUN, TURN, ICE | All | DUG | P0 STUN, P1 TURN (stage 2), P1 ICE (stage 3) | TURN credentials issued by server; TURN without ICE works against PBXs that lack ICE |
| Wi-Fi ↔ cellular handoff of active call | Mobile | SvR | P1 (stage 2) | Re-register + re-INVITE |
| QoS / DSCP marking | unconfirmed | — | P1 | EF for audio, CS3 for SIP |
| IPv6 | Push calls IPv4 only | PUSH | P1 | Dual stack from the start |

## 11. Mobile

| Feature | Reference product | Src | Pri | Note for Hail |
|---|---|---|---|---|
| iOS, Android, tablets | Enterprise and retail | ENT | P1 | iOS in stage 2, Android in stage 3; native shells over shared core |
| Push service that keeps registration for a sleeping app | All editions | CMP, PUSH | P1 (stage 2) | Edge on the organisation's own server + push relay run by the app publisher |
| Push server stores the user's SIP account config | yes | PUSH | P1 (stage 2) | Hail edge runs on the organisation's server; the relay holds no SIP data |
| Registration modes (continuous, alternating, takeover, single) | yes | PUSH | P1 (stage 2) | Hail: mobile always registers through the edge; no modes |
| CallKit / ConnectionService | unconfirmed | PUSH (not mentioned) | P1 (CallKit stage 2) | Mandatory for PushKit on iOS; feasibility spike in stage 1 |
| Help-desk remote access to a phone with consent | Enterprise | SvR | P2 | Remote log pull + test call |

## 12. Provisioning, administration, management

| Feature | Reference product | Src | Pri | Note for Hail |
|---|---|---|---|---|
| Cloud provisioning of settings | Enterprise | ENT, SvR | P0 | Self-hosted server |
| 250+ lockable settings | Enterprise | ENT (search summary) | P1 | Policy object with locked keys |
| Web admin console | Enterprise; portal in Solo/Teams | CMP | P0 | |
| End-user portal, change password | Enterprise; Teams via portal | CMP | P1 | Self-service page on server |
| Multi-tenant partitions for resellers | Enterprise | SvR | P2 | One implicit organisation per installation; `org_id` kept in the schema so multi-org hosting stays possible (SERVER S-ADR-7) |
| Remote debugging, troubleshooting logs | Enterprise | CMP, SvR | P0 logs, P1 remote pull | Redacted log bundle |
| Software updates | Enterprise | SvR | P1 | Signed auto-update; server policy on version |

## 13. Analytics

| Feature | Reference product | Src | Pri | Note for Hail |
|---|---|---|---|---|
| Call analytics, voice quality estimates | Teams, Enterprise | CMP, SvR | P1 | Per-call quality summary to server |
| Device/OS/headset inventory | Enterprise | SvR | P1 | Device records on server |

## 14. Commercial items, out of scope

Licence keys, per-device limits, payment, vendor-hosted ticketing and priority support. Hail has no
licensing system.

## 15. Requirements taken from user reviews

| Complaint about the reference product | Src | Hail requirement | Pri |
|---|---|---|---|
| Mobile push inconsistent, missed calls | REV | Push health indicator per device and a "test push" button; edge-only registration on mobile | P1 (stage 2) |
| Calls dropped on Wi-Fi ↔ cellular switch | REV | Network-change handling with call survival target (DESIGN §5) | P1 (stage 2) |
| Call history only visible if the desktop app runs 24/7 | REV | Server-synced history | P1 |
| Battery drain on mobile | REV | No persistent socket when idle on mobile | P1 (stage 2) |
| Frequent drops reported, vendor answers "ask your admin" | REV | Call diagnostics screen the user can read and export | P0 |
