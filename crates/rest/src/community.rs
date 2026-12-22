//! Templates others have shared, from a public GitHub repository.

use crate::Fetch;
use franchise_core::edit::MAX_SOURCES;
use franchise_core::text::{len16, order_key, sha256};
use franchise_core::validate::{valid_name, MAX_VIEWS};
use franchise_core::{template, Error, ErrorKind, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

const REPOSITORY: &str = "https://github.com/robzombie91/jellyfin-franchise-organizer";
const RAW: &str = "https://raw.githubusercontent.com/robzombie91/jellyfin-franchise-organizer/templates/";
const MAX_BYTES: usize = 1024 * 1024;
const FRESH: Duration = Duration::from_secs(600);

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Review {
    author: String,
    #[serde(default)]
    rating: Option<i32>,
    text: String,
    #[serde(default)]
    date: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Shared {
    slug: String,
    name: String,
    #[serde(default)]
    description: Option<String>,
    titles: usize,
    orders: usize,
    sha256: String,
    issue: i64,
    #[serde(default)]
    votes_up: i64,
    #[serde(default)]
    votes_down: i64,
    #[serde(default)]
    rating: Option<f64>,
    #[serde(default)]
    ratings: i64,
    #[serde(default)]
    reviews: i64,
    #[serde(default)]
    latest_reviews: Option<Vec<Review>>,
    #[serde(default)]
    submitter: Option<String>,
    #[serde(default)]
    approved_at: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Index {
    format: String,
    index_version: i32,
    generated_at: String,
    templates: Vec<Shared>,
}

#[derive(Default)]
pub struct Community(RefCell<Option<(Instant, Rc<Index>)>>);

fn unavailable(message: impl Into<String>) -> Error {
    Error::new(ErrorKind::External, message)
}

fn download(fetch: &dyn Fetch, path: &str) -> Result<Vec<u8>> {
    match fetch.download(&format!("{RAW}{path}")) {
        Err(_) => Err(unavailable("GitHub could not be reached. Check the server's internet connection and try again.")),
        Ok((404, _)) => Err(unavailable("The community template collection is not published yet.")),
        Ok((200, body)) if body.len() > MAX_BYTES => Err(unavailable("The community file is too large.")),
        Ok((200, body)) => Ok(body),
        Ok((status, _)) => Err(unavailable(format!("GitHub answered {status}. Try again later."))),
    }
}

fn is_slug(slug: &str) -> bool {
    (1..=100).contains(&slug.len()) && !slug.starts_with('-') && slug.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn is_login(name: &str) -> bool {
    let name = name.strip_suffix("[bot]").unwrap_or(name);
    (1..=39).contains(&name.len()) && !name.starts_with('-') && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

// The index is data from elsewhere: what does not look as it should is not shown.
fn check(index: &Index) -> std::result::Result<(), String> {
    if index.format != "franchise-organizer-template-index" || index.index_version != 1 {
        return Err("not a version 1 template index".into());
    }
    if index.templates.len() > 2000 {
        return Err("too many templates".into());
    }
    let mut slugs = std::collections::HashSet::new();
    for t in &index.templates {
        if !is_slug(&t.slug) || !slugs.insert(&t.slug) {
            return Err("invalid or repeated slug".into());
        }
        let bad = |what: &str| Err(format!("{}: {what}", t.slug));
        let reviews = t.latest_reviews.as_deref().unwrap_or_default();
        let fits = |r: &Review| is_login(&r.author) && len16(&r.text) <= 600 && r.rating.is_none_or(|n| (1..=5).contains(&n));
        if !valid_name(&t.name) || t.name.chars().any(char::is_control) {
            return bad("invalid name");
        }
        if t.description.as_deref().is_some_and(|d| len16(d) > template::MAX_DESCRIPTION) {
            return bad("description too long");
        }
        if t.sha256.len() != 64 || !t.sha256.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return bad("invalid sha256");
        }
        if t.issue < 1 || !(1..=MAX_SOURCES).contains(&t.titles) || !(1..=MAX_VIEWS).contains(&t.orders) || [t.votes_up, t.votes_down, t.ratings, t.reviews].iter().any(|n| *n < 0) {
            return bad("invalid counts");
        }
        if t.rating.is_some_and(|r| !(1.0..=5.0).contains(&r)) {
            return bad("invalid rating");
        }
        if t.submitter.as_deref().is_some_and(|s| !is_login(s)) {
            return bad("invalid submitter");
        }
        if reviews.len() > 5 || !reviews.iter().all(fits) {
            return bad("invalid review");
        }
    }
    Ok(())
}

impl Community {
    fn index(&self, fetch: &dyn Fetch, refresh: bool) -> Result<Rc<Index>> {
        if let Some((at, index)) = &*self.0.borrow() {
            if !refresh && at.elapsed() < FRESH {
                return Ok(index.clone());
            }
        }
        let bytes = download(fetch, "index.json")?;
        let index: Option<Index> = serde_json::from_slice(&bytes).ok();
        let problem = |p: &str| unavailable(format!("The community template index could not be read ({p})."));
        let index = index.ok_or_else(|| problem("not a version 1 template index"))?;
        check(&index).map_err(|p| problem(&p))?;
        let index = Rc::new(index);
        *self.0.borrow_mut() = Some((Instant::now(), index.clone()));
        Ok(index)
    }

    pub fn list(&self, fetch: &dyn Fetch, refresh: bool) -> Result<Value> {
        let index = self.index(fetch, refresh)?;
        let mut templates: Vec<&Shared> = index.templates.iter().collect();
        let score = |t: &Shared| (t.votes_up - t.votes_down, t.rating.unwrap_or(0.0));
        templates.sort_by(|a, b| score(b).0.cmp(&score(a).0).then(score(b).1.total_cmp(&score(a).1)).then_with(|| order_key(&a.name).cmp(&order_key(&b.name))));
        let entry = |t: &&Shared| json!({"Template": franchise_core::json::api(t), "ReviewUrl": format!("{REPOSITORY}/issues/{}", t.issue)});
        Ok(json!({
            "Templates": templates.iter().map(entry).collect::<Vec<_>>(), "GeneratedAt": index.generated_at,
            "SubmitUrl": format!("{REPOSITORY}/issues/new?template=template-submission.yml"), "Source": format!("{REPOSITORY}/tree/templates"),
        }))
    }

    /// The template's text, after the same checks as an uploaded file.
    pub fn get(&self, fetch: &dyn Fetch, slug: &str) -> Result<Vec<u8>> {
        let missing = || Error::new(ErrorKind::NotFound, "No such community template.");
        if !is_slug(slug) {
            return Err(missing());
        }
        let index = self.index(fetch, false)?;
        let expected = &index.templates.iter().find(|t| t.slug == slug).ok_or_else(missing)?.sha256;
        let bytes = download(fetch, &format!("templates/{slug}.json"))?;
        if sha256(&bytes) != *expected {
            self.0.take();
            return Err(Error::new(ErrorKind::Conflict, "The downloaded template does not match the community index. Try again in a few minutes."));
        }
        template::parse(&String::from_utf8_lossy(&bytes))?;
        Ok(bytes)
    }
}
