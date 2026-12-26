<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Web interface

Static PWA in [`web/`](../web/index.html), since 0.2.4. It uses only the REST API ([API.md](API.md)),
needs no third-party libraries and no build step, and is served by Seda in production
([INTEGRATIONS.md](INTEGRATIONS.md#2-seda-web-interface)).

## 1. Scope

| Page | Content | Visible to |
|------|---------|------------|
| Sign-in | email, password, one-time code (only if set up), language selection | everyone |
| Forgotten password `#/reset`, `#/reset/{token}` | request a link by email, choose a new password; only if email is set up | everyone |
| Invitation `#/invite/{token}` | create a new account or join with an existing one | whoever has the link |
| Time tracking | clock in, break, clock out; day strip; timer; time entries per week: add, change, void, continue | everyone except kiosk |
| – other people's times | choose the person; add, change and void with a reason | owner, admin, manager; accounting read-only |
| Timesheet `#/timesheet` | hours of a week per project, task and day in one table; add rows; description and exact times per cell | everyone except kiosk; own times only |
| Calendar `#/calendar` | time entries as blocks by day, work week or week, beside them the stamps, above them public holidays and absences; add, change, move and void; choose the person | everyone except kiosk; other people as on the time tracking page |
| Time account `#/account` | target and actual hours per day of a month, balance, bookings; managers see the balances of everyone first; set target hours, book hours by hand | everyone except kiosk; other people only for owner, admin, manager, accounting; changes by default only owner, admin |
| Absences `#/absences` | request holiday, time in lieu or special leave, report sick leave; holiday left, absences and public holidays of a year. Managers see open requests, who is away and the holiday left of everyone first, approve, reject, cancel and enter absences for others; owner and admin set the holiday entitlement and book days. Members choose "Everyone" to see who is away and when | everyone except kiosk; requests, holiday left and, unless switched on, the kind of other people's absences only for owner, admin, manager, accounting |
| Warnings `#/warnings` | warnings according to AZG and ARG per month, for managers of everyone first; owner and admin switch the check off for people the acts do not apply to. Those of the week shown are also above the time entries | everyone except kiosk; other people only for owner, admin, manager, accounting |
| Approval `#/approval` | months with hours and status: submit, withdraw; managers see what waits for approval and a month of everyone first, approve, reject, open again; link to the working-time record of the month | everyone except kiosk; other people only for owner, admin, manager, accounting (read-only) |
| Overview `#/overview` | how many are present, on a break, away or not there, and who; what waits for someone (requests, months, warnings of the week, budgets) with links; hours of a week against the target hours per person, hours and billable share per project | owner, admin, manager, accounting; members see the states without times and hours if the organisation wants so |
| Reports | hours by person, client, project, task, week or day, or single entries; filter by period, person, client, project, billable or not; amounts and, on request, costs and surplus; save as PDF or CSV | everyone except kiosk; other people's times only for owner, admin, manager, accounting; amounts only for owner, admin, accounting; costs only for owner, admin |
| Working-time record `#/record` | a month of one person with start, end and breaks per day, totals per week, work during the weekend and public holiday rest; save as PDF to sign or as CSV | everyone except kiosk; other people only for owner, admin, manager, accounting |
| Budgets `#/budgets` | hours, amount or both per project, what is used and what is left, the tightest first; set and remove. The list of projects shows the percentage too | owner, admin, manager; accounting read-only; amounts only for owner, admin, accounting; members see the hours if the organisation wants so |
| Hourly rates `#/rates` | default for everyone, rates for people, projects and tasks, each from a day on, with the next change; cost rates for everyone and per person; currency | owner, admin; accounting read-only and without cost rates |
| Projects, clients, tags | create, change, archive; tasks per project | owner, admin, manager |
| Members | role and status; invite by email or with a link to pass on, delivery status, revoke | owner, admin; manager and accounting read-only |
| Header of every page | switch the language (globe); when signed in, the choice is stored in the account | everyone |
| Settings | language, password, second factor with QR code | everyone |
| Organisation `#/organization` | mandatory fields (project, task, description), allow location stamps, reminder of running timers (only if email is set up) | owner, admin |
| Rules `#/rules` | usual hours per weekday, rest days, usual start; public holidays and further days off, once or every year; absences; basis of the time accounts; limits of the working-time rules; lock; working-time record; budgets; overview; step of the calendar; rights of managers and accounting | owner, admin |

The interface only hides what a role may not do; the server always checks.

## 2. Rules

- **Times** are shown in the time zone of the profile, not of the device. Running times follow the server's clock.
- **Working time** comes from the stamps, **Tracked** from the time entries. Both are shown separately and not offset against each other.
- **Input has minute precision.** If an entry starts in the minute in which another one ends, it follows on to the second.
- **Continue** stops a running timer and starts a new one with the same details; archived items are left out.
- **Timesheet:** hours as `7:30`, `7,5` or `7`; every cell is saved when it is left. Entries keep a start and an end:
  new hours start at 08:00 or in the next gap that is long enough. If there is none, they are spread over the gaps, and only then
  placed before 08:00. More hours extend the last entry of the cell or, if something follows it, add a new one with the same details;
  fewer hours shorten the last entry. Entries left without time are voided, which needs a reason. Future days and cells with a
  running timer cannot be filled in. The arithmetic is in `web/timesheet.js`.
- **Calendar:** a click into free time offers an hour from the last step before it, drawing offers what was drawn; both open the dialog. Dragging an entry saves at once
  and can be undone for ten seconds; for other people the dialog opens instead, because it needs a reason, and likewise if a mandatory field is missing. Times snap to the step of the organisation and to the
  edges of other entries. New times and edges stop at the neighbours, moving onto another entry, into the future or into a locked month is refused. Entries past midnight are shown on both days
  and changed in the dialog, as is the end of a running timer. On touch screens a finger scrolls; after 0.4 seconds it drags. Everything also works without dragging: every entry is a button that opens the dialog.
  "Work week" are the days with usual working hours, today and days with an entry. The view is remembered per device; phones begin with the day. The arithmetic is in `web/calendar.js`.
- **Mandatory fields:** a timer can be started without them but only stopped once they are filled in. The timesheet asks for the description
  if it is mandatory and the cell has none yet. Tasks are only demanded for projects that have some. The rules are in [API.md](API.md).
- **Time account:** without target hours there is none. The balance leaves out the current day. The organisation chooses whether time entries (default,
  because they can be corrected) or stamps are compared with the target hours. Public holidays and
  approved absences reduce the target hours; the day says why. The account does not distinguish between additional hours and overtime with a surcharge. The rules are in [API.md](API.md).
- **Rights** in this table are the defaults. The page follows `rights` in `/me`, which depend on what the organisation gave to managers and accounting ([SECURITY.md](SECURITY.md)).
- **Rules** of the organisation are preset with what applied before they could be changed; the texts of the pages follow them. The settings are in [API.md](API.md#settings).
- **Absences:** by default sick leave applies at once. It has no field for a note, so that nobody writes down a diagnosis. Everything else a member or manager enters
  for themselves has to be approved by someone else; owners and administrators need no approval. Approved absences are not changed but cancelled and
  entered again; to extend sick leave, add another one. Holiday left counts what is already planned until the end of the holiday year. The rules are in [API.md](API.md).
- **Warnings** block nothing and are recalculated each time. They use the same basis as the time accounts, so breaks have to be visible there: as a gap between time entries or as a stamped break. The rules and what is not covered are in [COMPLIANCE.md](COMPLIANCE.md).
- **Approval:** a submitted or approved month is locked (submitted ones only if the organisation wants so, which is the default). The time entries of its days have no buttons for changing, its cells in the timesheet are disabled, and both pages say so. Whoever could approve a month approves it directly, also without a submission; managers need someone else for their own. The rules are in [API.md](API.md).
- **Working-time record:** the page leaves out days without work, holiday or absence, the PDF contains all of them. The rules are in [COMPLIANCE.md](COMPLIANCE.md).
- **Rates and amounts:** the reports show amounts as soon as there is an hourly rate, costs only after they have been chosen, so that they do not end up in a file for a customer by accident. Billable time without a rate is named above the table. A rate from a day in the past also applies to the entries that already exist. Surplus is the amount minus the costs of all entries, billable or not. The rules are in [API.md](API.md).
- **Budgets** count entries that are over, not the running timer, and block nothing. An empty field means no budget. Emails can only be switched on or off if email is set up. The rules are in [API.md](API.md).
- **Overview:** refreshes every minute while the page is visible. Open requests and months are only counted if the person may decide on them. The rules are in [API.md](API.md).
- **Location stamps** only if the tenant allows them **and** the person ticks "Send location" (default: off). Without permission or reception the stamp is made without a location.
- **Texts** only through keys from `i18n/messages` ([I18N.md](I18N.md)).

## 3. Security

- The session cookie is `HttpOnly` and invisible to scripts. `localStorage` holds only the CSRF token (worthless without the cookie), the language, the chosen organisation, the view of the calendar and the location choice.
- Input reaches the page only as text nodes; `innerHTML` and `eval` are ruled out by a test, inline scripts and inline styles by the Content Security Policy ([SECURITY.md](SECURITY.md)).
- The QR code for the second factor is created in the browser (`web/qr.js`); the secret goes to no third-party service.
- The tokens for invitations and password resets are in the fragment of the address and therefore appear in no server log.
- Expired or ended sessions lead back to the sign-in page.

## 4. Without a network

The service worker (`web/sw.js`) keeps the interface files and the language catalogues, so the app starts
without a connection and says so. Responses with personal data are never stored.
**Clocking needs a connection**; offline clocking comes with the apps (phase 4). A new version
is offered and becomes active only on a click, so that no input is lost.

## 5. Development

```sh
node scripts/web-dev.mjs            # http://localhost:8080, forwards /api/ to 127.0.0.1:8720
node --test web/*.test.mjs
```

`--api` names another `ppc-timed`, `--sw` switches on the service worker. The development server sets
the same security headers as production. New files belong in the `FILES` list in `web/sw.js`; a test checks this.

## 6. Delivery

- Serve everything in `web/` except `*.test.mjs`; `/` returns `index.html`. No path rewriting is needed, the pages are behind `#`.
- `/api/` must be reachable under the same host name, otherwise cookie and CSP do not work. HTTPS is mandatory.
- Headers as in [SECURITY.md](SECURITY.md), section 6, plus `Cache-Control: no-cache`, above all for `sw.js`.
- MIME types: `.js` as `text/javascript`, `.webmanifest` as `application/manifest+json`.

## 7. Still open

Switching off the second factor
(until then `ppc-time-ctl user reset-mfa`).
