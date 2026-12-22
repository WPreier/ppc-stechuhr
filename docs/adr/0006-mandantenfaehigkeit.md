<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# ADR-0006: Mandantenfähigkeit

**Deutsch** · [English](../en/adr/0006-mandantenfaehigkeit.md)

**Status:** angenommen (Entscheidung Wolfgang Preier, 2026-12-19)

## Kontext
Eine Installation soll mehrere Organisationen (Mandanten) bedienen. Ein Fehler in der
Mandantentrennung wäre der schwerste denkbare Datenschutzvorfall.

## Entscheidung
1. **Eine Datenbank, ein Schema, Spalte `organization_id`** in jeder Mandantentabelle
   (Fremdschlüssel, Teil jedes eindeutigen Index).
2. **Zwei Schutzschichten:**
   - Code: Die `store`-Schicht verlangt für jede Abfrage einen `TenantContext`; ohne ihn kompiliert der Aufruf nicht (Typsystem).
   - Datenbank: **Row-Level-Security** `USING (organization_id = current_setting('stechuhr.org_id')::uuid)`
     auf allen Mandantentabellen, `FORCE ROW LEVEL SECURITY`, App-Rolle ohne `BYPASSRLS`.
     Jede Transaktion setzt `SET LOCAL stechuhr.org_id`.
3. Ein Benutzer kann Mitglied mehrerer Mandanten sein (`membership`); die aktive Organisation steht im Pfad (`/organizations/{org}/…`) und wird gegen die Mitgliedschaft geprüft.
4. Mandantenweite Einstellungen: Rechtsregeln (AZG-Profil), Feiertagskalender, Pflichtfelder, Aufbewahrungsfristen, GPS-Freigabe, M-Con-Absender.
5. Plattform-Administration (Mandanten anlegen, sperren, löschen) nur über `stechuhr-ctl` auf dem Host.
6. Export und Löschung je Mandant (DSGVO, Vertragsende) als eigene, auditierte Vorgänge.

## Nachtrag 0.2.0: Zugriffe ohne Mandant

Anmeldung, eigenes Profil und Sessions brauchen Zugriffe, bevor ein Mandant feststeht.
Statt RLS dafür abzuschalten, gibt es eng begrenzte Policies mit eigenen Kontext-Variablen:
`stechuhr.login_email` (nur `SELECT` auf das eine Konto während der Anmeldung),
`stechuhr.session_token` (nur die Session mit diesem Token-Hash) und `stechuhr.user_id`
(eigene Person, eigene Mitgliedschaften und deren Mandanten-Namen, eigene Zugangsdaten).
Die Mandantentabellen selbst bleiben ausschließlich über `stechuhr.org_id` erreichbar.

## Konsequenzen
- Tests: für jeden Endpunkt ein automatischer Fremdmandanten-Test; zusätzlich SQL-Tests, die RLS ohne Code-Filter prüfen.
- Ressourcen-Fairness: Rate-Limits je Mandant, Berichte mit Zeitlimit.
