// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Target hours and time account (F-TM-07). Pure arithmetic without a database.
//!
//! Everything is calculated day by day, so that later rules (absences, public holidays,
//! warnings) can change or inspect single days. Days are numbers counted from 1 January 2000.

use std::collections::BTreeMap;

/// Number of a day; 0 is 1 January 2000, a Saturday.
pub type Day = i32;

/// Agreed hours from a day on, until the next schedule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schedule {
    pub from: Day,
    /// Monday to Sunday.
    pub minutes: [i16; 7],
}

/// Everything that makes up the time account of a person.
#[derive(Debug, Clone, Default)]
pub struct Account {
    /// In ascending order of `from`. The account begins with the first one.
    pub schedules: Vec<Schedule>,
    /// Seconds worked per day.
    pub actual: BTreeMap<Day, i64>,
    /// Seconds booked by hand per day, positive or negative.
    pub booked: BTreeMap<Day, i64>,
    /// The current day: it is still under way and does not count yet.
    pub today: Day,
}

/// One day of the account, in seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DayLine {
    pub day: Day,
    /// `None` before the account begins.
    pub target: Option<i64>,
    pub actual: i64,
    /// Whether target and actual hours are part of the balance.
    pub counted: bool,
}

/// Sums of a period, in seconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Totals {
    pub target: i64,
    pub actual: i64,
    pub booked: i64,
}

impl Totals {
    #[must_use]
    pub fn balance(self) -> i64 {
        self.actual - self.target + self.booked
    }
}

impl Account {
    /// The schedule in force on a day.
    #[must_use]
    pub fn schedule(&self, day: Day) -> Option<&Schedule> {
        self.schedules.iter().rev().find(|s| s.from <= day)
    }

    #[must_use]
    pub fn line(&self, day: Day) -> DayLine {
        let target = self.schedule(day).map(|s| i64::from(s.minutes[weekday(day)]) * 60);
        let actual = self.actual.get(&day).copied().unwrap_or(0);
        DayLine { day, target, actual, counted: target.is_some() && day < self.today }
    }

    /// Sums from `from` to `to`, both included. Only days that count, but all bookings.
    #[must_use]
    pub fn totals(&self, from: Day, to: Day) -> Totals {
        let mut sum = Totals::default();
        if from <= to {
            sum.booked = self.booked.range(from..=to).map(|(_, s)| s).sum();
        }
        let Some(start) = self.schedules.first() else { return sum };
        for day in from.max(start.from)..=to.min(self.today - 1) {
            let line = self.line(day);
            sum.target += line.target.unwrap_or(0);
            sum.actual += line.actual;
        }
        sum
    }

    /// Balance at the end of a day; `None` without a time account.
    #[must_use]
    pub fn balance(&self, day: Day) -> Option<i64> {
        self.schedules.first().map(|_| self.totals(0, day).balance())
    }
}

/// Monday is 0.
#[must_use]
pub fn weekday(day: Day) -> usize {
    usize::try_from((day + 5).rem_euclid(7)).unwrap_or(0)
}

/// `YYYY-MM-DD` of a day from the year 2000 on.
#[must_use]
pub fn iso(day: Day) -> String {
    // Years run from March to February here, so that the leap day comes last (1 March 2000 is day 60).
    let days = day - 60;
    let era = days.div_euclid(146_097);
    let in_era = days.rem_euclid(146_097);
    let year = (in_era - in_era / 1_460 + in_era / 36_524 - in_era / 146_096) / 365;
    let in_year = in_era - (365 * year + year / 4 - year / 100);
    let month = (5 * in_year + 2) / 153;
    let dom = in_year - (153 * month + 2) / 5 + 1;
    let (month, next) = if month < 10 { (month + 3, 0) } else { (month - 9, 1) };
    format!("{:04}-{month:02}-{dom:02}", 2000 + era * 400 + year + next)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: i64 = 3600;

    #[test]
    fn days_and_weekdays() {
        for (day, text, wd) in [
            (0, "2000-01-01", 5),
            (59, "2000-02-29", 1),
            (60, "2000-03-01", 2),
            (366, "2001-01-01", 0),
            (9_855, "2026-12-25", 4),
            (10_285, "2028-02-28", 0),
            (10_286, "2028-02-29", 1),
            (36_524, "2099-12-31", 3),
        ] {
            assert_eq!((iso(day).as_str(), weekday(day)), (text, wd), "{day}");
        }
    }

    /// Monday 21 December 2026.
    const MONDAY: Day = 9_851;

    fn account() -> Account {
        Account {
            schedules: vec![
                Schedule { from: MONDAY + 1, minutes: [480, 480, 480, 480, 390, 0, 0] },
                Schedule { from: MONDAY + 7, minutes: [240, 240, 240, 240, 240, 0, 0] },
            ],
            actual: [(MONDAY, 5 * HOUR), (MONDAY + 1, 9 * HOUR), (MONDAY + 5, 2 * HOUR), (MONDAY + 7, 3 * HOUR)].into(),
            booked: [(MONDAY - 30, 10 * HOUR), (MONDAY + 7, -HOUR)].into(),
            today: MONDAY + 8,
        }
    }

    #[test]
    fn target_and_actual() {
        let a = account();
        let line = |d| a.line(MONDAY + d);
        assert_eq!((line(0).target, line(0).actual, line(0).counted), (None, 5 * HOUR, false), "before the start");
        assert_eq!((line(1).target, line(1).counted), (Some(8 * HOUR), true));
        assert_eq!(line(4).target, Some(6 * HOUR + HOUR / 2));
        assert_eq!((line(5).target, line(5).actual), (Some(0), 2 * HOUR), "work on a free day");
        assert_eq!(line(7).target, Some(4 * HOUR), "the next schedule");
        assert!(!line(8).counted, "today is still under way");
        let week = a.totals(MONDAY, MONDAY + 6);
        assert_eq!(week, Totals { target: 30 * HOUR + HOUR / 2, actual: 11 * HOUR, booked: 0 });
    }

    #[test]
    fn balance_carries_over() {
        let a = account();
        // The opening balance may be dated before the start.
        assert_eq!(a.balance(MONDAY), Some(10 * HOUR));
        assert_eq!(a.balance(MONDAY + 1), Some(11 * HOUR));
        let end = a.balance(MONDAY + 7).unwrap();
        assert_eq!(end, 10 * HOUR - (19 * HOUR + HOUR / 2) - HOUR - HOUR);
        assert_eq!(a.balance(MONDAY + 300), Some(end), "future days do not count");
        for split in -40..20 {
            let (before, after) = (a.totals(0, MONDAY + split), a.totals(MONDAY + split + 1, MONDAY + 30));
            assert_eq!(before.balance() + after.balance(), end);
        }
        let none = Account { schedules: Vec::new(), ..account() };
        assert_eq!(none.balance(MONDAY + 7), None);
    }
}
