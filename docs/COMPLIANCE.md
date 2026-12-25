<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Law and data protection

> **Note:** This document is a technical implementation list, not
> legal advice. All values are configurable and must be legally reviewed
> before productive use (collective agreement, works agreement).

## 1. Working-time records (Austria / EU)

Sources: AZG § 26 ([RIS](https://www.ris.bka.gv.at/), [USP](https://www.usp.gv.at/mitarbeiter/arbeitszeit/arbeitszeitaufzeichnungen.html)),
ECJ C‑55/18 (CCOO, 2019): objective, reliable and accessible system.

| Requirement | Implementation |
|-------------|----------------|
| Record start, end, breaks | `clock_event` (immutable) + calculated working time |
| Objective and reliable | server time, hash chain, voiding instead of deleting, correction with a reason |
| Accessible to employees | self-service access and export at any time; working-time record as PDF/CSV |
| Presentation to the labour inspectorate | working-time record per person and period; checksum of every file in the audit chain |
| Flexitime / balance records | working-time models, time accounts |

### Working-time record (since 0.2.19)

Checked on 2026-12-25 against [§ 26 AZG](https://www.ris.bka.gv.at/NormDokument.wxe?Abfrage=Bundesnormen&Gesetzesnummer=10008238&Paragraf=26),
§ 25 [ARG](https://www.ris.bka.gv.at/GeltendeFassung.wxe?Abfrage=Bundesnormen&Gesetzesnummer=10008541), the
[labour inspectorate](https://www.arbeitsinspektion.gv.at/arbeitsschutz/arbeitszeit/arbeitszeit_arbeitsruhe/aushang_aufzeichnung_arbeitszeit.html) and the
[USP](https://www.usp.gv.at/themen/mitarbeiter-und-gesundheit/urlaub-und-arbeitszeit/weitere-informationen-zu-urlaub-und-arbeitszeit/arbeitszeitaufzeichnungen.html).
The arithmetic is in `crates/server/src/record.rs`.

| Demanded | Source | In the record |
|----------|--------|---------------|
| Hours worked, with start and end | § 26 (1) AZG | per calendar day |
| Start and end of breaks | §§ 11, 26 (5) AZG | per calendar day |
| Daily and weekly working time, rest periods | USP | total per day and per whole week from Monday to Sunday; rest periods follow from the times |
| Place, duration and type of work during weekend, weekly, substitute and public holiday rest | § 25 (1) ARG | table of its own with times, duration, and project, task and description of the time entries; the place is filled in by hand |
| Substitute rest granted | § 25 (1) ARG | column to be filled in by hand |
| Beginning and length of an averaging period | § 26 (1) AZG | **not included**; the averaging period agreed has to be recorded elsewhere |
| Copy for employees once a month on request, free of charge | § 26 (8) AZG | everyone can save their own record at any time |

How the record is made:

- The basis is the one of the time accounts: time entries or stamps, in the time zone of the person. What is still running does not count and is pointed out.
- Work past midnight is divided between both days, as in the warnings. A time account based on time entries counts it on the day on which it starts, so both can differ for night work.
- Every gap between two pieces of work is a break, unless it reaches the daily rest period set for the organisation or, past midnight, 3 hours. Gaps of less than a minute are not listed but do not count as work either.
- The weekly rest is by default Sunday and begins on Saturday at 13:00 (§ 3 (2) ARG); rest days and the beginning can be set per organisation since 0.2.22. Work after that, on rest days and on statutory public holidays is listed even if an exception allows it. Different rest days for single people and substitute rest are not recognised.
- The period ends today at the latest. Public holidays and approved absences are named, sick leave as well; an organisation can have the record say only that someone was away.
- None of the sources above demands a signature; the lines are there because a signed record is easier to rely on, and can be left out. A record is calculated anew each time: after a later change it has to be printed and signed again. Once a month is approved (since 0.2.20), its time entries, absences and stamps can no longer change unless it is opened again with a reason; the record names who approved it and when. Changed holidays or another basis of the time accounts still have an effect.
- Records have to be kept for at least one year, with averaging counted from the end of the averaging period (USP).

### Rule checks (since 0.2.18)

Checked on 2026-12-25 against the versions in force of the
[AZG](https://www.ris.bka.gv.at/GeltendeFassung.wxe?Abfrage=Bundesnormen&Gesetzesnummer=10008238) and the
[ARG](https://www.ris.bka.gv.at/GeltendeFassung.wxe?Abfrage=Bundesnormen&Gesetzesnummer=10008541).
The arithmetic is in `crates/server/src/labour.rs`.

| Rule | Default | Source | Can be set |
|------|---------|--------|------------|
| Maximum daily working time | 12 h | § 9 (1) AZG | 8 to 24 h |
| Maximum weekly working time, Monday to Sunday | 60 h | § 9 (1), § 2 (1) AZG | 40 to 84 h |
| Average weekly working time | 48 h in every period of 17 consecutive weeks | § 9 (4) AZG, ECJ C‑254/18, [labour inspectorate](https://www.arbeitsinspektion.gv.at/arbeitsschutz/arbeitszeit/arbeitszeit_arbeitsruhe/tagesarbeitszeit_wochenarbeitszeit_ueberstunden.html) | 30 to 60 h; 17, 26 or 52 weeks |
| Break for more than 6 h of work | 30 min, parts of at least 10 min | § 11 (1) and (5) AZG | 15 to 60 min or off (§ 26 (5) AZG); from 1 to 12 h of work on; parts of 1 to 30 min |
| Daily rest period | 11 h | § 12 AZG | 8 to 24 h |
| Weekly rest period | 36 h | §§ 3 to 5 ARG, § 12 (3) AZG | 24 to 48 h |
| Work on rest days | any, on Sundays | §§ 3 and 4 ARG | other weekdays; on or off, together with public holidays |
| Work on statutory public holidays | after 6:00 | § 7 ARG | which of them apply |

How the rules are applied:

- A working day lasts until the next rest period, also past midnight, and belongs to the day on which it begins. An interruption that is shorter than the rest period counts as one that is too short if it lasts at least 3 hours and work goes on on another calendar day; otherwise it is a break.
- Lengths are compared in whole minutes, rounded in favour of what was recorded.
- Breaks are only judged once the working day is over, weekly rest and average once the week is over. The other warnings appear at once.
- A weekly rest period belongs to the week in which at least half of the demanded hours lie, so it may begin on Saturday evening or end on Monday morning.
- In the average, days of holiday, sick and special leave count with the agreed hours (without a schedule the usual hours of the organisation), time in lieu and public holidays with none. Of the two accepted ways of treating absences, meeting the limit with either one is enough ([WKO](https://www.wko.at/tourismus-freizeitwirtschaft/hotellerie/durchrechnung-der-hoechstarbeitszeit)); this is the more lenient one. Weeks before the first recorded one count as zero, so there is only a warning if the limit is exceeded for certain.
- The basis is the one of the time accounts: time entries or stamps. Running timers and open stamps do not count, but they end a rest period.

The limits are preset with the statutory values. Other values are the responsibility of the organisation; every change is in the audit chain.

Violations are **not blocked** (reality must remain recordable) but flagged as a warning.

**Not covered**, among others:

- whether an exception applies: permitted Sunday and holiday work (§§ 10 to 18 ARG), extraordinary cases (§ 20 AZG), standby, shift work with varying rest periods
- compensation for shortened rest (§ 12 (2) AZG, § 6 ARG), start of the weekend rest on Saturday at 13:00 (§ 3 (2) ARG)
- limits of normal working time, overtime and surcharges, night work (§§ 12a to 12d AZG)
- special rules for young people (KJBG), expectant and breastfeeding mothers (MSchG), drivers, hospitals (KA-AZG), bakeries and the public service
- work for other employers or in other organisations of the installation (§ 2 (2) AZG)

## 2. GDPR

| Topic | Implementation |
|-------|----------------|
| Legal basis | Art. 6(1)(c) (legal obligation) for working time; project times (b)/(f) — document in the record of processing activities |
| Data minimisation | no screenshots, no activity tracking; location stamp only when clocking in/out, opt-in per tenant (works agreement), own short deletion period |
| Special categories | sick leave without a diagnosis or note; the kind of an absence is visible only to the person, owner, admin, manager and accounting. Colleagues see that someone is away, the kind only if the organisation switches that on (off by default; clarify the legal basis under Art. 9 first); kiosk without biometrics |
| Access / export (Art. 15, 20) | `GET /me/export` (JSON + CSV) |
| Rectification (Art. 16) | traceable correction workflow |
| Erasure (Art. 17) | automatic after the retention period; before that, restriction instead of deletion |
| Retention | configurable, proposal 7 years for payroll-relevant data (BAO § 132) — to be reviewed |
| Processing on behalf | self-hosted; template for a processing agreement when operated for third parties |
| Works council | control measure under ArbVG § 96/96a → works agreement required |
| Technical and organisational measures | see [SECURITY.md](SECURITY.md) and [OPERATIONS.md](OPERATIONS.md) |

## 3. Accessibility

WCAG 2.2 AA (web interface and apps); relevant for public-sector clients
and the European Accessibility Act.
