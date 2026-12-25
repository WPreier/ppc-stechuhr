// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Working-time record of a person (F-BE-06) as JSON, CSV or PDF to sign. The rules are in `record`.
//!
//! Like the time account and the warnings it is calculated from the time entries or the stamps,
//! in the time zone of the person it is about.

use std::collections::{BTreeMap, BTreeSet};

use super::reports::{Format, language, print, texts};
use super::settings::Settings;
use super::*;
use crate::labour::monday;
use crate::leave::Kind;
use crate::record::{self, DayRecord, Rest, Span};
use crate::report::{self, Column, Row, Sheet, Table, hms, hours};
use crate::worktime::{Day, iso, weekday};

/// Longest period in one answer, in days.
const MAX_DAYS: Day = 366;

/// Times of day by the clock of the person, `HH:MM:SS`.
type Times = Vec<(String, String)>;

struct Line {
    record: DayRecord,
    work: Times,
    breaks: Times,
    rest_work: Times,
    /// What the work during the weekend and holiday rest consisted of.
    kinds: Vec<String>,
}

struct Sheets<'a> {
    organization: String,
    name: String,
    zone: String,
    /// Date and time of now by the clock of the person.
    created: (String, String),
    source: &'a str,
    from: Day,
    to: Day,
    running: bool,
    lines: Vec<Line>,
    holidays: Vec<holidays::Holiday>,
    person: crate::leave::Person,
    /// Name the kinds of absences.
    kinds: bool,
    /// Lines to sign on.
    signatures: bool,
    /// Who approved the month and when.
    approval: Option<(String, String)>,
}

pub(super) async fn get(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid, user: Uuid) -> ApiResult {
    let perm = if user == s.user_id { Permission::TrackOwn } else { Permission::ViewTeam };
    let m = enter_org(tx, s, org, perm).await?;
    let format = Format::read(ctx)?;
    let from = parse_day(&ctx.query("from").unwrap_or_default())?;
    let to = parse_day(&ctx.query("to").unwrap_or_default())?;
    if from > to || from < 0 {
        return Err(ApiError::unprocessable("invalid_range", "error.end_before_start"));
    }
    if to - from >= MAX_DAYS {
        return Err(ApiError::unprocessable("report_too_large", "error.report_too_large"));
    }
    let who = tx
        .query_opt(
            concat!(
                "SELECT u.name, u.time_zone, o.name, ",
                day_no!("(now() AT TIME ZONE u.time_zone)::date"),
                ", to_char(now() AT TIME ZONE u.time_zone, 'HH24:MI')
                 FROM membership m JOIN app_user u ON u.id = m.user_id JOIN organization o ON o.id = m.organization_id
                 WHERE m.organization_id = $1 AND m.user_id = $2 AND m.role <> 'kiosk'"
            ),
            &[&m.org, &user],
        )
        .await?
        .ok_or_else(ApiError::not_found)?;
    let zone: String = who.get(1);
    let today: Day = who.get(3);
    if from > today {
        return Err(ApiError::unprocessable("in_future", "error.time_in_future"));
    }
    // Nobody signs for days that are still to come.
    let to = to.min(today);

    let settings = Settings::load(tx, m.org).await?;
    let source = settings.time_account_source.as_str();
    let work = warnings::work(tx, m.org, source, Some(user), monday(from)).await?.remove(&user).unwrap_or_default();
    let holidays = holidays::load(tx, m.org).await?;
    let statutory: BTreeSet<Day> = holidays.iter().filter(|h| h.statutory().is_some()).map(|h| h.day).collect();
    let rest = Rest { days: settings.rest_week(), start_hour: settings.rest_start_hour };
    let overnight = i64::from(settings.min_daily_rest_hours) * 3600;
    let days = record::days(&work, from, to, &statutory, &rest, overnight);
    let sheets = Sheets {
        organization: who.get(2),
        name: who.get(0),
        lines: lines(tx, m.org, user, &zone, days).await?,
        zone,
        created: (iso(today), who.get(4)),
        source,
        from,
        to,
        running: work.iter().any(|w| w.to.is_none() && w.day <= to),
        holidays,
        person: absences::load(tx, m.org, Some(user)).await?.take(user),
        kinds: settings.record_absence_kinds,
        signatures: settings.record_signatures,
        approval: timesheets::approval(tx, m.org, user, from, to).await?,
    };

    let lang = language(ctx);
    let bytes = match format {
        Format::Json => return Ok(json_resp(StatusCode::OK, &sheets.json(user))),
        Format::Csv => report::csv(&sheets.table(lang), lang),
        Format::Pdf => print(sheets.sheet(lang), lang).await?,
    };
    // The checksum shows later whether a file is the one that was handed out.
    let payload = json!({
        "user_id": user, "format": format.as_str(), "from": iso(from), "to": iso(to),
        "seconds": sheets.seconds(), "sha256": crypto::sha256_hex(&bytes),
    });
    org_audit(tx, &m, s, "work_record.export", "membership", user, payload).await?;
    Ok(format.file(&format!("ppc-time-record_{}_{}", iso(from), iso(to)), bytes, lang))
}

