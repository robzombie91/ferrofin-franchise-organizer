//! Sections, pages, outline and next up: the parts of the C# plugin's ViewTests, EpisodeRangeTests and TimelineTests that read.
mod common;
use common::*;
use franchise_core::browse::*;
use franchise_core::model::*;
use franchise_core::timeline::Order;
use franchise_core::validate::validate;
use franchise_core::{Date, Error, ErrorKind, Id};
use serde_json::{json, Value};

fn undated(_: Option<i32>, _: i32) -> Option<Date> {
    None
}

/// Runs against the first view of a franchise.
struct World {
    lib: Lib,
    doc: Franchise,
    cache: TimelineCache,
}

impl World {
    fn new(lib: Lib, v: View) -> Self {
        let doc = lib.franchise(vec![v]);
        assert_eq!(validate(&doc), Ok(()));
        Self { lib, doc, cache: TimelineCache::default() }
    }
    fn browser(&self) -> Browser<'_, Lib> {
        Browser::new(&self.lib, &self.doc, &self.cache).unwrap()
    }
    fn view(&self) -> Id {
        self.doc.views[0].id
    }
    fn sections(&self, flat: bool) -> Vec<Section> {
        self.browser().sections(self.view(), Some(flat), 0, 1000, None).unwrap().items
    }
    fn timeline(&self) -> Vec<Id> {
        self.browser().timeline(self.view(), None, 0, 10_000, None).unwrap().items.iter().map(|e| e.item.as_ref().unwrap().id()).collect()
    }
    fn items(&self, node: Id, season: Option<i32>) -> Result<Vec<Id>, Error> {
        Ok(self.browser().items(self.view(), node, season, 0, 1000)?.items.iter().map(Item::id).collect())
    }
}

fn names(sections: &[Section]) -> Vec<&str> {
    sections.iter().map(|s| s.name.as_deref().unwrap()).collect()
}

fn numbered(n: i32) -> Vec<(Option<i32>, i32)> {
    (1..=n).map(|s| (Some(s), 3)).collect()
}

/// Kai with 7 seasons and Super with 5.
fn two_series() -> (World, Series, Series) {
    let mut lib = Lib::default();
    let kai = lib.named("Kai", &numbered(7), undated);
    let sup = lib.named("Super", &numbered(5), undated);
    let v = view(vec![series_node(kai.source), series_node(sup.source)]);
    (World::new(lib, v), kai, sup)
}

#[test]
fn flat_lists_the_seasons_of_both_series_directly_and_grouped_the_series() {
    let (w, kai, sup) = two_series();
    let (flat, grouped) = (w.sections(true), w.sections(false));
    assert_eq!(flat.len(), 12);
    assert_eq!(names(&flat)[5..9], ["Season 6", "Season 7", "Season 1", "Season 2"]);
    assert!(flat.iter().all(|s| (s.kind, s.item_count, s.episode_count) == (SectionKind::Season, Some(3), Some(3))));
    assert_eq!(names(&grouped), ["Kai", "Super"]);
    let nodes = &w.doc.views[0].nodes;
    assert_eq!(w.items(nodes[1].id(), Some(2)), Ok(sup.eps(2, 1..=3)));
    assert_eq!(w.items(nodes[0].id(), None).unwrap().len(), 7);
    assert_eq!(w.items(nodes[0].id(), Some(8)), Err(Error::not_found()));
    let page = w.browser().sections(w.view(), Some(true), 5, 4, None).unwrap();
    assert_eq!((page.total_record_count, page.start_index, page.items.len()), (12, 5, 4));
    assert_eq!(w.timeline()[..3], kai.eps(1, 1..=3));
}

