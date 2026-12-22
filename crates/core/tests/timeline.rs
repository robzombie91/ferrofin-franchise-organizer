//! Ordering semantics: the port of the C# plugin's TimelineTests, and the engine part of EpisodeRangeTests.
mod common;
use common::*;
use franchise_core::model::*;
use franchise_core::timeline::*;
use franchise_core::{Date, Id};
use Order::*;

fn weekly(season: Option<i32>, episode: i32) -> Option<Date> {
    Some(day(2000 + i64::from(season.unwrap_or(0)), 1, 1).add_days(i64::from(episode) * 7))
}

fn undated(_: Option<i32>, _: i32) -> Option<Date> {
    None
}

const S1: Option<i32> = Some(1);
const S2: Option<i32> = Some(2);

fn sources(entries: &[Entry]) -> Vec<DateSource> {
    entries.iter().map(|e| e.source).collect()
}

fn entry_override(node_id: Id, season: Option<i32>, episode: Option<i32>, date: Option<Date>, hidden: bool) -> EntryOverride {
    EntryOverride { key: EntryKey { node_id, season, episode }, date, hidden }
}

#[test]
fn manual_order_is_nodes_then_seasons_then_episodes() {
    let mut lib = Lib::default();
    let a = lib.series(&[(S1, 2), (S2, 2)], weekly);
    let b = lib.series(&[(S1, 2)], weekly);
    let v = view(vec![series_node(a.source), series_node(b.source)]);
    assert_eq!(ids(&build(&v, Manual, &lib)), [a.eps(1, 1..=2), a.eps(2, 1..=2), b.eps(1, 1..=2)].concat());
}

#[test]
fn chronological_interleaves_series_and_places_a_movie_between_individual_episodes() {
    let mut lib = Lib::default();
    let a = lib.series(&[(S1, 4)], |_, e| Some(day(2009, e.into(), 1)));
    let b = lib.series(&[(S1, 2)], |_, e| Some(day(2009, 1 + i64::from(e), 16)));
    let movie = lib.movie("m", Some(day(2009, 2, 20)));
    let v = view(vec![series_node(a.source), series_node(b.source), single(lib.source(movie))]);
    let entries = build(&v, Chronological, &lib);
    assert_eq!(ids(&entries), [a.ep(1, 1), a.ep(1, 2), b.ep(1, 1), movie, a.ep(1, 3), b.ep(1, 2), a.ep(1, 4)]);
    assert!(entries.iter().all(|e| e.source == DateSource::Jellyfin));
}

#[test]
fn identical_dates_break_by_node_order_then_season_and_episode() {
    let mut lib = Lib::default();
    let same = |_: Option<i32>, _: i32| Some(day(2010, 1, 1));
    let a = lib.series(&[(S1, 2)], same);
    let b = lib.series(&[(S1, 2)], same);
    let one = view(vec![series_node(a.source), series_node(b.source)]);
    let two = view(vec![series_node(b.source), series_node(a.source)]);
    assert_eq!(ids(&build(&one, Chronological, &lib)), [a.eps(1, 1..=2), b.eps(1, 1..=2)].concat());
    assert_eq!(ids(&build(&two, Chronological, &lib)), [b.eps(1, 1..=2), a.eps(1, 1..=2)].concat());
    let (x, y) = (lib.movie("x", Some(day(2011, 1, 1))), lib.movie("y", Some(day(2011, 1, 1))));
    let both = view(vec![single(lib.source(x)), single(lib.source(y))]);
    assert_eq!(ids(&build(&both, Chronological, &lib)), [x, y]);
}

#[test]
fn movie_only_views_keep_every_movie_in_both_orders() {
    let mut lib = Lib::default();
    let dates = [Some(day(2006, 3, 1)), Some(day(2000, 5, 5)), Some(day(2012, 9, 9)), None];
    let [returns, beginning, end, none] = dates.map(|d| lib.movie("m", d));
    let v = view([returns, beginning, end, none].map(|m| single(lib.source(m))).into());
    assert_eq!(ids(&build(&v, Manual, &lib)), [returns, beginning, end, none]);
    assert_eq!(ids(&build(&v, Chronological, &lib)), [beginning, returns, end, none]);
}

