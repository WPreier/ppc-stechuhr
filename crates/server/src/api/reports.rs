// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Reports on time entries (F-BE-01, F-BE-02): grouped totals and single entries as JSON, CSV or PDF.
//!
//! An entry belongs to the day on which it starts, in the time zone of the person asking.
//! Voided entries and running timers do not count.

use super::*;
use crate::http;
use crate::i18n::Lang;
use crate::report::{self, Column, Row, Sheet, Table, hms, hours};

/// Maximum number of lines in a report. Beyond it the request is refused, never cut off silently.
const MAX_LINES: i64 = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum View {
    Summary,
    Detailed,
}

impl View {
    pub(super) fn parse(s: &str) -> Option<Self> {
        match s {
            "summary" => Some(Self::Summary),
            "detailed" => Some(Self::Detailed),
            _ => None,
        }
    }
    fn as_str(self) -> &'static str {
        match self {
            Self::Summary => "summary",
            Self::Detailed => "detailed",
        }
    }
    fn title(self) -> &'static str {
        match self {
            Self::Summary => "ui.reports.summary",
            Self::Detailed => "ui.reports.detailed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Format {
    Json,
    Csv,
    Pdf,
}

impl Format {
    /// From the query, by default JSON.
    pub(super) fn read(ctx: &Ctx<'_>) -> Result<Self, ApiError> {
        match ctx.query("format").as_deref() {
            None | Some("json") => Ok(Self::Json),
            Some("csv") => Ok(Self::Csv),
            Some("pdf") => Ok(Self::Pdf),
            Some(_) => Err(invalid()),
        }
    }

    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Csv => "csv",
            Self::Pdf => "pdf",
        }
    }

    /// Answer with a file to save; `name` without the ending.
    pub(super) fn file(self, name: &str, bytes: Vec<u8>, lang: Lang) -> Resp {
        let mime = match self {
            Self::Json => "application/json",
            Self::Csv => "text/csv; charset=utf-8",
            Self::Pdf => "application/pdf",
        };
        let mut r = http::build(StatusCode::OK, mime, Bytes::from(bytes));
        if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{name}.{}\"", self.as_str())) {
            r.headers_mut().insert(header::CONTENT_DISPOSITION, v);
        }
        r.headers_mut().insert(header::CONTENT_LANGUAGE, HeaderValue::from_static(lang.code()));
        r.headers_mut().insert(header::VARY, HeaderValue::from_static("accept-language"));
        r
    }
}

/// Language of a file, from the request.
pub(super) fn language(ctx: &Ctx<'_>) -> Lang {
    Lang::negotiate(ctx.headers.get(header::ACCEPT_LANGUAGE).and_then(|v| v.to_str().ok()))
}

pub(super) async fn print(sheet: Sheet, lang: Lang) -> Result<Vec<u8>, ApiError> {
    tokio::task::spawn_blocking(move || report::pdf(&sheet, lang))
        .await
        .map_err(|e| ApiError::internal("log.what.report", &e))
}

/// What a report can be grouped by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dim {
    Person,
    Client,
    Project,
    Task,
    Week,
    Day,
}

impl Dim {
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "person" => Self::Person,
            "client" => Self::Client,
            "project" => Self::Project,
            "task" => Self::Task,
            "week" => Self::Week,
            "day" => Self::Day,
            _ => return None,
        })
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Person => "person",
            Self::Client => "client",
            Self::Project => "project",
            Self::Task => "task",
            Self::Week => "week",
            Self::Day => "day",
        }
    }

    /// Key, name, parent (client of a project, project of a task) and colour as SQL.
    fn columns(self) -> [&'static str; 4] {
        const NONE: &str = "NULL::text";
        match self {
            Self::Person => ["u.id::text", "u.name", NONE, NONE],
            Self::Client => ["c.id::text", "c.name", NONE, NONE],
            Self::Project => ["p.id::text", "p.name", "c.name", "p.color"],
            Self::Task => ["k.id::text", "k.name", "p.name", NONE],
            Self::Week => {
                let monday = "to_char(date_trunc('week', e.start_at AT TIME ZONE $4::text), 'YYYY-MM-DD')";
                [monday, monday, NONE, NONE]
            }
            Self::Day => {
                let day = "to_char(e.start_at AT TIME ZONE $4::text, 'YYYY-MM-DD')";
                [day, day, NONE, NONE]
            }
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Person => "ui.entries.person",
            Self::Client => "ui.clients.client",
            Self::Project => "ui.projects.project",
            Self::Task => "ui.tasks.task",
            Self::Week => "ui.reports.week",
            Self::Day => "ui.reports.day",
        }
    }

    /// Text for entries without this reference.
    fn none(self) -> &'static str {
        match self {
            Self::Client => "ui.clients.none",
            Self::Task => "ui.tasks.none",
            _ => "ui.projects.none",
        }
    }

    fn parent(self) -> Option<Self> {
        match self {
            Self::Project => Some(Self::Client),
            Self::Task => Some(Self::Project),
            _ => None,
        }
    }
}