#[test]
fn position_name_number_and_hidden_overrides_apply() {
    let (mut w, _, _) = two_series();
    let nodes: Vec<Id> = w.doc.views[0].nodes.iter().map(Node::id).collect();
    w.doc.views[0].section_overrides = vec![
        SectionOverride { display_name: Some("Resurrection of F".into()), display_number: Some(8), position: Some(0.5), ..section_override(nodes[1], Some(1)) },
        SectionOverride { hidden: true, ..section_override(nodes[0], Some(7)) },
    ];
    let sections = w.sections(true);
    assert_eq!(sections.len(), 11);
    assert_eq!(names(&sections)[4..8], ["Season 5", "Season 6", "Resurrection of F", "Season 2"]);
    let moved = &sections[6];
    assert_eq!((moved.node_id, moved.season_number, moved.native_name.as_deref(), moved.number, moved.position), (nodes[1], Some(1), Some("Season 1"), Some(8), 0.5));
    assert!(w.items(nodes[0], Some(7)).is_err());
}

#[test]
fn seasons_movies_and_groups_mix_and_keep_order() {
    let mut lib = Lib::default();
    let kai = lib.named("Kai", &numbered(2), undated);
    let [broly, ova, gone] = ["Broly", "OVA", "Gone"].map(|n| lib.movie(n, None));
    let extras = [ova, gone].map(|m| item_node(lib.source(m), None));
    let secret = group("Secret", vec![item_node(lib.source(gone), None)]);
    let v = view(vec![season(kai.source, 1, None, None), single(lib.source(broly)), season(kai.source, 2, None, None), group("Extras", extras.into()), secret.clone()]);
    lib.hidden.insert(gone);
    let w = World::new(lib, v);
    let sections = w.sections(true);
    use SectionKind::*;
    assert_eq!(sections.iter().map(|s| s.kind).collect::<Vec<_>>(), [Season, Item, Season, Group]);
    assert_eq!(names(&sections), ["Season 1", "Broly", "Season 2", "Extras"]);
    assert_eq!((sections[3].item_count, sections[3].group_kind), (Some(1), Some(GroupKind::Category)));
    assert_eq!(w.items(w.doc.views[0].nodes[3].id(), None), Ok(vec![ova]));
    assert!(w.items(secret.id(), None).is_err());
}

#[test]
fn only_what_the_user_can_see_is_listed_and_a_franchise_without_any_does_not_exist() {
    let (mut w, kai, sup) = two_series();
    w.lib.hidden.insert(sup.item);
    assert_eq!(w.sections(true).len(), 7);
    let page = w.browser().timeline(w.view(), None, 0, 200, None).unwrap();
    assert_eq!((page.total_record_count, page.items.len()), (21, 21));
    assert!(w.items(w.doc.views[0].nodes[1].id(), Some(1)).is_err());
    w.lib.hidden.insert(kai.item);
    assert_eq!(Browser::new(&w.lib, &w.doc, &w.cache).err(), Some(Error::not_found()));
}

#[test]
fn a_season_split_around_a_movie_keeps_every_episode_once_and_names_and_counts_its_parts() {
    let mut lib = Lib::default();
    let s = lib.named("Show", &[(Some(1), 6), (Some(2), 6)], undated);
    let movie = lib.movie("Movie", None);
    let v = view(vec![season(s.source, 1, Some(1), Some(3)), single(lib.source(movie)), season(s.source, 1, Some(4), None), season(s.source, 2, Some(4), Some(4)), season(s.source, 2, None, Some(3))]);
    lib.played.extend(s.eps(1, 1..=2));
    let mut w = World::new(lib, v);
    assert_eq!(w.timeline(), [s.eps(1, 1..=3), vec![movie], s.eps(1, 4..=6), vec![s.ep(2, 4)], s.eps(2, 1..=3)].concat());
    let sections = w.sections(true);
    assert_eq!(names(&sections), ["Season 1 · Episodes 1–3", "Movie", "Season 1 · Episodes 4 onwards", "Season 2 · Episode 4", "Season 2 · Episodes up to 3"]);
    assert_eq!(sections[0].native_name.as_deref(), Some("Season 1"));
    assert_eq!(w.items(sections[2].node_id, None), Ok(s.eps(1, 4..=6)));
    // The library's season says what the whole season says; each part counts its own.
    let state = |s: &Section| {
        let i = &s.item.as_ref().unwrap().0;
        (i["UserData"]["UnplayedItemCount"].clone(), i["UserData"]["Played"].clone(), i["ChildCount"].clone())
    };
    assert_eq!(state(&sections[0]), (json!(1), json!(false), json!(3)));
    assert_eq!(state(&sections[2]), (json!(3), json!(false), json!(3)));
    assert_eq!(sections[0].item.as_ref().unwrap().0["ImageTags"]["Primary"], "tag");
    w.lib.played.insert(s.ep(1, 3));
    assert_eq!(state(&w.sections(true)[0]), (json!(0), json!(true), json!(3)));
}

