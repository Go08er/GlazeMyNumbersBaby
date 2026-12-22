//! The date pickers' calendar: what it shows, which cell the keys are on,
//! and where a key takes them. Both twins draw it.
//!
//! The rules are WinUI's `CalendarView`'s (upstream's pickers are the
//! system's CalendarDatePicker, DateCalculator.xaml:1062-1122, whose own
//! source isn't published; WinUI's is, and is what it became):
//! `CalendarView::OnKeyDown` and `OnKeyboardNavigation`,
//! CalendarView_Partial_Interaction.cpp:70-260 at fd1299e0. The keys do
//! this with nothing else held, but for Ctrl+Up and Down:
//!
//! - an arrow moves a cell or a row;
//! - Home and End go to the first and the last cell of what is shown;
//! - Page Up and Down go a month back or on, a year in the year's view,
//!   ten in the decade's;
//! - Ctrl+Up goes from a month's days to its year's months to its
//!   decade's years, Ctrl+Down back, the keys staying on the same date.
//!
//! Space, Enter or a click picks a day, and opens a month or a year.

use chrono::{Datelike, Days, Months, NaiveDate};

use crate::input::{Key, KeyPress, Named};

/// How much time the calendar shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    /// A month's days, in weeks from Sunday.
    Month,
    /// A year's months.
    Year,
    /// A decade's years.
    Decade,
}

/// A cell of the calendar: a day, a month or a year.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    /// Its first day: what it is told apart by.
    pub first: NaiveDate,
    /// What it shows: `6`, `Oct`, `2026`.
    pub label: String,
    /// What it is read as: `Tuesday, October 6, 2026`, `October 2026`,
    /// `2026`.
    pub name: String,
    /// In the month, year or decade shown, not one beside it.
    pub inside: bool,
    /// In the pickers' range.
    pub enabled: bool,
    /// The day chosen (a month or a year never is, as WinUI's).
    pub chosen: bool,
    /// Today, or the month or year it is in.
    pub today: bool,
    /// The one the keys are on, the one Tab reaches.
    pub cursor: bool,
}

/// An open calendar.
#[derive(Clone, Copy, Debug)]
pub struct Calendar {
    scope: Scope,
    chosen: NaiveDate,
    cursor: NaiveDate,
}

/// `d` in the pickers' range.
fn within(d: NaiveDate) -> NaiveDate {
    d.clamp(datecalc::picker_min_date(), datecalc::picker_max_date())
}

/// `d` moved by whole months, the day kept where the month has it, else
/// its last.
fn add_months(d: NaiveDate, months: i32) -> NaiveDate {
    let by = Months::new(months.unsigned_abs());
    let moved = if months >= 0 {
        d.checked_add_months(by)
    } else {
        d.checked_sub_months(by)
    };
    moved.unwrap_or(d)
}

fn add_days(d: NaiveDate, days: i32) -> NaiveDate {
    let by = Days::new(days.unsigned_abs().into());
    let moved = if days >= 0 {
        d.checked_add_days(by)
    } else {
        d.checked_sub_days(by)
    };
    moved.unwrap_or(d)
}

impl Scope {
    /// Its columns and rows of cells.
    pub fn grid(self) -> (usize, usize) {
        match self {
            Scope::Month => (7, 6),
            Scope::Year | Scope::Decade => (4, 4),
        }
    }

    /// How many months it shows, which Page Up and Down move by.
    fn months(self) -> i32 {
        match self {
            Scope::Month => 1,
            Scope::Year => 12,
            Scope::Decade => 120,
        }
    }

    /// The first day of the month, year or decade that has `d`.
    fn start(self, d: NaiveDate) -> NaiveDate {
        let (year, month) = match self {
            Scope::Month => (d.year(), d.month()),
            Scope::Year => (d.year(), 1),
            Scope::Decade => (d.year().div_euclid(10) * 10, 1),
        };
        NaiveDate::from_ymd_opt(year, month, 1).unwrap_or(d)
    }

