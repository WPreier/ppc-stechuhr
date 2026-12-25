// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Warnings according to the Austrian Working Hours Act (AZG) and Rest Act (ARG), F-TM-14.
//! Pure arithmetic without a database. Checked against the versions in force on 25 December 2026:
//! AZG <https://www.ris.bka.gv.at/GeltendeFassung.wxe?Abfrage=Bundesnormen&Gesetzesnummer=10008238>,
//! ARG <https://www.ris.bka.gv.at/GeltendeFassung.wxe?Abfrage=Bundesnormen&Gesetzesnummer=10008541>.
//!
//! Lengths are compared in whole minutes, rounded in favour of the person who recorded them,
//! because input has minute precision.

use std::collections::{BTreeMap, BTreeSet};

use crate::worktime::{Day, weekday};

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;
/// A break in a split shift can be this long (§ 12 (2a) AZG); overnight it is a rest period that is too short.
pub(crate) const LONG_BREAK: i64 = 3 * HOUR;
/// The rest on a public holiday may begin this long after midnight (§ 7 (1) ARG).
const HOLIDAY_START: i64 = 6 * HOUR;

/// Recorded work within one day of the person, in seconds since the epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Work {
    pub day: Day,
    /// Beginning of that day.
    pub midnight: i64,
    pub from: i64,
    /// `None`: still going on. Its length does not count, but it ends a rest period.
    pub to: Option<i64>,
}

impl Work {
    fn end(&self) -> i64 {
        self.to.unwrap_or(self.from)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub daily_hours: i16,
    pub weekly_hours: i16,
    /// Average of the reference period (§ 9 (4) AZG) and its length.
    pub average_hours: i16,
    pub average_weeks: i16,
    /// Working time from which a break is due (§ 11 (1) AZG).
    pub break_after_hours: i16,
    /// Shorter interruptions are not part of the break (§ 11 (1) AZG).
    pub break_part_minutes: i16,
    /// `None`: breaks are not checked.
    pub break_minutes: Option<i16>,
    pub daily_rest_hours: i16,
    pub weekly_rest_hours: i16,
    /// Warn about work on rest days and public holidays.
    pub days_off: bool,
    /// Weekly rest days, Monday to Sunday.
    pub rest_days: [bool; 7],
}

/// Time off that counts as worked in the average (`credit`), up to the agreed hours of the day, in seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Credit {
    pub credit: i64,
    pub agreed: i64,
}

/// What is known about a person.
#[derive(Debug, Clone, Default)]
pub struct Record {
    /// In ascending order, without overlaps.
    pub work: Vec<Work>,
    pub absent: BTreeMap<Day, Credit>,
    /// The present moment in seconds since the epoch and the day it belongs to.
    pub now: i64,
    pub today: Day,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rule {
    DailyMax,
    Break,
    DailyRest,
    Sunday,
    /// A weekly rest day other than Sunday.
    RestDay,
    Holiday,
    WeeklyMax,
    WeeklyRest,
    WeeklyAverage,
}

impl Rule {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DailyMax => "daily_max",
            Self::Break => "break",
            Self::DailyRest => "daily_rest",
            Self::Sunday => "sunday",
            Self::RestDay => "rest_day",
            Self::Holiday => "holiday",
            Self::WeeklyMax => "weekly_max",
            Self::WeeklyRest => "weekly_rest",
            Self::WeeklyAverage => "weekly_average",
        }
    }
}

/// In ascending order of the day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Warning {
    pub day: Day,
    pub rule: Rule,
    /// What was recorded, in minutes; `None` for the weekly rest period.
    pub minutes: Option<i64>,
    /// What is allowed or demanded, in minutes; `None` for work on days off.
    pub limit: Option<i64>,
}

/// Work without a daily rest period in between.
struct Shift {
    day: Day,
    end: i64,
    worked: i64,
    pause: i64,
}

fn minutes_up(seconds: i64) -> i64 {
    (seconds + 59).div_euclid(60)
}

fn hours(h: i16) -> i64 {
    i64::from(h) * 60
}

pub(crate) fn monday(day: Day) -> Day {
    day - Day::try_from(weekday(day)).unwrap_or(0)
}

/// All warnings for the recorded work. `holidays` are the statutory public holidays.
#[must_use]
pub fn check(r: &Record, limits: &Limits, holidays: &BTreeSet<Day>) -> Vec<Warning> {
    let mut out = Vec::new();
    shifts(r, limits, &mut out);
    if limits.days_off {
        days_off(r, limits, holidays, &mut out);
    }
    weeks(r, limits, &mut out);
    out.sort_unstable();
    out
}