#[test]
fn an_anchored_movie_is_listed_in_its_season_and_not_beside_it() {
    let mut lib = Lib::default();
    let s = lib.named("Show", &[(Some(1), 3), (Some(2), 3)], undated);
    let movie = lib.movie("Movie", None);
    let v = view(vec![series_node(s.source), anchored(lib.source(movie), s.source, 1, 2, Placement::After)]);
    let mut w = World::new(lib, v);
    let node = w.doc.views[0].nodes[0].id();
    let sections = w.sections(true);
    assert_eq!(names(&sections), ["Season 1", "Season 2"]);
    assert_eq!((sections[0].item_count, sections[0].episode_count), (Some(4), Some(3)));
    assert_eq!(w.items(node, Some(1)), Ok(vec![s.ep(1, 1), s.ep(1, 2), movie, s.ep(1, 3)]));
    let outline = w.browser().outline(w.view(), None).unwrap();
    let entry = &outline.entries[2];
    assert_eq!((outline.total, entry.name.as_str(), entry.kind.as_str(), entry.section.as_deref(), entry.season), (7, "Movie", "Other", Some("Season 1"), None));
    // An episode hidden one by one leaves the listing, the counts and the timeline.
    w.doc.revision += 1;
    w.doc.views[0].entry_overrides = vec![EntryOverride { key: EntryKey { node_id: node, season: Some(2), episode: Some(1) }, date: None, hidden: true }];
    assert_eq!(w.items(node, Some(2)), Ok(s.eps(2, 2..=3)));
    assert_eq!((w.sections(true)[1].item_count, w.timeline().len()), (Some(2), 6));
}

/// Every page size reproduces the whole timeline, once each.
#[test]
fn pages_never_miss_or_repeat_an_entry_across_a_thousands_entry_timeline() {
    for order in [Order::Manual, Order::Chronological] {
        let mut lib = Lib::default();
        let shows: Vec<Series> = (0..3).map(|n| lib.named(&format!("S{n}"), &[(Some(1), 1200)], |_, e| (e * 7 % 4 != 0).then(|| day(2000 + i64::from(e / 40), 1, 1)))).collect();
        let movie = lib.movie("M", Some(day(2010, 1, 1)));
        let mut nodes: Vec<Node> = shows.iter().map(|s| series_node(s.source)).collect();
        nodes.push(anchored(lib.source(movie), shows[0].source, 1, 600, Placement::After));
        let w = World::new(lib, view(nodes));
        let read = |size: usize| {
            let (mut all, mut start) = (Vec::new(), 0);
            loop {
                let page = w.browser().timeline(w.view(), Some(order), start, size, None).unwrap();
                assert_eq!(page.total_record_count, 3601);
                if page.items.is_empty() {
                    return all;
                }
                for (i, e) in page.items.iter().enumerate() {
                    assert_eq!(e.index, start + i);
                    all.push(e.item.as_ref().unwrap().id());
                }
                start += size;
            }
        };
        let reference = read(200);
        assert_eq!(reference.iter().collect::<std::collections::HashSet<_>>().len(), 3601);
        for size in [7, 50, 199] {
            assert_eq!(read(size), reference);
        }
        assert_eq!(w.cache.len(), 1);
    }
}