/// Adds the times by the clock of the person, and what was done on weekends and public holidays.
async fn lines(
    tx: &Transaction<'_>,
    org: Uuid,
    user: Uuid,
    zone: &str,
    days: Vec<DayRecord>,
) -> Result<Vec<Line>, ApiError> {
    let spans = days.iter().flat_map(|d| [&d.work, &d.breaks, &d.rest_work]).flatten();
    let points: Vec<i64> = spans.flat_map(|s| [s.from, s.to]).collect();
    let rows = tx
        .query(
            "SELECT t, to_char(to_timestamp(t) AT TIME ZONE $1::text, 'HH24:MI:SS')
             FROM (SELECT DISTINCT unnest($2::bigint[]) AS t) p",
            &[&zone, &points],
        )
        .await?;
    let clock: BTreeMap<i64, String> = rows.iter().map(|r| (r.get(0), r.get(1))).collect();
    let time = |at: i64| clock.get(&at).cloned().unwrap_or_default();
    let times = |list: &[Span]| {
        let end = |at| Some(time(at)).filter(|t| t != "00:00:00").unwrap_or_else(|| "24:00:00".to_owned());
        list.iter().map(|s| (time(s.from), end(s.to))).collect::<Times>()
    };

    // Always from the time entries: stamps do not say what was done.
    let (mut at, mut from, mut to) = (Vec::new(), Vec::new(), Vec::new());
    for d in &days {
        for s in &d.rest_work {
            at.push(d.day);
            from.push(s.from);
            to.push(s.to);
        }
    }
    let rows = tx
        .query(
            "SELECT r.day, concat_ws(' / ', p.name, k.name, nullif(e.description, ''))
             FROM unnest($3::integer[], $4::bigint[], $5::bigint[]) r (day, since, until)
             JOIN time_entry e ON e.start_at < to_timestamp(r.until) AND e.end_at > to_timestamp(r.since)
             LEFT JOIN project p ON p.organization_id = e.organization_id AND p.id = e.project_id
             LEFT JOIN task k ON k.organization_id = e.organization_id AND k.id = e.task_id
             WHERE e.organization_id = $1 AND e.user_id = $2 AND e.voided_at IS NULL
             ORDER BY r.day, e.start_at, e.id",
            &[&org, &user, &at, &from, &to],
        )
        .await?;
    let mut kinds: BTreeMap<Day, Vec<String>> = BTreeMap::new();
    for r in &rows {
        let (list, kind): (_, String) = (kinds.entry(r.get(0)).or_default(), r.get(1));
        if !kind.is_empty() && !list.contains(&kind) {
            list.push(kind);
        }
    }
    Ok(days
        .into_iter()
        .map(|record| Line {
            work: times(&record.work),
            breaks: times(&record.breaks),
            rest_work: times(&record.rest_work),
            kinds: kinds.remove(&record.day).unwrap_or_default(),
            record,
        })
        .collect())
}

/// `08:00–12:00, 12:30–17:00`
fn print_times(times: &Times) -> String {
    let short = |t: &str| t.get(..5).unwrap_or_default().to_owned();
    times.iter().map(|(from, to)| format!("{}–{}", short(from), short(to))).collect::<Vec<_>>().join(", ")
}

