// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Files for reports: tables as CSV for spreadsheets and as PDF. Knows nothing about the database.

use crate::i18n::Lang;
use crate::pdf::{self, Doc, Face};

/// Duration as `h:mm:ss`; whole seconds, so that the lines add up exactly to the total.
#[must_use]
pub fn hms(secs: i64) -> String {
    format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

fn decimal_comma(lang: Lang) -> bool {
    lang.code() != "en"
}

/// Hours as a decimal number in the notation of the language.
#[must_use]
pub fn hours(secs: i64, decimals: usize, lang: Lang) -> String {
    #[allow(clippy::cast_precision_loss)] // exact far beyond any possible duration
    let text = format!("{:.decimals$}", secs as f64 / 3600.0);
    if decimal_comma(lang) { text.replace('.', ",") } else { text }
}

/// Amount in cents as a decimal number in the notation of the language, without a currency.
#[must_use]
pub fn money(cents: i64, lang: Lang) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let point = if decimal_comma(lang) { ',' } else { '.' };
    format!("{sign}{}{point}{:02}", cents.unsigned_abs() / 100, cents.unsigned_abs() % 100)
}

/// Date `YYYY-MM-DD` in the notation of the language. English stays with ISO 8601, because
/// day and month are swapped between its regions.
#[must_use]
pub fn date(iso: &str, lang: Lang) -> String {
    let mut parts = iso.splitn(3, '-');
    let (Some(y), Some(m), Some(d)) = (parts.next(), parts.next(), parts.next()) else { return iso.to_owned() };
    match lang.code() {
        "en" | "sv" | "lt" => iso.to_owned(),
        "hu" => format!("{y}. {m}. {d}."),
        "cs" | "sk" | "sl" => format!("{d}. {m}. {y}"),
        "hr" => format!("{d}. {m}. {y}."),
        "nl" => format!("{d}-{m}-{y}"),
        "fr" | "es" | "it" | "pt" | "ca" | "gl" => format!("{d}/{m}/{y}"),
        _ => format!("{d}.{m}.{y}"),
    }
}

/// Table as CSV that spreadsheets open directly: UTF-8 with a byte order mark, and a semicolon
/// as separator where the comma is the decimal separator.
#[must_use]
pub fn csv(rows: &[Vec<String>], lang: Lang) -> Vec<u8> {
    let separator = if decimal_comma(lang) { ';' } else { ',' };
    let mut out = String::from("\u{feff}");
    for row in rows {
        for (i, cell) in row.iter().enumerate() {
            if i > 0 {
                out.push(separator);
            }
            // A spreadsheet would run such texts as a formula (docs/SECURITY.md); negative numbers are harmless.
            let negative = cell.strip_prefix('-').is_some_and(|n| {
                n.starts_with(|c: char| c.is_ascii_digit())
                    && n.bytes().all(|b| b.is_ascii_digit() || b".,".contains(&b))
            });
            let formula = !negative && cell.starts_with(['=', '+', '-', '@', '\t', '\r', '\n']);
            if formula || cell.contains(['"', ',', ';', '\r', '\n']) {
                out.push('"');
                if formula {
                    out.push('\'');
                }
                out.push_str(&cell.replace('"', "\"\""));
                out.push('"');
            } else {
                out.push_str(cell);
            }
        }
        out.push_str("\r\n");
    }
    out.into_bytes()
}

pub struct Column {
    pub title: String,
    /// Share of the page width; the shares of all columns add up to 1.
    pub share: f32,
    pub right: bool,
}

pub struct Row {
    pub cells: Vec<String>,
    /// Heading of a group.
    pub bold: bool,
    /// Below a group.
    pub indent: bool,
}

pub struct Table {
    /// Heading above the table; none if the title of the report says it all.
    pub title: Option<String>,
    pub columns: Vec<Column>,
    pub rows: Vec<Row>,
    pub total: Vec<String>,
}

/// A report ready to print.
pub struct Sheet {
    pub organization: String,
    pub title: String,
    /// Period, filters and notes above the first table.
    pub notes: Vec<String>,
    pub tables: Vec<Table>,
    /// Lines to sign on at the end, side by side.
    pub signatures: Vec<String>,
    /// Printed at the bottom of every page.
    pub footer: String,
    pub landscape: bool,
    /// Less space between the rows, so that a month fits on one page.
    pub compact: bool,
}

const INK: (u8, u8, u8) = (20, 33, 46);
const SOFT: (u8, u8, u8) = (82, 97, 111);
const LINE: (u8, u8, u8) = (211, 218, 224);
const ACCENT: (u8, u8, u8) = (240, 138, 36);

const MARGIN: f32 = 45.0;
const SIZE: f32 = 9.0;
const LEADING: f32 = 12.0;
/// Space beside the text of a cell, and above and below the text of a row unless it is compact.
const PAD: f32 = 4.0;
const COMPACT: f32 = 2.2;
const INDENT: f32 = 12.0;
/// Rows up to this many lines are never split between two pages.
const KEEP_LINES: usize = 10;
/// Room for signing above the line, and between two lines side by side.
const SIGNATURE: f32 = 50.0;
const SIGNATURE_GAP: f32 = 30.0;