/// Selection of the entries; parameters $1 to $7 as in `Filter::params`.
const SELECTION: &str = "
    FROM time_entry e
    JOIN app_user u ON u.id = e.user_id
    LEFT JOIN project p ON p.organization_id = e.organization_id AND p.id = e.project_id
    LEFT JOIN client c ON c.organization_id = p.organization_id AND c.id = p.client_id
    LEFT JOIN task k ON k.organization_id = e.organization_id AND k.id = e.task_id
    WHERE e.organization_id = $1 AND e.voided_at IS NULL
      AND e.start_at >= $2::text::date::timestamp AT TIME ZONE $4::text
      AND e.start_at < ($3::text::date + 1)::timestamp AT TIME ZONE $4::text
      AND ($5::uuid IS NULL OR e.user_id = $5)
      AND ($6::uuid IS NULL OR p.client_id = $6)
      AND ($7::uuid IS NULL OR e.project_id = $7)";

/// Whole seconds per entry, so that the lines of a report add up to its total.
const SECONDS: &str = "floor(extract(epoch FROM e.end_at - e.start_at))::bigint";

struct Filter {
    org: Uuid,
    /// First and last day, both included.
    from: String,
    to: String,
    zone: String,
    user: Option<Uuid>,
    client: Option<Uuid>,
    project: Option<Uuid>,
}

type Params<'a> = [&'a (dyn tokio_postgres::types::ToSql + Sync); 7];

impl Filter {
    fn params(&self) -> Params<'_> {
        [&self.org, &self.from, &self.to, &self.zone, &self.user, &self.client, &self.project]
    }
}

#[derive(Clone, Copy, Default)]
struct Sum {
    seconds: i64,
    billable: i64,
    entries: i64,
}

impl Sum {
    /// From three consecutive columns.
    fn read(r: &tokio_postgres::Row, at: usize) -> Self {
        Self { seconds: r.get(at), billable: r.get(at + 1), entries: r.get(at + 2) }
    }
    fn add(&mut self, other: Self) {
        self.seconds += other.seconds;
        self.billable += other.billable;
        self.entries += other.entries;
    }
    fn json(self) -> Value {
        json!({ "seconds": self.seconds, "billable_seconds": self.billable, "entries": self.entries })
    }
}

fn sums() -> String {
    format!(
        "coalesce(sum({SECONDS}), 0)::bigint, coalesce(sum({SECONDS}) FILTER (WHERE e.billable), 0)::bigint, count(*)"
    )
}

fn invalid() -> ApiError {
    ApiError::bad_request("invalid_input", "error.invalid_input")
}

fn too_large() -> ApiError {
    ApiError::unprocessable("report_too_large", "error.report_too_large")
}

/// `YYYY-MM-DD`; PostgreSQL checks whether the day exists.
fn day(ctx: &Ctx<'_>, key: &str) -> Result<String, ApiError> {
    ctx.query(key).filter(|d| is_day(d)).ok_or_else(invalid)
}

fn id(ctx: &Ctx<'_>, key: &str) -> Result<Option<Uuid>, ApiError> {
    ctx.query(key).map(|v| Uuid::try_parse(&v).map_err(|_| invalid())).transpose()
}

fn dim(ctx: &Ctx<'_>, key: &str) -> Result<Option<Dim>, ApiError> {
    ctx.query(key).map(|v| Dim::parse(&v).ok_or_else(invalid)).transpose()
}