impl Sheets<'_> {
    fn seconds(&self) -> i64 {
        self.lines.iter().map(|l| l.record.seconds).sum()
    }

    fn holiday(&self, day: Day) -> Option<&holidays::Holiday> {
        self.holidays.iter().find(|h| h.day == day)
    }

    /// Whether a week reaches beyond the period.
    fn cut(&self) -> bool {
        weekday(self.from) != 0 || weekday(self.to) != 6
    }

    fn json(&self, user: Uuid) -> Value {
        let times = |list: &Times| list.iter().map(|(a, b)| json!({ "start": a, "end": b })).collect::<Vec<_>>();
        let days: Vec<Value> = self
            .lines
            .iter()
            .map(|l| {
                let day = l.record.day;
                let absent = self.person.absent(day);
                let rest_work = (!l.rest_work.is_empty()).then(
                    || json!({ "work": times(&l.rest_work), "seconds": l.record.rest_seconds, "kinds": l.kinds }),
                );
                json!({
                    "day": iso(day),
                    "work": times(&l.work),
                    "breaks": times(&l.breaks),
                    "seconds": l.record.seconds,
                    "week_seconds": l.record.week,
                    "holiday": self.holiday(day).map(holidays::Holiday::json),
                    "absences": absent.map(|a| json!({ "kind": self.kinds.then_some(a.kind.as_str()), "half_day": a.half })).collect::<Vec<_>>(),
                    "rest_work": rest_work,
                })
            })
            .collect();
        json!({
            "user_id": user, "name": self.name, "time_zone": self.zone, "source": self.source, "today": self.created.0,
            "from": iso(self.from), "to": iso(self.to), "running": self.running, "seconds": self.seconds(), "days": days,
            "approval": self.approval.as_ref().map(|(name, day)| json!({ "by": name, "day": day })),
        })
    }

    /// Holidays and absences of a day.
    fn remarks(&self, day: Day, t: &dyn Fn(&str) -> String) -> String {
        let holiday = self.holiday(day).map(|h| (h.name(t), h.half()));
        let kind =
            |k: Kind| if self.kinds { t(&format!("ui.absence.kind.{}", k.as_str())) } else { t("ui.absence.away") };
        let absent = self.person.absent(day).map(|a| (kind(a.kind), a.half));
        let half = |(name, half)| if half { format!("{name} ({})", t("ui.absence.half")) } else { name };
        holiday.into_iter().chain(absent).map(half).collect::<Vec<_>>().join(", ")
    }

    /// Flat table for spreadsheets: one line per day, ISO dates.
    fn table(&self, lang: Lang) -> Vec<Vec<String>> {
        let t = texts(lang);
        let head = [
            "ui.entries.person",
            "ui.reports.day",
            "ui.entries.start",
            "ui.entries.end",
            "ui.clock.worked",
            "ui.clock.pause",
            "ui.entries.duration",
            "ui.reports.hours",
            "ui.reports.week",
            "ui.absence.note",
            "ui.record.rest_work",
            "ui.record.work_kind",
        ];
        let mut out = vec![head.map(&t).to_vec()];
        out.extend(self.lines.iter().map(|l| {
            let r = &l.record;
            vec![
                self.name.clone(),
                iso(r.day),
                l.work.first().map(|w| w.0.clone()).unwrap_or_default(),
                l.work.last().map(|w| w.1.clone()).unwrap_or_default(),
                print_times(&l.work),
                print_times(&l.breaks),
                hms(r.seconds),
                hours(r.seconds, 4, lang),
                r.week.map(hms).unwrap_or_default(),
                self.remarks(r.day, &t),
                if r.rest_seconds > 0 { hms(r.rest_seconds) } else { String::new() },
                l.kinds.join("; "),
            ]
        }));
        out
    }

    /// Laid out for print, with lines to sign on.
    fn sheet(&self, lang: Lang) -> Sheet {
        let t = texts(lang);
        let date = |day: Day| report::date(&iso(day), lang);
        let weekdays = t("ui.record.weekdays");
        let day_name = |day: Day| {
            let name = weekdays.split(' ').nth(weekday(day)).unwrap_or_default();
            format!("{name} {}", date(day))
        };
        let source = t(if self.source == "clock" { "ui.clock.title" } else { "ui.entries.title" });
        let period = format!("{} – {}", date(self.from), date(self.to));
        let mut notes = vec![
            format!("{}: {}", t("ui.entries.person"), self.name),
            format!("{}: {period}", t("ui.reports.period")),
            format!("{}: {source}", t("ui.record.source")),
        ];
        if let Some((name, day)) = &self.approval {
            let (title, status) = (t("ui.approval.title"), t("ui.approval.status.approved"));
            notes.push(format!("{title}: {status}, {}, {name}", report::date(day, lang)));
        }
        let exact = |list: &Times| list.iter().all(|(a, b)| a.ends_with(":00") && b.ends_with(":00"));
        let seconds = self.lines.iter().any(|l| !exact(&l.work) || l.record.seconds % 60 != 0);
        for (when, key) in
            [(self.cut(), "ui.record.week_hint"), (seconds, "ui.record.seconds"), (self.running, "ui.record.running")]
        {
            if when {
                notes.push(t(key));
            }
        }

        let column = |title: String, share, right| Column { title, share, right };
        let span = format!("{} – {}", t("ui.entries.start"), t("ui.entries.end"));
        let plain = |cells| Row { cells, bold: false, indent: false };
        let main = Table {
            title: None,
            columns: vec![
                column(t("ui.reports.day"), 0.16, false),
                column(span.clone(), 0.27, false),
                column(t("ui.clock.pause"), 0.16, false),
                column(t("ui.clock.worked"), 0.12, true),
                column(t("ui.reports.week"), 0.11, true),
                column(t("ui.absence.note"), 0.18, false),
            ],
            rows: self
                .lines
                .iter()
                .map(|l| {
                    let r = &l.record;
                    plain(vec![
                        day_name(r.day),
                        print_times(&l.work),
                        print_times(&l.breaks),
                        if r.seconds > 0 { hms(r.seconds) } else { String::new() },
                        r.week.map(hms).unwrap_or_default(),
                        self.remarks(r.day, &t),
                    ])
                })
                .collect(),
            total: vec![t("ui.reports.total"), String::new(), String::new(), hms(self.seconds())],
        };
        let rest: Vec<&Line> = self.lines.iter().filter(|l| !l.rest_work.is_empty()).collect();
        let mut tables = vec![main];
        if !rest.is_empty() {
            let sum = rest.iter().map(|l| l.record.rest_seconds).sum();
            tables.push(Table {
                title: Some(format!("{} (§ 25 ARG)", t("ui.record.rest_work"))),
                columns: vec![
                    column(t("ui.reports.day"), 0.16, false),
                    column(span, 0.15, false),
                    column(t("ui.entries.duration"), 0.10, true),
                    column(t("ui.record.work_kind"), 0.27, false),
                    // Not recorded, to be filled in by hand.
                    column(t("ui.record.place"), 0.16, false),
                    column(t("ui.record.substitute_rest"), 0.16, false),
                ],
                rows: rest
                    .iter()
                    .map(|l| {
                        plain(vec![
                            day_name(l.record.day),
                            print_times(&l.rest_work),
                            hms(l.record.rest_seconds),
                            l.kinds.join("; "),
                        ])
                    })
                    .collect(),
                total: vec![t("ui.reports.total"), String::new(), hms(sum)],
            });
        }
        let created = format!("{} {}", report::date(&self.created.0, lang), self.created.1);
        let created = i18n::message(lang, "ui.reports.created", &[("date", created)]);
        Sheet {
            organization: self.organization.clone(),
            title: t("ui.record.title"),
            notes,
            tables,
            signatures: if self.signatures {
                vec![t("ui.record.sign_employee"), t("ui.record.sign_employer")]
            } else {
                Vec::new()
            },
            // Every page says whose it is, as they are signed and filed on paper.
            footer: format!("{}, {period} · PPC-Time · {created} · {}", self.name, self.zone),
            landscape: false,
            compact: true,
        }
    }
}