#[test]
fn missing_dates_inherit_from_neighbours_and_undated_entries_go_last() {
    let mut lib = Lib::default();
    let a = lib.series(&[(S1, 5)], |_, e| match e {
        2 => Some(day(2010, 1, 1)),
        5 => Some(day(2010, 6, 1)),
        _ => None,
    });
    let b = lib.series(&[(S1, 1)], |_, _| Some(day(2010, 3, 1)));
    let c = lib.series(&[(S1, 2)], undated);
    let movie = lib.movie("m", None);
    let v = view(vec![series_node(a.source), series_node(b.source), series_node(c.source), single(lib.source(movie))]);
    let entries = build(&v, Chronological, &lib);
    assert_eq!(ids(&entries), [a.eps(1, 1..=4), vec![b.ep(1, 1), a.ep(1, 5)], c.eps(1, 1..=2), vec![movie]].concat());
    assert_eq!(sources(&entries[..4]), [DateSource::Inherited, DateSource::Jellyfin, DateSource::Inherited, DateSource::Inherited]);
    assert_eq!(sources(&entries[6..]), [DateSource::None; 3]);
}

#[test]
fn date_overrides_correct_chronology_and_hidden_episodes_disappear() {
    let mut lib = Lib::default();
    let a = lib.series(&[(S1, 3)], |_, e| Some(day(2010 + i64::from(e), 1, 1)));
    let movie = lib.movie("m", Some(day(2012, 6, 1)));
    let (node, movie_node) = (series_node(a.source), single(lib.source(movie)));
    let overrides = vec![
        entry_override(node.id(), S1, Some(1), Some(day(2020, 1, 1)), false),
        entry_override(node.id(), S1, Some(3), None, true),
        entry_override(movie_node.id(), None, None, Some(day(2010, 6, 1)), false),
    ];
    let v = View { entry_overrides: overrides, ..view(vec![node, movie_node]) };
    let entries = build(&v, Chronological, &lib);
    assert_eq!(ids(&entries), [movie, a.ep(1, 2), a.ep(1, 1)]);
    assert_eq!(sources(&entries), [DateSource::Override, DateSource::Jellyfin, DateSource::Override]);
    assert!(!ids(&build(&v, Manual, &lib)).contains(&a.ep(1, 3)));
}

#[test]
fn an_anchored_item_sits_between_individual_episodes() {
    for (placement, at) in [(Placement::After, 2), (Placement::Before, 1)] {
        let mut lib = Lib::default();
        let a = lib.series(&[(S1, 4)], weekly);
        let b = lib.series(&[(S1, 1)], weekly);
        let movie = lib.movie("m", Some(day(2030, 1, 1)));
        let v = view(vec![series_node(a.source), series_node(b.source), anchored(lib.source(movie), a.source, 1, 2, placement)]);
        let entries = ids(&build(&v, Manual, &lib));
        assert_eq!(entries.iter().position(|e| *e == movie), Some(at));
        assert_eq!((entries.len(), entries[4], entries[5]), (6, a.ep(1, 4), b.ep(1, 1)));
    }
}

#[test]
fn anchors_use_numbers_so_a_missing_episode_still_places_the_item() {
    let mut lib = Lib::default();
    let a = lib.series(&[(S1, 5)], weekly);
    lib.remove(a.item, a.ep(1, 3));
    let movie = lib.movie("m", None);
    let source = lib.source(movie);
    let v = view(vec![series_node(a.source), anchored(source, a.source, 1, 3, Placement::After)]);
    assert_eq!(ids(&build(&v, Manual, &lib)), [a.ep(1, 1), a.ep(1, 2), movie, a.ep(1, 4), a.ep(1, 5)]);
    // A season that does not exist has no host: the item keeps its own place, after the series.
    let late = view(vec![series_node(a.source), anchored(source, a.source, 9, 1, Placement::After)]);
    assert_eq!(ids(&build(&late, Manual, &lib)).last(), Some(&movie));
}

#[test]
fn anchored_items_keep_their_place_in_chronological_order_and_own_dates_win() {
    let mut lib = Lib::default();
    let a = lib.series(&[(S1, 4)], |_, e| Some(day(2010, e.into(), 1)));
    let (undated, dated) = (lib.movie("u", None), lib.movie("d", Some(day(2010, 4, 15))));
    let nodes = [undated, dated].map(|m| anchored(lib.source(m), a.source, 1, 2, Placement::After));
    let v = view([vec![series_node(a.source)], nodes.into()].concat());
    let entries = build(&v, Chronological, &lib);
    assert_eq!(ids(&entries), [a.ep(1, 1), a.ep(1, 2), undated, a.ep(1, 3), a.ep(1, 4), dated]);
    assert_eq!(entries[2].source, DateSource::Inherited);
}

