// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Working-time record of a person (F-BE-06): what § 26 AZG and § 25 ARG want written down, day by day.
//! Pure arithmetic without a database. The sources are in docs/COMPLIANCE.md.

use std::collections::BTreeSet;

use crate::labour::{LONG_BREAK, Work, monday};
use crate::worktime::{Day, weekday};

const MINUTE: i64 = 60;
const HOUR: i64 = 3600;

/// The weekly rest: whole days, and the hour from which it begins on the day before the first of them;
/// from 24 on not before midnight. By law from Saturday at 13:00 at the latest until Sunday (§ 3 (2) ARG).
#[derive(Debug, Clone, Copy)]
pub struct Rest {
    /// Monday to Sunday.
    pub days: [bool; 7],
    pub start_hour: i16,
}

impl Rest {
    /// From how many seconds after midnight on a day belongs to the rest.
    fn begins(&self, day: Day) -> Option<i64> {
        if self.days[weekday(day)] {
            return Some(0);
        }
        (self.days[weekday(day + 1)] && self.start_hour < 24).then_some(i64::from(self.start_hour) * HOUR)
    }
}

/// In seconds since the epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub from: i64,
    pub to: i64,
}

impl Span {
    #[must_use]
    pub fn seconds(self) -> i64 {
        self.to - self.from
    }
}

/// A calendar day; work past midnight is divided between both days.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayRecord {
    pub day: Day,
    pub work: Vec<Span>,
    pub breaks: Vec<Span>,
    /// Working time without breaks.
    pub seconds: i64,
    /// On the last day shown of every week: working time from Monday to Sunday, also outside the period.
    pub week: Option<i64>,
    /// The part of the work that lies in the weekend rest or on a public holiday.
    pub rest_work: Vec<Span>,
    pub rest_seconds: i64,
}

/// The days from `from` to `to`, both included. `work` is in ascending order and covers whole weeks;
/// what is still going on is left out. From `overnight` seconds on, an interruption is a rest period and no break.
#[must_use]
pub fn days(
    work: &[Work],
    from: Day,
    to: Day,
    holidays: &BTreeSet<Day>,
    rest: &Rest,
    overnight: i64,
) -> Vec<DayRecord> {
    let mut out: Vec<DayRecord> = (from..=to)
        .map(|day| {
            let last = day == to || weekday(day) == 6;
            let week = monday(day)..monday(day) + 7;
            let total = || work.iter().filter(|w| week.contains(&w.day)).map(length).sum();
            DayRecord {
                day,
                work: Vec::new(),
                breaks: Vec::new(),
                seconds: 0,
                week: last.then(total),
                rest_work: Vec::new(),
                rest_seconds: 0,
            }
        })
        .collect();
    let at = |day: Day| usize::try_from(day - from).ok();
    let mut before: Option<(Day, i64)> = None;
    for w in work {
        let Some(end) = w.to else { continue };
        // Breaks first, so that one past midnight reaches the day before as well.
        if let Some((day, since)) = before {
            let gap = w.from - since;
            let limit = if day == w.day { overnight } else { overnight.min(LONG_BREAK) };
            if (MINUTE..limit).contains(&gap) {
                let today = Span { from: since.max(w.midnight), to: w.from };
                let earlier = Span { from: since, to: w.midnight };
                for (day, span) in [(day, earlier), (w.day, today)] {
                    if span.seconds() > 0
                        && let Some(d) = at(day).and_then(|i| out.get_mut(i))
                    {
                        d.breaks.push(span);
                    }
                }
            }
        }
        before = Some((w.day, end));
        let Some(d) = at(w.day).and_then(|i| out.get_mut(i)) else { continue };
        d.seconds += end - w.from;
        push(&mut d.work, Span { from: w.from, to: end });
        let begins = if holidays.contains(&w.day) { Some(0) } else { rest.begins(w.day) };
        let Some(free) = begins.map(|b| w.midnight + b) else { continue };
        if end > free {
            let span = Span { from: w.from.max(free), to: end };
            d.rest_seconds += span.seconds();
            push(&mut d.rest_work, span);
        }
    }
    out
}

fn length(w: &Work) -> i64 {
    w.to.map_or(0, |to| to - w.from)
}