struct Printer {
    doc: Doc,
    /// Space above and below the text of a row.
    pad: f32,
    y: f32,
    bottom: f32,
    columns: Vec<(String, f32, f32, bool)>,
}

impl Printer {
    fn cell(&mut self, column: usize, indent: f32, y: f32, face: Face, color: (u8, u8, u8), text: &str) {
        let (_, x, w, right) = self.columns[column];
        let x = if right { x + w - PAD - pdf::width(text, face, SIZE) } else { x + PAD + indent };
        self.doc.text(x, y, face, SIZE, color, text);
    }

    fn rule(&mut self, height: f32, color: (u8, u8, u8)) {
        let w = self.doc.width - 2.0 * MARGIN;
        self.doc.rect(MARGIN, self.y, w, height, color);
    }

    fn head(&mut self) {
        let titles: Vec<Vec<String>> =
            self.columns.iter().map(|(t, _, w, _)| pdf::wrap(t, Face::Bold, SIZE, w - 2.0 * PAD)).collect();
        let lines = titles.iter().map(Vec::len).max().unwrap_or(1);
        for i in 0..lines {
            for (column, title) in titles.iter().enumerate() {
                // Short titles stand at the bottom.
                if let Some(text) = (i + title.len()).checked_sub(lines).and_then(|n| title.get(n)) {
                    self.cell(column, 0.0, self.y + PAD + SIZE, Face::Bold, SOFT, text);
                }
            }
            self.y += LEADING;
        }
        self.y += PAD + 2.0;
        self.rule(1.0, INK);
        self.y += 1.0;
    }

    /// Heading of a further table, never alone at the bottom of a page.
    fn heading(&mut self, title: &str, width: f32) {
        self.y += 16.0;
        if self.y + 80.0 > self.bottom {
            self.doc.add_page();
            self.y = MARGIN;
        }
        for line in pdf::wrap(title, Face::Bold, 11.0, width) {
            self.y += 14.0;
            self.doc.text(MARGIN, self.y, Face::Bold, 11.0, INK, &line);
        }
        self.y += 6.0;
    }

    fn signatures(&mut self, labels: &[String], width: f32) {
        if labels.is_empty() {
            return;
        }
        if self.y + SIGNATURE + 2.0 * LEADING > self.bottom {
            self.doc.add_page();
            self.y = MARGIN;
        }
        self.y += SIGNATURE;
        #[allow(clippy::cast_precision_loss)]
        let step = (width + SIGNATURE_GAP) / labels.len() as f32;
        let mut x = MARGIN;
        for label in labels {
            self.doc.rect(x, self.y, step - SIGNATURE_GAP, 0.5, INK);
            for (line, y) in pdf::wrap(label, Face::Regular, 8.0, step - SIGNATURE_GAP).iter().zip([11.0, 21.0]) {
                self.doc.text(x, self.y + y, Face::Regular, 8.0, SOFT, line);
            }
            x += step;
        }
    }

    fn next_page(&mut self) {
        self.doc.add_page();
        self.y = MARGIN;
        self.head();
    }

    fn row(&mut self, row: &Row) {
        let face = if row.bold { Face::Bold } else { Face::Regular };
        let indent = |column| if row.indent && column == 0 { INDENT } else { 0.0 };
        let cells: Vec<Vec<String>> = row
            .cells
            .iter()
            .zip(&self.columns)
            .enumerate()
            .map(|(i, (text, (_, _, w, _)))| pdf::wrap(text, face, SIZE, w - 2.0 * PAD - indent(i)))
            .collect();
        let lines = cells.iter().map(Vec::len).max().unwrap_or(1);
        #[allow(clippy::cast_precision_loss)]
        let needed = lines.min(KEEP_LINES) as f32 * LEADING + 2.0 * self.pad;
        if self.y + needed > self.bottom {
            self.next_page();
        }
        for i in 0..lines {
            if self.y + LEADING + 2.0 * self.pad > self.bottom {
                self.next_page();
            }
            for (column, cell) in cells.iter().enumerate() {
                if let Some(text) = cell.get(i) {
                    self.cell(column, indent(column), self.y + self.pad + SIZE, face, INK, text);
                }
            }
            self.y += LEADING;
        }
        self.y += 2.0 * self.pad - (LEADING - SIZE);
        self.rule(0.5, LINE);
    }
}

/// Columns with their position and width on the page.
fn columns(table: &Table, inner: f32) -> Vec<(String, f32, f32, bool)> {
    let mut x = MARGIN;
    let place = |c: &Column| {
        let at = x;
        x += c.share * inner;
        (c.title.clone(), at, c.share * inner, c.right)
    };
    table.columns.iter().map(place).collect()
}