#[test]
fn items_without_an_eligible_host_stand_alone() {
    let mut lib = Lib::default();
    let a = lib.series(&[(S1, 2), (S2, 2)], weekly);
    let other = lib.series(&[(S1, 1)], weekly);
    let movie = lib.movie("m", None);
    let (series, item) = (series_node(a.source), anchored(lib.source(movie), a.source, 2, 1, Placement::After));
    let hide = SectionOverride { hidden: true, ..section_override(series.id(), S2) };
    let hidden = View { section_overrides: vec![hide], ..view(vec![series, item.clone()]) };
    assert_eq!(ids(&build(&hidden, Manual, &lib)), [a.ep(1, 1), a.ep(1, 2), movie]);
    let standalone = view(vec![series_node(other.source), item]);
    assert_eq!(ids(&build(&standalone, Manual, &lib)), [other.ep(1, 1), movie]);
}

#[test]
fn conflicting_positions_are_resolved_by_node_order_then_season_and_decimals_are_exact() {
    let mut lib = Lib::default();
    let kai = lib.series(&[(S1, 1), (S2, 1), (Some(3), 1)], weekly);
    let sup = lib.series(&[(S1, 1), (S2, 1)], weekly);
    let (k, s) = (series_node(kai.source), series_node(sup.source));
    let at = |season, position| SectionOverride { position: Some(position), ..section_override(s.id(), season) };
    let with = |overrides: Vec<SectionOverride>| ids(&build(&View { section_overrides: overrides, ..view(vec![k.clone(), s.clone()]) }, Manual, &lib));
    let kais = vec![kai.ep(1, 1), kai.ep(2, 1), kai.ep(3, 1)];
    let supers = vec![sup.ep(1, 1), sup.ep(2, 1)];
    assert_eq!(with(vec![at(S1, 0.0)]), [kais.clone(), supers.clone()].concat());
    // 0.1 + 0.2 is not 0.3 in floating point; the position is, and ties with it.
    assert_eq!(with(vec![at(S1, 0.1 + 0.2), at(S2, 0.3)]), [kais.clone(), supers.clone()].concat());
    assert_eq!(with(vec![at(S2, -0.5), at(S1, -0.5)]), [supers, kais].concat());
}

#[test]
fn unnumbered_seasons_are_kept_and_ordered_after_numbered_ones() {
    let mut lib = Lib::default();
    let a = lib.series(&[(None, 2), (S1, 1), (Some(0), 1)], undated);
    let entries = build(&view(vec![series_node(a.source)]), Manual, &lib);
    assert_eq!(ids(&entries), [a.ep(0, 1), a.ep(1, 1), a.ids[&(None, 1)], a.ids[&(None, 2)]]);
    assert_eq!(entries.iter().map(|e| e.season_key.unwrap()).collect::<Vec<_>>(), [0, 1, -1, -1]);
    assert!(season_order(9999) < season_order(-1) && season_order(-1) < season_order(-2));
}

#[test]
fn an_item_in_several_places_appears_once() {
    let mut lib = Lib::default();
    let a = lib.series(&[(S1, 3)], weekly);
    let v = view(vec![series_node(a.source), single(lib.source(a.ep(1, 2)))]);
    assert_eq!(build(&v, Manual, &lib).len(), 3);
}

#[test]
fn sources_the_user_cannot_see_are_left_out() {
    let mut lib = Lib::default();
    let a = lib.series(&[(S1, 2)], weekly);
    let b = lib.series(&[(S1, 2)], weekly);
    lib.hidden.insert(b.item);
    let v = view(vec![series_node(a.source), series_node(b.source)]);
    assert_eq!(ids(&build(&v, Chronological, &lib)), a.eps(1, 1..=2));
}

