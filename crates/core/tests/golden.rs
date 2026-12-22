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
        lib.media.push(Rc::new(MediaItem { id: get(&m["Id"]), kind: get(&m["Kind"]), name: get(&m["Name"]), path: get(&m["Path"]), provider_ids, year: None }));
    }
    lib.names = get(&case["names"]);
    lib.dates = get(&case["dates"]);
    lib.played = get(&case["played"]);
    lib.files = get(&case["files"]);
    lib.files.values_mut().for_each(|f| *f = f.trim_start_matches("/media/").into());
    lib.dates.extend(get::<std::collections::HashMap<Id, franchise_core::Date>>(&case["seriesDates"]));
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

fn cases() -> Vec<Value> {
    let path = std::env::var("GOLDEN").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden.json").into());
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn answers_are_those_of_the_csharp_plugin() {
    let cases = cases();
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
        check("views", ask(&|b| answer(Ok(b.views(false)))), &theirs["views"]);
        for i in theirs["items"].as_array().unwrap() {
            let (node, season) = (get(&i["Node"]), get(&i["Season"]));
            check(&format!("items of {node} {season:?}"), ask(&|b| answer(b.items(view, node, season, 0, 200))), &i["Answer"]);
        }
    }
    println!("{} franchises, {compared} answers ({refused} refusals), {entries} entries", cases.len());
    assert!(entries > 1000 && refused > 10);
}

/// Both sides in one form: members sorted, nulls gone, dates and ids written alike, and ids that one side made up (they are
/// not in `known`) replaced by the order in which they appear.
fn canonical(v: &Value, known: &str) -> Value {
    fn walk(v: &Value, known: &str, made: &mut Vec<Id>) -> Value {
        match v {
            Value::Array(a) => a.iter().map(|x| walk(x, known, made)).collect(),
            Value::Object(o) => {
                let mut members: Vec<_> = o.iter().filter(|(_, v)| !v.is_null()).collect();
                members.sort_by_key(|(k, _)| *k);
                members.into_iter().map(|(k, v)| (k.clone(), walk(v, known, made))).collect()
            }
            Value::Number(n) => json!(n.as_f64()),
            Value::String(s) => {
                if let Ok(id) = s.parse::<Id>() {
                    if known.contains(&id.to_string()) || id.is_empty() {
                        return json!(id);
                    }
                    let at = made.iter().position(|m| *m == id).unwrap_or_else(|| {
                        made.push(id);
                        made.len() - 1
                    });
                    return json!(format!("new {at}"));
                }
                match s.parse::<franchise_core::Date>() {
                    Ok(d) if s.contains('T') => json!(d),
                    _ => v.clone(),
                }
            }
            other => other.clone(),
        }
    }
    walk(v, known, &mut Vec::new())
}

fn first_difference(a: &Value, b: &Value, at: String) -> Option<String> {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => x.keys().chain(y.keys()).find_map(|k| first_difference(&a[k], &b[k], format!("{at}.{k}"))),
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => x.iter().zip(y).enumerate().find_map(|(i, (p, q))| first_difference(p, q, format!("{at}[{i}]"))),
        _ => (a != b).then(|| format!("{at}\n ours: {a}\n C#:   {b}")),
    }
}

fn told<T: Serialize>(r: Result<T, Error>) -> Value {
    r.map_or_else(|e| json!({"Refused": format!("{:?}", e.kind), "Message": e.message}), |v| serde_json::to_value(v).unwrap())
}