/// Daily working time, breaks and daily rest periods. A working day lasts until the next rest period,
/// also past midnight, and belongs to the day on which it begins.
fn shifts(r: &Record, limits: &Limits, out: &mut Vec<Warning>) {
    let rest = hours(limits.daily_rest_hours);
    let mut finish = |s: &Shift, over: bool| {
        let (worked, pause) = (s.worked / 60, minutes_up(s.pause));
        let mut warn = |rule, minutes, limit| {
            out.push(Warning { day: s.day, rule, minutes: Some(minutes), limit: Some(limit) });
        };
        if worked > hours(limits.daily_hours) {
            warn(Rule::DailyMax, worked, hours(limits.daily_hours));
        }
        if let Some(due) = limits.break_minutes.map(i64::from)
            && over
            && worked > hours(limits.break_after_hours)
            && pause < due
        {
            warn(Rule::Break, pause, due);
        }
    };
    let mut short = Vec::new();
    let mut current: Option<Shift> = None;
    for w in &r.work {
        let gap = current.as_ref().map(|s| w.from - s.end);
        if let (Some(s), Some(gap)) = (&current, gap) {
            let enough = minutes_up(gap) >= rest;
            if enough || (gap >= LONG_BREAK && w.day != s.day) {
                finish(s, true);
                if !enough {
                    short.push(Warning {
                        day: w.day,
                        rule: Rule::DailyRest,
                        minutes: Some(minutes_up(gap)),
                        limit: Some(rest),
                    });
                }
                current = None;
            }
        }
        let s = current.get_or_insert(Shift { day: w.day, end: w.from, worked: 0, pause: 0 });
        let gap = w.from - s.end;
        if gap >= i64::from(limits.break_part_minutes) * 60 {
            s.pause += gap;
        }
        s.worked += w.end() - w.from;
        s.end = w.end();
    }
    if let Some(s) = &current {
        // A break can still follow until the rest period is over.
        let open = r.work.last().is_some_and(|w| w.to.is_none());
        finish(s, !open && minutes_up(r.now - s.end) >= rest);
    }
    out.append(&mut short);
}

fn days_off(r: &Record, limits: &Limits, holidays: &BTreeSet<Day>, out: &mut Vec<Warning>) {
    let mut worked: BTreeMap<(Day, Rule), i64> = BTreeMap::new();
    for w in &r.work {
        // A public holiday on a Sunday follows the rules for Sundays (§ 7 (7) ARG).
        let day = weekday(w.day);
        let (rule, from) = if limits.rest_days[day] && day == 6 {
            (Rule::Sunday, w.from)
        } else if holidays.contains(&w.day) {
            (Rule::Holiday, w.from.max(w.midnight + HOLIDAY_START))
        } else if limits.rest_days[day] {
            (Rule::RestDay, w.from)
        } else {
            continue;
        };
        *worked.entry((w.day, rule)).or_default() += (w.end() - from).max(0);
    }
    for ((day, rule), seconds) in worked {
        if seconds >= 60 {
            out.push(Warning { day, rule, minutes: Some(seconds / 60), limit: None });
        }
    }
}

