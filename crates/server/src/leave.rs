// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Public holidays, absences and leave (F-TM-05, F-TM-06). Pure arithmetic without a database.
//!
//! Days off are counted in halves: 2 is a whole day. The statutory holidays are those of
//! § 7 (2) ARG, see <https://www.usp.gv.at/mitarbeiter/arbeitszeit/woechentliche-ruhezeit-und-feiertagsruhe.html>.

use std::collections::BTreeMap;

use crate::worktime::{Day, Schedule, civil, day_of, schedule_on, weekday};

/// A whole day in halves.
pub const WHOLE: i32 = 2;

/// Sickness during leave only gives the leave back if it lasts longer than this many calendar days (§ 5 UrlG).
const SICK_DAYS_WITHIN_LEAVE: Day = 3;

/// Easter Sunday in the Gregorian calendar (anonymous algorithm, "Meeus/Jones/Butcher").
#[must_use]
pub fn easter(year: i32) -> Day {
    let a = year % 19;
    let (b, c) = (year / 100, year % 100);
    let (d, e) = (b / 4, b % 4);
    let g = (b - (b + 8) / 25 + 1) / 3;
    let h = (19 * a + b - d - g + 15) % 30;
    let l = (32 + 2 * e + 2 * (c / 4) - h - c % 4) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let n = h + l - 7 * m + 114;
    day_of(year, n / 31, n % 31 + 1)
}

/// The 13 statutory public holidays of a year in Austria with stable codes. Good Friday is
/// none since 2019, the days of the patron saints of the federal states never were.
#[must_use]
pub fn austrian_holidays(year: i32) -> [(Day, &'static str); 13] {
    let easter = easter(year);
    [
        (day_of(year, 1, 1), "new_year"),
        (day_of(year, 1, 6), "epiphany"),
        (easter + 1, "easter_monday"),
        (day_of(year, 5, 1), "labour_day"),
        (easter + 39, "ascension"),
        (easter + 50, "whit_monday"),
        (easter + 60, "corpus_christi"),
        (day_of(year, 8, 15), "assumption"),
        (day_of(year, 10, 26), "national_day"),
        (day_of(year, 11, 1), "all_saints"),
        (day_of(year, 12, 8), "immaculate_conception"),
        (day_of(year, 12, 25), "christmas"),
        (day_of(year, 12, 26), "st_stephen"),
    ]
}

/// Halves off per public or company holiday.
pub type Holidays = BTreeMap<Day, i32>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Vacation,
    Sick,
    /// Overtime taken as time off: the target hours stay, so the time account goes down.
    TimeInLieu,
    /// Paid absence for other reasons, e.g. a wedding, a move or care leave.
    Special,
}

impl Kind {
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "vacation" => Self::Vacation,
            "sick" => Self::Sick,
            "time_in_lieu" => Self::TimeInLieu,
            "special" => Self::Special,
            _ => return None,
        })
    }

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Vacation => "vacation",
            Self::Sick => "sick",
            Self::TimeInLieu => "time_in_lieu",
            Self::Special => "special",
        }
    }
}

/// An absence that is requested or approved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Absence {
    pub kind: Kind,
    pub from: Day,
    /// Included.
    pub to: Day,
    /// Only for single days.
    pub half: bool,
    pub approved: bool,
}

impl Absence {
    #[must_use]
    pub fn covers(&self, day: Day) -> bool {
        (self.from..=self.to).contains(&day)
    }

    fn halves(&self) -> i32 {
        if self.half { 1 } else { WHOLE }
    }

    /// Whether both can stand side by side: sickness during leave, or two half days.
    #[must_use]
    pub fn fits(&self, existing: &Self) -> bool {
        let apart = self.to < existing.from || existing.to < self.from;
        apart || (self.half && existing.half) || (self.kind == Kind::Sick && existing.kind == Kind::Vacation)
    }
}

/// What decides which days of a person are working days and which are off.
#[derive(Debug, Clone, Default)]
pub struct Person {
    /// In ascending order of `from`. Without one, Monday to Friday are working days.
    pub schedules: Vec<Schedule>,
    pub absences: Vec<Absence>,
}

