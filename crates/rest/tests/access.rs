//! What a user gets to see, against a server that leaks as Ferrofin 1.6.0 does.
mod common;
use common::*;
use franchise_core::browse::{Browser, Library};
use franchise_core::model::Franchise;
use franchise_core::{Error, ErrorKind, Id};
use franchise_rest::{Cache, UserLibrary};

fn timeline(server: &Server, cache: &Cache, user: Id, doc: &Franchise) -> Result<Vec<(String, bool)>, Error> {
    let library = UserLibrary::new(cache, server, user)?;
    library.prefetch(doc)?;
    let page = Browser::new(&library, doc, library.timelines())?.timeline(Id(10), None, 0, 200, None)?;
    assert_eq!(page.total_record_count, page.items.len());
    Ok(page.items.into_iter().filter_map(|e| e.item).map(|i| (i.name().unwrap().to_owned(), i.played())).collect())
}

fn names(entries: Result<Vec<(String, bool)>, Error>) -> Vec<String> {
    entries.unwrap().into_iter().map(|e| e.0).collect()
}

const ALL: [&str; 9] = ["Main 1x1", "Main 1x2", "Film", "Main 1x3", "Main 0x1", "Main 1x4", "Next 0x1", "Next 1x1", "Next 1x2"];
const SHOWN: [&str; 5] = ["Main 1x1", "Main 1x2", "Main 1x3", "Main 0x1", "Main 1x4"];

#[test]
fn everyone_gets_their_own_part_in_order_with_watched_state() {
    let (server, cache, doc) = (Server::new(), Cache::new("t".into()), franchise());
    server.played.borrow_mut().push(FILM);
    let all = timeline(&server, &cache, ADMIN, &doc).unwrap();
    assert_eq!(all.iter().map(|e| e.0.as_str()).collect::<Vec<_>>(), ALL);
    assert_eq!(all.iter().filter(|e| e.1).map(|e| e.0.as_str()).collect::<Vec<_>>(), ["Film"]);
    assert_eq!(names(timeline(&server, &cache, RESTRICTED, &doc)), SHOWN);
}

#[test]
fn a_hidden_item_is_never_even_asked_for_by_id_with_the_users_name() {
    let (server, cache, doc) = (Server::new(), Cache::new("t".into()), franchise());
    timeline(&server, &cache, ADMIN, &doc).unwrap();
    let library = UserLibrary::new(&cache, &server, RESTRICTED).unwrap();
    server.requests();
    let hidden = [NEXT, FILM, Id(NEXT.0 + 1), Id(NEXT.0 + 0x11)];
    assert!(library.describe(&hidden).unwrap().is_empty() && library.labels(&hidden).unwrap().is_empty());
    assert_eq!(server.requests(), Vec::<String>::new());
    for id in hidden {
        assert_eq!(library.can_see(id), Ok(false));
    }
    assert!(library.episodes(NEXT).unwrap().is_empty() && library.seasons(NEXT).unwrap().is_empty() && library.season_items(NEXT).unwrap().is_empty());
    assert!(library.libraries_of(NEXT).unwrap().is_empty());
    assert_eq!(library.libraries_of(MAIN), Ok(vec![SHOWS]));
}

#[test]
fn a_change_of_access_applies_at_once_without_an_event() {
    let (server, cache, doc) = (Server::new(), Cache::new("t".into()), franchise());
    assert_eq!(names(timeline(&server, &cache, ADMIN, &doc)), ALL);
    server.access.borrow_mut().insert(ADMIN, vec![SHOWS]);
    assert_eq!(names(timeline(&server, &cache, ADMIN, &doc)), SHOWN);
    server.access.borrow_mut().insert(RESTRICTED, vec![MORE]);
    assert_eq!(names(timeline(&server, &cache, RESTRICTED, &doc)), ["Film", "Next 0x1", "Next 1x1", "Next 1x2"]);
    // A disabled user, and one the server does not know.
    server.access.borrow_mut().insert(RESTRICTED, vec![]);
    for user in [RESTRICTED, Id(0xbad)] {
        assert_eq!(timeline(&server, &cache, user, &doc), Err(Error::not_found()));
    }
}

#[test]
fn a_cached_page_needs_two_requests_and_a_library_change_reads_again() {
    let (server, cache, doc) = (Server::new(), Cache::new("t".into()), franchise());
    timeline(&server, &cache, ADMIN, &doc).unwrap();
    server.requests();
    server.items.borrow_mut().push(episode(MAIN, "Main", SHOWS, 1, 5, "2001-01-01T00:00:00.0000000Z"));
    server.played.borrow_mut().push(FILM);
    let cached = timeline(&server, &cache, ADMIN, &doc).unwrap();
    assert_eq!((cached.len(), cached[2].1), (9, true)); // watched state is never cached
    let paths: Vec<_> = server.requests().iter().map(|r| r.split('?').next().unwrap().to_owned()).collect();
    assert_eq!(paths, [format!("/Users/{ADMIN}"), "/Items".into()]);
    cache.library_changed();
    assert_eq!(names(timeline(&server, &cache, ADMIN, &doc))[5..7], ["Main 1x4", "Main 1x5"]);
}

#[test]
fn an_episode_with_a_new_id_is_found_by_its_provider_id_at_its_old_path() {
    let (server, cache, mut doc) = (Server::new(), Cache::new("t".into()), franchise());
    doc.sources[3].reference.last_item_id = Id(0xdead);
    assert_eq!(names(timeline(&server, &cache, RESTRICTED, &doc)), SHOWN);
    // At another path it is not taken over silently.
    doc.revision += 1;
    doc.sources[3].reference.path = Some("/elsewhere".into());
    assert!(!names(timeline(&server, &cache, RESTRICTED, &doc)).contains(&"Main 0x1".to_owned()));
}

#[test]
fn a_refused_key_is_reported_and_nothing_is_kept_from_it() {
    let (server, cache, doc) = (Server::new(), Cache::new("t".into()), franchise());
    for status in [401, 403, 500] {
        server.status.set(status);
        let error = timeline(&server, &cache, ADMIN, &doc).unwrap_err();
        assert_eq!((error.kind, error.status()), (ErrorKind::Unavailable, 502));
    }
    server.status.set(200);
    assert_eq!(names(timeline(&server, &cache, ADMIN, &doc)), ALL);
}