/// Weekly working time, its average and the weekly rest period. Weeks run from Monday to Sunday (§ 2 AZG).
fn weeks(r: &Record, limits: &Limits, out: &mut Vec<Warning>) {
    let (Some(first), Some(last)) = (r.work.first(), r.work.last()) else { return };
    let limit = hours(limits.weekly_hours);
    let rest = hours(limits.weekly_rest_hours);
    // Free time between the work, unlimited before and after it.
    let mut free = vec![(i64::MIN / 2, first.from)];
    free.extend(r.work.windows(2).map(|w| (w[0].end(), w[1].from)));
    if last.to.is_some() {
        free.push((last.end(), i64::MAX / 2));
    }
    free.retain(|(from, to)| minutes_up(to - from) >= rest);

    let mut counted: BTreeMap<Day, i64> = BTreeMap::new();
    let mut week: Vec<&Work> = Vec::new();
    for (i, w) in r.work.iter().enumerate() {
        week.push(w);
        if r.work.get(i + 1).is_some_and(|next| monday(next.day) == monday(w.day)) {
            continue;
        }
        let start = monday(w.day);
        let mut total = 0;
        let mut exceeded = None;
        for w in std::mem::take(&mut week) {
            total += w.end() - w.from;
            *counted.entry(w.day).or_default() += w.end() - w.from;
            if exceeded.is_none() && total / 60 > limit {
                exceeded = Some(w.day);
            }
        }
        if let Some(day) = exceeded {
            out.push(Warning { day, rule: Rule::WeeklyMax, minutes: Some(total / 60), limit: Some(limit) });
        }
        // The rest period belongs to the week in which at least half of what is demanded lies, so that
        // a weekend may begin on Saturday evening or end on Monday morning.
        let from = w.midnight - i64::from(w.day - start) * DAY;
        let rested = free.iter().any(|f| f.1.min(from + 7 * DAY) - f.0.max(from) >= rest * 60 / 2);
        if start + 7 <= r.today && !rested {
            out.push(Warning { day: start + 6, rule: Rule::WeeklyRest, minutes: None, limit: Some(rest) });
        }
    }
    for (day, a) in &r.absent {
        let worked = counted.entry(*day).or_default();
        *worked = (*worked).max((*worked + a.credit).min(a.agreed));
    }
    // Every period of consecutive weeks counts (ECJ C-254/18), as soon as its last week is over.
    let span = Day::from(limits.average_weeks);
    let most = hours(limits.average_hours);
    let mut end = monday(first.day) + 7;
    while end <= r.today {
        let sum: i64 = counted.range(end - 7 * span..end).map(|(_, s)| s).sum();
        let average = sum / 60 / i64::from(span);
        if average > most {
            out.push(Warning { day: end - 1, rule: Rule::WeeklyAverage, minutes: Some(average), limit: Some(most) });
        }
        end += 7;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: Limits = Limits {
        daily_hours: 12,
        weekly_hours: 60,
        average_hours: 48,
        average_weeks: 17,
        break_after_hours: 6,
        break_part_minutes: 10,
        break_minutes: Some(30),
        daily_rest_hours: 11,
        weekly_rest_hours: 36,
        days_off: true,
        rest_days: [false, false, false, false, false, false, true],
    };

    /// Monday 21 December 2026.
    const MONDAY: Day = 9_851;

    /// Work given as day from `MONDAY`, start and end in hours; ends beyond 24 are split at midnight.
    fn work(list: &[(Day, f64, f64)]) -> Vec<Work> {
        let mut out = Vec::new();
        for (day, from, to) in list {
            #[allow(clippy::cast_possible_truncation)]
            let (mut from, to) = ((from * 3600.0).round() as i64, (to * 3600.0).round() as i64);
            let mut day = MONDAY + day;
            let mut midnight = i64::from(day) * DAY;
            let to = midnight + to;
            from += midnight;
            while from < to {
                let end = to.min(midnight + DAY);
                out.push(Work { day, midnight, from, to: Some(end) });
                (day, midnight, from) = (day + 1, midnight + DAY, end);
            }
        }
        out
    }

    fn record(list: &[(Day, f64, f64)]) -> Record {
        let today = MONDAY + 1000;
        Record { work: work(list), today, now: i64::from(today) * DAY, ..Record::default() }
    }

    type Line = (Day, &'static str, Option<i64>);

    fn lines(r: &Record, limits: &Limits) -> Vec<Line> {
        let holidays = BTreeSet::from([MONDAY + 4, MONDAY + 13]);
        check(r, limits, &holidays).iter().map(|w| (w.day - MONDAY, w.rule.as_str(), w.minutes)).collect()
    }

    fn found(list: &[(Day, f64, f64)]) -> Vec<Line> {
        lines(&record(list), &LIMITS)
    }

    #[test]
    fn daily_working_time() {
        assert_eq!(found(&[(0, 7.0, 13.0), (0, 13.5, 19.5)]), [], "exactly 12 hours");
        assert_eq!(found(&[(0, 7.0, 13.0), (0, 13.5, 19.51)]), [], "seconds do not count");
        assert_eq!(found(&[(0, 7.0, 13.0), (0, 13.5, 19.75)]), [(0, "daily_max", Some(735))]);
        assert_eq!(found(&[(0, 20.0, 26.0), (0, 26.5, 33.0)]), [(0, "daily_max", Some(750))], "past midnight");
        assert_eq!(found(&[(0, 6.0, 12.5), (0, 16.0, 22.0)]), [(0, "daily_max", Some(750))], "split shift");
        assert_eq!(found(&[(0, 0.0, 6.0), (0, 17.0, 23.5)]), [(0, "break", Some(0))], "a rest period in between");
    }

    #[test]
    fn breaks() {
        assert_eq!(found(&[(0, 8.0, 14.0)]), [], "six hours need none");
        assert_eq!(found(&[(0, 8.0, 14.1)]), [(0, "break", Some(0))]);
        assert_eq!(found(&[(0, 8.0, 12.0), (0, 12.25, 14.0), (0, 14.25, 17.0)]), [], "two quarters of an hour");
        let nine = 9.0 / 60.0;
        let coffee = [(0, 8.0, 10.0), (0, 10.0 + nine, 12.0), (0, 12.25, 15.0), (0, 15.0 + nine, 17.0)];
        assert_eq!(found(&coffee), [(0, "break", Some(15))], "parts below ten minutes do not count");
        let other = Limits { break_part_minutes: 9, ..LIMITS };
        assert_eq!(lines(&record(&coffee), &other), []);
        let other = Limits { break_after_hours: 9, ..LIMITS };
        assert_eq!(lines(&record(&coffee), &other), []);
        let off = Limits { break_minutes: None, ..LIMITS };
        assert_eq!(lines(&record(&[(0, 8.0, 17.0)]), &off), []);

        // As long as the day may go on, a break can still follow.
        let mut r = record(&[(0, 8.0, 15.0)]);
        (r.today, r.now) = (MONDAY, i64::from(MONDAY) * DAY + 16 * HOUR);
        assert_eq!(lines(&r, &LIMITS), []);
        r.now += 10 * HOUR;
        r.today += 1;
        assert_eq!(lines(&r, &LIMITS), [(0, "break", Some(0))]);
        // Running work after half an hour: the break was taken.
        let start = i64::from(MONDAY) * DAY;
        r.work.push(Work { day: MONDAY, midnight: start, from: start + 15 * HOUR + 1800, to: None });
        assert_eq!(lines(&r, &LIMITS), []);
    }

    #[test]
    fn daily_rest() {
        assert_eq!(found(&[(0, 14.0, 20.0), (1, 7.0, 13.0)]), []);
        assert_eq!(found(&[(0, 14.0, 20.0), (1, 6.5, 12.5)]), [(1, "daily_rest", Some(630))]);
        assert_eq!(found(&[(0, 14.0, 20.0), (1, 6.992, 12.0)]), [], "half a minute");
        assert_eq!(found(&[(0, 8.0, 12.0), (0, 18.0, 22.0)]), [], "a long break on the same day");
        // Called out at night: the night is a day of its own.
        assert_eq!(found(&[(0, 12.0, 17.0), (1, 0.5, 1.5), (1, 8.0, 13.0)]), [(1, "daily_rest", Some(450))]);
        let agreed = Limits { daily_rest_hours: 10, ..LIMITS };
        assert_eq!(lines(&record(&[(0, 14.0, 20.0), (1, 6.5, 12.5)]), &agreed), []);
        // Running work already shows that the rest was too short.
        let mut r = record(&[(0, 14.0, 20.0)]);
        let midnight = i64::from(MONDAY + 1) * DAY;
        r.work.push(Work { day: MONDAY + 1, midnight, from: midnight + 5 * HOUR, to: None });
        r.today = MONDAY + 1;
        assert_eq!(lines(&r, &LIMITS), [(1, "daily_rest", Some(540))]);
    }

    #[test]
    fn sundays_and_holidays() {
        assert_eq!(found(&[(6, 10.0, 12.0)]), [(6, "sunday", Some(120))]);
        assert_eq!(found(&[(4, 10.0, 12.0), (4, 14.0, 15.0)]), [(4, "holiday", Some(180))]);
        assert_eq!(found(&[(13, 10.0, 12.0)]), [(13, "sunday", Some(120))], "a holiday on a Sunday");
        assert_eq!(found(&[(3, 23.0, 29.0)]), [], "the night shift may end by six");
        assert_eq!(found(&[(3, 23.5, 31.0)]), [(3, "break", Some(0)), (4, "holiday", Some(60))]);
        let off = Limits { days_off: false, ..LIMITS };
        assert_eq!(lines(&record(&[(4, 10.0, 12.0), (6, 10.0, 12.0)]), &off), []);
        // Closed on Mondays and Fridays instead of Sundays
        let other = Limits { rest_days: [true, false, false, false, true, false, false], ..LIMITS };
        let r = record(&[(4, 10.0, 12.0), (6, 10.0, 12.0), (7, 4.0, 6.0), (13, 10.0, 12.0)]);
        let expected = [(4, "holiday", Some(120)), (7, "rest_day", Some(120)), (13, "holiday", Some(120))];
        assert_eq!(lines(&r, &other), expected);
    }

    fn days(week: Day, range: std::ops::Range<Day>, hours: f64) -> Vec<(Day, f64, f64)> {
        range.flat_map(|d| [(week * 7 + d, 7.0, 12.0), (week * 7 + d, 13.0, 8.0 + hours)]).collect()
    }

    #[test]
    fn weekly_working_time() {
        // From Monday, 4 January 2027, to avoid the holidays.
        assert_eq!(found(&days(2, 0..5, 12.0)), []);
        let mut list = days(2, 0..5, 12.0);
        list.push((19, 7.0, 7.5));
        assert_eq!(found(&list), [(19, "weekly_max", Some(3630))], "on the day the limit is passed");
        // Sunday night counts up to midnight.
        let mut list = days(2, 0..5, 11.5);
        list.push((20, 22.0, 28.0));
        assert_eq!(found(&list), [(20, "sunday", Some(120))]);
    }

    #[test]
    fn weekly_rest() {
        let six = |to: f64| {
            let mut list = days(2, 0..5, 5.5);
            list.push((19, 13.0, to));
            list.push((21, 6.0, 7.0));
            list
        };
        assert_eq!(found(&six(18.0)), [], "Saturday evening to Monday morning");
        assert_eq!(found(&six(18.5)), [(20, "weekly_rest", None)]);
        // On Sunday at work, but free on Wednesday.
        let list =
            [(14, 8.0, 14.0), (15, 8.0, 14.0), (17, 8.0, 14.0), (18, 8.0, 14.0), (19, 8.0, 14.0), (20, 8.0, 14.0)];
        assert_eq!(found(&list), [(20, "sunday", Some(360))]);
        // Free from Sunday evening on: that is the rest of the next week.
        let mut list = days(2, 0..6, 5.5);
        list.push((20, 18.0, 20.0));
        assert_eq!(found(&list), [(20, "sunday", Some(120)), (20, "weekly_rest", None)]);
        let mut r = record(&list);
        r.today = MONDAY + 20;
        assert_eq!(lines(&r, &LIMITS), [(20, "sunday", Some(120))], "the week is not over yet");
    }

    #[test]
    fn average_of_the_reference_period() {
        let weeks = |n: Day, hours: f64| (2..2 + n).flat_map(|w| days(w, 0..5, hours)).collect::<Vec<_>>();
        assert_eq!(found(&weeks(17, 9.6)), [], "48 hours");
        assert_eq!(found(&weeks(16, 10.0)), [], "too short to exceed the average for certain");
        assert_eq!(found(&weeks(17, 10.0)), [(18 * 7 + 6, "weekly_average", Some(3000))]);
        assert_eq!(found(&weeks(18, 10.0)).len(), 2, "every period of 17 weeks counts");
        let higher = Limits { average_hours: 50, ..LIMITS };
        assert_eq!(lines(&record(&weeks(17, 10.0)), &higher), []);
        let longer = Limits { average_weeks: 26, ..LIMITS };
        assert_eq!(lines(&record(&weeks(17, 10.0)), &longer), []);

        // A week of leave counts with the agreed hours, time in lieu does not count.
        let mut list = weeks(8, 10.5);
        list.extend((11..19).flat_map(|w| days(w, 0..5, 10.5)));
        let mut r = record(&list);
        assert_eq!(lines(&r, &LIMITS), [(18 * 7 + 6, "weekly_average", Some(2964))]);
        r = record(&list[..list.len() - 6]);
        assert_eq!(lines(&r, &LIMITS), []);
        let eight = Credit { credit: 8 * HOUR, agreed: 8 * HOUR };
        r.absent = (0..5).map(|d| (MONDAY + 10 * 7 + d, eight)).collect();
        assert_eq!(lines(&r, &LIMITS).last(), Some(&(18 * 7 + 6, "weekly_average", Some(2994))));
        // Work on such a day is not counted twice.
        r.absent = [(MONDAY + 11 * 7, eight)].into();
        assert_eq!(lines(&r, &LIMITS), []);
    }

    #[test]
    fn nothing_recorded() {
        assert_eq!(found(&[]), []);
    }
}