pub(super) async fn get(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid, view: View) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::TrackOwn).await?;
    let format = Format::read(ctx)?;
    let group = dim(ctx, "group")?.unwrap_or(Dim::Project);
    let then = dim(ctx, "then")?.filter(|d| *d != group);
    let user = if m.role.allows(Permission::ViewTeam) { id(ctx, "user_id")? } else { Some(target_user(ctx, s, &m)?) };
    let zone = tx.query_one("SELECT time_zone FROM app_user WHERE id = $1", &[&s.user_id]).await?.get(0);
    let f = Filter {
        org,
        from: day(ctx, "from")?,
        to: day(ctx, "to")?,
        zone,
        user,
        client: id(ctx, "client_id")?,
        project: id(ctx, "project_id")?,
    };
    if f.from > f.to {
        return Err(ApiError::unprocessable("invalid_range", "error.end_before_start"));
    }

    let ended = tx.query_one(&format!("SELECT {} {SELECTION} AND e.end_at IS NOT NULL", sums()), &f.params()).await?;
    let total = Sum::read(&ended, 0);
    let running: i64 =
        tx.query_one(&format!("SELECT count(*) {SELECTION} AND e.end_at IS NULL"), &f.params()).await?.get(0);

    let lang = language(ctx);
    let body = match view {
        View::Summary => Body::Summary { group, then, groups: groups(tx, &f, group, then).await? },
        View::Detailed => {
            if format != Format::Json && total.entries > MAX_LINES {
                return Err(too_large());
            }
            let limit = if format == Format::Json { LIST_LIMIT } else { MAX_LINES };
            Body::Detailed(entries(tx, &f, limit).await?)
        }
    };
    let bytes = match format {
        Format::Json => {
            let mut v = json!({
                "from": f.from, "to": f.to, "time_zone": f.zone, "total": total.json(), "running": running,
            });
            body.json(&mut v);
            return Ok(json_resp(StatusCode::OK, &v));
        }
        Format::Csv => report::csv(&body.table(lang), lang),
        Format::Pdf => {
            let sheet = sheet(tx, &f, &body, view, total, running > 0, lang).await?;
            print(sheet, lang).await?
        }
    };
    // Files with personal data leave the system: who took which ones is on record (T08).
    let filter = json!({
        "view": view.as_str(), "format": format.as_str(), "from": f.from, "to": f.to, "entries": total.entries,
        "user_id": f.user, "client_id": f.client, "project_id": f.project,
    });
    org_audit(tx, &m, s, "report.export", "organization", org, filter).await?;

    Ok(format.file(&format!("ppc-time-{}_{}_{}", view.as_str(), f.from, f.to), bytes, lang))
}

// ---------------------------------------------------------------- Queries

/// One value of a dimension: a person, a project, a week …; without `key` the entries have none.
#[derive(Clone, PartialEq, Eq)]
struct Item {
    key: Option<String>,
    name: Option<String>,
    parent: Option<String>,
    color: Option<String>,
}

impl Item {
    fn read(r: &tokio_postgres::Row, at: usize) -> Self {
        Self { key: r.get(at), name: r.get(at + 1), parent: r.get(at + 2), color: r.get(at + 3) }
    }

    fn json(&self, sum: Sum) -> Value {
        let mut v = sum.json();
        v["key"] = json!(self.key);
        v["name"] = json!(self.name);
        v["parent"] = json!(self.parent);
        v["color"] = json!(self.color);
        v
    }

    fn text(&self, dim: Dim, t: &dyn Fn(&str) -> String) -> String {
        self.name.clone().unwrap_or_else(|| t(dim.none()))
    }

    /// Name for print, together with the parent.
    fn print(&self, dim: Dim, lang: Lang) -> String {
        let t = texts(lang);
        match (dim, &self.key) {
            (Dim::Day, Some(d)) => report::date(d, lang),
            // Weeks are named by their first and last day.
            (Dim::Week, Some(monday)) => {
                format!("{} – {}", report::date(monday, lang), report::date(&sunday(monday), lang))
            }
            _ => match &self.parent {
                Some(p) => format!("{} ({p})", self.text(dim, &t)),
                None => self.text(dim, &t),
            },
        }
    }
}

struct Group {
    item: Item,
    sum: Sum,
    /// Second level; empty without `then`.
    rows: Vec<(Item, Sum)>,
}

