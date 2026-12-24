# Google Play store listing: Hail Softphone

Package: `dev.globalart.hail`. Every claim below was checked against `apps/android` (Main.java, AndroidManifest.xml, README.md) and the core crates it links. Character limits: name 30, short description 80, full description 4000, release notes 500 per language.

The Android app has a Russian-only interface today (all strings are in Main.java). The English text says so on purpose. Do not remove that sentence while the interface is Russian.

## Main store listing settings

| Field | Proposal | Who decides |
|---|---|---|
| Default language | en-US | Owner |
| Additional language | ru-RU | Owner |
| App or game | App | Owner |
| Free or paid | Free. This cannot be changed to paid later for the same app. | Owner |
| Category | Communication | Owner (proposal) |
| Tags | Pick from the list the Console offers. Candidates: "Phone calls" or "VoIP", "Business", "Productivity". The exact labels differ by Console version, so choose the closest ones. | Owner |
| Contact e-mail | Required by the Console and shown publicly. A shared role mailbox is better than a personal one. | Owner only |
| Website | https://github.com/GlobalArtInc/hail | Owner |
| Privacy policy | https://github.com/GlobalArtInc/hail/blob/main/docs/PRIVACY.md | Owner |

## en-US

App name (14 of 30):

```
Hail Softphone
```

Short description (79 of 80):

```
Open-source SIP softphone: calls via your own SIP server, contacts and history.
```

Full description:

```
Hail Softphone is an open-source softphone for the SIP account you already have. Enter your SIP server and credentials, and call from your phone. Hail is not a phone service and does not sell minutes: it works with any standards-compliant SIP PBX or SIP provider.

WHAT YOU CAN DO
- Add one or more SIP accounts by hand and pick the line for each call.
- Dial a number on the keypad, or type a SIP address that starts with sip: or sips:.
- Answer or decline incoming calls while the app is open.
- During a call: mute, speaker, hold and resume, tone dialling (DTMF) keypad, a second call, and blind transfer to another number.
- Choose the transport per account: TLS, TCP or UDP. SRTP audio encryption works with TLS. New accounts start with TLS and required SRTP.
- Keep contacts and favourites on the device, search them by name or number, and see recent and missed calls.
- Switch on Do not disturb to reject incoming calls.

PRIVACY
- No ads, no analytics, no tracking, no account with us.
- The app talks only to the SIP server you enter. Your voice, the numbers you dial and your SIP login go there and nowhere else.
- Contacts, favourites and call history stay on your device. SIP passwords are kept in memory only and are not written to storage.
- The microphone is used only during calls. The app does not read your address book or location.

GOOD TO KNOW
- This is an early release. The interface is currently in Russian only.
- You need an existing SIP account: server address, number and password from your administrator or provider.
- There is no push notification or background service yet: an incoming call rings and vibrates, following your ringer mode, only while Hail is open. A second call during a conversation is signalled by a call waiting tone. Keep the app on screen when you expect a call, and during a call.
- Passwords are not saved, so enter the password again in the account settings after the app restarts.
- The Android app has no sign-in to a Hail server yet. Accounts are entered by hand.
- Requires a 64-bit ARM device with Android 10 or newer.

OPEN SOURCE
Hail is MIT-licensed. Source code, documentation and the privacy policy: https://github.com/GlobalArtInc/hail
```

Release notes (first release):

```
First internal test release. Manual SIP accounts with TLS, TCP, UDP and SRTP, calls with hold, mute, speaker, DTMF and blind transfer, local contacts and favourites, call history, Do not disturb. Interface in Russian.
```

## ru-RU

Название приложения (14 из 30):

```
Hail Softphone
```

Краткое описание (70 из 80):

```
Открытый SIP-софтфон: звонки через ваш SIP-сервер, контакты и история.
```

Полное описание:

```
Hail Softphone: открытый софтфон для SIP-аккаунта, который у вас уже есть. Введите адрес SIP-сервера и учётные данные и звоните с телефона. Hail не продаёт минуты и не является оператором связи: приложение работает с любой АТС или провайдером, которые поддерживают стандарт SIP.

ЧТО УМЕЕТ ПРИЛОЖЕНИЕ
- Добавление одного или нескольких SIP-аккаунтов вручную и выбор линии для звонка.
- Набор номера на клавиатуре или ввод SIP-адреса, который начинается с sip: или sips:.
- Ответ на входящий звонок и отклонение, пока приложение открыто.
- Во время разговора: выключение микрофона, громкая связь, удержание и возобновление, тональный набор (DTMF), второй звонок и слепой перевод на другой номер.
- Транспорт для каждого аккаунта: TLS, TCP или UDP. Шифрование звука SRTP работает с TLS. Новый аккаунт по умолчанию использует TLS и обязательный SRTP.
- Контакты и избранное на устройстве, поиск по имени и номеру, список недавних и пропущенных звонков.
- Режим «Не беспокоить» отклоняет входящие звонки.

КОНФИДЕНЦИАЛЬНОСТЬ
- Без рекламы, аналитики и слежки. Учётной записи у нас нет.
- Приложение обращается только к указанному вами SIP-серверу. Ваш голос, набираемые номера и SIP-логин передаются туда и больше никуда.
- Контакты, избранное и история звонков остаются на устройстве. SIP-пароли хранятся только в памяти и на диск не записываются.
- Микрофон используется только во время звонков. Адресная книга и местоположение не читаются.

ВАЖНО ЗНАТЬ
- Это ранняя версия.
- Нужен готовый SIP-аккаунт: адрес сервера, номер и пароль выдаёт администратор или провайдер.
- Пока нет push-уведомлений и фоновой службы: входящий вызов звонит и вибрирует, с учётом режима звонка телефона, только пока Hail открыт. О втором вызове во время разговора сообщает сигнал ожидания. Держите приложение на экране, если ждёте звонок, и во время разговора.
- Пароль не сохраняется: после перезапуска приложения введите его снова в настройках аккаунта.
- Входа через сервер Hail в Android-версии пока нет, аккаунты вводятся вручную.
- Нужно 64-разрядное ARM-устройство с Android 10 или новее.

ОТКРЫТЫЙ КОД
Hail распространяется по лицензии MIT. Исходный код, документация и политика конфиденциальности: https://github.com/GlobalArtInc/hail
```

Примечания к выпуску (первый выпуск):

```
Первый выпуск для внутреннего тестирования. Ручные SIP-аккаунты с TLS, TCP, UDP и SRTP, звонки с удержанием, отключением микрофона, громкой связью, DTMF и слепым переводом, локальные контакты и избранное, история звонков, «Не беспокоить».
```

## Graphics

| Asset | File | Status |
|---|---|---|
| App icon 512x512, 32-bit PNG | docs/play/graphics/icon-512.png | Done. Made from the iOS 1024 px icon, which is the same artwork as the in-app icon (white "h" on #4844c9). |
| Feature graphic 1024x500, no alpha | docs/play/graphics/feature-1024x500.png | Done. Icon, "Hail Softphone", "Open-source SIP softphone". |
| Phone screenshots, at least 2, up to 8 (PNG or JPEG, 320-3840 px per side, aspect ratio 9:16 or 16:9, 8 MB at most) | none | Missing. Not produced here: there is no Android SDK or device on this machine. Suggested set: dial pad, active call, recent calls, account form, contacts. For recommendation surfaces use at least 4 at 1080x1920. Capture them from the emulator or a device, with a test account and no real numbers, and pad taller phone captures to 9:16. |
| Tablet screenshots | none | Optional. |

## Open points for the owner

- The name "Hail": `docs/ROADMAP.md` records that a trademark and store-name check is still owed before the first store submission. The store title "Hail Softphone" is the owner's call.
- `apps/android/README.md` states the build was tested on an emulator with a loopback SIP endpoint (UDP, PCMU), and that there was no physical audio, external PBX, TLS interoperability or incoming call test. The wording above ("early release") reflects that. Do not strengthen it without a real test.
- The Console shows the developer name from the account. `docs/PRIVACY.md` names the publisher as "GlobalArt". These must match.
