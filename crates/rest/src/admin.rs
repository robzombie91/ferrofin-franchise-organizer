//! The routes under `Admin/`, for administrators only: editing, settings, templates, collections and backups.

use crate::api::{decode, id, no_route, Api, Query, Request, Response};
use crate::artwork::{self, Slot};
use crate::collections::{images_of, Collections, Match, Projection, Projector};
use crate::store::{Repository, Stored};
use crate::{Fetch, Viewer};
use base64::Engine;
use franchise_core::browse::{check_paging, Browser, TimelineCache};
use franchise_core::dates::{self, report};
use franchise_core::draft::{self, Applied, Problem};
use franchise_core::edit::{empty, Access, Editor, Operation, SourceInput};
use franchise_core::json::{api, request, stored};
use franchise_core::model::*;
use franchise_core::resolve::{resolve, Resolution};
use franchise_core::settings::*;
use franchise_core::text;
use franchise_core::timeline::Order;
use franchise_core::validate::{valid_name, validate};
use franchise_core::{template, Date, Error, ErrorKind, Id, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;

pub struct Admin<'a> {
    pub api: &'a Api,
    pub fetch: &'a dyn Fetch,
    pub repository: Repository<'a>,
    pub request: &'a Request<'a>,
    pub query: Query<'a>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Presentation {
    show_in_library: Option<bool>,
    hide_originals: Option<bool>,
    description: Option<String>,
    display_library_ids: Option<Vec<Id>>,
    sort_name: Option<String>,
    poster_item_id: Option<Id>,
    backdrop_item_id: Option<Id>,
    artwork_chosen: bool,
    poster_mode: Option<String>,
    backdrop_mode: Option<String>,
    poster_upload: Option<String>,
    backdrop_upload: Option<String>,
    hidden_modes: Option<Vec<String>>,
    default_mode: Option<String>,
    inline_viewer: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct DraftRequest {
    operations: Option<Vec<Operation>>,
    view_id: Option<Id>,
    order: Option<String>,
    start_index: i64,
    limit: Option<i64>,
    skip_invalid: bool,
    include_timeline: Option<bool>,
    #[serde(rename = "baseETag")]
    base_etag: Option<String>,
    #[serde(flatten)]
    query: dates::Query,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct TemplateRequest {
    mode: template::Target,
    franchise_id: Option<Id>,
    name: Option<String>,
    choices: Option<Vec<template::Choice>>,
    confirm: Option<String>,
}

fn unknown_library(id: Id) -> Error {
    Error::invalid(format!("Library {id} does not exist."))
}

impl<'a> Admin<'a> {
    pub fn handle(&self, path: &[&str]) -> Result<Response> {
        let r = self.request;
        match (r.method, path) {
            ("GET", ["Franchises"]) => self.list(),
            ("GET", ["Franchises", "Summaries"]) => self.summaries(),
            ("POST", ["Franchises"]) => self.create(),
            ("POST", ["Franchises", "Settings", "Recheck"]) => Ok(Response::ok(&json!({}))),
            ("GET", ["Franchises", f]) => self.described(&*self.repository.require(id(f)?)?),
            ("PUT", ["Franchises", f]) => self.change(id(f)?, |viewer, doc| {
                #[derive(Default, Deserialize)]
                #[serde(default)]
                struct Body {
                    name: Option<String>,
                    sources: Option<Vec<SourceInput>>,
                }
                let b: Body = self.body()?;
                Editor(viewer).set_sources(doc.clone(), b.name.as_deref(), b.sources.as_deref())
            }),
            ("DELETE", ["Franchises", f]) => self.delete(id(f)?),
            ("POST", ["Franchises", f, "Sync"]) => self.written(id(f)?),
            (_, ["Franchises", f, "Presentation"]) => self.presentation(id(f)?),
            ("POST", ["Franchises", f, "Artwork", "Staging"]) => {
                self.repository.require(id(f)?)?;
                let (token, info) = self.api.staging.stage(r.body)?;
                Ok(Response::ok(&json!({"Token": token, "ContentType": info.content_type, "Width": info.width, "Height": info.height, "Bytes": r.body.len()})))
            }
            ("POST", ["Franchises", f, "Draft"]) => self.save_draft(id(f)?),
            ("POST", ["Franchises", f, "Draft", "Preview"]) => self.preview_draft(id(f)?),
            ("POST", ["Franchises", f, "Dates"]) => self.dates(id(f)?),
            (_, ["Franchises", f, "CollectionMetadata", rest @ ..]) => self.metadata(id(f)?, rest),
            (_, ["Franchises", f, "Views", rest @ ..]) => self.view(id(f)?, rest),
            (_, ["Settings", rest @ ..]) => self.settings(rest),
            (_, ["Templates", rest @ ..]) => self.templates(rest),
            ("GET", ["Reconciliation"]) => self.with_projector(|p| Ok(Response::ok(&p.status(p.last_report().as_ref())))),
            ("POST", ["Reconciliation"]) => self.reconcile(),
            ("POST", ["Resume"]) => {
                self.with_projector(|p| p.resume())?;
                self.reconcile()
            }
            ("POST", ["Cleanup"]) => {
                #[derive(Default, Deserialize)]
                #[serde(default)]
                struct Body {
                    confirm: bool,
                }
                if !self.body::<Body>()?.confirm {
                    return Err(Error::invalid("Cleanup requires \"confirm\": true."));
                }
                let results = self.with_projector(|p| p.cleanup())?;
                self.reconcile()?;
                Ok(Response::ok(&results))
            }
            ("GET", ["Export"]) => self.export(),
            ("POST", ["Import"]) => self.import(),
            _ => no_route(),
        }
    }

    fn body<T: serde::de::DeserializeOwned>(&self) -> Result<T> {
        request(self.request.body)
    }

    fn viewer(&self) -> Result<Viewer<'a>> {
        Viewer::new(&self.api.cache, self.fetch, self.request.user)
    }

    pub fn with_projector<T>(&self, run: impl FnOnce(&Projector) -> Result<T>) -> Result<T> {
        let lookup = crate::Lookup::new(&self.api.cache, self.fetch)?;
        run(&Projector { repository: &self.repository, collections: Collections { fetch: self.fetch }, lookup: &lookup })
    }

    fn reconcile(&self) -> Result<Response> {
        let mut log = Vec::new();
        let status = self.with_projector(|p| {
            let report = p.reconcile(&mut |line| log.push(line))?;
            Ok(p.status(Some(&report)))
        })?;
        Ok(Response { log: (!log.is_empty()).then(|| log.join(" ")), ..Response::ok(&status) })
    }

    // ---- franchises

    /// A franchise with its sources resolved. What this administrator cannot see is said to be there, and no more.
    fn describe(&self, viewer: &Viewer, franchise: &Stored) -> Result<Value> {
        let doc = &franchise.document;
        viewer.lookup.prefetch(doc)?;
        let mut sources = Vec::new();
        for s in &doc.sources {
            let found = resolve(viewer, &s.reference)?;
            let mut hidden = match found.item() {
                Some(i) => !viewer.can_see(i.id)?,
                None => false,
            };
            let mut candidates = Vec::new();
            for c in found.candidates() {
                if viewer.can_see(c.id)? {
                    candidates.push(json!({"ItemId": c.id, "Name": c.name, "Path": c.path, "ProviderIds": c.provider_ids}));
                } else {
                    hidden = true; // a stored title or path may describe it
                }
            }
            let mut source = json!({"SourceId": s.id, "Status": found.status(), "Candidates": candidates});
            if !hidden {
                source["Reference"] = api(&s.reference);
                if let Some(i) = found.item() {
                    source["ItemId"] = json!(i.id);
                }
            }
            sources.push(source);
        }
        let mut described = json!({"Id": doc.id, "Name": doc.name, "Revision": doc.revision, "ETag": franchise.etag, "Sources": sources, "Views": doc.views.iter().map(api).collect::<Vec<_>>()});
        if let Some(c) = doc.collection_id {
            described["CollectionId"] = json!(c);
        }
        Ok(described)
    }

    fn described(&self, franchise: &Stored) -> Result<Response> {
        Ok(Response::ok(&self.describe(&self.viewer()?, franchise)?).tagged(&franchise.etag))
    }

    /// After a change was stored: the collection follows, and both are told.
    fn projected(&self, id: Id) -> Result<Projection> {
        self.with_projector(|p| {
            let result = p.sync(id)?;
            if !matches!(result.status, "Failed" | "Conflict" | "Suspended") {
                let _ = p.sync_images(id);
            }
            Ok(result)
        })
    }

    fn written(&self, id: Id) -> Result<Response> {
        let projection = self.projected(id)?;
        // Syncing may have recorded the collection, which is a revision of its own.
        let now = self.repository.require(id)?;
        let franchise = self.describe(&self.viewer()?, &now)?;
        Ok(Response::ok(&json!({"Franchise": franchise, "Projection": api(&projection)})).tagged(&now.etag))
    }

    fn change(&self, id: Id, change: impl FnOnce(&Viewer, &Franchise) -> Result<Franchise>) -> Result<Response> {
        let viewer = self.viewer()?;
        self.repository.update(id, self.request.if_match, |doc| {
            viewer.lookup.prefetch(doc)?;
            change(&viewer, doc)
        })?;
        self.written(id)
    }

    fn list(&self) -> Result<Response> {
        let (start, limit) = self.query.page()?;
        let viewer = self.viewer()?;
        let all = self.repository.all()?;
        let mut page = Vec::new();
        for f in all.iter().skip(start).take(limit) {
            let mut unresolved = 0;
            viewer.lookup.prefetch(&f.document)?;
            for s in &f.document.sources {
                unresolved += usize::from(resolve(&viewer, &s.reference)?.item().is_none());
            }
            page.push(json!({"Id": f.document.id, "Name": f.document.name, "ETag": f.etag, "UnresolvedSources": unresolved}));
        }
        Ok(Response::ok(&json!({"Items": page, "TotalRecordCount": all.len(), "StartIndex": start})))
    }

    fn summaries(&self) -> Result<Response> {
        let viewer = self.viewer()?;
        let settings = self.repository.settings()?;
        let all = self.repository.all()?;
        let mut resolved: Vec<Vec<(Id, Resolution)>> = Vec::new();
        let mut items = Vec::new();
        for f in all.iter() {
            viewer.lookup.prefetch(&f.document)?;
            let found = f.document.sources.iter().map(|s| Ok((s.id, resolve(&viewer, &s.reference)?))).collect::<Result<Vec<_>>>()?;
            items.extend(found.iter().filter_map(|(_, r)| r.item()).map(|i| i.id).chain(f.document.collection_id));
            resolved.push(found);
        }
        let images = images_of(self.fetch, &items)?;
        let has = |id: &Id| images.get(id).is_some_and(|i| i.tag(Slot::Poster).is_some());
        let mut summaries = Vec::new();
        for (f, found) in all.iter().zip(&resolved) {
            let doc = &f.document;
            let art = settings.artwork(doc.id);
            let of = |k: MediaKind| doc.sources.iter().filter(|s| s.reference.kind == k).count();
            let missing = found.iter().filter(|(_, r)| matches!(r, Resolution::Missing)).count();
            let unresolved = found.iter().filter(|(_, r)| r.item().is_none()).count();
            let chosen = found.iter().find(|(s, _)| Some(*s) == art.poster_source_id).and_then(|(_, r)| r.item()).filter(|i| i.kind != MediaKind::Episode).map(|i| i.id);
            let members = || found.iter().filter_map(|(_, r)| r.item()).map(|i| i.id);
            let image = chosen.into_iter().chain(doc.collection_id).chain(members()).find(|i| has(i));
            let mut s = json!({
                "Id": doc.id, "Name": doc.name, "ETag": f.etag, "Sources": doc.sources.len(), "Series": of(MediaKind::Series), "Movies": of(MediaKind::Movie), "Episodes": of(MediaKind::Episode),
                "Views": doc.views.len(), "Unresolved": unresolved, "Missing": missing, "Status": if missing > 0 { "bad" } else if unresolved > 0 { "warn" } else { "ok" },
                "ShowInLibrary": settings.shows_card(doc.id), "HideOriginals": settings.hides_originals(doc.id), "DisplayLibraryIds": settings.display_libraries(doc.id).iter().map(|l| l.id).collect::<Vec<_>>(),
            });
            let mut set = |k: &str, v: Value| if !v.is_null() { s[k] = v };
            set("CollectionId", json!(doc.collection_id));
            set("ImageItemId", json!(image));
            set("SortName", json!(settings.sort_name(doc.id)));
            set("CustomPoster", json!(art.poster_custom.as_ref().map(CustomImage::version)));
            summaries.push(s);
        }
        Ok(Response::ok(&summaries))
    }

    fn create(&self) -> Result<Response> {
        #[derive(Default, Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        struct Body {
            name: Option<String>,
            series_ids: Option<Vec<Id>>,
        }
        let b: Body = self.body()?;
        let inputs: Option<Vec<SourceInput>> = b.series_ids.map(|ids| ids.into_iter().map(|i| SourceInput { source_id: None, item_id: Some(i) }).collect());
        let doc = Editor(&self.viewer()?).set_sources(empty(), b.name.as_deref(), inputs.as_deref())?;
        let id = self.repository.create(doc)?.document.id;
        self.start(id)?;
        let answer = self.written(id)?;
        self.match_new(id);
        Ok(Response { status: 201, ..answer })
    }

    /// Gives a new franchise the defaults.
    fn start(&self, id: Id) -> Result<()> {
        self.repository.change_settings(|s| s.apply_defaults(id, &FIELDS))
    }

    /// Never a reason for a creation to fail: a match can be found by hand.
    fn match_new(&self, id: Id) {
        if self.repository.settings().is_ok_and(|s| s.defaults().match_collection) {
            let _ = self.with_projector(|p| p.match_new(id));
        }
    }

    fn delete(&self, id: Id) -> Result<Response> {
        let stored = self.repository.check_match(id, self.request.if_match)?;
        if self.query.text("deleteCollection").is_some_and(|d| d.eq_ignore_ascii_case("true")) {
            self.with_projector(|p| p.delete_collection(&stored.document))?;
        }
        self.repository.delete(id)?;
        // The franchise is gone; what is left of it is never read.
        let art = self.repository.settings()?.artwork(id);
        artwork::prune(&self.repository, id, &art, &Artwork::default());
        let _ = self.repository.change_settings(|s| {
            s.forget(id);
            Ok(())
        });
        let _ = self.repository.forget_preferences(id);
        Ok(Response::empty(204))
    }

    // ---- views, one change at a time

    fn view(&self, franchise: Id, path: &[&str]) -> Result<Response> {
        let mut op: Operation = if self.request.method == "DELETE" { Operation::default() } else { self.body()? };
        let name = match (self.request.method, path) {
            ("POST", []) => "createView",
            ("PUT", [_]) => "updateView",
            ("DELETE", [_]) => "deleteView",
            ("POST", [_, "Nodes"]) => "addNode",
            ("DELETE", [_, "Nodes", _]) => "removeNode",
            ("POST", [_, "Nodes", _, "Move"]) => "moveNode",
            ("PUT", [_, "Overrides"]) => "setOverride",
            ("PUT", [_, "EntryOverrides"]) => "setEntryOverride",
            ("PUT", [_, "Nodes", _, "Anchor"]) => "setAnchor",
            ("DELETE", [_, "Nodes", _, "Anchor"]) => "clearAnchor",
            ("PUT", [_, "Nodes", _, "Range"]) => "setEpisodeRange",
            _ => return no_route(),
        };
        op.op = Some(name.into());
        if let Some(v) = path.first() {
            op.view_id = Some(id(v)?);
        }
        if let Some(n) = path.get(2) {
            op.node_id = Some(id(n)?);
        }
        self.change(franchise, |viewer, doc| Editor(viewer).apply(doc.clone(), &op))
    }

    // ---- drafts

    fn draft(&self) -> Result<(DraftRequest, Vec<Operation>)> {
        let mut r: DraftRequest = self.body()?;
        let operations = r.operations.take().unwrap_or_default();
        draft::check_count(&operations)?;
        Ok((r, operations))
    }

    fn preview_draft(&self, id: Id) -> Result<Response> {
        let (r, operations) = self.draft()?;
        let (start, limit) = check_paging(r.start_index, r.limit.unwrap_or(50))?;
        let order = match r.order.as_deref().map(str::to_ascii_lowercase).as_deref() {
            None | Some("") => None,
            Some("manual") => Some(Order::Manual),
            Some("chronological") => Some(Order::Chronological),
            _ => return Err(Error::invalid("order must be manual or chronological.")),
        };
        let current = self.repository.require(id)?;
        let viewer = self.viewer()?;
        viewer.lookup.prefetch(&current.document)?;
        let Applied { document, failures, invalid } = draft::apply(&viewer, current.document.clone(), &operations, r.skip_invalid)?;
        let error = |code, message| Problem { severity: "error", code, message, view_id: None, node_id: None };
        let mut problems: Vec<Problem> = failures.iter().map(|f| error("OperationFailed", format!("Change {} ({}) cannot be applied: {}", f.index + 1, f.op, f.message))).collect();
        problems.extend(invalid.map(|i| error("DocumentInvalid", format!("The result is not valid: {i}."))));
        let mut timeline = None;
        if invalid.is_none() {
            problems.extend(draft::diagnose(&viewer, viewer.library.as_ref(), &document)?);
            if let Some(library) = viewer.library.as_ref().filter(|_| r.include_timeline.unwrap_or(true)) {
                let cache = TimelineCache::default();
                // A draft of which nothing is visible has an empty timeline.
                timeline = Some(match Browser::new(library, &document, &cache) {
                    Ok(b) => json!(b.preview(r.view_id.unwrap_or(document.views[0].id), order, start, limit)?),
                    Err(e) if e.kind == ErrorKind::NotFound => json!({"Items": [], "TotalRecordCount": 0, "StartIndex": start}),
                    Err(e) => return Err(e),
                });
            }
        }
        let valid = problems.iter().all(|p| p.severity != "error");
        let changed = Stored { document, etag: current.etag.clone() };
        let mut answer = json!({
            "ETag": current.etag, "Revision": current.document.revision, "Stale": r.base_etag.is_some_and(|t| t != current.etag), "Valid": valid,
            "Problems": problems, "Failures": failures, "Draft": self.describe(&viewer, &changed)?,
        });
        if let Some(t) = timeline {
            answer["Timeline"] = t;
        }
        Ok(Response::ok(&answer))
    }

    fn save_draft(&self, id: Id) -> Result<Response> {
        let (_, operations) = self.draft()?;
        if operations.is_empty() {
            return self.written(id);
        }
        self.change(id, |viewer, doc| {
            let applied = draft::apply(viewer, doc.clone(), &operations, false)?;
            if let Some(f) = applied.failures.first() {
                return Err(Error::invalid(format!("Change {} ({}) cannot be applied: {} Nothing was saved.", f.index + 1, f.op, f.message)));
            }
            match applied.invalid {
                Some(i) => Err(Error::invalid(format!("The result is not valid: {i}. Nothing was saved."))),
                None => Ok(applied.document),
            }
        })
    }

    fn dates(&self, id: Id) -> Result<Response> {
        let (r, operations) = self.draft()?;
        let limit = r.limit.unwrap_or(50);
        if !(1..=dates::MAX_LIMIT).contains(&limit) || r.start_index < 0 {
            return Err(Error::invalid(format!("limit must be 1 to {} and startIndex at least 0.", dates::MAX_LIMIT)));
        }
        let current = self.repository.require(id)?;
        let viewer = self.viewer()?;
        let library = viewer.library.as_ref().ok_or_else(|| Error::invalid("Date diagnostics need a signed-in administrator (an API key has no library view)."))?;
        viewer.lookup.prefetch(&current.document)?;
        let applied = draft::apply(&viewer, current.document.clone(), &operations, false)?;
        let old = &current.document;
        let new = if operations.is_empty() || applied.invalid.is_some() { old } else { &applied.document };
        let view = r.view_id.unwrap_or(old.views[0].id);
        let cache = TimelineCache::default();
        let (before, after) = (Browser::new(library, old, &cache)?, Browser::new(library, new, &cache)?);
        let report = report(library, (old, &before), (new, &after), view, &r.query, r.start_index as usize, limit as usize)?;
        let mut answer = json!({"ETag": current.etag, "Revision": old.revision, "Stale": r.base_etag.is_some_and(|t| t != current.etag), "ViewId": view, "Failures": applied.failures, "Report": report});
        if let Some(i) = applied.invalid {
            answer["Invalid"] = json!(i);
        }
        Ok(Response::ok(&answer))
    }

    // ---- presentation

    fn libraries(&self, viewer: &Viewer, ids: &[Id]) -> Result<Vec<DisplayLibrary>> {
        let all = viewer.lookup.folders()?;
        let find = |id: &Id| all.iter().find(|f| f.item_id == Some(*id)).map(|f| DisplayLibrary { id: *id, name: f.name.clone(), locations: Some(f.locations.clone()) });
        ids.iter().filter(|i| !i.is_empty()).map(|i| find(i).ok_or_else(|| unknown_library(*i))).collect()
    }

    fn presentation(&self, id: Id) -> Result<Response> {
        let doc = self.repository.require(id)?.document.clone();
        let viewer = self.viewer()?;
        viewer.lookup.prefetch(&doc)?;
        match self.request.method {
            "GET" => {}
            "PUT" => {
                let mut b: Presentation = self.body()?;
                let old = self.repository.settings()?.artwork(id);
                let artwork = self.chosen_artwork(&viewer, &doc, &b, &old)?;
                let change = Change {
                    show_in_library: b.show_in_library,
                    hide_originals: b.hide_originals,
                    description: b.description.take(),
                    sort_name: b.sort_name.take(),
                    display_libraries: b.display_library_ids.as_deref().map(|l| self.libraries(&viewer, l)).transpose()?,
                    artwork: artwork.clone(),
                    hidden_modes: b.hidden_modes.take(),
                    default_mode: b.default_mode.take(),
                    inline_viewer: b.inline_viewer.take(),
                };
                let saved = self.repository.change_settings(|s| s.apply(id, change, self.request.if_match));
                if let Some(new) = &artwork {
                    // Whichever of the two is not in use now.
                    match &saved {
                        Ok(()) => artwork::prune(&self.repository, id, &old, new),
                        Err(_) => artwork::prune(&self.repository, id, new, &old),
                    }
                }
                saved?;
                [&b.poster_upload, &b.backdrop_upload].into_iter().flatten().for_each(|t| self.api.staging.release(t));
                let _ = self.with_projector(|p| p.sync_images(id));
            }
            _ => return no_route(),
        }
        self.presented(&viewer, &doc)
    }

    /// The item a chosen artwork source leads to now.
    fn artwork_item(&self, viewer: &Viewer, doc: &Franchise, source: Option<Id>) -> Result<Option<Id>> {
        let Some(s) = source.and_then(|s| doc.source(s)).filter(|s| s.reference.kind != MediaKind::Episode) else { return Ok(None) };
        Ok(resolve(viewer, &s.reference)?.item().map(|i| i.id))
    }

    /// The artwork a request asks for; `None` if it leaves it alone. Uploads are stored last, when all else is valid.
    fn chosen_artwork(&self, viewer: &Viewer, doc: &Franchise, b: &Presentation, old: &Artwork) -> Result<Option<Artwork>> {
        // The older form names items for both at once.
        let mode = |mode: &Option<String>, item: Option<Id>| match (b.artwork_chosen, mode.as_deref()) {
            (true, Some("custom")) => Some("custom".to_owned()),
            (true, _) => Some(if item.is_some() { "member" } else { "auto" }.to_owned()),
            (false, m) => m.map(str::to_owned),
        };
        let slots = [(Slot::Poster, mode(&b.poster_mode, b.poster_item_id), b.poster_item_id, &b.poster_upload), (Slot::Backdrop, mode(&b.backdrop_mode, b.backdrop_item_id), b.backdrop_item_id, &b.backdrop_upload)];
        if slots.iter().all(|s| s.1.is_none()) {
            return Ok(None);
        }
        let mut chosen: Vec<(Option<Id>, Option<CustomImage>)> = Vec::new();
        for (slot, mode, item, upload) in &slots {
            chosen.push(match mode.as_deref() {
                None => (slot.source(old), slot.custom(old).cloned()),
                Some("auto") => (None, None),
                Some("member") => {
                    let item = item.ok_or_else(|| Error::invalid("Choose the series or movie to take the artwork from."))?;
                    let mut own = Vec::new();
                    for s in &doc.sources {
                        if resolve(viewer, &s.reference)?.item().is_some_and(|i| i.id == item) {
                            own.push(s);
                        }
                    }
                    if own.is_empty() {
                        return Err(Error::invalid(format!("Item {item} is not a resolved member of this franchise.")));
                    }
                    let source = own.into_iter().find(|s| s.reference.kind != MediaKind::Episode).ok_or_else(|| Error::invalid("Only a series or a movie can supply artwork, not an episode."))?;
                    (Some(source.id), None)
                }
                Some("custom") if upload.is_none() && slot.custom(old).is_none() => return Err(Error::invalid(format!("There is no uploaded {} to keep; upload an image.", slot.name()))),
                Some("custom") => (None, slot.custom(old).cloned()),
                Some(other) => return Err(Error::invalid(format!("Unknown artwork mode '{other}'; use auto, member or custom."))),
            });
        }
        for ((slot, mode, _, upload), chosen) in slots.iter().zip(&mut chosen) {
            if let (Some("custom"), Some(token)) = (mode.as_deref(), upload) {
                chosen.1 = Some(self.api.staging.commit(&self.repository, doc.id, *slot, token)?);
            }
        }
        let (backdrop, poster) = (chosen.pop().unwrap_or_default(), chosen.pop().unwrap_or_default());
        Ok(Some(Artwork { poster_source_id: poster.0, poster_custom: poster.1, backdrop_source_id: backdrop.0, backdrop_custom: backdrop.1 }))
    }

    fn presented(&self, viewer: &Viewer, doc: &Franchise) -> Result<Response> {
        let id = doc.id;
        let s = self.repository.settings()?;
        let mut warnings: Vec<String> = Vec::new();
        let chosen = s.display_libraries(id);
        let now = viewer.lookup.placed(chosen)?;
        match chosen.len() - now.len() {
            0 => {}
            gone if gone == chosen.len() => warnings.push("Every chosen display library no longer exists, so the franchise is shown automatically (in each library holding a member). Choose new display libraries.".into()),
            1 => warnings.push("1 chosen display library no longer exists and is ignored.".into()),
            gone => warnings.push(format!("{gone} chosen display libraries no longer exist and are ignored.")),
        }
        let art = s.artwork(id);
        let mut answer = json!({
            "ShowInLibrary": s.shows_card(id), "HideOriginals": s.hides_originals(id), "DisplayLibraryIds": now, "ArtworkChosen": true, "Version": s.version(id),
            "HiddenModes": s.modes(id).hidden, "InlineViewer": s.inline_viewer(id),
        });
        let mut set = |k: &str, v: Value| if !v.is_null() { answer[k] = v };
        set("Description", json!(s.description(id)));
        set("SortName", json!(s.sort_name(id)));
        set("DefaultMode", json!(s.modes(id).default));
        for (slot, name) in [(Slot::Poster, "Poster"), (Slot::Backdrop, "Backdrop")] {
            let item = self.artwork_item(viewer, doc, slot.source(&art))?;
            if slot.source(&art).is_some() && item.is_none() {
                warnings.push(format!("The chosen {0}'s source is no longer available, so the {0} is automatic. Choose another.", slot.name()));
            }
            let custom = slot.custom(&art);
            let available = custom.is_some_and(|c| artwork::read(&self.repository, id, c).is_some());
            if custom.is_some() && !available {
                warnings.push(format!("The uploaded {0} file is missing or unreadable, so the {0} is automatic. Upload it again or switch to another source.", slot.name()));
            }
            set(&format!("{name}ItemId"), json!(item));
            set(&format!("{name}Mode"), json!(if custom.is_some() { "custom" } else if slot.source(&art).is_some() { "member" } else { "auto" }));
            set(&format!("{name}Custom"), json!(custom.map(|c| json!({"Version": c.version(), "Width": c.width, "Height": c.height, "Bytes": c.bytes, "ContentType": c.content_type, "Available": available}))));
        }
        if !warnings.is_empty() {
            set("Warning", json!(warnings.join(" ")));
        }
        Ok(Response::ok(&answer).tagged(&s.version(id)))
    }

    // ---- plugin settings

    fn settings(&self, path: &[&str]) -> Result<Response> {
        let repository = &self.repository;
        match (self.request.method, path) {
            ("GET", []) => {}
            ("PUT", ["Defaults"]) => {
                #[derive(Default, Deserialize)]
                #[serde(rename_all = "camelCase", default)]
                struct Body {
                    #[serde(flatten)]
                    defaults: Defaults,
                    display_library_ids: Option<Vec<Id>>,
                }
                let mut b: Body = self.body()?;
                b.defaults.display_libraries = Some(self.libraries(&self.viewer()?, &b.display_library_ids.unwrap_or_default())?);
                repository.change_settings(|s| s.set_defaults(Some(b.defaults), self.request.if_match))?;
            }
            ("DELETE", ["Defaults"]) => repository.change_settings(|s| s.set_defaults(None, self.request.if_match))?,
            ("POST", ["Defaults", "Apply"]) => return self.apply_defaults(),
            _ => return no_route(),
        }
        let s = repository.settings()?;
        let d = s.defaults();
        let chosen = d.display_libraries.as_deref().unwrap_or_default();
        let viewer = self.viewer()?;
        let now = viewer.lookup.placed(chosen)?;
        let mut answer = json!({
            "Defaults": {"ShowInLibrary": d.show_in_library, "HideOriginals": d.hide_originals, "DisplayLibraryIds": now, "HiddenModes": d.hidden_modes.clone().unwrap_or_default(), "InlineViewer": d.inline_viewer, "MatchCollection": d.match_collection},
            "DefaultsVersion": s.defaults_version(), "CustomDefaults": s.has_own_defaults(), "TvdbAvailable": self.with_projector(|p| Ok(p.tvdb_available()))?,
        });
        if let Some(m) = d.default_mode {
            answer["Defaults"]["DefaultMode"] = json!(m);
        }
        match chosen.len() - now.len() {
            0 => {}
            gone if gone == chosen.len() => answer["Warning"] = json!("Every library chosen for new franchises no longer exists, so new franchises are shown automatically. Choose libraries again."),
            1 => answer["Warning"] = json!("1 of the libraries chosen for new franchises no longer exists and is ignored."),
            gone => answer["Warning"] = json!(format!("{gone} of the libraries chosen for new franchises no longer exist and are ignored.")),
        }
        Ok(Response::ok(&answer).tagged(&s.defaults_version()))
    }

    fn apply_defaults(&self) -> Result<Response> {
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Body {
            fields: Option<Vec<String>>,
            preview: Option<bool>,
        }
        let b: Body = self.body()?;
        let names = b.fields.unwrap_or_default();
        if let Some(bad) = names.iter().find(|n| !FIELDS.iter().any(|f| f.eq_ignore_ascii_case(n))) {
            return Err(Error::invalid(format!("\"{bad}\" is not a part of the defaults; use card, libraries, modes or viewer.")));
        }
        let fields: Vec<&'static str> = FIELDS.into_iter().filter(|f| names.iter().any(|n| f.eq_ignore_ascii_case(n))).collect();
        if fields.is_empty() {
            return Err(Error::invalid("Choose at least one part of the defaults to apply."));
        }
        let preview = b.preview.unwrap_or(true);
        let mut settings = (*self.repository.settings()?).clone();
        let mut changed = Vec::new();
        for f in self.repository.all()?.iter() {
            let id = f.document.id;
            let differs = settings.differences(id, &fields);
            if !differs.is_empty() {
                changed.push(json!({"Id": id, "Name": f.document.name, "Fields": differs}));
                settings.apply_defaults(id, &differs)?;
            }
        }
        if !preview {
            self.repository.set_settings(&settings)?;
        }
        Ok(Response::ok(&json!({"Franchises": changed, "Applied": !preview, "Failed": []})))
    }

    // ---- templates

    fn templates(&self, path: &[&str]) -> Result<Response> {
        // The template is read by its own strict rules, from the text as sent.
        let read = || -> Result<(TemplateRequest, template::Template)> {
            let raw: Value = serde_json::from_slice(self.request.body).map_err(|e| Error::invalid(format!("The request could not be read: {e}")))?;
            let t = raw.get("Template").or_else(|| raw.get("template")).filter(|t| t.is_object()).ok_or_else(|| Error::invalid("The request carries no template."))?;
            Ok((self.body()?, template::parse(&t.to_string())?))
        };
        let target = |r: &TemplateRequest| r.franchise_id.ok_or_else(|| Error::invalid("Choose the franchise to replace or add to."));
        match (self.request.method, path) {
            ("GET", ["Export", f]) => {
                let (t, warnings) = template::export(&self.repository.require(id(f)?)?.document)?;
                Ok(Response::ok(&json!({"Template": api(&t), "Warnings": warnings})))
            }
            ("GET", ["Community"]) => {
                let refresh = self.query.text("refresh").is_some_and(|r| r.eq_ignore_ascii_case("true"));
                Ok(Response::ok(&self.api.community.list(self.fetch, refresh)?))
            }
            ("GET", ["Community", slug]) => Ok(Response::raw("application/json; charset=utf-8", self.api.community.get(self.fetch, &decode(slug))?)),
            ("POST", ["Preview"]) => {
                let (r, t) = read()?;
                let current = if r.mode == template::Target::New { None } else { Some(self.repository.require(target(&r)?)?) };
                Ok(Response::ok(&template::preview(&self.viewer()?, &t, current.as_ref().map(|c| (&c.document, c.etag.as_str())), r.mode)?))
            }
            ("POST", ["Apply"]) => {
                let (r, t) = read()?;
                if r.name.as_deref().is_some_and(|n| !valid_name(n.trim())) {
                    return Err(Error::invalid("A name of 1 to 200 characters is required."));
                }
                let viewer = self.viewer()?;
                let choices = r.choices.as_deref().unwrap_or_default();
                let mut before = None;
                let written = if r.mode == template::Target::New {
                    let made = self.repository.create(template::build(&viewer, &t, choices, r.mode, None, r.name.as_deref())?)?;
                    self.start(made.document.id)?;
                    made
                } else {
                    let replaces = r.mode == template::Target::Replace;
                    self.repository.update(target(&r)?, self.request.if_match, |doc| {
                        if replaces && r.confirm.as_deref().map(str::trim) != Some(doc.name.trim()) {
                            return Err(Error::invalid(format!("Type the franchise's name, “{}”, to confirm replacing it.", doc.name)));
                        }
                        before = Some(doc.revision);
                        viewer.lookup.prefetch(doc)?;
                        template::build(&viewer, &t, choices, r.mode, Some(doc), r.name.as_deref().filter(|_| replaces))
                    })?
                };
                let doc = &written.document;
                let projection = self.projected(doc.id)?;
                if r.mode == template::Target::New {
                    self.match_new(doc.id);
                }
                let mut answer = json!({"FranchiseId": doc.id, "Name": doc.name, "Applied": doc.revision, "Projection": api(&projection)});
                if let Some(b) = before {
                    answer["Before"] = json!(b);
                }
                Ok(Response::ok(&answer))
            }
            ("POST", ["Undo"]) => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct Body {
                    franchise_id: Id,
                    before: i64,
                    applied: i64,
                }
                let b: Body = self.body()?;
                self.repository.revert(b.franchise_id, b.before, b.applied)?;
                Ok(Response::ok(&api(&self.projected(b.franchise_id)?)))
            }
            _ => no_route(),
        }
    }

    // ---- the collection's metadata

    fn metadata(&self, id: Id, path: &[&str]) -> Result<Response> {
        #[derive(Default, Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        struct Body {
            name: Option<String>,
            year: Option<i32>,
            #[serde(rename = "match")]
            found: Option<Match>,
            replace_images: Option<bool>,
            id: Option<String>,
        }
        let body = || if self.request.body.is_empty() { Ok(Body::default()) } else { self.body::<Body>() };
        let answer = self.with_projector(|p| {
            Ok(Some(match (self.request.method, path) {
                ("GET", []) => p.metadata(id)?,
                ("GET", ["Suggestions"]) => p.suggestions(id)?,
                ("DELETE", []) => p.forget(id)?,
                ("POST", ["Refresh"]) => p.refresh(id)?,
                ("POST", ["Search"]) => body().and_then(|b| p.search(id, b.name.as_deref(), b.year))?,
                ("POST", ["Apply"]) => body().and_then(|b| p.apply(id, b.found, b.replace_images.unwrap_or(true)))?,
                ("PUT", ["TvdbList"]) => body().and_then(|b| p.set_tvdb_list(id, b.id.as_deref()))?,
                _ => return Ok(None),
            }))
        })?;
        answer.map_or_else(no_route, |a| Ok(Response::ok(&a)))
    }

    // ---- backup

    fn export(&self) -> Result<Response> {
        let settings = self.repository.settings()?;
        let mut images = Vec::new();
        for f in self.repository.all()?.iter() {
            let id = f.document.id;
            for slot in Slot::BOTH {
                let art = settings.artwork(id);
                let Some(image) = slot.custom(&art) else { continue };
                if let Some(data) = artwork::read(&self.repository, id, image).filter(|d| text::sha256(d) == image.sha256) {
                    let data = base64::engine::general_purpose::STANDARD.encode(data);
                    images.push(json!({"franchiseId": stored(&id), "slot": slot.name(), "contentType": image.content_type, "data": data}));
                }
            }
        }
        let franchises: Vec<Value> = self.repository.all()?.iter().map(|f| f.document.to_json()).collect();
        let mut file = json!({"exportVersion": 1, "exportedAt": Date::now(), "franchises": franchises, "unreadable": []});
        if !images.is_empty() {
            file["customArtwork"] = json!(images);
        }
        Ok(Response::raw("application/json; charset=utf-8", serde_json::to_vec_pretty(&file).unwrap_or_default()))
    }

    /// Restores what an export holds and this server does not have. The web client sends a large file in parts, so artwork may
    /// come after its franchise.
    fn import(&self) -> Result<Response> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Image {
            franchise_id: Id,
            slot: String,
            data: String,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct File {
            export_version: i32,
            franchises: Vec<Franchise>,
            #[serde(default)]
            custom_artwork: Option<Vec<Image>>,
        }
        let nothing = |why: &str| Error::invalid(format!("Nothing was imported: {why}."));
        let file: File = serde_json::from_slice(self.request.body).map_err(|_| Error::invalid("The file is not a valid export."))?;
        if file.export_version != 1 {
            return Err(Error::invalid("The file is not a supported export."));
        }
        if file.franchises.len() > 500 {
            return Err(Error::invalid("At most 500 franchises can be imported."));
        }
        let mut seen: HashMap<Id, ()> = HashMap::new();
        for f in &file.franchises {
            validate(f).map_err(nothing)?;
            if seen.insert(f.id, ()).is_some() {
                return Err(nothing("duplicate franchise ID"));
            }
        }
        let mut images = Vec::new();
        for i in file.custom_artwork.unwrap_or_default() {
            let slot = Slot::parse(&i.slot).ok_or_else(|| nothing("an artwork entry has an unknown slot"))?;
            let data = base64::engine::general_purpose::STANDARD.decode(&i.data).map_err(|_| nothing("an artwork entry is not valid base64"))?;
            images.push((i.franchise_id, slot, data));
        }
        let (mut restored, mut skipped) = (Vec::new(), Vec::new());
        for f in file.franchises {
            let id = f.id;
            if self.repository.restore(f, false)?.is_some() {
                self.start(id)?;
                self.api.restored.borrow_mut().insert(id);
                restored.push(id);
            } else {
                skipped.push(id);
            }
        }
        self.api.cache.library_changed();
        let (mut kept, mut left) = (0, 0);
        for (id, slot, data) in images {
            let mut art = self.repository.settings()?.artwork(id);
            // Only on a franchise this import brought: another keeps what it has.
            let fits = self.api.restored.borrow().contains(&id) && slot.custom(&art).is_none();
            let image = if fits { artwork::import(&self.repository, id, slot, &data).ok() } else { None };
            let Some(image) = image else {
                left += 1;
                continue;
            };
            if slot == Slot::Poster { art.poster_custom = Some(image) } else { art.backdrop_custom = Some(image) }
            self.repository.change_settings(|s| s.apply(id, Change { artwork: Some(art), ..Change::default() }, None))?;
            kept += 1;
        }
        if !restored.is_empty() || kept > 0 {
            self.reconcile()?;
        }
        Ok(Response::ok(&json!({"Restored": restored, "Skipped": skipped, "ArtworkRestored": kept, "ArtworkSkipped": left})))
    }
}