async fn groups(tx: &Transaction<'_>, f: &Filter, group: Dim, then: Option<Dim>) -> Result<Vec<Group>, ApiError> {
    let first = group.columns();
    let second = then.map_or(["NULL::text"; 4], Dim::columns);
    let rows = tx
        .query(
            &format!(
                "SELECT * FROM (
                     SELECT {} AS k1, {} AS n1, {} AS p1, {} AS c1, {} AS k2, {} AS n2, {} AS p2, {} AS c2, {}
                     {SELECTION} AND e.end_at IS NOT NULL
                     GROUP BY 1, 2, 3, 4, 5, 6, 7, 8) g
                 ORDER BY lower(n1) NULLS LAST, k1, lower(n2) NULLS LAST, k2 LIMIT {}",
                first[0],
                first[1],
                first[2],
                first[3],
                second[0],
                second[1],
                second[2],
                second[3],
                sums(),
                MAX_LINES + 1
            ),
            &f.params(),
        )
        .await?;
    if i64::try_from(rows.len()).unwrap_or(i64::MAX) > MAX_LINES {
        return Err(too_large());
    }
    let mut out: Vec<Group> = Vec::new();
    for r in &rows {
        let (item, sum) = (Item::read(r, 0), Sum::read(r, 8));
        if out.last().is_none_or(|g| g.item != item) {
            out.push(Group { item, sum: Sum::default(), rows: Vec::new() });
        }
        if let Some(g) = out.last_mut() {
            g.sum.add(sum);
            if then.is_some() {
                g.rows.push((Item::read(r, 4), sum));
            }
        }
    }
    Ok(out)
}

struct Entry {
    id: Uuid,
    start_at: String,
    end_at: String,
    day: String,
    start: String,
    end: String,
    user_id: Uuid,
    person: String,
    client: Option<String>,
    project: Option<String>,
    color: Option<String>,
    task: Option<String>,
    description: String,
    tags: Vec<String>,
    billable: bool,
    seconds: i64,
}

async fn entries(tx: &Transaction<'_>, f: &Filter, limit: i64) -> Result<Vec<Entry>, ApiError> {
    let rows = tx
        .query(
            &format!(
                "SELECT e.id, ppc_time_rfc3339(e.start_at), ppc_time_rfc3339(e.end_at),
                        to_char(e.start_at AT TIME ZONE $4::text, 'YYYY-MM-DD'),
                        to_char(e.start_at AT TIME ZONE $4::text, 'HH24:MI:SS'),
                        to_char(e.end_at AT TIME ZONE $4::text, 'HH24:MI:SS'),
                        e.user_id, u.name, c.name, p.name, p.color, k.name, e.description,
                        ARRAY(SELECT g.name FROM time_entry_tag x
                              JOIN tag g ON g.organization_id = x.organization_id AND g.id = x.tag_id
                              WHERE x.organization_id = e.organization_id AND x.time_entry_id = e.id
                              ORDER BY lower(g.name)),
                        e.billable, {SECONDS}
                 {SELECTION} AND e.end_at IS NOT NULL
                 ORDER BY e.start_at, e.id LIMIT {limit}"
            ),
            &f.params(),
        )
        .await?;
    Ok(rows
        .iter()
        .map(|r| Entry {
            id: r.get(0),
            start_at: r.get(1),
            end_at: r.get(2),
            day: r.get(3),
            start: r.get(4),
            end: r.get(5),
            user_id: r.get(6),
            person: r.get(7),
            client: r.get(8),
            project: r.get(9),
            color: r.get(10),
            task: r.get(11),
            description: r.get(12),
            tags: r.get(13),
            billable: r.get(14),
            seconds: r.get(15),
        })
        .collect())
}

// ---------------------------------------------------------------- Output

pub(super) fn texts(lang: Lang) -> impl Fn(&str) -> String {
    move |key| i18n::message::<u8>(lang, key, &[])
}

