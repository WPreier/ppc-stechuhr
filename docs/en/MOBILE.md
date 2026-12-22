<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Mobile apps and kiosk

[Deutsch](../MOBILE.md) · **English**

## 1. Strategy

| Stage | Platform | When | Purpose |
|-------|----------|------|---------|
| 1 | **PWA** (installable web interface) | phase 2 | on all devices immediately, offline cache, no store |
| 2 | **Android** native (Kotlin, Jetpack Compose) | phase 4 | offline stamping with a hardware key, NFC, kiosk mode, widgets |
| 3 | **iOS/iPadOS** native (Swift, SwiftUI) | phase 4 | Secure Enclave, widgets, live activity for a running timer |

**Decision (2026-12-19):** Android and iOS are **maintained separately**, without
a shared code base. Only the platform SDKs offer direct access to
Keystore/Secure Enclave, NFC and kiosk functions without additional
third-party libraries; the apps' dependency list stays close to zero.

Only the **contracts** are shared, not the code: REST API (OpenAPI),
sync protocol, canonical JSON for signatures and shared test vectors in the
server repository (`spec/`). Both apps must pass the same vectors. The texts also come from
one source, the catalogues in `i18n/messages` ([I18N.md](I18N.md)).

| | Android | iOS |
|-|---------|-----|
| Repository (proposal) | `ppc-stechuhr-android` | `ppc-stechuhr-ios` |
| Language / UI | Kotlin, Jetpack Compose | Swift, SwiftUI |
| Local DB | Room (SQLite) | SwiftData or SQLite |
| Keys | Android Keystore / StrongBox | Secure Enclave (CryptoKit) |
| Background | WorkManager | BGTaskScheduler |
| Versioning | own `VERSION` + CHANGELOG, SemVer | own `VERSION` + CHANGELOG, SemVer |

## 2. Functions

- Start/stop timer, clock in/out/break, manual entries, weekly overview
- Request time off, view balances, approvals (manager)
- Offline: queue for up to 7 days / 10,000 events, "not synchronised" indicator
- Notifications scheduled locally (timer reminder, AZG break hint); server-side push only optional (FCM/APNs are third-party services → opt-in, content-free wake-up signals only)
- Home-screen widgets / quick actions
- **Location stamp** (decided 2026-12-19): only a single position when clocking in/out, if the tenant has enabled it (off by default). No background location permission, no geofencing, no continuous tracking. The accuracy is stored as well; if the person denies permission, the stamp is still recorded (marked "without location"). Visible only to the person themselves and to roles with the right `location:read`; deletion after a tenant-wide period (proposal: 90 days).

## 3. Security (OWASP MASVS L2)

| Area | Measure |
|------|---------|
| Keys | ECDSA P-256 in the Android Keystore (StrongBox if available) or Secure Enclave; not exportable; use bound to biometrics/device lock |
| Device registration | after sign-in + MFA; the server stores the public key; Android Key Attestation / Apple App Attest optional to verify genuine devices |
| Local data | Android: Room/SQLite in app-private storage, encrypted with a Keystore key; iOS: Data Protection `completeUntilFirstUserAuthentication` + Keychain |
| Transport | TLS 1.3, system trust store, optional SPKI pinning with a backup pin, no cleartext (`usesCleartextTraffic=false`, ATS active) |
| Tokens | short-lived access token (15 min) + refresh token bound to the device key (proof of possession) |
| Blocking | device can be blocked on the web → refresh fails, local data is deleted after sync |
| Code | R8/obfuscation is not a security feature; no secrets in the app bundle |
| Screens | `FLAG_SECURE` optional for sensitive views, screenshot protection in the app switcher (iOS) |

## 4. Kiosk / terminal

- Android tablet in **lock task mode** (device owner) or iPad with **Guided Access**.
- Identification: personal NFC tag (UID **plus** a stored secret on an NTAG with password protection) or QR code from the personal app (rotating, valid for 30 s, signed) — each **plus PIN** (configurable).
- The kiosk device authenticates with an **mTLS client certificate** (issued internally; server certificate for `kiosk.zeit.intern` via secure-acme-dns).
- Offline-capable like the app; shows a stamp confirmation without further personal data.
- No storage of photos/biometrics (GDPR Art. 9).

## 5. Distribution

- Android: Google Play + signed APK directly (an F-Droid-ready build without Google services is the aim).
- iOS: App Store; for business customers optionally Apple Business Manager (custom app).
- Each app has its own SemVer version; the supported API/sync protocol version is listed in the CHANGELOG. The minimum server version is checked through `/version`.