/// Entries that follow each other within a minute are shown as one piece.
fn push(list: &mut Vec<Span>, span: Span) {
    match list.last_mut() {
        Some(last) if span.from - last.to < MINUTE => last.to = span.to,
        _ => list.push(span),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Monday 21 December 2026.
    const MONDAY: Day = 9_851;
    const DAY: i64 = 24 * HOUR;
    const AUSTRIA: Rest = Rest { days: [false, false, false, false, false, false, true], start_hour: 13 };

    /// Work given as day from `MONDAY`, start and end in minutes of that day.
    fn work(list: &[(Day, i64, i64)]) -> Vec<Work> {
        let piece = |(day, from, to): &(Day, i64, i64)| {
            let midnight = i64::from(MONDAY + day) * DAY;
            Work { day: MONDAY + day, midnight, from: midnight + from * 60, to: Some(midnight + to * 60) }
        };
        list.iter().map(piece).collect()
    }

    fn check(list: &[Work], from: Day, to: Day) -> Vec<DayRecord> {
        days(list, MONDAY + from, MONDAY + to, &BTreeSet::from([MONDAY + 4]), &AUSTRIA, 11 * HOUR)
    }

    /// In minutes of the day.
    fn minutes(d: &DayRecord, list: &[Span]) -> Vec<(i64, i64)> {
        let midnight = i64::from(d.day) * DAY;
        list.iter().map(|s| ((s.from - midnight) / 60, (s.to - midnight) / 60)).collect()
    }

    #[test]
    fn work_and_breaks_of_a_day() {
        let list = work(&[(0, 480, 600), (0, 600, 720), (0, 750, 1020), (1, 0, 360), (1, 1020, 1380)]);
        let d = check(&list, 0, 2);
        assert_eq!(d.len(), 3);
        assert_eq!(minutes(&d[0], &d[0].work), [(480, 720), (750, 1020)], "entries in a row are one piece");
        assert_eq!((minutes(&d[0], &d[0].breaks), d[0].seconds), (vec![(720, 750)], 510 * 60));
        assert_eq!(minutes(&d[1], &d[1].breaks), [], "eleven hours are a rest period");
        assert_eq!((d[2].seconds, d[2].work.len()), (0, 0));
    }

    #[test]
    fn seconds_between_two_entries_are_no_break_but_do_not_count() {
        let mut list = work(&[(0, 480, 600), (0, 600, 720)]);
        list[1].from += 59;
        let d = check(&list, 0, 0);
        assert_eq!((minutes(&d[0], &d[0].work), d[0].breaks.len()), (vec![(480, 720)], 0));
        assert_eq!(d[0].seconds, 240 * 60 - 59);
    }

    #[test]
    fn a_break_past_midnight_belongs_to_both_days() {
        let d = check(&work(&[(0, 1200, 1425), (1, 15, 360)]), 0, 1);
        assert_eq!(minutes(&d[0], &d[0].breaks), [(1425, 1440)]);
        assert_eq!(minutes(&d[1], &d[1].breaks), [(0, 15)]);
        // The day before is outside the period.
        let d = check(&work(&[(0, 1200, 1425), (1, 15, 360)]), 1, 1);
        assert_eq!(minutes(&d[0], &d[0].breaks), [(0, 15)]);
        // Going home for the night is no break, even if the rest was too short.
        let d = check(&work(&[(0, 1200, 1380), (1, 360, 600)]), 0, 1);
        assert!(d.iter().all(|d| d.breaks.is_empty()));
    }

    #[test]
    fn weeks_count_in_full() {
        let list = work(&[(-1, 480, 540), (0, 480, 600), (3, 480, 600), (6, 480, 540), (7, 480, 500), (9, 480, 500)]);
        let weeks = |from, to| check(&list, from, to).iter().filter_map(|d| d.week).collect::<Vec<_>>();
        assert_eq!(weeks(3, 7), [300 * 60, 40 * 60], "also days before and after the period");
        assert_eq!(weeks(6, 6), [300 * 60]);
    }

    #[test]
    fn work_during_the_weekend_rest_and_on_holidays() {
        let d = check(&work(&[(3, 480, 600), (4, 480, 600), (5, 720, 840), (6, 0, 60)]), 0, 6);
        let found: Vec<_> = d.iter().map(|d| minutes(d, &d.rest_work)).collect();
        assert_eq!(found, [vec![], vec![], vec![], vec![], vec![(480, 600)], vec![(780, 840)], vec![(0, 60)]]);
        assert_eq!(d[5].rest_seconds, 3600);

        // Closed on Sundays and Mondays, the rest begins at midnight
        let rest = Rest { days: [true, false, false, false, false, false, true], start_hour: 24 };
        let list = work(&[(0, 480, 600), (5, 720, 840), (6, 0, 60)]);
        let d = days(&list, MONDAY, MONDAY + 6, &BTreeSet::new(), &rest, 11 * HOUR);
        assert_eq!(d.iter().map(|d| d.rest_seconds).collect::<Vec<_>>(), [7200, 0, 0, 0, 0, 0, 3600]);
    }

    #[test]
    fn running_work_is_left_out() {
        let mut list = work(&[(0, 480, 600), (0, 660, 720)]);
        list[1].to = None;
        let d = check(&list, 0, 0);
        assert_eq!((d[0].seconds, d[0].breaks.len(), d[0].week), (7200, 0, Some(7200)));
    }
}