/// Prints a report on A4 pages with the table head repeated on every page.
#[must_use]
pub fn pdf(sheet: &Sheet, lang: Lang) -> Vec<u8> {
    let doc = Doc::new(sheet.landscape);
    let inner = doc.width - 2.0 * MARGIN;
    let bottom = doc.height - MARGIN - 10.0;
    let mut p = Printer { doc, pad: if sheet.compact { COMPACT } else { PAD }, y: MARGIN, bottom, columns: Vec::new() };

    p.doc.rect(MARGIN, p.y, 28.0, 3.0, ACCENT);
    p.y += 20.0;
    for (text, face, size, color, step) in
        [(&sheet.organization, Face::Bold, 10.0, SOFT, 22.0), (&sheet.title, Face::Bold, 18.0, INK, 18.0)]
    {
        for line in pdf::wrap(text, face, size, inner) {
            p.doc.text(MARGIN, p.y, face, size, color, &line);
            p.y += step;
        }
    }
    for note in &sheet.notes {
        for line in pdf::wrap(note, Face::Regular, 10.0, inner) {
            p.doc.text(MARGIN, p.y, Face::Regular, 10.0, INK, &line);
            p.y += 14.0;
        }
    }
    p.y += 10.0;
    for table in &sheet.tables {
        p.columns = columns(table, inner);
        if let Some(title) = &table.title {
            p.heading(title, inner);
        }
        p.head();
        for row in &table.rows {
            p.row(row);
        }
        p.row(&Row { cells: table.total.clone(), bold: true, indent: false });
    }
    p.signatures(&sheet.signatures, inner);

    let pages = p.doc.pages();
    for page in 0..pages {
        p.doc.select(page);
        let y = p.doc.height - MARGIN + 8.0;
        let number = format!("{} / {pages}", page + 1);
        let right = p.doc.width - MARGIN - pdf::width(&number, Face::Regular, 8.0);
        p.doc.text(MARGIN, y, Face::Regular, 8.0, SOFT, &sheet.footer);
        p.doc.text(right, y, Face::Regular, 8.0, SOFT, &number);
    }
    p.doc.finish(&format!("{} · {}", sheet.title, sheet.organization), lang.code())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lang(code: &str) -> Lang {
        Lang::from_tag(code).unwrap()
    }

    #[test]
    fn numbers_and_dates() {
        assert_eq!(hms(0), "0:00:00");
        assert_eq!(hms(100 * 3600 + 61), "100:01:01");
        assert_eq!(hours(5400, 2, lang("de")), "1,50");
        assert_eq!(hours(60, 4, lang("en")), "0.0167");
        assert_eq!([0, 5, 123_450, -8_505].map(|c| money(c, lang("de"))), ["0,00", "0,05", "1234,50", "-85,05"]);
        assert_eq!(money(-5, lang("en")), "-0.05");
        for (code, want) in [("de", "05.12.2026"), ("en", "2026-12-05"), ("hu", "2026. 12. 05."), ("fr", "05/12/2026")]
        {
            assert_eq!(date("2026-12-05", lang(code)), want);
        }
    }

    #[test]
    fn csv_quotes_and_defuses_formulas() {
        let rows = [
            vec!["Kunde".to_owned(), "a;b".to_owned(), "sagt \"ja\"\nund".to_owned()],
            vec!["=1+1".to_owned(), "@x".to_owned(), "1,5".to_owned()],
        ];
        let text = String::from_utf8(csv(&rows, lang("de"))).unwrap();
        assert_eq!(text, "\u{feff}Kunde;\"a;b\";\"sagt \"\"ja\"\"\nund\"\r\n\"'=1+1\";\"'@x\";\"1,5\"\r\n");
        let row = ["-1.5", "-1+1", "-", "-.5", "-A1"].map(str::to_owned).to_vec();
        let text = String::from_utf8(csv(&[row], lang("en"))).unwrap();
        assert_eq!(text, "\u{feff}-1.5,\"'-1+1\",\"'-\",\"'-.5\",\"'-A1\"\r\n");
        let text = String::from_utf8(csv(&[vec!["a".to_owned(), "1.5".to_owned()]], lang("en"))).unwrap();
        assert_eq!(text, "\u{feff}a,1.5\r\n");
    }

    #[test]
    fn long_reports_continue_on_further_pages() {
        let row = |text: &str| Row { cells: vec![text.to_owned(), "1:00:00".to_owned()], bold: false, indent: true };
        let mut rows: Vec<Row> = (0..100).map(|_| row("Projekt")).collect();
        rows.push(row(&"sehr lange Beschreibung ".repeat(400))); // longer than a page
        let column = |title: &str, share, right| Column { title: title.to_owned(), share, right };
        let sheet = Sheet {
            organization: "PPC".into(),
            title: "Auswertung".into(),
            notes: vec!["Zeitraum".into()],
            tables: vec![Table {
                title: None,
                columns: vec![column("Projekt", 0.8, false), column("Dauer", 0.2, true)],
                rows,
                total: vec!["Summe".into(), "101:00:00".into()],
            }],
            signatures: vec!["Unterschrift".into()],
            footer: "PPC-Time".into(),
            landscape: false,
            compact: false,
        };
        let file = pdf(&sheet, lang("de"));
        let at = file.windows(7).position(|w| w == b"/Count ").unwrap() + 7;
        let count: u32 = String::from_utf8_lossy(&file[at..at + 2]).trim().parse().unwrap();
        assert!((5..15).contains(&count), "{count}");
    }
}
