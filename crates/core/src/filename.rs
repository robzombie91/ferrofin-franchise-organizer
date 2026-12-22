//! A date in an episode's file name. Only a form that can be read one way is taken: 01-02-2003 is reported, not guessed.

use crate::Day;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Status {
    None,
    Found,
    Ambiguous,
    Conflict,
    Invalid,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FilenameDate {
    pub status: Status,
    pub date: Option<Day>,
    pub candidates: Vec<String>,
}

// Longest first, so that "June" wins over "Jun".
const NAMES: [(&str, i64); 24] = [
    ("september", 9), ("february", 2), ("november", 11), ("december", 12), ("january", 1), ("october", 10), ("august", 8), ("march", 3), ("april", 4), ("june", 6), ("july", 7), ("sept", 9),
    ("may", 5), ("jan", 1), ("feb", 2), ("mar", 3), ("apr", 4), ("jun", 6), ("jul", 7), ("aug", 8), ("sep", 9), ("oct", 10), ("nov", 11), ("dec", 12),
];

struct Scan(Vec<char>);

type Found = (usize, Option<Day>);

impl Scan {
    fn at(&self, i: usize) -> char {
        self.0.get(i).copied().unwrap_or('\0')
    }

    fn digit(&self, i: usize) -> bool {
        self.at(i).is_ascii_digit()
    }

    fn separator(&self, i: usize) -> bool {
        matches!(self.at(i), ' ' | '_' | '.' | '-')
    }

    /// One or two digits that are not part of a longer number.
    fn short(&self, i: usize) -> Option<(usize, i64)> {
        let len = (i..i + 3).take_while(|&k| self.digit(k)).count();
        (1..=2).contains(&len).then(|| (i + len, self.0[i..i + len].iter().fold(0, |n, c| n * 10 + i64::from(*c as u8 - b'0'))))
    }

    /// 1900 to 2099, not part of a longer number on the right.
    fn year(&self, i: usize) -> Option<(usize, i64)> {
        let four = (i..i + 4).all(|k| self.digit(k)) && matches!((self.at(i), self.at(i + 1)), ('1', '9') | ('2', '0')) && !self.digit(i + 4);
        four.then(|| (i + 4, self.0[i..i + 4].iter().fold(0, |n, c| n * 10 + i64::from(*c as u8 - b'0'))))
    }

    /// The year after at least one separator.
    fn year_after(&self, mut i: usize) -> Option<(usize, i64)> {
        if !self.separator(i) {
            return None;
        }
        while self.separator(i) {
            i += 1;
        }
        self.year(i)
    }

    fn months(&self, i: usize) -> impl Iterator<Item = (usize, i64)> + '_ {
        let matches = move |name: &str| name.chars().enumerate().all(|(k, c)| self.at(i + k).to_ascii_lowercase() == c);
        NAMES.iter().filter(move |(name, _)| matches(name)).map(move |(name, month)| (i + name.len(), *month))
    }

    fn skip(&self, i: usize, c: char) -> usize {
        i + usize::from(self.at(i) == c)
    }

    fn suffix(&self, i: usize) -> usize {
        let two = (self.at(i).to_ascii_lowercase(), self.at(i + 1).to_ascii_lowercase());
        if matches!(two, ('s', 't') | ('n', 'd') | ('r', 'd') | ('t', 'h')) { i + 2 } else { i }
    }

    // "May 5, 2019", "May.05.2019"
    fn month_first(&self, i: usize) -> Option<Found> {
        if i > 0 && self.at(i - 1).is_ascii_alphabetic() {
            return None;
        }
        self.months(i).find_map(|(after, month)| {
            let mut p = self.skip(after, '.');
            p += usize::from(self.separator(p));
            let (p, day) = self.short(p)?;
            let (end, year) = self.year_after(self.skip(self.suffix(p), ','))?;
            Some((end, Day::new(year, month, day)))
        })
    }

    // "5 May 2019", "5th.May.2019". The day touches the month through one separator, so "Show - 05 - May 2019" is not a day.
    fn day_first(&self, i: usize) -> Option<Found> {
        if i > 0 && self.at(i - 1).is_ascii_alphanumeric() {
            return None;
        }
        let (p, day) = self.short(i)?;
        let p = self.suffix(p);
        let starts = [self.skip(p, '.'), p].into_iter().filter(|&q| self.separator(q)).map(|q| q + 1);
        starts.flat_map(|q| self.months(q)).find_map(|(after, month)| {
            let (end, year) = [self.skip(after, '.'), after].into_iter().find_map(|q| self.year_after(self.skip(q, ',')))?;
            Some((end, Day::new(year, month, day)))
        })
    }

    // "2019-05-05"
    fn iso(&self, i: usize) -> Option<Found> {
        if i > 0 && self.digit(i - 1) {
            return None;
        }
        let (p, year) = self.year(i)?;
        let separator = self.at(p);
        let (q, month) = self.short(p + 1).filter(|_| matches!(separator, '-' | '.' | '_'))?;
        let (end, day) = self.short(q + 1).filter(|_| self.at(q) == separator)?;
        Some((end, Day::new(year, month, day)))
    }

    // "05-06-2019": which is the month cannot be told.
    fn numeric(&self, i: usize) -> Option<Found> {
        if i > 0 && self.at(i - 1).is_ascii_alphanumeric() {
            return None;
        }
        let (p, _) = self.short(i)?;
        let separator = self.at(p);
        let (q, _) = self.short(p + 1).filter(|_| matches!(separator, '-' | '.' | '_' | '/' | ' '))?;
        let (end, _) = self.year(q + 1).filter(|_| self.at(q) == separator)?;
        Some((end, None))
    }

    fn all(&self, rule: impl Fn(&Self, usize) -> Option<Found>) -> Vec<(usize, usize, Option<Day>)> {
        let (mut found, mut i) = (Vec::new(), 0);
        while i < self.0.len() {
            if let Some((end, date)) = rule(self, i) {
                found.push((i, end, date));
                i = end;
            } else {
                i += 1;
            }
        }
        found
    }
}