#[test]
fn the_order_does_not_depend_on_the_order_the_library_returns_episodes_in() {
    for order in [Manual, Chronological] {
        let mut lib = Lib::default();
        let date = |_: Option<i32>, e: i32| Some(day(2010, 1 + i64::from(e % 3), 1 + i64::from(e % 5)));
        let a = lib.series(&[(S1, 30), (S2, 30)], date);
        let b = lib.series(&[(S1, 30)], date);
        let movie = lib.movie("m", Some(day(2010, 2, 3)));
        let v = view(vec![series_node(a.source), series_node(b.source), anchored(lib.source(movie), a.source, 1, 10, Placement::Before)]);
        let baseline = ids(&build(&v, order, &lib));
        for seed in 1..=5 {
            lib.shuffle(seed);
            assert_eq!(ids(&build(&v, order, &lib)), baseline);
        }
        assert_eq!(baseline.len(), 91);
    }
}

#[test]
fn a_multi_episode_file_belongs_to_the_range_of_its_first_number_and_carries_its_anchors() {
    let mut lib = Lib::default();
    let s = lib.series(&[(S1, 6)], undated);
    lib.episode_mut(s.item, s.ep(1, 3)).episode_end = Some(4);
    lib.remove(s.item, s.ep(1, 4));
    let (first, second) = (season(s.source, 1, None, Some(3)), season(s.source, 1, Some(4), None));
    let entries = build(&view(vec![first.clone(), second.clone()]), Manual, &lib);
    assert_eq!(ids(&entries), [1, 2, 3, 5, 6].map(|e| s.ep(1, e)));
    assert_eq!(entries.iter().map(|e| e.section_node_id == first.id()).collect::<Vec<_>>(), [true, true, true, false, false]);
    // "Before 4" goes before the file that covers 3 and 4, "after 3" after it.
    let movie = lib.movie("m", None);
    let source = lib.source(movie);
    for (episode, placement, at) in [(4, Placement::Before, 2), (3, Placement::After, 3)] {
        let v = view(vec![series_node(s.source), anchored(source, s.source, 1, episode, placement)]);
        assert_eq!(ids(&build(&v, Manual, &lib)).iter().position(|e| *e == movie), Some(at));
    }
}

#[test]
fn an_anchored_item_joins_the_range_that_holds_its_episode() {
    let mut lib = Lib::default();
    let s = lib.series(&[(S1, 6)], undated);
    let movie = lib.movie("m", None);
    let source = lib.source(movie);
    let (first, second, closed) = (season(s.source, 1, None, Some(3)), season(s.source, 1, Some(4), None), season(s.source, 1, Some(4), Some(5)));
    let before4 = anchored(source, s.source, 1, 4, Placement::Before);
    let entries = build(&view(vec![first.clone(), second.clone(), before4]), Manual, &lib);
    assert_eq!(ids(&entries), [s.eps(1, 1..=3), vec![movie], s.eps(1, 4..=6)].concat());
    assert_eq!(entries[3].section_node_id, second.id());
    // An open range holds every later number; an anchor that no range holds joins the first entry of its season.
    for (range, host) in [(&second, &second), (&closed, &first)] {
        let after9 = anchored(source, s.source, 1, 9, Placement::After);
        let v = view(vec![first.clone(), range.clone(), after9]);
        let ctx = ViewContext::new(&v, &lib);
        assert_eq!(ctx.host(v.items().next().unwrap()).unwrap().1.id(), host.id());
    }
}

#[test]
fn overlapping_ranges_show_an_episode_once_in_the_first_entry() {
    let mut lib = Lib::default();
    let s = lib.series(&[(S1, 6)], undated);
    let v = view(vec![season(s.source, 1, Some(1), Some(4)), season(s.source, 1, Some(3), Some(6))]);
    let entries = build(&v, Manual, &lib);
    assert_eq!(ids(&entries), s.eps(1, 1..=6));
    assert_eq!(entries[3].node_id, v.nodes[0].id());
}

#[test]
fn a_range_uses_the_files_first_number_and_leaves_unnumbered_episodes_to_whole_seasons() {
    let node = |first_episode, last_episode| SeasonNode { id: id(), source_id: id(), season_number: 1, first_episode, last_episode };
    assert!(node(None, None).includes(None) && !node(Some(3), Some(5)).includes(None));
    assert_eq!([2, 3, 4, 5, 6].map(|n| node(Some(3), Some(5)).includes(Some(n))), [false, true, true, true, false]);
    assert!(node(Some(4), None).includes(Some(99)) && !node(None, Some(4)).includes(Some(5)));
}