impl Person {
    fn works(&self, day: Day) -> bool {
        schedule_on(&self.schedules, day).map_or(weekday(day) < 5, |s| s.minutes[weekday(day)] > 0)
    }

    /// Approved absences on a day; a whole day of sickness hides the leave it interrupts.
    pub fn absent(&self, day: Day) -> impl Iterator<Item = &Absence> {
        let sick = self.sick(day);
        self.absences.iter().filter(move |a| a.approved && a.covers(day) && !(sick && a.kind == Kind::Vacation))
    }

    fn sick(&self, day: Day) -> bool {
        self.absences.iter().any(|a| a.approved && a.kind == Kind::Sick && !a.half && a.covers(day))
    }

    /// Halves by which the target hours of a day are reduced.
    #[must_use]
    pub fn off(&self, holidays: &Holidays, day: Day) -> i32 {
        let absent: i32 = self.absent(day).filter(|a| a.kind != Kind::TimeInLieu).map(Absence::halves).sum();
        (holidays.get(&day).copied().unwrap_or(0) + absent).min(WHOLE)
    }

    /// Length of the uninterrupted sickness around a day, in calendar days.
    fn sickness(&self, day: Day) -> Day {
        let (mut from, mut to) = (day, day);
        while self.sick(from - 1) {
            from -= 1;
        }
        while self.sick(to + 1) {
            to += 1;
        }
        to - from + 1
    }

    /// Working days of an absence between `from` and `to`, in halves. Holidays do not count,
    /// nor does leave during a longer sickness.
    #[must_use]
    pub fn length(&self, holidays: &Holidays, a: &Absence, from: Day, to: Day) -> i32 {
        (a.from.max(from)..=a.to.min(to))
            .filter(|d| self.works(*d))
            .filter(|d| a.kind != Kind::Vacation || !self.sick(*d) || self.sickness(*d) <= SICK_DAYS_WITHIN_LEAVE)
            .map(|d| a.halves().min(WHOLE - holidays.get(&d).copied().unwrap_or(0)))
            .sum()
    }

    /// Leave between `from` and `to`, in halves.
    fn vacation(&self, holidays: &Holidays, approved: bool, from: Day, to: Day) -> i32 {
        self.absences
            .iter()
            .filter(|a| a.kind == Kind::Vacation && a.approved == approved)
            .map(|a| self.length(holidays, a, from, to))
            .sum()
    }
}

/// Entitlement and bookings, in halves.
#[derive(Debug, Clone, Default)]
pub struct LeaveAccount {
    /// Leave per year from a day on, in ascending order. The account begins with the first one.
    pub entitlements: Vec<(Day, i32)>,
    pub bookings: Vec<(Day, i32)>,
}

/// A leave year, in halves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeaveYear {
    pub from: Day,
    pub to: Day,
    /// Left over from the years before.
    pub carried: i32,
    pub granted: i32,
    pub booked: i32,
    /// Approved leave up to today and after it.
    pub taken: i32,
    pub planned: i32,
    /// Not decided yet and therefore not deducted.
    pub requested: i32,
}

impl LeaveYear {
    #[must_use]
    pub fn left(&self) -> i32 {
        self.carried + self.granted + self.booked - self.taken - self.planned
    }
}

impl LeaveAccount {
    /// Start and leave of every leave year that begins up to a day.
    fn grants(&self, until: Day) -> Vec<(Day, i32)> {
        let mut out = Vec::new();
        for (i, &(first, halves)) in self.entitlements.iter().enumerate() {
            let next = self.entitlements.get(i + 1).map_or(Day::MAX, |e| e.0);
            let (year, month, day) = civil(first);
            // 29 February moves to 1 March in other years.
            let starts = (year..).map(|y| day_of(y, month, day)).take_while(|d| *d < next && *d <= until);
            out.extend(starts.map(|d| (d, halves)));
        }
        out
    }