    /// The first day of the cell that has `d`.
    fn cell(self, d: NaiveDate) -> NaiveDate {
        match self {
            Scope::Month => d,
            Scope::Year => Scope::Month.start(d),
            Scope::Decade => Scope::Year.start(d),
        }
    }

    /// `d` moved on by `n` cells.
    fn step(self, d: NaiveDate, n: i32) -> NaiveDate {
        match self {
            Scope::Month => add_days(d, n),
            Scope::Year => add_months(d, n),
            Scope::Decade => add_months(d, 12 * n),
        }
    }
}

impl Calendar {
    /// Opened with `chosen` chosen: its month, the keys on it.
    pub fn new(chosen: NaiveDate) -> Self {
        let chosen = within(chosen);
        Calendar {
            scope: Scope::Month,
            chosen,
            cursor: chosen,
        }
    }

    pub fn scope(&self) -> Scope {
        self.scope
    }

    pub fn chosen(&self) -> NaiveDate {
        self.chosen
    }

    /// The date the keys are on.
    pub fn cursor(&self) -> NaiveDate {
        self.cursor
    }

    /// The first day of the cell the keys are on.
    pub fn cursor_cell(&self) -> NaiveDate {
        self.scope.cell(self.cursor)
    }

    /// The heading: `October 2026`, `2026`, `2020 – 2029`.
    pub fn title(&self) -> String {
        match self.scope {
            Scope::Month => self.cursor.format("%B %Y").to_string(),
            Scope::Year => self.cursor.year().to_string(),
            Scope::Decade => {
                let first = Scope::Decade.start(self.cursor).year();
                format!("{first} – {}", first + 9)
            }
        }
    }

