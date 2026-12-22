//! Templates: a franchise's structure without its library, to share between servers. The file format of the C# plugin.

use crate::edit::{empty, pruned, Access, MAX_SOURCES};
use crate::model::*;
use crate::resolve::{is_never_matched, resolve, MediaItem, Resolution};
use crate::text::{clip, len16, same};
use crate::validate::*;
use crate::{Day, Error, Id, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Not;
use std::rc::Rc;
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

const FORMAT: &str = "franchise-organizer-template";
const VERSION: i32 = 1;
pub const MAX_BYTES: usize = 1024 * 1024;
pub const MAX_DESCRIPTION: usize = 2000;
const MAX_EPISODE_DETAILS: usize = 5000;
const PROVIDERS: [&str; 3] = ["Tmdb", "Tvdb", "Imdb"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Template {
    format: String,
    template_version: i32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub titles: Vec<Title>,
    pub orders: Vec<OrderOf>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Title {
    pub key: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<i32>,
    pub ids: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OrderOf {
    pub name: String,
    pub presentation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ordering: Option<String>,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub hidden: bool,
    pub entries: Vec<TemplateEntry>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct TemplateEntry {
    #[serde(skip_serializing_if = "Option::is_none")]
    series: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    season: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    number: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    first: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    item: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    anchor: Option<TemplateAnchor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    group: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    items: Option<Vec<TemplateEntry>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    season_names: Option<BTreeMap<String, String>>,
    #[serde(skip_serializing_if = "Not::not")]
    hidden: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    hidden_seasons: Option<Vec<i32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dates: Option<Vec<EpisodeDate>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hidden_episodes: Option<Vec<Episode>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TemplateAnchor {
    series: String,
    season: i32,
    episode: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    placement: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Episode {
    season: i32,
    episode: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EpisodeDate {
    season: i32,
    episode: i32,
    date: String,
}

impl TemplateEntry {
    /// The entry, or what the group holds.
    fn flat(&self) -> &[TemplateEntry] {
        if self.group.is_some() { self.items.as_deref().unwrap_or_default() } else { std::slice::from_ref(self) }
    }

    fn date_count(&self) -> usize {
        self.dates.as_ref().map_or(0, Vec::len) + usize::from(self.date.is_some())
    }

    fn hidden_count(&self) -> usize {
        self.hidden_episodes.as_ref().map_or(0, Vec::len)
    }
}

fn day(text: &str) -> Option<Day> {
    let b = text.as_bytes();
    let shape = b.len() == 10 && b.iter().enumerate().all(|(i, c)| if matches!(i, 4 | 7) { *c == b'-' } else { c.is_ascii_digit() });
    let n = |a: usize, z: usize| text[a..z].parse::<i64>().ok();
    if !shape {
        return None;
    }
    Day::new(n(0, 4)?, n(5, 7)?, n(8, 10)?).filter(|d| (1900..=2200).contains(&d.year()))
}

fn valid_id(provider: &str, value: &str) -> bool {
    let digits = |t: &str, len: std::ops::RangeInclusive<usize>| len.contains(&t.len()) && t.bytes().all(|b| b.is_ascii_digit());
    match provider {
        "Tmdb" | "Tvdb" => digits(value, 1..=12),
        "Imdb" => value.strip_prefix("tt").is_some_and(|t| digits(t, 5..=12)),
        _ => false,
    }
}

pub fn parse(text: &str) -> Result<Template> {
    if text.len() > MAX_BYTES {
        return Err(Error::invalid(format!("The template is larger than {} MB.", MAX_BYTES / 1024 / 1024)));
    }
    let short = |e: serde_json::Error| clip(&e.to_string(), 300).to_owned();
    let raw: Value = serde_json::from_str(text).map_err(|e| Error::invalid(format!("The template is not valid JSON: {}", short(e))))?;
    if raw["format"] != FORMAT {
        return Err(Error::invalid("This is not a franchise template."));
    }
    // Before the rest, so that a newer file is refused as newer rather than as unreadable.
    if let Some(n) = raw["templateVersion"].as_i64().filter(|n| *n > i64::from(VERSION)) {
        return Err(Error::invalid(format!("This template is version {n}, made for a newer version of the plugin. Update the plugin to use it.")));
    }
    let template: Template = serde_json::from_str(text).map_err(|e| Error::invalid(format!("The template could not be read: {}", short(e))))?;
    check(&template).map_err(Error::invalid)?;
    Ok(template)
}

fn text_fits(value: &str, max: usize, multiline: bool) -> bool {
    len16(value) <= max && !value.chars().any(|c| c.is_control() && !(multiline && matches!(c, '\n' | '\r' | '\t')))
}

fn is_name(value: &str) -> bool {
    !value.trim().is_empty() && text_fits(value, MAX_NAME_LENGTH, false)
}

fn cut(value: &str) -> String {
    if len16(value) <= 40 { value.into() } else { format!("{}…", clip(value, 40)) }
}

fn is_season(n: i32) -> bool {
    (MIN_SEASON_KEY..=MAX_SEASON).contains(&n)
}

fn is_episode(season: i32, episode: i32) -> bool {
    is_season(season) && (0..=MAX_EPISODE).contains(&episode)
}

type Problem = std::result::Result<(), String>;

macro_rules! ensure {
    ($ok:expr, $($why:tt)*) => { if !$ok { return Err(format!($($why)*)); } };
}

/// The first problem, with where it is.
fn check(t: &Template) -> Problem {
    ensure!(t.format == FORMAT, "This is not a franchise template.");
    ensure!(t.template_version == VERSION, "Template version {} is not supported.", t.template_version);
    ensure!(is_name(&t.name), "name: 1 to {MAX_NAME_LENGTH} characters, no control characters.");
    ensure!(t.description.as_deref().is_none_or(|d| text_fits(d, MAX_DESCRIPTION, true)), "description: up to {MAX_DESCRIPTION} characters, no control characters.");
    ensure!((1..=MAX_SOURCES).contains(&t.titles.len()), "titles: 1 to {MAX_SOURCES} are needed.");
    ensure!((1..=MAX_VIEWS).contains(&t.orders.len()), "orders: 1 to {MAX_VIEWS} are needed.");
    let mut kinds: HashMap<&str, &str> = HashMap::new();
    for (i, title) in t.titles.iter().enumerate() {
        let at = format!("titles[{i}]");
        let key = &title.key;
        ensure!((1..=40).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')), "{at}.key: 1 to 40 letters, digits, '-' or '_'.");
        ensure!(!kinds.contains_key(key.as_str()), "{at}.key: \"{key}\" is used twice.");
        ensure!(["series", "movie", "episode"].contains(&title.kind.as_str()), "{at}.kind: series, movie or episode.");
        ensure!(title.title.as_deref().is_none_or(is_name), "{at}.title: 1 to {MAX_NAME_LENGTH} characters, no control characters.");
        ensure!(title.year.is_none_or(|y| (1800..=2200).contains(&y)), "{at}.year: between 1800 and 2200.");
        for (provider, value) in &title.ids {
            ensure!(PROVIDERS.contains(&provider.as_str()), "{at}.ids: \"{}\" is not a supported provider (Tmdb, Tvdb, Imdb).", cut(provider));
            ensure!(valid_id(provider, value), "{at}.ids.{provider}: \"{}\" is not a valid {provider} ID.", cut(value));
        }
        kinds.insert(key, &title.kind);
    }
    for (o, order) in t.orders.iter().enumerate() {
        let at = format!("orders[{o}]");
        ensure!(is_name(&order.name), "{at}.name: 1 to {MAX_NAME_LENGTH} characters.");
        ensure!(["grouped", "flat"].contains(&order.presentation.as_str()), "{at}.presentation: grouped or flat.");
        ensure!(order.ordering.as_deref().is_none_or(|v| ["manual", "chronological"].contains(&v)), "{at}.ordering: manual or chronological.");
        ensure!(!order.hidden || o > 0, "{at}.hidden: the first order is the default and cannot be hidden.");
        let (mut seen, mut count, mut details) = (HashSet::new(), 0, 0);
        for (e, entry) in order.entries.iter().enumerate() {
            count += 1 + entry.items.as_ref().map_or(0, Vec::len);
            details += check_entry(entry, &format!("{at}.entries[{e}]"), &kinds, &mut seen)?;
        }
        ensure!(count <= MAX_NODES, "{at}: at most {MAX_NODES} entries.");
        ensure!(details <= MAX_EPISODE_DETAILS, "{at}: at most {MAX_EPISODE_DETAILS} date corrections and hidden episodes.");
    }
    Ok(())
}

// How many dates and hidden episodes it has.
fn check_entry(e: &TemplateEntry, at: &str, kinds: &HashMap<&str, &str>, seen: &mut HashSet<String>) -> std::result::Result<usize, String> {
    let of_episodes = e.season_names.is_some() || e.dates.is_some() || e.hidden_episodes.is_some() || e.hidden_seasons.is_some();
    let of_season = e.number.is_some() || e.first.is_some() || e.last.is_some();
    if let Some(group) = &e.group {
        let alone = e.series.is_none() && e.season.is_none() && e.item.is_none() && !of_season && e.category.is_none() && e.anchor.is_none() && e.name.is_none() && !of_episodes && e.date.is_none();
        ensure!(alone, "{at}: a group entry has only group, kind, items and hidden.");
        ensure!(is_name(group), "{at}.group: a name of 1 to {MAX_NAME_LENGTH} characters.");
        ensure!(e.kind.as_deref().is_some_and(|k| ["category", "arc", "era", "virtualSeason"].contains(&k)), "{at}.kind: category, arc, era or virtualSeason.");
        let items = e.items.as_ref().ok_or_else(|| format!("{at}.items: required (it may be empty)."))?;
        for (c, child) in items.iter().enumerate() {
            let item = child.item.as_ref().ok_or_else(|| format!("{at}.items[{c}]: a group holds item entries only."))?;
            check_item(child, item, &format!("{at}.items[{c}]"), kinds, seen)?;
        }
        return Ok(0);
    }
    ensure!(e.kind.is_none() && e.items.is_none(), "{at}: kind and items belong to group entries.");
    let (key, whole) = match (&e.series, &e.season, &e.item) {
        (None, None, Some(item)) => {
            check_item(e, item, at, kinds, seen)?;
            return Ok(0);
        }
        (Some(series), None, None) => (series, true),
        (None, Some(season), None) => (season, false),
        _ => return Err(format!("{at}: exactly one of series, season, item or group is needed.")),
    };
    let kind = kinds.get(key.as_str()).ok_or_else(|| format!("{at}: no title has the key \"{}\".", cut(key)))?;
    ensure!(*kind == "series", "{at}: \"{key}\" is a {kind}, not a series.");
    ensure!(e.category.is_none() && e.anchor.is_none() && e.date.is_none(), "{at}: category, anchor and date belong to item entries.");
    let mut only = None;
    if whole {
        ensure!(!of_season, "{at}: number, first and last belong to season entries.");
        ensure!(e.name.is_none(), "{at}.name: a series entry names its seasons with seasonNames.");
        ensure!(seen.insert(format!("series:{key}")), "{at}: the series \"{key}\" is already in this order.");
        for (season, name) in e.season_names.iter().flatten() {
            ensure!(season.parse().is_ok_and(is_season), "{at}.seasonNames: \"{}\" is not a season number.", cut(season));
            ensure!(is_name(name), "{at}.seasonNames.{season}: 1 to {MAX_NAME_LENGTH} characters.");
        }
        let mut hidden = HashSet::new();
        for season in e.hidden_seasons.iter().flatten() {
            ensure!(is_season(*season) && hidden.insert(season), "{at}.hiddenSeasons: {season} is not a season number, or is listed twice.");
        }
    } else {
        ensure!(e.season_names.is_none() && e.hidden_seasons.is_none(), "{at}: seasonNames and hiddenSeasons belong to series entries; a season entry uses name and hidden.");
        let number = e.number.filter(|n| is_season(*n)).ok_or_else(|| format!("{at}.number: a season number is required."))?;
        ensure!(valid_range(e.first, e.last), "{at}: first and last need numbers from 0 to {MAX_EPISODE}, and first cannot come after last.");
        ensure!(e.name.as_deref().is_none_or(is_name), "{at}.name: 1 to {MAX_NAME_LENGTH} characters.");
        ensure!(seen.insert(format!("season:{key}:{number}:{:?}:{:?}", e.first, e.last)), "{at}: this season with the same range is already in this order.");
        only = Some(number);
    }
    let own = |what: &str, season: i32, episode: i32, seen: &mut HashSet<(i32, i32)>| -> Problem {
        ensure!(is_episode(season, episode), "{at}.{what}: a season and episode number are required.");
        if let Some(s) = only.filter(|s| *s != season) {
            return Err(format!("{at}.{what}: season {season} is not season {s}."));
        }
        ensure!(seen.insert((season, episode)), "{at}.{what}: S{season}E{episode} is listed twice.");
        Ok(())
    };
    let (mut dated, mut hidden) = (HashSet::new(), HashSet::new());
    for d in e.dates.iter().flatten() {
        ensure!(!is_episode(d.season, d.episode) || only.is_some_and(|s| s != d.season) || day(&d.date).is_some(), "{at}.dates: \"{}\" is not a date (YYYY-MM-DD, 1900 to 2200).", cut(&d.date));
        own("dates", d.season, d.episode, &mut dated)?;
    }
    for h in e.hidden_episodes.iter().flatten() {
        own("hiddenEpisodes", h.season, h.episode, &mut hidden)?;
    }
    Ok(dated.len() + hidden.len())
}

fn check_item(e: &TemplateEntry, item: &str, at: &str, kinds: &HashMap<&str, &str>, seen: &mut HashSet<String>) -> Problem {
    ensure!(e.series.is_none() && e.season.is_none() && e.group.is_none() && e.kind.is_none() && e.items.is_none(), "{at}: exactly one of series, season, item or group is needed.");
    let plain = e.number.is_none() && e.first.is_none() && e.last.is_none() && e.season_names.is_none() && e.dates.is_none() && e.hidden_episodes.is_none() && e.hidden_seasons.is_none();
    ensure!(plain, "{at}: an item entry has only item, category, anchor, date, name and hidden.");
    if let Some(d) = e.date.as_deref().filter(|d| day(d).is_none()) {
        return Err(format!("{at}.date: \"{}\" is not a date (YYYY-MM-DD, 1900 to 2200).", cut(d)));
    }
    let kind = kinds.get(item).ok_or_else(|| format!("{at}: no title has the key \"{}\".", cut(item)))?;
    ensure!(*kind != "series", "{at}: \"{item}\" is a series; use a series or season entry.");
    ensure!(e.category.as_deref().is_none_or(|c| CATEGORIES.iter().any(|(n, _)| *n == c)), "{at}.category: movie, special, ova, short, featurette or other.");
    ensure!(e.name.as_deref().is_none_or(is_name), "{at}.name: 1 to {MAX_NAME_LENGTH} characters.");
    if let Some(a) = &e.anchor {
        let kind = kinds.get(a.series.as_str()).ok_or_else(|| format!("{at}.anchor: no title has the key \"{}\".", cut(&a.series)))?;
        ensure!(*kind == "series", "{at}.anchor: \"{}\" is not a series.", a.series);
        ensure!(is_episode(a.season, a.episode), "{at}.anchor: a season and episode number are required.");
        ensure!(a.placement.as_deref().is_none_or(|p| ["after", "before"].contains(&p)), "{at}.anchor.placement: after or before.");
    }
    ensure!(seen.insert(format!("item:{item}")), "{at}: \"{item}\" is already in this order.");
    Ok(())
}

const CATEGORIES: [(&str, Category); 6] =
    [("movie", Category::Movie), ("special", Category::Special), ("ova", Category::Ova), ("short", Category::Short), ("featurette", Category::Featurette), ("other", Category::Other)];

fn kind_of(kind: &str) -> MediaKind {
    match kind {
        "series" => MediaKind::Series,
        "movie" => MediaKind::Movie,
        _ => MediaKind::Episode,
    }
}

// ---- applying

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
pub enum Target {
    #[default]
    New,
    Replace,
    Add,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
pub enum Use {
    #[default]
    Auto,
    Item,
    Missing,
    Omit,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub key: String,
    #[serde(default, rename = "use")]
    pub how: Use,
    #[serde(default)]
    pub item_id: Option<Id>,
}

fn missing_ref(t: &Title) -> MediaRef {
    MediaRef { kind: kind_of(&t.kind), last_item_id: Id::default(), path: None, provider_ids: t.ids.clone(), title: t.title.clone(), year: t.year }
}

fn find(access: &impl Access, title: &Title) -> Result<(&'static str, Vec<Rc<MediaItem>>)> {
    if title.ids.is_empty() {
        return Ok(("Missing", vec![]));
    }
    let found = resolve(access, &missing_ref(title))?;
    let mut candidates: Vec<Rc<MediaItem>> = Vec::new();
    let all = if let Resolution::Resolved(i) = &found { std::slice::from_ref(i) } else { found.candidates() };
    for c in all {
        if access.can_see(c.id)? && candidates.iter().all(|o| o.id != c.id) {
            candidates.push(c.clone());
        }
    }
    let status = match candidates.len() {
        0 => "Missing",
        1 if found.item().is_some() => "Found",
        _ => "Ambiguous",
    };
    Ok((status, candidates))
}

/// What applying the template would do. `target` is the franchise it would replace or add to, with its version.
pub fn preview(access: &impl Access, t: &Template, target: Option<(&Franchise, &str)>, mode: Target) -> Result<Value> {
    let mut titles = Vec::new();
    for title in &t.titles {
        let (status, candidates) = find(access, title)?;
        let (mut entries, mut anchors, mut dates, mut hidden) = (0, 0, 0, 0);
        for e in t.orders.iter().flat_map(|o| &o.entries).flat_map(TemplateEntry::flat) {
            let key = Some(&title.key);
            if e.series.as_ref() == key || e.season.as_ref() == key || e.item.as_ref() == key {
                entries += 1;
                dates += e.date_count();
                hidden += e.hidden_count();
            } else if e.anchor.as_ref().is_some_and(|a| a.series == title.key) {
                anchors += 1;
            }
        }
        titles.push(serde_json::json!({
            "Key": title.key, "Kind": title.kind, "Title": title.title, "Year": title.year, "Ids": title.ids, "Status": status,
            "Candidates": candidates.iter().map(|c| serde_json::json!({"ItemId": c.id, "Name": c.name, "Year": c.year, "Path": c.path})).collect::<Vec<_>>(),
            "Dependents": {"Entries": entries, "Anchors": anchors, "Dates": dates, "HiddenEpisodes": hidden},
        }));
    }
    let order = |o: &OrderOf| {
        let flat: Vec<&TemplateEntry> = o.entries.iter().flat_map(TemplateEntry::flat).collect();
        serde_json::json!({
            "Name": o.name, "Chronological": o.ordering.as_deref() == Some("chronological"), "Hidden": o.hidden, "Entries": flat.len(),
            "Ranges": flat.iter().filter(|e| e.season.is_some() && (e.first.is_some() || e.last.is_some())).count(),
            "Anchors": flat.iter().filter(|e| e.anchor.is_some()).count(), "Groups": o.entries.iter().filter(|e| e.group.is_some()).count(),
            "Dates": flat.iter().map(|e| e.date_count()).sum::<usize>(), "HiddenEpisodes": flat.iter().map(|e| e.hidden_count()).sum::<usize>(),
        })
    };
    let summary = target.filter(|_| mode != Target::New).map(|(doc, etag)| {
        let entries = doc.views.iter().flat_map(|v| &v.entry_overrides);
        let lost = |v: &&View| mode == Target::Replace && !t.orders.iter().any(|o| same(&o.name, &v.name));
        serde_json::json!({
            "Id": doc.id, "Name": doc.name, "ETag": etag, "Orders": doc.views.iter().map(|v| &v.name).collect::<Vec<_>>(),
            "Entries": doc.views.iter().flat_map(View::all).filter(|n| !matches!(n, NodeRef::Group(_))).count(),
            "Dates": entries.clone().filter(|e| e.date.is_some()).count(), "HiddenEpisodes": entries.filter(|e| e.hidden).count(),
            "OrdersLost": doc.views.iter().filter(lost).map(|v| &v.name).collect::<Vec<_>>(),
        })
    });
    Ok(without_nulls(serde_json::json!({"Name": t.name, "Description": t.description, "Titles": titles, "Orders": t.orders.iter().map(order).collect::<Vec<_>>(), "Target": summary})))
}

fn without_nulls(v: Value) -> Value {
    match v {
        Value::Array(a) => a.into_iter().map(without_nulls).collect(),
        Value::Object(o) => o.into_iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k, without_nulls(v))).collect(),
        other => other,
    }
}

/// The franchise the template makes. Its revision and id are the target's, or those of a new one.
pub fn build(access: &impl Access, t: &Template, choices: &[Choice], mode: Target, into: Option<&Franchise>, name: Option<&str>) -> Result<Franchise> {
    let into = into.filter(|_| mode != Target::New);
    if mode != Target::New && into.is_none() {
        return Err(Error::invalid("Choose the franchise to replace or add to."));
    }
    let mut chosen: HashMap<&str, &Choice> = HashMap::new();
    for c in choices {
        if t.titles.iter().all(|x| x.key != c.key) {
            return Err(Error::invalid("A choice names a title the template does not have."));
        }
        if chosen.insert(&c.key, c).is_some() {
            return Err(Error::invalid(format!("“{}” has two choices.", c.key)));
        }
    }
    // A title already in the franchise stays the same source.
    let existing: &[Source] = into.map_or(&[], |d| &d.sources);
    let mut items = Vec::new();
    for s in existing {
        items.push(resolve(access, &s.reference)?.item().map(|i| i.id));
    }
    let mut sources: Vec<Source> = if mode == Target::Add { existing.to_vec() } else { vec![] };
    let mut by_key: HashMap<&str, Id> = HashMap::new();
    let mut used: HashMap<Id, &str> = HashMap::new();
    for title in &t.titles {
        let label = title.title.as_deref().unwrap_or(&title.key);
        let choice = chosen.get(title.key.as_str());
        let reference = match choice.map_or(Use::Auto, |c| c.how) {
            Use::Omit => continue,
            Use::Missing => missing_ref(title),
            Use::Item => {
                let id = choice.and_then(|c| c.item_id).unwrap_or_default();
                let item = if !id.is_empty() && access.can_see(id)? { access.get(id)? } else { None };
                let item = item.filter(|i| i.kind == kind_of(&title.kind));
                item.ok_or_else(|| Error::invalid(format!("The item chosen for “{label}” is not an accessible {}.", title.kind)))?.to_ref()
            }
            Use::Auto => match find(access, title)? {
                ("Found", candidates) => candidates[0].to_ref(),
                ("Missing", _) => missing_ref(title),
                _ => return Err(Error::invalid(format!("Several items match “{label}”: choose which one to use."))),
            },
        };
        let target = Some(reference.last_item_id).filter(|i| !i.is_empty());
        if let Some(other) = target.and_then(|id| used.insert(id, label)) {
            return Err(Error::invalid(format!("“{other}” and “{label}” would use the same item. Choose another item for one of them, or leave one out.")));
        }
        let reuse = match target {
            Some(id) => existing.iter().zip(&items).find(|(_, i)| **i == Some(id)).map(|(s, _)| s),
            None => existing.iter().find(|s| same_missing(&s.reference, &reference)),
        };
        let source = reuse.cloned().unwrap_or_else(|| Source { id: Id::random(), reference });
        by_key.insert(&title.key, source.id);
        if sources.iter().all(|s| s.id != source.id) {
            sources.push(source);
        }
    }
    if by_key.is_empty() {
        return Err(Error::invalid("Every title is left out, so there would be nothing to show. Keep or choose at least one title."));
    }
    let old_views: &[View] = into.map_or(&[], |d| &d.views);
    let mut reusable: Vec<&View> = if mode == Target::Replace { old_views.iter().collect() } else { vec![] };
    let mut names: Vec<String> = if mode == Target::Add { old_views.iter().map(|v| v.name.clone()).collect() } else { vec![] };
    let mut views = Vec::new();
    for (i, order) in t.orders.iter().enumerate() {
        // An order with the name of a replaced one keeps its id, so users who chose it stay on it.
        let kept = reusable.iter().position(|v| same(&v.name, &order.name)).map(|k| reusable.remove(k).id);
        let name = if mode == Target::Add { unclashed(&order.name, &names) } else { order.name.clone() };
        names.push(name.clone());
        let mut view = pruned(view(order, kept.unwrap_or_else(Id::random), name, &by_key));
        view.hidden = order.hidden && (mode == Target::Add || i > 0);
        views.push(view);
    }
    let base = into.cloned().unwrap_or_else(empty);
    let named = |own: &str| name.unwrap_or(own).trim().to_owned();
    let mut doc = match mode {
        Target::New => Franchise { name: named(&t.name), sources, views, ..base },
        Target::Replace => Franchise { name: named(&base.name.clone()), sources, views, ..base },
        Target::Add => Franchise { sources, views: base.views.iter().cloned().chain(views).collect(), ..base },
    };
    // A title no order uses would be in the collection but in no order. The franchise's own sources are left alone.
    let in_use: HashSet<Id> = {
        let anchor = |n: NodeRef| if let NodeRef::Item(i) = n { i.anchor.map(|a| a.source_id) } else { None };
        doc.views.iter().flat_map(View::all).flat_map(|n| [n.source(), anchor(n)]).flatten().collect()
    };
    doc.sources.retain(|s| in_use.contains(&s.id) || (mode == Target::Add && existing.iter().any(|e| e.id == s.id)));
    if doc.sources.is_empty() {
        return Err(Error::invalid("No viewing order uses any of the kept titles, so there would be nothing to show."));
    }
    if doc.sources.len() > MAX_SOURCES {
        return Err(Error::invalid(format!("A franchise can have at most {MAX_SOURCES} titles; this would make {}.", doc.sources.len())));
    }
    if doc.views.len() > MAX_VIEWS {
        return Err(Error::invalid(format!("A franchise can have at most {MAX_VIEWS} viewing orders; this would make {}.", doc.views.len())));
    }
    let checked = Franchise { revision: doc.revision.max(1), schema_version: doc.required_schema(), ..doc.clone() };
    validate(&checked).map_err(|p| Error::invalid(format!("The result is not a valid franchise ({p}).")))?;
    Ok(doc)
}

// Without ids, only the same title is the same: two empty sets say nothing about identity.
fn same_missing(a: &MediaRef, b: &MediaRef) -> bool {
    let ids = a.provider_ids.len() == b.provider_ids.len() && a.provider_ids.iter().all(|(k, v)| b.provider_ids.iter().any(|(q, w)| k.eq_ignore_ascii_case(q) && same(v, w)));
    let title = |r: &MediaRef| r.title.clone().unwrap_or_default();
    is_never_matched(a) && a.kind == b.kind && ids && (!b.provider_ids.is_empty() || (same(&title(a), &title(b)) && a.year == b.year))
}

fn unclashed(name: &str, taken: &[String]) -> String {
    let free = |n: &str| !taken.iter().any(|t| same(t, n));
    if free(name) {
        return name.into();
    }
    let candidates = (1..).map(|i| {
        let suffix = if i == 1 { " (template)".into() } else { format!(" (template {i})") };
        format!("{}{suffix}", clip(name, MAX_NAME_LENGTH - suffix.len()).trim_end())
    });
    candidates.into_iter().find(|c| free(c)).unwrap_or_default()
}

fn view(order: &OrderOf, id: Id, name: String, by_key: &HashMap<&str, Id>) -> View {
    let mut v = View {
        id,
        name,
        presentation: if order.presentation == "flat" { Presentation::Flat } else { Presentation::Grouped },
        nodes: vec![],
        section_overrides: vec![],
        ordering: if order.ordering.as_deref() == Some("chronological") { Ordering::Chronological } else { Ordering::Manual },
        entry_overrides: vec![],
        hidden: false,
    };
    let section = |node_id, season_number, name: Option<&String>, hidden| SectionOverride { key: SectionKey { node_id, season_number }, display_name: name.map(|n| n.trim().into()), display_number: None, position: None, hidden };
    for e in &order.entries {
        let id = Id::random();
        if let Some(group) = &e.group {
            let items = e.items.as_deref().unwrap_or_default();
            let children: Vec<ItemNode> = items.iter().filter_map(|c| item(c, by_key, &mut v)).collect();
            if children.is_empty() && !items.is_empty() {
                continue; // every member left out
            }
            let kind = match e.kind.as_deref() {
                Some("arc") => GroupKind::Arc,
                Some("era") => GroupKind::Era,
                Some("virtualSeason") => GroupKind::VirtualSeason,
                _ => GroupKind::Category,
            };
            if e.hidden {
                v.section_overrides.push(section(id, None, None, true));
            }
            v.nodes.push(Node::Group(GroupNode { id, name: group.trim().into(), kind, children }));
            continue;
        }
        if e.item.is_some() {
            if let Some(i) = item(e, by_key, &mut v) {
                v.nodes.push(Node::Item(i));
            }
            continue;
        }
        let Some(&source_id) = e.series.as_ref().or(e.season.as_ref()).and_then(|k| by_key.get(k.as_str())) else { continue };
        if e.series.is_some() {
            v.nodes.push(Node::Series(SeriesNode { id, source_id }));
            let names: BTreeMap<i32, &String> = e.season_names.iter().flatten().filter_map(|(k, n)| Some((k.parse().ok()?, n))).collect();
            let hidden: BTreeSet<i32> = e.hidden_seasons.iter().flatten().copied().collect();
            for season in names.keys().copied().chain(hidden.iter().copied()).collect::<BTreeSet<i32>>() {
                v.section_overrides.push(section(id, Some(season), names.get(&season).copied(), hidden.contains(&season)));
            }
            if e.hidden {
                v.section_overrides.push(section(id, None, None, true));
            }
        } else {
            v.nodes.push(Node::Season(SeasonNode { id, source_id, season_number: e.number.unwrap_or_default(), first_episode: e.first, last_episode: e.last }));
            if e.name.is_some() || e.hidden {
                v.section_overrides.push(section(id, None, e.name.as_ref(), e.hidden));
            }
        }
        let mut hidden: Vec<(i32, i32)> = e.hidden_episodes.iter().flatten().map(|h| (h.season, h.episode)).collect();
        let key = |season, episode| EntryKey { node_id: id, season: Some(season), episode: Some(episode) };
        for d in e.dates.iter().flatten() {
            let at = hidden.iter().position(|h| *h == (d.season, d.episode));
            at.map(|i| hidden.remove(i));
            v.entry_overrides.push(EntryOverride { key: key(d.season, d.episode), date: day(&d.date).map(Day::date), hidden: at.is_some() });
        }
        v.entry_overrides.extend(hidden.into_iter().map(|(s, n)| EntryOverride { key: key(s, n), date: None, hidden: true }));
    }
    v
}

fn item(e: &TemplateEntry, by_key: &HashMap<&str, Id>, view: &mut View) -> Option<ItemNode> {
    let id = Id::random();
    let source_id = *by_key.get(e.item.as_deref()?)?;
    let anchor = e.anchor.as_ref().and_then(|a| {
        let placement = if a.placement.as_deref() == Some("before") { Placement::Before } else { Placement::After };
        Some(Anchor { source_id: *by_key.get(a.series.as_str())?, season: a.season, episode: a.episode, placement })
    });
    if e.name.is_some() || e.hidden {
        view.section_overrides.push(SectionOverride { key: SectionKey { node_id: id, season_number: None }, display_name: e.name.as_ref().map(|n| n.trim().into()), display_number: None, position: None, hidden: e.hidden });
    }
    if let Some(d) = e.date.as_deref().and_then(day) {
        view.entry_overrides.push(EntryOverride { key: EntryKey { node_id: id, season: None, episode: None }, date: Some(d.date()), hidden: false });
    }
    let category = CATEGORIES.iter().find(|(n, _)| Some(*n) == e.category.as_deref()).map_or(Category::Other, |(_, c)| *c);
    Some(ItemNode { id, source_id, category, anchor })
}

// ---- saving

/// The franchise as a template, and what of it a template cannot hold.
pub fn export(doc: &Franchise) -> Result<(Template, Vec<String>)> {
    let mut warnings = Vec::new();
    let mut keys: Vec<(Id, String)> = Vec::new();
    let mut titles = Vec::new();
    for s in &doc.sources {
        let r = &s.reference;
        let name = r.title.as_deref().map(str::trim).filter(|t| !t.is_empty());
        let kind = format!("{:?}", r.kind);
        let key = unique(slug(name.unwrap_or(&kind)), &keys);
        let of = |p: &str| r.provider_ids.iter().find(|(k, _)| k.eq_ignore_ascii_case(p)).map(|(_, v)| v.trim().to_owned());
        let ids: BTreeMap<String, String> = PROVIDERS.iter().filter_map(|p| Some((p.to_string(), of(p).filter(|v| valid_id(p, v))?))).collect();
        if ids.is_empty() {
            warnings.push(format!("“{}” has no TMDB, TVDB or IMDb ID, so other servers can only match it by hand.", name.unwrap_or(&key)));
        }
        titles.push(Title { key: key.clone(), kind: kind.to_lowercase(), title: name.map(|n| clip(n, MAX_NAME_LENGTH).trim_end().into()), year: r.year.filter(|y| (1800..=2200).contains(y)), ids });
        keys.push((s.id, key));
    }
    let keys: HashMap<Id, String> = keys.into_iter().collect();
    let mut dropped = BTreeSet::new();
    let mut orders = Vec::new();
    for (i, v) in doc.views.iter().enumerate() {
        orders.push(OrderOf {
            name: v.name.clone(),
            presentation: if v.presentation == Presentation::Flat { "flat".into() } else { "grouped".into() },
            ordering: (v.ordering == Ordering::Chronological).then(|| "chronological".into()),
            hidden: v.hidden && i > 0,
            entries: v.nodes.iter().map(|n| entry(v, n, &keys, &mut dropped)).collect(),
        });
    }
    warnings.extend(dropped.into_iter().map(str::to_owned));
    let template = Template { format: FORMAT.into(), template_version: VERSION, name: doc.name.clone(), description: None, titles, orders };
    check(&template).map_err(|p| Error::invalid(format!("This franchise cannot be saved as a template ({p}).")))?;
    let size = serde_json::to_string_pretty(&template).unwrap_or_default().len();
    if size > MAX_BYTES {
        return Err(Error::invalid(format!("This franchise is too large to save as a template: the file would be {} KB, and a template can be at most {} MB. Date corrections and hidden episodes take the most room.", size / 1024, MAX_BYTES / 1024 / 1024)));
    }
    Ok((template, warnings))
}

fn own_section(v: &View, node: Id) -> Option<&SectionOverride> {
    v.section_overrides.iter().find(|o| o.key == SectionKey { node_id: node, season_number: None })
}

fn own_name(o: Option<&SectionOverride>) -> Option<String> {
    o.and_then(|o| o.display_name.as_deref()).map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned)
}

fn entry(v: &View, node: &Node, keys: &HashMap<Id, String>, dropped: &mut BTreeSet<&'static str>) -> TemplateEntry {
    let id = node.id();
    let own = own_section(v, id);
    let sections = || v.section_overrides.iter().filter(|o| o.key.node_id == id);
    if sections().any(|o| o.display_number.is_some() || o.position.is_some()) {
        dropped.insert("Section numbers and positions are not part of templates; sections keep their natural number and place.");
    }
    let hidden = own.is_some_and(|o| o.hidden);
    let key = |source: Id| keys.get(&source).cloned();
    let details = |only: Option<i32>| {
        let mine = || v.entry_overrides.iter().filter(|e| e.key.node_id == id && e.key.season.is_some() && only.is_none_or(|s| e.key.season == Some(s)));
        let at = |e: &EntryOverride| (e.key.season.unwrap_or_default(), e.key.episode.unwrap_or_default());
        let dates: Vec<EpisodeDate> = mine().filter_map(|e| Some(EpisodeDate { season: at(e).0, episode: at(e).1, date: e.date?.day().to_string() })).collect();
        let hidden: Vec<Episode> = mine().filter(|e| e.hidden).map(|e| Episode { season: at(e).0, episode: at(e).1 }).collect();
        ((!dates.is_empty()).then_some(dates), (!hidden.is_empty()).then_some(hidden))
    };
    match node {
        Node::Series(s) => {
            let names: BTreeMap<String, String> = sections().filter_map(|o| Some((o.key.season_number?.to_string(), own_name(Some(o))?))).collect();
            let seasons: Vec<i32> = sections().filter(|o| o.hidden).filter_map(|o| o.key.season_number).collect();
            let (dates, hidden_episodes) = details(None);
            TemplateEntry { series: key(s.source_id), season_names: (!names.is_empty()).then_some(names), hidden_seasons: (!seasons.is_empty()).then_some(seasons), hidden, dates, hidden_episodes, ..Default::default() }
        }
        Node::Season(s) => {
            if v.entry_overrides.iter().any(|e| e.key.node_id == id && e.key.season != Some(s.season_number)) {
                dropped.insert("Date corrections and hidden episodes outside a season entry's own season were left out.");
            }
            let (dates, hidden_episodes) = details(Some(s.season_number));
            TemplateEntry { season: key(s.source_id), number: Some(s.season_number), first: s.first_episode, last: s.last_episode, name: own_name(own), hidden, dates, hidden_episodes, ..Default::default() }
        }
        Node::Item(i) => item_entry(v, i, keys),
        Node::Group(g) => {
            let name = own_name(own);
            if own.and_then(|o| o.display_name.as_ref()).is_some_and(|n| !n.trim().is_empty() && *n != g.name) {
                dropped.insert("A group's display name is saved as the group's name.");
            }
            let kind = match g.kind {
                GroupKind::Category => "category",
                GroupKind::Arc => "arc",
                GroupKind::Era => "era",
                GroupKind::VirtualSeason => "virtualSeason",
            };
            TemplateEntry { group: Some(name.unwrap_or_else(|| g.name.clone())), kind: Some(kind.into()), items: Some(g.children.iter().map(|c| item_entry(v, c, keys)).collect()), hidden, ..Default::default() }
        }
    }
}

fn item_entry(v: &View, node: &ItemNode, keys: &HashMap<Id, String>) -> TemplateEntry {
    let own = own_section(v, node.id);
    let anchor = node.anchor.and_then(|a| {
        Some(TemplateAnchor { series: keys.get(&a.source_id)?.clone(), season: a.season, episode: a.episode, placement: (a.placement == Placement::Before).then(|| "before".into()) })
    });
    let date = v.entry_overrides.iter().find(|e| e.key.node_id == node.id && e.key.season.is_none() && e.date.is_some()).and_then(|e| e.date);
    TemplateEntry {
        item: keys.get(&node.source_id).cloned(),
        category: CATEGORIES.iter().find(|(_, c)| *c == node.category).map(|(n, _)| n.to_string()),
        anchor,
        name: own_name(own),
        hidden: own.is_some_and(|o| o.hidden),
        date: date.map(|d| d.day().to_string()),
        ..Default::default()
    }
}

fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.nfd().flat_map(char::to_lowercase) {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') && !is_combining_mark(c) {
            out.push('-');
        }
    }
    let out = out.trim_matches('-');
    let out = out[..out.len().min(32)].trim_end_matches('-');
    if out.is_empty() { "title".into() } else { out.into() }
}

fn unique(key: String, taken: &[(Id, String)]) -> String {
    let free = |k: &str| taken.iter().all(|(_, t)| t != k);
    if free(&key) {
        return key;
    }
    (2..).map(|i| format!("{key}-{i}")).find(|k| free(k)).unwrap_or(key)
}
