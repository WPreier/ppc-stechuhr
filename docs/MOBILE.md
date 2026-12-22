<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Mobile Apps und Kiosk

**Deutsch** · [English](en/MOBILE.md)

## 1. Strategie

| Stufe | Plattform | Wann | Zweck |
|-------|-----------|------|-------|
| 1 | **PWA** (Web-Oberfläche installierbar) | Phase 2 | sofort auf allen Geräten, Offline-Cache, kein Store |
| 2 | **Android** nativ (Kotlin, Jetpack Compose) | Phase 4 | Offline-Stempeln mit Hardware-Schlüssel, NFC, Kiosk-Modus, Widgets |
| 3 | **iOS/iPadOS** nativ (Swift, SwiftUI) | Phase 4 | Secure Enclave, Widgets, Live Activity für laufenden Timer |

**Entscheidung (2026-12-19):** Android und iOS werden **getrennt geführt**, ohne
gemeinsame Codebasis. Nur die Plattform-SDKs bieten direkten Zugriff auf
Keystore/Secure Enclave, NFC und Kiosk-Funktionen ohne zusätzliche
Fremdbibliotheken; die Abhängigkeitsliste der Apps bleibt nahe null.

Gemeinsam sind nur die **Verträge**, nicht der Code: REST-API (OpenAPI),
Sync-Protokoll, kanonisches JSON für Signaturen und gemeinsame Testvektoren im
Server-Repository (`spec/`). Beide Apps müssen dieselben Vektoren bestehen. Auch die Texte kommen aus einer Quelle,
den Katalogen unter `i18n/messages` ([I18N.md](I18N.md)).

| | Android | iOS |
|-|---------|-----|
| Repository (Vorschlag) | `ppc-stechuhr-android` | `ppc-stechuhr-ios` |
| Sprache / UI | Kotlin, Jetpack Compose | Swift, SwiftUI |
| Lokale DB | Room (SQLite) | SwiftData oder SQLite |
| Schlüssel | Android Keystore / StrongBox | Secure Enclave (CryptoKit) |
| Hintergrund | WorkManager | BGTaskScheduler |
| Versionierung | eigene `VERSION` + CHANGELOG, SemVer | eigene `VERSION` + CHANGELOG, SemVer |

## 2. Funktionen

- Timer starten/stoppen, Kommen/Gehen/Pause, manuelle Einträge, Wochenübersicht
- Abwesenheit beantragen, Salden sehen, Freigaben (Manager)
- Offline: Warteschlange bis 7 Tage / 10 000 Ereignisse, Anzeige „nicht synchronisiert“
- Benachrichtigungen lokal geplant (Erinnerung Timer, Pausenhinweis AZG); serverseitige Push nur optional (FCM/APNs sind Drittdienste → Opt-in, nur Inhalts-freie Weck-Signale)
- Home-Screen-Widgets / Schnellaktionen
- **Ortsstempel** (entschieden 2026-12-19): nur beim Kommen/Gehen ein einzelner Standortpunkt, wenn der Mandant es freigegeben hat (Standard aus). Keine Hintergrund-Standortberechtigung, kein Geofencing, kein laufendes Tracking. Genauigkeit wird mitgespeichert; verweigert die Person die Berechtigung, wird trotzdem gestempelt (Markierung „ohne Ort“). Sichtbar nur für die Person selbst und Rollen mit Recht `location:read`; Löschung nach mandantenweiter Frist (Vorschlag 90 Tage).

## 3. Sicherheit (OWASP MASVS L2)

| Bereich | Maßnahme |
|---------|----------|
| Schlüssel | ECDSA P-256 im Android Keystore (StrongBox wenn verfügbar) bzw. Secure Enclave; nicht exportierbar; Nutzung an Biometrie/Gerätesperre gebunden |
| Geräteregistrierung | nach Login + MFA; Server speichert Public Key; Android Key Attestation / Apple App Attest optional zur Prüfung echter Geräte |
| Lokale Daten | Android: Room/SQLite in app-privatem Speicher, verschlüsselt mit Keystore-Schlüssel; iOS: Data Protection `completeUntilFirstUserAuthentication` + Keychain |
| Transport | TLS 1.3, System-Trust-Store, optional SPKI-Pinning mit Backup-Pin, kein Cleartext (`usesCleartextTraffic=false`, ATS aktiv) |
| Tokens | kurzlebiges Zugriffstoken (15 min) + Refresh-Token gebunden an Geräte-Schlüssel (Proof-of-Possession) |
| Sperre | Gerät im Web sperrbar → Refresh schlägt fehl, lokale Daten werden nach Sync gelöscht |
| Code | R8/Obfuskation ist kein Sicherheitsmerkmal; keine Secrets im App-Bundle |
| Screens | `FLAG_SECURE` für sensible Ansichten optional, Screenshot-Schutz im App-Switcher (iOS) |

## 4. Kiosk / Terminal

- Android-Tablet im **Lock-Task-Modus** (Device Owner) oder iPad mit **Geführtem Zugriff**.
- Identifikation: persönlicher NFC-Tag (UID **plus** gespeicherter Geheimwert auf NTAG mit Passwortschutz) oder QR-Code aus der persönlichen App (rotierend, 30 s gültig, signiert) — jeweils **plus PIN** (konfigurierbar).
- Kiosk-Gerät authentisiert sich per **mTLS-Client-Zertifikat** (Ausstellung intern; Server-Zertifikat für `kiosk.zeit.intern` über secure-acme-dns).
- Offline-Fähig wie die App; zeigt Stempelbestätigung ohne weitere personenbezogene Daten.
- Keine Fotos/Biometrie-Speicherung (DSGVO Art. 9).

## 5. Verteilung

- Android: Google Play + signierte APK direkt (F-Droid-tauglicher Build ohne Google-Dienste angestrebt).
- iOS: App Store; für Firmenkunden optional Apple Business Manager (Custom App).
- Jede App hat eine eigene SemVer-Version; die unterstützte API-/Sync-Protokollversion steht im CHANGELOG. Mindest-Serverversion wird über `/version` geprüft.