#[test]
fn next_is_the_first_unplayed_entry_in_the_chosen_order() {
    let mut lib = Lib::default();
    let s = lib.named("S", &[(Some(1), 400)], |_, e| Some(day(2000, 1, 1).add_days(e.into())));
    let mut w = World::new(lib, view(vec![series_node(s.source)]));
    let next = |w: &World| w.browser().next(w.view(), None).unwrap().map(|n| (n.item.unwrap().id(), n.index, n.section_index, n.revision.is_some()));
    assert_eq!(next(&w), Some((s.ep(1, 1), 0, Some(0), true)));
    assert_eq!(*w.lib.described.borrow(), 100);
    w.lib.played.extend(s.eps(1, 1..=333));
    assert_eq!(next(&w), Some((s.ep(1, 334), 333, Some(333), true)));
    w.lib.played.extend(s.eps(1, 1..=400));
    assert_eq!(next(&w), None);
}

#[test]
fn a_change_of_the_library_or_the_franchise_refuses_later_pages_and_drops_the_cached_order() {
    let (mut w, _, _) = two_series();
    let revision = w.browser().timeline(w.view(), None, 0, 5, None).unwrap().revision;
    let read = |w: &World| w.browser().timeline(w.view(), None, 5, 5, revision.as_deref()).map(|p| p.items.len()).map_err(|e| e.kind);
    assert_eq!(read(&w), Ok(5));
    w.lib.version += 1;
    assert_eq!(read(&w), Err(ErrorKind::PreconditionFailed));
    w.lib.version -= 1;
    w.doc.revision += 1;
    assert_eq!(read(&w), Err(ErrorKind::PreconditionFailed));
}

#[test]
fn seasons_beyond_two_hundred_and_unnumbered_ones_are_listed() {
    let mut lib = Lib::default();
    let mut seasons: Vec<(Option<i32>, i32)> = (1..=450).map(|n| (Some(n), 1)).collect();
    seasons.push((None, 2));
    let s = lib.named("Long", &seasons, undated);
    let w = World::new(lib, view(vec![series_node(s.source)]));
    let page = w.browser().sections(w.view(), Some(true), 450, 10, None).unwrap();
    assert_eq!((page.total_record_count, page.items[0].season_number, page.items[0].name.as_deref()), (451, Some(-1), Some("Season Unknown")));
    assert_eq!(w.items(w.doc.views[0].nodes[0].id(), Some(-1)).unwrap().len(), 2);
}

#[test]
fn json_uses_the_names_of_the_csharp_api_and_leaves_out_nulls() {
    let mut lib = Lib::default();
    let movie = lib.movie("Movie", Some(day(2001, 2, 3)));
    let mut node = item_node(lib.source(movie), None);
    node.category = Category::Movie;
    let w = World::new(lib, view(vec![Node::Item(node.clone())]));
    let page = serde_json::to_value(w.browser().timeline(w.view(), None, 0, 10, None).unwrap()).unwrap();
    let id = movie.to_string();
    assert_eq!(page, json!({
        "Items": [{"Index": 0, "NodeId": node.id, "Kind": "Item", "Category": "Movie", "Date": "2001-02-03T00:00:00.0000000Z", "DateSource": "Jellyfin",
            "Item": {"Id": id, "Name": "Movie", "UserData": {"Played": false}}, "SectionNodeId": node.id}],
        "TotalRecordCount": 1, "StartIndex": 0, "Revision": "d1.0.0"}));
    assert_eq!(serde_json::to_value(w.browser().views(false)).unwrap(), json!([{"Id": w.view(), "Name": "v", "Presentation": "Flat", "IsDefault": true}]));
}

#[test]
fn paging_is_bounded() {
    assert_eq!(check_paging(0, 200).unwrap(), (0, 200));
    for (start, limit) in [(-1, 50), (0, 0), (0, 201), (0, -5)] {
        assert_eq!(check_paging(start, limit).unwrap_err().status(), 400);
    }
}