pub fn parse(file: Option<&str>) -> FilenameDate {
    let nothing = FilenameDate { status: Status::None, date: None, candidates: vec![] };
    let Some(file) = file.filter(|f| !f.trim().is_empty()) else { return nothing };
    let scan = Scan(name_only(file).chars().take(512).collect());
    let mut taken: Vec<(usize, usize)> = Vec::new();
    let mut free = |start: usize, end: usize| {
        let free = !taken.iter().any(|t| start < t.1 && t.0 < end);
        if free {
            taken.push((start, end));
        }
        free
    };
    let text = |a: usize, b: usize| scan.0[a..b].iter().collect::<String>().trim().to_owned();
    let mut candidates = Vec::new();
    let mut valid: Vec<Day> = Vec::new();
    for rule in [Scan::month_first, Scan::day_first, Scan::iso] {
        for (a, b, date) in scan.all(rule) {
            if free(a, b) {
                candidates.push(text(a, b));
                valid.extend(date.filter(|d| !valid.contains(d)));
            }
        }
    }
    let ambiguous: Vec<String> = scan.all(Scan::numeric).into_iter().filter(|(a, b, _)| free(*a, *b)).map(|(a, b, _)| text(a, b)).collect();
    let unclear = !ambiguous.is_empty();
    candidates.extend(ambiguous);
    let (status, date) = match valid[..] {
        [_, _, ..] => (Status::Conflict, None),
        [_] if unclear => (Status::Conflict, None),
        [day] => (Status::Found, Some(day)),
        [] if unclear => (Status::Ambiguous, None),
        [] if !candidates.is_empty() => (Status::Invalid, None),
        [] => return nothing,
    };
    FilenameDate { status, date, candidates }
}

/// Without folders and the extension.
pub fn name_only(path: &str) -> &str {
    let name = path.rfind(['/', '\\']).map_or(path, |i| &path[i + 1..]);
    match name.rfind('.') {
        Some(dot) if dot > 0 && name[dot..].chars().count() <= 6 && !name[dot + 1..].chars().all(char::is_numeric) => &name[..dot],
        _ => name,
    }
}