#[test]
fn administration_is_that_of_the_csharp_plugin() {
    use franchise_core::{dates, draft, edit::Operation, json::stored, settings::*, template};
    let (mut compared, mut failures, mut problems, mut refused_templates) = (0, 0, 0, 0);
    for (n, case) in cases().iter().enumerate() {
        let lib = library(case);
        let doc: Franchise = get(&case["document"]);
        let admin = &case["admin"];
        let operations: Vec<&Value> = admin["drafts"].as_array().unwrap().iter().map(|d| &d["operations"]).collect();
        let known = format!("{}{}{}", case["media"], case["document"], json!(operations)).replace('-', "");
        let mut check = |what: String, ours: &Value, theirs: &Value| {
            let (a, b) = (canonical(ours, &known), canonical(theirs, &known));
            if let Some(d) = first_difference(&a, &b, String::new()) {
                panic!("case {n}, {what}: {d}");
            }
            compared += 1;
        };
        for (k, d) in admin["drafts"].as_array().unwrap().iter().enumerate() {
            let operations: Vec<Operation> = get(&d["operations"]);
            let applied = draft::apply(&lib, doc.clone(), &operations, get(&d["skip"])).unwrap();
            check(format!("draft {k} failures"), &json!(applied.failures), &d["failures"]);
            check(format!("draft {k} document"), &stored(&applied.document), &d["document"]);
            check(format!("draft {k} validity"), &json!(applied.invalid), &d["invalid"]);
            failures += applied.failures.len();
            if applied.invalid.is_none() {
                let own = draft::diagnose(&lib, Some(&lib), &applied.document).unwrap();
                problems += own.len();
                check(format!("draft {k} problems"), &json!(own), &d["problems"]);
                check(format!("draft {k} problems for a key"), &json!(draft::diagnose(&lib, None::<&Lib>, &applied.document).unwrap()), &d["keyProblems"]);
            }
        }
        let changed: Franchise = get(&admin["changed"]);

        let d = &admin["dates"];
        let (cache, view, query) = (TimelineCache::default(), get(&d["view"]), get::<dates::Query>(&d["query"]));
        if let (Ok(old), Ok(new)) = (Browser::new(&lib, &doc, &cache), Browser::new(&lib, &changed, &cache)) {
            let start = d["query"]["startIndex"].as_u64().unwrap() as usize;
            check("dates".into(), &told(dates::report(&lib, (&doc, &old), (&doc, &old), view, &dates::Query::default(), 0, 200)), &d["same"]);
            check("dates of a draft".into(), &told(dates::report(&lib, (&doc, &old), (&changed, &new), view, &query, start, 40)), &d["report"]);
        }

        let t = &admin["template"];
        let exported = template::export(&changed);
        check("template".into(), &told(exported.as_ref().map(|(t, w)| json!({"template": t, "warnings": w})).map_err(Clone::clone)), &t["export"]);
        if let Ok((exported, _)) = exported {
            let parsed = template::parse(&serde_json::to_string(&exported).unwrap()).unwrap();
            assert_eq!(parsed, exported);
            let into = t["into"].as_bool().unwrap().then_some(&doc);
            let mode = get(&t["mode"]);
            check("template preview".into(), &told(template::preview(&lib, &parsed, into.map(|d| (d, "\"tag\"")), mode)), &t["preview"]);
            let built = template::build(&lib, &parsed, &get::<Vec<_>>(&t["choices"]), mode, into, t["name"].as_str());
            // The C# file still says the schema and revision of what it was made from; both are set when it is stored.
            let plain = |v: &Value| {
                let mut v = v.clone();
                v.as_object_mut().map(|o| (o.shift_remove("schemaVersion"), o.shift_remove("revision")));
                v
            };
            check("template built".into(), &plain(&built.map_or_else(|e| told::<()>(Err(e)), |d| stored(&d))), &plain(&t["built"]));
            for b in t["broken"].as_array().unwrap() {
                let ours = template::parse(b["text"].as_str().unwrap()).err().map(|e| e.message);
                let theirs = b["problem"].as_str().map(str::to_owned);
                refused_templates += usize::from(theirs.is_some());
                // Why JSON itself does not fit is told in each library's own words.
                let vague = |m: &Option<String>| m.as_deref().is_some_and(|m| m.starts_with("The template could not be read"));
                assert!(ours == theirs || (vague(&ours) && vague(&theirs)), "case {n}, broken template\n ours: {ours:?}\n C#:   {theirs:?}\n{}", b["text"]);
            }
        }

        let mut settings = Settings::default();
        for (k, step) in admin["settings"].as_array().unwrap().iter().enumerate() {
            let error = if !step["defaults"].is_null() {
                settings.set_defaults(Some(get(&step["defaults"])), None)
            } else if !step["apply"].is_null() {
                let names: Vec<String> = get(&step["apply"]);
                let fields: Vec<&str> = FIELDS.into_iter().filter(|f| names.iter().any(|n| n == f)).collect();
                check(format!("setting {k} differences"), &json!(settings.differences(doc.id, &fields)), &step["differs"]);
                settings.apply_defaults(doc.id, &fields)
            } else {
                let c = &step["change"];
                let change = Change {
                    show_in_library: get(&c["showInLibrary"]), hide_originals: get(&c["hideOriginals"]), description: get(&c["description"]), sort_name: get(&c["sortName"]), display_libraries: get(&c["displayLibraries"]),
                    artwork: get(&c["artwork"]), hidden_modes: get(&c["hiddenModes"]), default_mode: get(&c["defaultMode"]), inline_viewer: get(&c["inlineViewer"]),
                };
                settings.apply(doc.id, change, None)
            };
            assert_eq!(error.err().map(|e| e.message).as_deref(), step["error"].as_str(), "case {n}, setting {k}: {step}");
            let (id, m) = (doc.id, settings.modes(doc.id));
            let state = json!({"shows": settings.shows_card(id), "hides": settings.hides_originals(id), "description": settings.description(id), "sort": settings.sort_name(id), "libraries": settings.display_libraries(id).iter().map(|l| l.id).collect::<Vec<_>>(),
                "hidden": m.hidden, "default": m.default, "viewer": settings.inline_viewer(id), "poster": settings.artwork(id).poster_source_id, "defaults": stored(&settings.defaults())});
            check(format!("setting {k}"), &state, &step["state"]);
            // What is written reads back as the same.
            assert_eq!(stored(&get::<Settings>(&stored(&settings))), stored(&settings));
        }
    }
    println!("{compared} answers, {failures} refused operations, {problems} problems, {refused_templates} refused templates");
    // The cases have to hold something to compare.
    let least = 2 * cases().len();
    assert!(failures > least && problems > least && refused_templates > least);
}
