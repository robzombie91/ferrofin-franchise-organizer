//! The Rust port against the C# plugin itself: random franchises and libraries, with the answers its ViewBrowser gave,
//! serialized as Jellyfin's API would. See dev/golden/GoldenExport.cs. GOLDEN names another file.
mod common;
use common::Lib;
use franchise_core::browse::*;
use franchise_core::model::*;
use franchise_core::resolve::MediaItem;
use franchise_core::timeline::*;
use franchise_core::validate::validate;
use franchise_core::{Error, Id};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::rc::Rc;

fn get<T: DeserializeOwned>(v: &Value) -> T {
    serde_json::from_value(v.clone()).unwrap()
}

fn library(case: &Value) -> Lib {
    let mut lib = Lib::default();
    for m in case["media"].as_array().unwrap() {
        let provider_ids = BTreeMap::from([("Tvdb".into(), get(&m["Tvdb"]))]);
        lib.media.push(Rc::new(MediaItem { id: get(&m["Id"]), kind: get(&m["Kind"]), name: get(&m["Name"]), path: get(&m["Path"]), provider_ids }));
    }
    lib.names = get(&case["names"]);
    lib.dates = get(&case["dates"]);
    lib.played = get(&case["played"]);
    let visible: std::collections::HashSet<Id> = get(&case["visible"]);
    lib.hidden = lib.names.keys().filter(|i| !visible.contains(i)).copied().collect();
    for (id, s) in case["series"].as_object().unwrap() {
        let id: Id = id.parse().unwrap();
        for season in s["Seasons"].as_array().unwrap() {
            let info = SeasonInfo { id: get(&season["Id"]), number: get(&season["IndexNumber"]) };
            lib.names.insert(info.id, get(&season["Name"]));
            lib.seasons.entry(id).or_default().push(info);
        }
        let episode = |e: &Value| EpisodeKey { id: get(&e["Id"]), season_id: get(&e["SeasonId"]), season: get(&e["Season"]), episode: get(&e["Episode"]), date: get(&e["Date"]), episode_end: get(&e["EpisodeEnd"]) };
        lib.episodes.insert(id, s["Episodes"].as_array().unwrap().iter().map(episode).collect());
    }
    lib
}

/// Without the parts of an item that only the fakes fill in differently and without the revision, whose text is the library's
/// own. 1 and 1.0 are the same.
fn comparable(v: &Value, inside_item: bool) -> Value {
    match v {
        Value::Array(a) => a.iter().map(|x| comparable(x, inside_item)).collect(),
        Value::Object(o) => {
            let item = inside_item || o.contains_key("UserData") || o.get("Type").is_some();
            let keep = |k: &str| !item || matches!(k, "Id" | "Name" | "IndexNumber" | "ChildCount" | "UserData" | "Played" | "UnplayedItemCount" | "PlayedPercentage");
            o.iter().filter(|(k, v)| keep(k) && *k != "Revision" && !v.is_null()).map(|(k, v)| (k.clone(), comparable(v, item))).collect()
        }
        // .NET's decimal to double differs in the last bit.
        Value::Number(n) => json!(format!("{:.12e}", n.as_f64().unwrap())),
        other => other.clone(),
    }
}

fn answer<T: Serialize>(result: Result<T, Error>) -> Value {
    match result {
        Ok(v) => serde_json::to_value(v).unwrap(),
        Err(e) => json!({ "Refused": format!("{:?}", e.kind) }),
    }
}

#[test]
fn answers_are_those_of_the_csharp_plugin() {
    let path = std::env::var("GOLDEN").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden.json").into());
    let cases: Vec<Value> = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let (mut compared, mut entries, mut refused) = (0, 0, 0);
    for (n, case) in cases.iter().enumerate() {
        let lib = library(case);
        let doc: Franchise = get(&case["document"]);
        assert_eq!(validate(&doc), Ok(()), "case {n}");
        let cache = TimelineCache::default();
        let view = doc.views[0].id;
        let ask = |f: &dyn Fn(&Browser<Lib>) -> Value| Browser::new(&lib, &doc, &cache).map_or_else(|e| answer::<()>(Err(e)), |b| f(&b));
        let mut check = |what: &str, ours: Value, theirs: &Value| {
            let (ours, theirs) = (comparable(&ours, false), comparable(theirs, false));
            assert!(ours == theirs, "case {n}, {what}\n ours: {ours}\nC#:    {theirs}");
            compared += 1;
            refused += usize::from(theirs.get("Refused").is_some());
            entries += theirs["Items"].as_array().map_or(0, Vec::len);
        };
        let theirs = &case["answers"];
        let (manual, chronological) = (Some(Order::Manual), Some(Order::Chronological));
        check("manual", ask(&|b| answer(b.timeline(view, manual, 0, 500, None))), &theirs["manual"]);
        check("chronological", ask(&|b| answer(b.timeline(view, chronological, 0, 500, None))), &theirs["chronological"]);
        check("default", ask(&|b| answer(b.timeline(view, None, 3, 7, None))), &theirs["default"]);
        check("outline", ask(&|b| answer(b.outline(view, manual))), &theirs["outline"]);
        check("next", ask(&|b| answer(b.next(view, manual))), &theirs["next"]);
        check("next chronological", ask(&|b| answer(b.next(view, chronological))), &theirs["nextChronological"]);
        check("flat", ask(&|b| answer(b.sections(view, Some(true), 0, 200, None))), &theirs["flat"]);
        check("grouped", ask(&|b| answer(b.sections(view, Some(false), 0, 200, None))), &theirs["grouped"]);
        check("views", ask(&|b| answer(Ok(b.views()))), &theirs["views"]);
        for i in theirs["items"].as_array().unwrap() {
            let (node, season) = (get(&i["Node"]), get(&i["Season"]));
            check(&format!("items of {node} {season:?}"), ask(&|b| answer(b.items(view, node, season, 0, 200))), &i["Answer"]);
        }
    }
    println!("{} franchises, {compared} answers ({refused} refusals), {entries} entries", cases.len());
    assert!(entries > 1000 && refused > 10);
}