/// Last day of the week that starts on `monday`.
fn sunday(monday: &str) -> String {
    let mut n = monday.split('-').map(|p| p.parse::<u32>().unwrap_or(1));
    let (y, m, d) = (n.next().unwrap_or(1), n.next().unwrap_or(1), n.next().unwrap_or(1) + 6);
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let days = match m {
        2 => 28 + u32::from(leap),
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    let (y, m, d) = match (d > days, m) {
        (false, _) => (y, m, d),
        (true, 12) => (y + 1, 1, d - days),
        (true, _) => (y, m + 1, d - days),
    };
    format!("{y:04}-{m:02}-{d:02}")
}

enum Body {
    Summary { group: Dim, then: Option<Dim>, groups: Vec<Group> },
    Detailed(Vec<Entry>),
}

impl Body {
    fn json(&self, v: &mut Value) {
        match self {
            Self::Summary { group, then, groups } => {
                v["group"] = json!(group.as_str());
                v["then"] = json!(then.map(Dim::as_str));
                v["groups"] = groups
                    .iter()
                    .map(|g| {
                        let mut row = g.item.json(g.sum);
                        row["groups"] = g.rows.iter().map(|(i, sum)| i.json(*sum)).collect();
                        row
                    })
                    .collect();
            }
            Self::Detailed(entries) => {
                v["entries"] = entries
                    .iter()
                    .map(|e| {
                        json!({
                            "id": e.id, "start_at": e.start_at, "end_at": e.end_at, "day": e.day,
                            "user_id": e.user_id, "person": e.person, "client": e.client, "project": e.project,
                            "color": e.color, "task": e.task, "description": e.description, "tags": e.tags,
                            "billable": e.billable, "seconds": e.seconds,
                        })
                    })
                    .collect();
            }
        }
    }

    /// Flat table for spreadsheets: one line per combination or entry, no totals, ISO dates.
    fn table(&self, lang: Lang) -> Vec<Vec<String>> {
        let t = texts(lang);
        let sums = |seconds, billable| [hms(seconds), hours(seconds, 4, lang), hours(billable, 4, lang)];
        let sum_titles = ["ui.entries.duration", "ui.reports.hours", "ui.entries.billable"];
        match self {
            Self::Summary { group, then, groups } => {
                let dims: Vec<Dim> = std::iter::once(*group).chain(*then).collect();
                // Projects come with their client and tasks with their project, unless grouped by it anyway.
                let parent = |d: Dim| d.parent().filter(|p| !dims.contains(p));
                let mut head = Vec::new();
                for d in &dims {
                    head.extend(parent(*d).map(|p| t(p.label())));
                    head.push(t(d.label()));
                }
                head.extend(sum_titles.map(&t));
                let cells = |d: Dim, i: &Item| {
                    let above = parent(d).map(|_| i.parent.clone().unwrap_or_default());
                    above.into_iter().chain([i.text(d, &t)]).collect::<Vec<_>>()
                };
                let mut out = vec![head];
                for g in groups {
                    let first = cells(*group, &g.item);
                    match then {
                        None => out.push([first, sums(g.sum.seconds, g.sum.billable).to_vec()].concat()),
                        Some(d) => out.extend(g.rows.iter().map(|(i, sum)| {
                            [first.clone(), cells(*d, i), sums(sum.seconds, sum.billable).to_vec()].concat()
                        })),
                    }
                }
                out
            }
            Self::Detailed(entries) => {
                let titles = [
                    "ui.reports.day",
                    "ui.entries.start",
                    "ui.entries.end",
                    "ui.entries.person",
                    "ui.clients.client",
                    "ui.projects.project",
                    "ui.tasks.task",
                    "ui.timer.description",
                    "ui.tags.title",
                ];
                let mut out = vec![titles.into_iter().chain(sum_titles).map(&t).collect::<Vec<_>>()];
                out.extend(entries.iter().map(|e| {
                    let mut row = vec![e.day.clone(), e.start.clone(), e.end.clone(), e.person.clone()];
                    row.extend([&e.client, &e.project, &e.task].map(|v| v.clone().unwrap_or_default()));
                    row.extend([e.description.clone(), e.tags.join(", ")]);
                    row.extend(sums(e.seconds, if e.billable { e.seconds } else { 0 }));
                    row
                }));
                out
            }
        }
    }
}

/// Lays a report out for print.
async fn sheet(
    tx: &Transaction<'_>,
    f: &Filter,
    body: &Body,
    view: View,
    total: Sum,
    running: bool,
    lang: Lang,
) -> Result<Sheet, ApiError> {
    let t = texts(lang);
    let names = tx
        .query_one(
            "SELECT o.name, to_char(now() AT TIME ZONE $2::text, 'YYYY-MM-DD'), to_char(now() AT TIME ZONE $2::text, 'HH24:MI'),
                    (SELECT name FROM app_user WHERE id = $3),
                    (SELECT name FROM client WHERE organization_id = $1 AND id = $4),
                    (SELECT name FROM project WHERE organization_id = $1 AND id = $5)
             FROM organization o WHERE o.id = $1",
            &[&f.org, &f.zone, &f.user, &f.client, &f.project],
        )
        .await?;
    let mut notes =
        vec![format!("{}: {} – {}", t("ui.reports.period"), report::date(&f.from, lang), report::date(&f.to, lang))];
    for (at, label) in [(3, "ui.entries.person"), (4, "ui.clients.client"), (5, "ui.projects.project")] {
        if let Some(name) = names.get::<_, Option<String>>(at) {
            notes.push(format!("{}: {name}", t(label)));
        }
    }
    if running {
        notes.push(t("ui.reports.running"));
    }

    let column = |title: String, share, right| Column { title, share, right };
    let sum_columns = |share| {
        [
            column(t("ui.entries.duration"), share, true),
            column(t("ui.reports.hours"), share, true),
            column(t("ui.entries.billable"), share, true),
        ]
    };
    let sum_cells = |s: Sum| [hms(s.seconds), hours(s.seconds, 2, lang), hms(s.billable)];
    let (columns, rows, label_cells) = match body {
        Body::Summary { group, then, groups } => {
            let title = std::iter::once(*group).chain(*then).map(|d| t(d.label())).collect::<Vec<_>>().join(" / ");
            let mut columns = vec![column(title, 0.52, false)];
            columns.extend(sum_columns(0.16));
            let line = |d: Dim, i: &Item, s: Sum, bold, indent| Row {
                cells: std::iter::once(i.print(d, lang)).chain(sum_cells(s)).collect(),
                bold,
                indent,
            };
            let mut rows = Vec::new();
            for g in groups {
                rows.push(line(*group, &g.item, g.sum, then.is_some(), false));
                if let Some(d) = then {
                    rows.extend(g.rows.iter().map(|(i, s)| line(*d, i, *s, false, true)));
                }
            }
            (columns, rows, 1)
        }
        Body::Detailed(entries) => {
            let work = ["ui.clients.client", "ui.projects.project", "ui.tasks.task"].map(&t).join(" / ");
            let columns = vec![
                column(t("ui.reports.day"), 0.09, false),
                column(format!("{} – {}", t("ui.entries.start"), t("ui.entries.end")), 0.11, false),
                column(t("ui.entries.person"), 0.14, false),
                column(work, 0.22, false),
                column(t("ui.timer.description"), 0.26, false),
                column(t("ui.entries.duration"), 0.09, true),
                column(t("ui.entries.billable"), 0.09, true),
            ];
            let minutes = |time: &str| time.get(..5).unwrap_or_default().to_owned();
            let rows = entries
                .iter()
                .map(|e| {
                    let work = [&e.client, &e.project, &e.task].into_iter().flatten().cloned().collect::<Vec<_>>();
                    let text = std::iter::once(&e.description).filter(|d| !d.is_empty()).chain(&e.tags).cloned();
                    Row {
                        cells: vec![
                            report::date(&e.day, lang),
                            format!("{} – {}", minutes(&e.start), minutes(&e.end)),
                            e.person.clone(),
                            work.join(" / "),
                            text.collect::<Vec<_>>().join(" · "),
                            hms(e.seconds),
                            if e.billable { hms(e.seconds) } else { String::new() },
                        ],
                        bold: false,
                        indent: false,
                    }
                })
                .collect();
            (columns, rows, 5)
        }
    };
    let mut total_row = vec![String::new(); label_cells];
    total_row[0] = t("ui.reports.total");
    match view {
        View::Summary => total_row.extend(sum_cells(total)),
        View::Detailed => total_row.extend([hms(total.seconds), hms(total.billable)]),
    }
    let created = format!("{} {}", report::date(names.get(1), lang), names.get::<_, String>(2));
    let created = i18n::message(lang, "ui.reports.created", &[("date", created)]);
    Ok(Sheet {
        organization: names.get(0),
        title: format!("{}: {}", t("ui.reports.title"), t(view.title())),
        notes,
        tables: vec![Table { title: None, columns, rows, total: total_row }],
        signatures: Vec::new(),
        footer: format!("PPC-Time · {created} · {}: {}", t("ui.reports.time_zone"), f.zone),
        landscape: view == View::Detailed,
        compact: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn end_of_the_week() {
        for (monday, want) in [
            ("2026-12-21", "2026-12-27"),
            ("2026-12-28", "2027-01-03"),
            ("2028-02-28", "2028-03-05"),
            ("2027-02-22", "2027-02-28"),
            ("2026-06-29", "2026-07-05"),
        ] {
            assert_eq!(sunday(monday), want);
        }
    }
}
