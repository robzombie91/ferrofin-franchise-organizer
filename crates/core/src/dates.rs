//! The dates behind Release Order, for the administrator: what is missing, implausible or contradicted by a file name.

use crate::browse::{Browser, Library};
use crate::filename::{self, Status};
use crate::model::*;
use crate::timeline::{override_of, season_order, DateSource, Entry, EntryKind, EpisodeKey, Order};
use crate::{text, Date, Day, Error, ErrorKind, Id, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

const REVERSAL_DAYS: i64 = 30;
const OUT_OF_STEP_DAYS: i64 = 30;
const GAP_DAYS: i64 = 400;
const FILE_TOLERANCE_DAYS: i64 = 1;
pub const MAX_LIMIT: i64 = 200;

#[derive(Debug, Clone, Default)]
pub struct Facts {
    pub name: String,
    pub series_name: Option<String>,
    pub series_id: Option<Id>,
    /// The library's own word: Episode, Movie, Series.
    pub kind: String,
    pub premiere: Option<Date>,
    pub file: Option<String>,
    pub episode_end: Option<i32>,
}

/// What the report needs beyond [`Library`]: for items the user can see.
pub trait FactSource {
    fn facts(&self, ids: &[Id]) -> Result<HashMap<Id, Facts>>;
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Warning {
    pub code: &'static str,
    pub level: &'static str,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Row {
    pub position: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stored_position: Option<usize>,
    pub item_id: Id,
    pub node_id: Id,
    pub kind: EntryKind,
    #[serde(rename = "Type")]
    pub item_type: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series_id: Option<Id>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub season: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub episode: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub override_episode: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original: Option<Day>,
    pub original_valid: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effective: Option<Day>,
    pub source: DateSource,
    #[serde(rename = "Override", skip_serializing_if = "Option::is_none")]
    pub own: Option<Day>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stored_effective: Option<Day>,
    pub stored_source: DateSource,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stored_override: Option<Day>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_name: Option<String>,
    pub file_date: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggested: Option<Day>,
    pub candidates: Vec<String>,
    pub correctable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_correctable: Option<&'static str>,
    pub warnings: Vec<Warning>,
    pub changed: bool,
    pub moved: bool,
    pub has_suggestion: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Query {
    pub filter: Option<String>,
    pub search: Option<String>,
    pub series_id: Option<Id>,
    pub season: Option<i32>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Summary {
    total: usize,
    with_date: usize,
    missing: usize,
    invalid: usize,
    inherited: usize,
    overridden: usize,
    suspicious: usize,
    suggestions: usize,
    review: usize,
    changed: usize,
    moved: usize,
    uncorrectable: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
struct SeriesOf {
    series_id: Id,
    name: String,
    seasons: Vec<i32>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
struct Match {
    item_id: Id,
    node_id: Id,
    #[serde(skip_serializing_if = "Option::is_none")]
    season: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    episode: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    suggested: Option<Day>,
    #[serde(rename = "Override", skip_serializing_if = "Option::is_none")]
    own: Option<Day>,
    correctable: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Report {
    summary: Summary,
    series: Vec<SeriesOf>,
    total: usize,
    rows: Vec<Row>,
    matches: Vec<Match>,
}

/// `stored` and `draft` are the franchise as saved and as edited; the same browser twice when there are no edits.
pub fn report<L: Library + FactSource>(library: &L, stored: (&Franchise, &Browser<L>), draft: (&Franchise, &Browser<L>), view: Id, q: &Query, start: usize, limit: usize) -> Result<Report> {
    let rows = analyze(library, stored, draft, view)?;
    let count = |f: &dyn Fn(&Row) -> bool| rows.iter().filter(|r| f(r)).count();
    let suspicious = |r: &Row| r.warnings.iter().any(|w| w.level == "warning");
    let summary = Summary {
        total: rows.len(),
        with_date: count(&|r| r.original_valid),
        missing: count(&|r| r.original.is_none()),
        invalid: count(&|r| r.original.is_some() && !r.original_valid),
        inherited: count(&|r| r.source == DateSource::Inherited),
        overridden: count(&|r| r.source == DateSource::Override),
        suspicious: count(&suspicious),
        suggestions: count(&|r| r.has_suggestion),
        review: count(&review),
        changed: count(&|r| r.changed),
        moved: count(&|r| r.moved),
        uncorrectable: count(&|r| !r.correctable),
    };
    let mut series: Vec<SeriesOf> = Vec::new();
    for r in &rows {
        let Some(id) = r.series_id else { continue };
        let at = series.iter().position(|s| s.series_id == id).unwrap_or_else(|| {
            series.push(SeriesOf { series_id: id, name: r.series.clone().unwrap_or_default(), seasons: vec![] });
            series.len() - 1
        });
        let season = r.season.unwrap_or(-1);
        if !series[at].seasons.contains(&season) {
            series[at].seasons.push(season);
        }
    }
    series.iter_mut().for_each(|s| s.seasons.sort_by_key(|k| season_order(*k)));
    series.sort_by_key(|s| text::order_key(&s.name));
    let filtered: Vec<Row> = rows.into_iter().filter(|r| matches(r, q)).collect();
    let only = |r: &Row, n: Option<i32>| n.filter(|_| r.kind == EntryKind::Episode);
    let matched = |r: &Row| Match { item_id: r.item_id, node_id: r.node_id, season: only(r, r.season), episode: only(r, r.override_episode), suggested: r.suggested, own: r.own, correctable: r.correctable };
    Ok(Report { summary, series, total: filtered.len(), matches: filtered.iter().map(matched).collect(), rows: filtered.into_iter().skip(start).take(limit).collect() })
}

fn review(r: &Row) -> bool {
    matches!(r.file_date, Status::Ambiguous | Status::Conflict | Status::Invalid)
}

fn matches(r: &Row, q: &Query) -> bool {
    let keep = match q.filter.as_deref().unwrap_or("all").to_lowercase().as_str() {
        "suspicious" => r.warnings.iter().any(|w| w.level == "warning"),
        "missing" => r.original.is_none() || !r.original_valid,
        "inherited" => r.source == DateSource::Inherited,
        "overridden" => r.source == DateSource::Override,
        "suggested" => r.has_suggestion,
        "review" => review(r),
        "changed" => r.changed,
        "moved" => r.moved,
        "uncorrectable" => !r.correctable,
        _ => true,
    };
    let of_series = q.series_id.is_none_or(|s| r.series_id == Some(s) && q.season.is_none_or(|n| r.season == Some(n)));
    if !keep || !of_series {
        return false;
    }
    let Some(search) = q.search.as_deref().map(str::trim).filter(|s| !s.is_empty()) else { return true };
    if let Some((season, episode)) = code(search) {
        return r.kind == EntryKind::Episode && r.season == Some(season) && r.episode == Some(episode);
    }
    [Some(r.name.as_str()), r.series.as_deref(), r.file_name.as_deref()].into_iter().any(|t| text::contains(t, search))
}

/// "S01E02", "1x2".
fn code(search: &str) -> Option<(i32, i32)> {
    let lower = search.to_ascii_lowercase();
    let (season, episode) = lower.strip_prefix('s').unwrap_or(&lower).split_once(['e', 'x'])?;
    let number = |t: &str| {
        let digits = (1..=4).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| t.parse().ok()).flatten()
    };
    Some((number(season.trim_end())?, number(episode.trim_start())?))
}

pub fn plausible(day: Option<Day>) -> bool {
    day.is_some_and(|d| d.year() >= 1900 && d <= Date::now().day().add_years(5))
}

fn shown(day: Option<Day>) -> String {
    day.map_or_else(|| "no date".into(), |d| d.to_string())
}

// The override that applies, by the engine's own rule, and its key.
fn override_for<'a>(overrides: &HashMap<EntryKey, &'a EntryOverride>, e: &Entry, end: Option<i32>) -> (Option<EntryKey>, Option<&'a EntryOverride>) {
    if e.kind == EntryKind::Item {
        let key = EntryKey { node_id: e.node_id, season: None, episode: None };
        return (Some(key), overrides.get(&key).copied());
    }
    let (Some(_), Some(season)) = (e.episode, e.season_key) else { return (None, None) };
    let file = EpisodeKey { id: e.item_id, season_id: Id::default(), season: Some(season), episode: e.episode, date: None, episode_end: end };
    match override_of(overrides, e.node_id, season, &file) {
        Some(found) => (Some(found.key), Some(found)),
        None => (Some(EntryKey { node_id: e.node_id, season: Some(season), episode: e.episode }), None),
    }
}

fn analyze<L: Library + FactSource>(library: &L, stored: (&Franchise, &Browser<L>), draft: (&Franchise, &Browser<L>), view: Id) -> Result<Vec<Row>> {
    let of = |doc: &Franchise| doc.views.iter().find(|v| v.id == view).cloned();
    let draft_view = of(draft.0).ok_or_else(|| Error::new(ErrorKind::NotFound, "Viewing order not found."))?;
    let entries = draft.1.fresh_entries(&draft_view, Order::Chronological)?;
    let stored_view = of(stored.0);
    let before = match &stored_view {
        Some(v) if !std::ptr::eq(stored.0, draft.0) => stored.1.fresh_entries(v, Order::Chronological)?,
        _ => entries.clone(),
    };
    let facts = library.facts(&entries.iter().map(|e| e.item_id).collect::<Vec<_>>())?;
    let mut series: Vec<Id> = facts.values().filter_map(|f| f.series_id).collect();
    series.sort();
    series.dedup();
    let premieres = library.facts(&series)?;
    let mut then: HashMap<Id, (usize, &Entry)> = HashMap::new();
    for (i, e) in before.iter().enumerate() {
        then.entry(e.item_id).or_insert((i, e));
    }
    let keyed = |v: &'_ [EntryOverride]| v.iter().map(|o| (o.key, *o)).collect::<HashMap<_, _>>();
    let (now, old) = (keyed(&draft_view.entry_overrides), keyed(stored_view.as_ref().map_or(&[], |v| &v.entry_overrides)));
    let (now, old): (HashMap<_, _>, HashMap<_, _>) = (now.iter().map(|(k, v)| (*k, v)).collect(), old.iter().map(|(k, v)| (*k, v)).collect());
    let day = |d: Option<Date>| d.map(Date::day);
    let mut rows = Vec::with_capacity(entries.len());
    for (position, e) in entries.iter().enumerate() {
        let f = facts.get(&e.item_id);
        let episode = e.kind == EntryKind::Episode;
        // Episodes only: a date in a film's name is usually its title, not its release.
        let file = filename::parse(f.and_then(|f| f.file.as_deref()).filter(|_| episode));
        let end = f.and_then(|f| f.episode_end);
        let (key, over) = override_for(&now, e, end);
        let (_, stored_over) = override_for(&old, e, end);
        let was = then.get(&e.item_id);
        let not_correctable = match e {
            _ if !episode => None,
            Entry { episode: None, .. } => Some("It has no episode number."),
            Entry { season_key: Some(..0), .. } => Some("Its season has no number."),
            _ => None,
        };
        let (original, effective, own, stored_override) = (day(f.and_then(|f| f.premiere)), day(e.date), day(over.and_then(|o| o.date)), day(stored_over.and_then(|o| o.date)));
        let correctable = not_correctable.is_none();
        rows.push(Row {
            position,
            stored_position: was.map(|w| w.0),
            item_id: e.item_id,
            node_id: e.node_id,
            kind: e.kind,
            item_type: f.map_or("Unknown".into(), |f| f.kind.clone()),
            name: f.map_or("(unavailable)".into(), |f| f.name.clone()),
            series: f.and_then(|f| f.series_name.clone()),
            series_id: f.and_then(|f| f.series_id),
            season: e.season_key,
            episode: e.episode,
            override_episode: key.and_then(|k| k.episode).or(e.episode),
            original,
            original_valid: plausible(original),
            effective,
            source: e.source,
            own,
            stored_effective: was.and_then(|w| day(w.1.date)),
            stored_source: was.map_or(DateSource::None, |w| w.1.source),
            stored_override,
            file_name: f.and_then(|f| f.file.clone()),
            file_date: file.status,
            suggested: file.date,
            candidates: file.candidates,
            correctable,
            not_correctable,
            warnings: vec![],
            changed: own != stored_override,
            moved: was.map(|w| w.0) != Some(position),
            has_suggestion: correctable && file.date.is_some() && file.date != effective,
        });
    }
    warn(&mut rows, &premieres);
    Ok(rows)
}

fn warn(rows: &mut [Row], series: &HashMap<Id, Facts>) {
    for r in rows.iter_mut() {
        let decided = r.source == DateSource::Override; // the administrator's own date
        let mut add = |code, level, message| r.warnings.push(Warning { code, level, message });
        if !decided && r.original.is_none() {
            add("MissingDate", "warning", if r.source == DateSource::Inherited {
                format!("Jellyfin has no premiere date for this entry. Release Order uses {}, inherited from the neighbouring episode of the same series.", shown(r.effective))
            } else {
                "Jellyfin has no premiere date for this entry. Release Order places it after every dated entry.".into()
            });
        } else if !decided && !r.original_valid {
            add("InvalidDate", "warning", format!("Jellyfin's premiere date {} is not a plausible air date (before 1900 or more than five years ahead). Release Order still uses it.", shown(r.original)));
        }
        let found = r.candidates.join(", ");
        match (r.file_date, r.effective, r.suggested) {
            (Status::Ambiguous, ..) => add("FilenameAmbiguous", "review", format!("The file name holds {found}: a numeric date whose day and month order cannot be told apart. It is not suggested; check it by hand.")),
            (Status::Conflict, ..) => add("FilenameConflict", "review", format!("The file name holds more than one date ({found}). None is suggested; check it by hand.")),
            (Status::Invalid, ..) => add("FilenameInvalid", "review", format!("The file name holds {found}, which is not a real calendar date. It is not suggested.")),
            (Status::Found, Some(effective), Some(file)) if !decided && r.source != DateSource::Inherited => {
                let apart = (effective.0 - file.0).abs();
                if apart > FILE_TOLERANCE_DAYS {
                    add("FilenameMismatch", "warning", format!("The file name says {file}; Jellyfin says {effective} ({apart} days apart). One of them is probably wrong."));
                }
            }
            _ => {}
        }
    }
    // Within a series: regular seasons only (season 0 follows no air order). Only the library's own dates are judged; an
    // override is a decision and an inherited date is derived, but every dated episode is compared with.
    let mut seasons: Vec<((Id, i32), Vec<usize>)> = Vec::new();
    for (i, r) in rows.iter().enumerate() {
        let (EntryKind::Episode, Some(id), Some(season @ 1..), Some(_)) = (r.kind, r.series_id, r.season, r.effective) else { continue };
        if r.source == DateSource::Inherited || !plausible(r.effective) {
            continue;
        }
        match seasons.iter_mut().find(|(k, _)| *k == (id, season)) {
            Some((_, list)) => list.push(i),
            None => seasons.push(((id, season), vec![i])),
        }
    }
    for ((id, season), mut list) in seasons {
        list.sort_by_key(|&i| (rows[i].episode.unwrap_or(i32::MAX), rows[i].item_id));
        let days: Vec<Day> = list.iter().filter_map(|&i| rows[i].effective).collect();
        let labels: Vec<String> = list.iter().map(|&i| rows[i].episode.map_or_else(|| rows[i].name.clone(), |e| format!("S{season}E{e}"))).collect();
        let judged: Vec<bool> = list.iter().map(|&i| rows[i].source == DateSource::Jellyfin).collect();
        let mut add = |k: usize, code, level, message| rows[list[k]].warnings.push(Warning { code, level, message });
        let premiere = series.get(&id).and_then(|f| f.premiere).map(Date::day).filter(|d| plausible(Some(*d)));
        let is_year = (1900..=2100).contains(&season);
        for k in (0..list.len()).filter(|&k| judged[k]) {
            if let Some(start) = premiere.filter(|s| days[k].0 < s.0 - 1) {
                add(k, "BeforeSeriesPremiere", "warning", format!("Dated {}, before the series' own premiere date in Jellyfin ({start}). Specials and flashbacks can predate a series; regular episodes rarely do.", days[k]));
            }
            if is_year && (days[k].year() - i64::from(season)).abs() > 1 {
                add(k, "SeasonYearMismatch", "warning", format!("Season {season} looks like a year, but the episode is dated {}.", days[k]));
            }
        }
        // Mostly backwards: ordered on purpose, or by another numbering.
        let steps = list.len().saturating_sub(1);
        let backwards = days.windows(2).filter(|w| w[1].0 < w[0].0 - REVERSAL_DAYS).count();
        if steps >= 3 && backwards * 2 > steps {
            continue;
        }
        let mut outliers = HashSet::new();
        for k in 1..steps {
            let (prev, cur, next) = (days[k - 1], days[k], days[k + 1]);
            if judged[k] && prev.0 <= next.0 + 1 && (cur.0 < prev.0 - OUT_OF_STEP_DAYS || cur.0 > next.0 + OUT_OF_STEP_DAYS) {
                outliers.insert(k);
                add(k, "OutOfStep", "warning", format!("Dated {cur}, out of step with the episodes around it ({} {prev}, {} {next}).", labels[k - 1], labels[k + 1]));
            }
        }
        let mut last: Option<usize> = None;
        for k in (0..list.len()).filter(|k| !outliers.contains(k)) {
            if let Some(l) = last.filter(|_| judged[k]) {
                let apart = days[k].0 - days[l].0;
                if apart < -REVERSAL_DAYS {
                    add(k, "Reversal", "warning", format!("Dated {}, {} days before the previous episode ({}, {}). A delayed broadcast or an unusual order can explain this.", days[k], -apart, labels[l], days[l]));
                } else if apart > GAP_DAYS && !is_year {
                    add(k, "LargeGap", "review", format!("Dated {}, {apart} days after the previous episode ({}). Long breaks happen; check it if unexpected.", days[k], labels[l]));
                }
            }
            last = Some(k);
        }
    }
}