fn document() -> Value {
    json!({
        "schemaVersion": 3, "id": "11111111-1111-1111-1111-111111111111", "revision": 4, "name": "Saga", "collectionId": null,
        "sources": [
            {"id": "00000000-0000-0000-0000-0000000000a1", "ref": {"kind": "Series", "lastItemId": "00000000-0000-0000-0000-0000000000b1", "path": "/m/a", "providerIds": {"Tvdb": "1"}, "title": "A", "year": 2001}},
            {"id": "00000000-0000-0000-0000-0000000000a2", "ref": {"kind": "Movie", "lastItemId": "00000000-0000-0000-0000-0000000000b2", "path": null, "providerIds": {}}}],
        "views": [{"id": "00000000-0000-0000-0000-0000000000c1", "name": "Order", "presentation": "Flat", "ordering": "Manual", "sectionOverrides": [], "entryOverrides": [],
            "nodes": [
                {"type": "series", "id": "00000000-0000-0000-0000-0000000000d1", "sourceId": "00000000-0000-0000-0000-0000000000a1"},
                {"type": "item", "id": "00000000-0000-0000-0000-0000000000d2", "sourceId": "00000000-0000-0000-0000-0000000000a2", "category": "Movie",
                    "anchor": {"sourceId": "00000000-0000-0000-0000-0000000000a1", "season": 1, "episode": 2, "placement": "After"}}]}]
    })
}

#[test]
fn stored_documents_are_read_and_checked() {
    let read = |v: &Value| serde_json::from_value::<Franchise>(v.clone()).map_err(|e| e.to_string()).and_then(|d| validate(&d).map_err(Into::into).map(|()| d));
    let good = document();
    let doc = read(&good).unwrap();
    assert!(matches!(&doc.views[0].nodes[1], Node::Item(i) if i.anchor.unwrap().episode == 2));
    let node = "00000000-0000-0000-0000-0000000000d1";
    let problems = [
        ("/schemaVersion", json!(5), "unsupported schemaVersion"),
        ("/revision", json!(0), "revision must be positive"),
        ("/name", json!(" "), "invalid name"),
        ("/id", json!("00000000-0000-0000-0000-000000000000"), "id does not match file"),
        ("/views", json!([]), "between 1 and 20 views"),
        ("/views/0/hidden", json!(true), "must be visible"),
        ("/sources/0/ref/kind", json!("Movie"), "wrong kind"),
        ("/sources/0/ref/providerIds/Tvdb", json!(" "), "empty provider id"),
        ("/views/0/nodes/1/id", json!(node), "duplicate node id"),
        ("/views/0/nodes/1/sourceId", json!(node), "unknown source"),
        ("/views/0/nodes/1/anchor/episode", json!(-1), "invalid node"),
        ("/views/0/nodes/1/anchor/season", json!(10000), "invalid node"),
        ("/views/0/nodes/0/type", json!("window"), "unknown variant"),
        ("/views/0/nodes/0/colour", json!("red"), "unknown field"),
        ("/views/0/colour", json!("red"), "unknown field"),
        ("/views/0/sectionOverrides", json!([{"key": {"nodeId": node, "seasonNumber": 1}, "position": 2e6, "hidden": false}]), "invalid position"),
        ("/views/0/sectionOverrides", json!([{"key": {"nodeId": "00000000-0000-0000-0000-0000000000d2", "seasonNumber": 1}, "hidden": true}]), "unknown section"),
        ("/views/0/entryOverrides", json!([{"key": {"nodeId": node, "season": null, "episode": null}, "hidden": true}]), "wrong shape"),
        ("/views/0/entryOverrides", json!([{"key": {"nodeId": node, "season": 1, "episode": 1}, "date": "1800-01-01T00:00:00Z", "hidden": false}]), "out of range"),
    ];
    for (path, value, problem) in problems {
        let mut bad = good.clone();
        let (parent, key) = path.rsplit_once('/').unwrap();
        bad.pointer_mut(parent).unwrap()[key] = value;
        let found = read(&bad).unwrap_err();
        assert!(found.contains(problem), "{path}: {found}");
    }
}

#[test]
fn ranges_are_validated_like_episode_numbers() {
    use franchise_core::validate::valid_range;
    let cases = [(None, None, true), (Some(1), Some(12), true), (Some(5), Some(5), true), (Some(0), None, true), (None, Some(7), true), (Some(8), Some(7), false), (Some(-1), Some(3), false), (Some(1), Some(100_000), false)];
    for (first, last, valid) in cases {
        assert_eq!(valid_range(first, last), valid);
    }
}
