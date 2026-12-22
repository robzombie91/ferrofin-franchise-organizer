//! Reference resolution: the port of the C# plugin's ReferenceResolverTests.
mod common;
use common::{id, Lib};
use franchise_core::model::{MediaKind, MediaRef};
use franchise_core::resolve::{resolve, MediaItem, Resolution};
use franchise_core::Id;
use std::collections::BTreeMap;
use std::rc::Rc;

fn item(path: &str, ids: &[(&str, &str)]) -> MediaItem {
    let provider_ids: BTreeMap<String, String> = ids.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    MediaItem { id: id(), kind: MediaKind::Series, name: "Kai".into(), path: Some(path.into()), provider_ids, year: None }
}

fn reference(i: &MediaItem) -> MediaRef {
    MediaRef { kind: i.kind, last_item_id: i.id, path: i.path.clone(), provider_ids: i.provider_ids.clone(), title: Some(i.name.clone()), year: None }
}

#[derive(Debug, PartialEq)]
enum Is {
    Resolved(Id),
    Ambiguous(usize),
    Candidate(Id),
    Missing,
}

fn check(library: &[&MediaItem], r: &MediaRef) -> Is {
    let lib = Lib { media: library.iter().map(|i| Rc::new((*i).clone())).collect(), ..Lib::default() };
    match resolve(&lib, r).unwrap() {
        Resolution::Resolved(i) => Is::Resolved(i.id),
        Resolution::Ambiguous(c) => Is::Ambiguous(c.len()),
        Resolution::ReplacementCandidate(i) => Is::Candidate(i.id),
        Resolution::Missing => Is::Missing,
    }
}

const TVDB: &[(&str, &str)] = &[("Tvdb", "1")];

#[test]
fn the_cached_id_wins_while_identity_and_path_match_even_over_a_duplicate() {
    let (a, copy) = (item("/media/tv/Kai", &[("Tvdb", "1"), ("Imdb", "tt1")]), item("/media/other/Kai", TVDB));
    assert_eq!(check(&[&copy, &a], &reference(&a)), Is::Resolved(a.id));
}

/// An independent copy never silently replaces the selected series.
#[test]
fn an_existing_copy_is_only_offered_when_the_original_disappears() {
    let (a, copy) = (item("/media/tv/Kai", TVDB), item("/media/other/Kai", TVDB));
    let r = reference(&a);
    assert_eq!(check(&[&copy], &r), Is::Candidate(copy.id));
    assert_eq!(check(&[&copy, &a], &r), Is::Resolved(a.id));
}

#[test]
fn a_new_id_at_the_original_path_is_recovered_despite_copies_elsewhere() {
    let r = reference(&item("/media/Kai", TVDB));
    let (back, one, two) = (item("/media/Kai", TVDB), item("/media/1/Kai", TVDB), item("/media/2/Kai", TVDB));
    assert_eq!(check(&[&back], &r), Is::Resolved(back.id));
    assert_eq!(check(&[&one, &two, &back], &r), Is::Resolved(back.id));
    assert_eq!(check(&[&back, &item("/media/Kai", TVDB)], &r), Is::Ambiguous(2));
}

#[test]
fn a_contradicting_item_at_the_stored_path_is_ambiguous_and_no_copy_is_chosen() {
    let r = reference(&item("/media/Kai", &[("Tvdb", "1"), ("Tmdb", "2")]));
    let (changed, copy) = (item("/media/Kai", &[("Tvdb", "1"), ("Tmdb", "3")]), item("/media/other/Kai", &[("Tvdb", "1"), ("Tmdb", "2")]));
    assert_eq!(check(&[&changed, &copy], &r), Is::Ambiguous(2));
}

#[test]
fn any_other_path_needs_approval() {
    let a = item("/media/Kai", TVDB);
    let r = reference(&a);
    let moved = MediaItem { path: Some("/media/kai".into()), ..a.clone() };
    assert_eq!(check(&[&moved], &r), Is::Candidate(a.id));
    let back = item("/media/Kai", TVDB);
    assert_eq!(check(&[&moved, &back], &r), Is::Resolved(back.id));
    for path in [Some("/media/kai"), Some("/media/Kai/"), None] {
        let r = MediaRef { last_item_id: id(), path: path.map(Into::into), ..r.clone() };
        assert_eq!(check(&[&a], &r), Is::Candidate(a.id));
    }
}

#[test]
fn a_changed_kind_or_identity_at_the_cached_id_is_rejected() {
    let a = item("/media/Kai", TVDB);
    let r = reference(&a);
    let other = |ids: &[(&str, &str)]| MediaItem { id: a.id, ..item("/media/Kai", ids) };
    assert_eq!(check(&[&other(&[("Tvdb", "999")])], &r), Is::Missing);
    assert_eq!(check(&[&other(&[])], &r), Is::Missing);
    assert_eq!(check(&[&MediaItem { kind: MediaKind::Movie, ..a.clone() }], &r), Is::Missing);
    let moved = item("/media/moved", TVDB);
    assert_eq!(check(&[&other(&[("Tvdb", "999")]), &moved], &r), Is::Candidate(moved.id));
    assert_eq!(check(&[], &r), Is::Missing);
}

#[test]
fn several_candidates_or_a_conflicting_id_are_ambiguous() {
    let r = reference(&item("/media/old", &[("Tvdb", "1"), ("Tmdb", "2")]));
    assert_eq!(check(&[&item("/a", TVDB), &item("/b", &[("Tmdb", "2")])], &r), Is::Ambiguous(2));
    assert_eq!(check(&[&item("/a", &[("Tvdb", "1"), ("Tmdb", "3")])], &r), Is::Ambiguous(1));
}

#[test]
fn a_reference_without_provider_ids_needs_the_exact_path() {
    let a = item("/media/Home", &[]);
    let r = MediaRef { last_item_id: id(), ..reference(&a) };
    assert_eq!(check(&[&a], &r), Is::Resolved(a.id));
    assert_eq!(check(&[&a], &MediaRef { path: Some("/media/home".into()), ..r }), Is::Missing);
}

/// A template title kept as missing has no earlier item it could be confused with.
#[test]
fn a_never_matched_reference_takes_its_one_verified_match() {
    let a = item("/media/Kai", TVDB);
    let r = MediaRef { last_item_id: Id::default(), path: None, ..reference(&a) };
    assert_eq!(check(&[&a], &r), Is::Resolved(a.id));
    assert_eq!(check(&[&a, &item("/b", TVDB)], &r), Is::Ambiguous(2));
}