    /// The leave year that contains `today`, or the first one if it is still to come.
    #[must_use]
    pub fn year(&self, person: &Person, holidays: &Holidays, today: Day) -> Option<LeaveYear> {
        let first = self.entitlements.first()?.0;
        let reference = today.max(first);
        let grants = self.grants(reference + 366);
        let &(from, granted) = grants.iter().rfind(|g| g.0 <= reference)?;
        let to = grants.iter().find(|g| g.0 > from).map_or(from + 365, |g| g.0 - 1);
        let before = |list: &[(Day, i32)]| list.iter().filter(|x| x.0 < from).map(|x| x.1).sum::<i32>();
        Some(LeaveYear {
            from,
            to,
            carried: before(&grants) + before(&self.bookings) - person.vacation(holidays, true, first, from - 1),
            granted,
            booked: self.bookings.iter().filter(|b| b.0 >= from && b.0 <= to).map(|b| b.1).sum(),
            taken: person.vacation(holidays, true, from, to.min(today)),
            planned: person.vacation(holidays, true, from.max(today + 1), to),
            requested: person.vacation(holidays, false, from, to),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worktime::iso;

    fn day(text: &str) -> Day {
        crate::worktime::parse(text).unwrap()
    }

    fn absence(kind: Kind, from: &str, to: &str) -> Absence {
        Absence { kind, from: day(from), to: day(to), half: false, approved: true }
    }

    fn austria(years: std::ops::RangeInclusive<i32>) -> Holidays {
        years.flat_map(austrian_holidays).map(|(d, _)| (d, WHOLE)).collect()
    }

    #[test]
    fn easter_and_the_days_that_depend_on_it() {
        // Extremes and exceptions of the Gregorian rule included
        for text in [
            "2000-04-23",
            "2008-03-23",
            "2011-04-24",
            "2019-04-21",
            "2025-04-20",
            "2026-04-05",
            "2038-04-25",
            "2076-04-19",
        ] {
            assert_eq!(iso(easter(text[..4].parse().unwrap())), text);
        }
        let list: Vec<_> = austrian_holidays(2026).iter().map(|(d, _)| iso(*d)[5..].to_owned()).collect();
        assert_eq!(
            list,
            [
                "01-01", "01-06", "04-06", "05-01", "05-14", "05-25", "06-04", "08-15", "10-26", "11-01", "12-08",
                "12-25", "12-26"
            ]
        );
        for year in 2000..=2099 {
            assert_eq!(weekday(easter(year)), 6, "{year}");
        }
    }

    #[test]
    fn holidays_and_free_days_cost_no_leave() {
        let mut holidays = austria(2026..=2027);
        holidays.insert(day("2026-12-24"), 1);
        let mut p = Person { absences: vec![absence(Kind::Vacation, "2026-12-21", "2027-01-06")], ..Person::default() };
        let all = |p: &Person| p.length(&holidays, &p.absences[0], 0, Day::MAX);
        // 21 to 23, half of the 24th, 28 to 31 December, 4 and 5 January
        assert_eq!(all(&p), 19);
        assert_eq!(p.length(&holidays, &p.absences[0], day("2027-01-01"), Day::MAX), 4);
        // Four-day week with Fridays off
        p.schedules = vec![Schedule { from: 0, minutes: [480, 480, 480, 480, 0, 0, 0] }];
        assert_eq!(all(&p), 19);
        p.schedules[0].minutes = [0, 480, 0, 0, 0, 0, 0];
        assert_eq!(all(&p), 3 * WHOLE);
        assert_eq!(p.off(&holidays, day("2026-12-24")), WHOLE, "half holiday and leave are one day");
        assert_eq!(p.off(&holidays, day("2026-12-20")), 0);
    }

    #[test]
    fn kinds_and_half_days() {
        let none = Holidays::new();
        let half = |kind| Absence { half: true, ..absence(kind, "2026-03-02", "2026-03-02") };
        let person = |absences| Person { schedules: Vec::new(), absences };
        let off = |absences| person(absences).off(&none, day("2026-03-02"));
        assert_eq!(off(vec![half(Kind::Vacation)]), 1);
        assert_eq!(off(vec![half(Kind::Vacation), half(Kind::Sick)]), 2);
        assert_eq!(off(vec![half(Kind::Vacation), half(Kind::TimeInLieu)]), 1);
        assert_eq!(off(vec![absence(Kind::TimeInLieu, "2026-03-02", "2026-03-02")]), 0);
        assert_eq!(off(vec![absence(Kind::Special, "2026-03-02", "2026-03-02")]), 2);
        assert_eq!(off(vec![Absence { approved: false, ..absence(Kind::Vacation, "2026-03-02", "2026-03-06") }]), 0);

        let week = absence(Kind::Vacation, "2026-03-02", "2026-03-06");
        assert!(absence(Kind::Sick, "2026-03-04", "2026-03-10").fits(&week));
        assert!(!week.fits(&absence(Kind::Sick, "2026-03-04", "2026-03-10")));
        assert!(!half(Kind::Vacation).fits(&week));
        assert!(half(Kind::Vacation).fits(&half(Kind::Special)));
        assert!(absence(Kind::Vacation, "2026-03-07", "2026-03-07").fits(&week));
    }

    #[test]
    fn longer_sickness_gives_leave_back() {
        let none = Holidays::new();
        let leave = absence(Kind::Vacation, "2026-03-02", "2026-03-13");
        let cost = |sick: &[(&str, &str)]| {
            let mut absences = vec![leave];
            absences.extend(sick.iter().map(|(a, b)| absence(Kind::Sick, a, b)));
            Person { schedules: Vec::new(), absences }.length(&none, &leave, 0, Day::MAX) / WHOLE
        };
        assert_eq!(cost(&[]), 10);
        assert_eq!(cost(&[("2026-03-03", "2026-03-05")]), 10, "three calendar days do not count");
        assert_eq!(cost(&[("2026-03-03", "2026-03-06")]), 6);
        assert_eq!(cost(&[("2026-03-06", "2026-03-09")]), 8, "the weekend counts for the length");
        assert_eq!(cost(&[("2026-03-03", "2026-03-04"), ("2026-03-05", "2026-03-06")]), 6, "extended");
        assert_eq!(cost(&[("2026-02-26", "2026-03-02")]), 9, "begun before the leave");
    }

    #[test]
    fn leave_years() {
        let holidays = austria(2024..=2027);
        let mut p = Person {
            schedules: Vec::new(),
            absences: vec![
                absence(Kind::Vacation, "2024-08-26", "2024-09-06"), // before and after the account begins
                absence(Kind::Vacation, "2025-08-25", "2025-09-05"), // across two leave years
                absence(Kind::Vacation, "2026-01-05", "2026-01-09"), // with a holiday
                absence(Kind::Vacation, "2026-08-24", "2026-09-04"), // planned, across two leave years
                Absence { approved: false, ..absence(Kind::Vacation, "2026-05-04", "2026-05-04") },
                absence(Kind::Sick, "2026-02-02", "2026-02-20"),
            ],
        };
        let mut a = LeaveAccount {
            entitlements: vec![(day("2024-09-01"), 50)],
            bookings: vec![(day("2024-08-31"), 6), (day("2025-12-01"), -1)],
        };
        let year = a.year(&p, &holidays, day("2026-03-01")).unwrap();
        // 3 brought along, 25 granted, 5 taken in September 2024 and 5 in August 2025
        let expected = LeaveYear {
            from: day("2025-09-01"),
            to: day("2026-08-31"),
            carried: 36,
            granted: 50,
            booked: -1,
            taken: 18,
            planned: 12,
            requested: 2,
        };
        assert_eq!(year, expected);
        assert_eq!(year.left(), 55);
        let next = a.year(&p, &holidays, day("2026-09-01")).unwrap();
        assert_eq!((next.carried, next.taken, next.planned), (55, 2, 6), "what is left moves on");

        // Another entitlement from the next leave year on
        a.entitlements.push((day("2026-09-01"), 60));
        let next = a.year(&p, &holidays, day("2027-08-31")).unwrap();
        assert_eq!((next.carried, next.granted, next.to), (55, 60, day("2027-08-31")));

        p.absences.clear();
        a = LeaveAccount { entitlements: vec![(day("2028-02-29"), 50)], bookings: Vec::new() };
        let y = |today: &str| a.year(&p, &holidays, day(today)).map(|y| (iso(y.from), iso(y.to), y.carried)).unwrap();
        assert_eq!(y("2026-01-01"), ("2028-02-29".into(), "2029-02-28".into(), 0), "still to come");
        assert_eq!(y("2032-02-29"), ("2032-02-29".into(), "2033-02-28".into(), 200));
        assert_eq!(LeaveAccount::default().year(&p, &holidays, 0), None);
    }
}