    /// The four arrows about the heading: each one's name, the months it
    /// moves by and whether there is anything that way. In a year's or a
    /// decade's view there is one each way.
    pub fn arrows(&self) -> [Option<(&'static str, i32, bool)>; 4] {
        let start = self.scope.start(self.cursor);
        let back = start > self.scope.start(datecalc::picker_min_date());
        let on = start < self.scope.start(datecalc::picker_max_date());
        match self.scope {
            Scope::Month => [
                Some(("Previous year", -12, back)),
                Some(("Previous month", -1, back)),
                Some(("Next month", 1, on)),
                Some(("Next year", 12, on)),
            ],
            Scope::Year => [
                Some(("Previous year", -12, back)),
                None,
                None,
                Some(("Next year", 12, on)),
            ],
            Scope::Decade => [
                Some(("Previous decade", -120, back)),
                None,
                None,
                Some(("Next decade", 120, on)),
            ],
        }
    }

    /// The cells shown, a row after another.
    pub fn cells(&self, today: NaiveDate) -> Vec<Cell> {
        let scope = self.scope;
        let start = scope.start(self.cursor);
        let (columns, rows) = scope.grid();
        // A month's weeks begin on Sunday; the others with their first.
        let lead = match scope {
            Scope::Month => start.weekday().num_days_from_sunday() as i32,
            _ => 0,
        };
        (0..(columns * rows) as i32)
            .map(|i| {
                let first = scope.step(start, i - lead);
                let last = add_days(scope.step(first, 1), -1);
                let (label, name) = match scope {
                    Scope::Month => (
                        first.day().to_string(),
                        datecalc::format_long_date(&datecalc::utc_midnight(first)),
                    ),
                    Scope::Year => (
                        first.format("%b").to_string(),
                        first.format("%B %Y").to_string(),
                    ),
                    Scope::Decade => (first.year().to_string(), first.year().to_string()),
                };
                Cell {
                    first,
                    label,
                    name,
                    inside: scope.start(first) == start,
                    enabled: last >= datecalc::picker_min_date()
                        && first <= datecalc::picker_max_date(),
                    chosen: scope == Scope::Month && first == self.chosen,
                    today: first == scope.cell(today),
                    cursor: first == scope.cell(self.cursor),
                }
            })
            .collect()
    }

    /// Moves the keys on by whole months (an arrow about the heading).
    pub fn turn(&mut self, months: i32) {
        self.cursor = within(add_months(self.cursor, months));
    }

    /// A key on a cell. False if it isn't the calendar's.
    pub fn key(&mut self, kp: &KeyPress) -> bool {
        let Key::Named(key) = kp.key else {
            return false;
        };
        if kp.shift || kp.alt {
            return false;
        }
        if kp.ctrl {
            self.scope = match (key, self.scope) {
                (Named::Up, Scope::Month) => Scope::Year,
                (Named::Up, _) => Scope::Decade,
                (Named::Down, Scope::Decade) => Scope::Year,
                (Named::Down, _) => Scope::Month,
                _ => return false,
            };
            return true;
        }
        let (scope, c) = (self.scope, self.cursor);
        let row = scope.grid().0 as i32;
        let to = within(match key {
            Named::Left => scope.step(c, -1),
            Named::Right => scope.step(c, 1),
            Named::Up => scope.step(c, -row),
            Named::Down => scope.step(c, row),
            Named::Home => scope.start(c),
            Named::End => add_days(add_months(scope.start(c), scope.months()), -1),
            Named::PageUp => add_months(c, -scope.months()),
            Named::PageDown => add_months(c, scope.months()),
            _ => return false,
        });
        // A month or a year moved to is its first day (FocusItemByIndex,
        // CalendarView_Partial_Interaction.cpp:319-365).
        self.cursor = within(scope.cell(to));
        true
    }

    /// The cell that begins on `first` activated (Space, Enter, a click):
    /// the day picked, or `None` for a month or a year, which it shows.
    pub fn activate(&mut self, first: NaiveDate) -> Option<NaiveDate> {
        let first = within(first);
        // A month or a year keeps the date the keys were on, as far as it
        // has it.
        let months = (first.year() - self.cursor.year()) * 12 + first.month0() as i32
            - self.cursor.month0() as i32;
        match self.scope {
            Scope::Month => {
                (self.chosen, self.cursor) = (first, first);
                return Some(first);
            }
            Scope::Year => {
                self.turn(months);
                self.scope = Scope::Month;
            }
            Scope::Decade => {
                self.turn(12 * (first.year() - self.cursor.year()));
                self.scope = Scope::Year;
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    /// Where `key` takes the keys from `from`, in `scope`.
    fn to(scope: Scope, from: NaiveDate, key: Named) -> NaiveDate {
        let mut c = Calendar {
            scope,
            ..Calendar::new(from)
        };
        assert!(c.key(&KeyPress::named(key)), "{key:?}");
        c.cursor()
    }

    /// Home and End go to the ends of what is shown (they went to the
    /// week's), the pages a month, a year or ten years, keeping the day
    /// where there is one, and nothing leaves the pickers' range.
    #[test]
    fn the_keys_move_as_winuis_calendar() {
        use Named::*;
        use Scope::*;
        let from = d(2026, 10, 31);
        for (scope, key, want) in [
            (Month, Left, d(2026, 10, 30)),
            (Month, Down, d(2026, 11, 7)),
            (Month, Home, d(2026, 10, 1)),
            (Month, End, d(2026, 10, 31)),
            (Month, PageUp, d(2026, 9, 30)),
            (Month, PageDown, d(2026, 11, 30)),
            (Year, Right, d(2026, 11, 1)),
            (Year, Up, d(2026, 6, 1)),
            (Year, Home, d(2026, 1, 1)),
            (Year, End, d(2026, 12, 1)),
            (Year, PageDown, d(2027, 10, 1)),
            (Decade, Left, d(2025, 1, 1)),
            (Decade, Down, d(2030, 1, 1)),
            (Decade, Home, d(2020, 1, 1)),
            (Decade, End, d(2029, 1, 1)),
            (Decade, PageUp, d(2016, 1, 1)),
        ] {
            assert_eq!(to(scope, from, key), want, "{scope:?} {key:?}");
        }
        assert_eq!(to(Month, d(1601, 1, 3), Up), d(1601, 1, 1));
        assert_eq!(to(Decade, d(2545, 6, 1), PageDown), d(2550, 1, 1));
        // Only bare: Shift+Page Up was a year.
        let mut c = Calendar::new(from);
        assert!(!c.key(&KeyPress::named(PageUp).shift()));
        assert!(!c.key(&KeyPress::named(Home).ctrl()));
        assert_eq!(c.cursor(), from);
    }

    /// Ctrl+Up shows the year, then the decade, and Ctrl+Down goes back, on
    /// the same date; a year opens its months, a month its days, and a day
    /// is picked.
    #[test]
    fn ctrl_up_and_down_change_the_scope() {
        let mut c = Calendar::new(d(2024, 2, 29));
        let ctrl = |k| KeyPress::named(k).ctrl();
        let mut titles = vec![c.title()];
        for key in [Named::Up, Named::Up, Named::Up, Named::Down, Named::Down] {
            assert!(c.key(&ctrl(key)));
            titles.push(c.title());
        }
        assert_eq!(
            titles,
            [
                "February 2024",
                "2024",
                "2020 – 2029",
                "2020 – 2029",
                "2024",
                "February 2024",
            ]
        );
        assert_eq!(c.cursor(), d(2024, 2, 29));

        c.key(&ctrl(Named::Up));
        c.key(&ctrl(Named::Up));
        assert_eq!(c.activate(d(2025, 1, 1)), None);
        assert_eq!((c.scope(), c.cursor()), (Scope::Year, d(2025, 2, 28)));
        assert_eq!(c.activate(d(2025, 3, 1)), None);
        assert_eq!((c.scope(), c.cursor()), (Scope::Month, d(2025, 3, 28)));
        assert_eq!(c.activate(d(2025, 3, 5)), Some(d(2025, 3, 5)));
        assert_eq!(c.chosen(), d(2025, 3, 5));
    }

    /// The cells of each view, and what is marked in them.
    #[test]
    fn the_cells_are_days_months_and_years() {
        let today = d(2026, 10, 6);
        let mut c = Calendar::new(d(2026, 10, 9));
        let days = c.cells(today);
        // October 2026 begins on a Thursday.
        assert_eq!((days.len(), days[0].first), (42, d(2026, 9, 27)));
        assert_eq!((days[4].inside, days[3].inside), (true, false));
        assert_eq!(days[9].name, "Tuesday, October 6, 2026");
        assert!(days[9].today && days[12].chosen && days[12].cursor);

        c.key(&KeyPress::named(Named::Up).ctrl());
        let months = c.cells(today);
        assert_eq!((months.len(), months[0].label.as_str()), (16, "Jan"));
        assert_eq!(months[9].name, "October 2026");
        assert!(months[9].today && months[9].cursor && !months[9].chosen);
        assert_eq!((months[11].inside, months[12].inside), (true, false));

        c.key(&KeyPress::named(Named::Up).ctrl());
        let years = c.cells(today);
        assert_eq!((years[0].label.as_str(), years[6].cursor), ("2020", true));
        assert_eq!((years[9].inside, years[10].inside), (true, false));

        // The range's ends: nothing before 1601, a decade begun in it.
        let mut c = Calendar::new(d(1601, 1, 1));
        assert_eq!(c.arrows()[0], Some(("Previous year", -12, false)));
        assert!(!c.cells(today)[0].enabled);
        c.key(&KeyPress::named(Named::Up).ctrl());
        c.key(&KeyPress::named(Named::Up).ctrl());
        let years = c.cells(today);
        assert_eq!((years[0].enabled, years[1].enabled), (false, true));
    }
}
