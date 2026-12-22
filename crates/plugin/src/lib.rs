//! Franchise Organizer for Ferrofin: the adapter between the server's plugin interface and `franchise-rest`, which holds
//! the routes. Only this crate knows about WASM.

#[allow(clippy::too_many_arguments)]
mod bindings {
    wit_bindgen::generate!({ path: "wit", world: "plugin" });
}

use bindings::ferrofin::plugin::host;
use bindings::ferrofin::plugin::types::{HttpRequest, LogLevel};
use bindings::*;
use franchise_rest::api::{Api, Request, Store};
use franchise_rest::{Fetch, Reply};
use std::hash::{BuildHasher, RandomState};

struct Plugin;

const TASK: &str = "reconcile";

thread_local! {
    // Lives as long as the instance. The host replaces that after a trap or a call over its time, and the cache starts empty.
    static API: Api = Api::new(format!("{:08x}-", RandomState::new().hash_one(0) as u32));
}

/// Reads the server's own REST API with the key from the plugin's configuration.
struct Server {
    url: String,
    key: String,
}

impl Server {
    fn from_config() -> Self {
        let config: serde_json::Value = serde_json::from_str(&host::get_config()).unwrap_or_default();
        let text = |name: &str| config[name].as_str().unwrap_or_default().trim().to_owned();
        Self { url: text("ServerUrl").trim_end_matches('/').to_owned(), key: text("ApiKey") }
    }
}

impl Fetch for Server {
    fn send(&self, method: &str, path: &str, body: Option<(&str, &[u8])>) -> Reply {
        if self.key.is_empty() || self.url.is_empty() {
            return Err("ServerUrl and ApiKey are not set in the plugin's configuration.".into());
        }
        let mut headers = vec![("Authorization".into(), format!("MediaBrowser Token=\"{}\"", self.key))];
        headers.extend(body.map(|(kind, _)| ("Content-Type".into(), kind.into())));
        let body = body.map(|(_, data)| data.to_vec());
        host::http_fetch(&HttpRequest { method: method.into(), url: format!("{}{path}", self.url), headers, body }).map(|r| (r.status, r.body))
    }

    fn download(&self, url: &str) -> Reply {
        let headers = vec![("User-Agent".into(), "Ferrofin-FranchiseOrganizer".into())];
        host::http_fetch(&HttpRequest { method: "GET".into(), url: url.into(), headers, body: None }).map(|r| (r.status, r.body))
    }
}

struct State;

impl Store for State {
    fn get(&self, key: &str) -> Option<Vec<u8>> {
        host::get_state(key)
    }
    fn set(&self, key: &str, value: Option<Vec<u8>>) -> Result<(), String> {
        host::set_state(key, value.as_deref())
    }
}

macro_rules! files {
    ($($name:literal),*) => { &[$(($name, include_str!(concat!("../web/", $name)))),*] };
}

/// The web client's own files, the only answers for a caller who is not signed in: a script tag cannot sign in. Static text.
#[rustfmt::skip]
const FILES: &[(&str, &str)] =
    files!["admin.css", "admin.js", "adminkit.js", "anchors.js", "browser.js", "collection.js", "content.js", "dates.js", "dnd.js", "dom.js", "draft.js", "editor.js", "episodes.js", "ferrofin.js", "franchise.css", "layout.js", "library.js", "main.js", "navigate.js", "newfranchise.js", "order.js", "orders.js", "picker.js", "prefs.js", "routes.js", "seasons.js", "settings.js", "sorting.js", "templates.js", "workspace.js"];

fn client(name: &str) -> PluginResponse {
    let Some((_, text)) = FILES.iter().find(|(n, _)| *n == name) else { return reply(404, "text/plain", vec![]) };
    reply(200, if name.ends_with(".css") { "text/css; charset=utf-8" } else { "application/javascript; charset=utf-8" }, text.as_bytes().to_vec())
}

/// Library changes and tasks have nobody to answer to but the log.
fn note(level: LogLevel, lines: Vec<String>) {
    for line in lines {
        host::log(level, &line);
    }
}

fn reply(status: u16, kind: &str, body: Vec<u8>) -> PluginResponse {
    PluginResponse { status, headers: vec![("content-type".into(), kind.into()), ("cache-control".into(), "no-cache".into())], body }
}

impl Guest for Plugin {
    fn descriptor() -> PluginDescriptor {
        PluginDescriptor {
            id: env!("FERROFIN_PLUGIN_GUID").into(),
            name: env!("FERROFIN_PLUGIN_NAME").into(),
            version: env!("CARGO_PKG_VERSION").into(),
            description: env!("FERROFIN_PLUGIN_DESCRIPTION").into(),
        }
    }

    fn default_config() -> String {
        r#"{"ServerUrl":"http://127.0.0.1:8096","ApiKey":""}"#.into()
    }

    fn web_transforms() -> Vec<WebTransform> {
        let script = concat!("<script type=\"module\" src=\"../Plugins/", env!("FERROFIN_PLUGIN_GUID"), "/web/Client/main.js\"></script></body>");
        vec![WebTransform { path_pattern: "index.html".into(), search: "</body>".into(), replace: script.into() }]
    }

    fn handle_request(r: PluginRequest) -> PluginResponse {
        if let ("GET", Some(name)) = (r.method.as_str(), r.path.strip_prefix("/Client/")) {
            return client(name);
        }
        let request = Request {
            method: &r.method,
            path: &r.path,
            query: &r.query,
            body: r.body.as_deref().unwrap_or_default(),
            if_match: r.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("if-match")).map(|(_, v)| v.as_str()),
            user: r.user_id.as_deref().and_then(|u| u.parse().ok()),
            is_admin: r.is_admin,
            is_authenticated: r.is_authenticated,
        };
        let answer = API.with(|api| api.handle(&request, &Server::from_config(), &State));
        if let Some(why) = answer.log {
            host::log(LogLevel::Warn, &format!("{} {}: {why}", r.method, r.path));
        }
        let mut response = reply(answer.status, &answer.kind, answer.body);
        response.headers.extend(answer.etag.map(|t| ("etag".into(), t)));
        if answer.is_final {
            // The address carries the content's version.
            response.headers[1].1 = "private, max-age=31536000, immutable".into();
        }
        response
    }

    fn on_event(name: String, _: String) {
        if name == "LibraryChanged" {
            note(LogLevel::Warn, API.with(|api| api.library_changed(&Server::from_config(), &State)));
        }
    }

    fn declared_egress() -> Vec<String> {
        env!("FERROFIN_PLUGIN_EGRESS").split(',').filter(|e| !e.is_empty()).map(str::to_owned).collect()
    }

    fn config_pages() -> Vec<ConfigPage> {
        vec![ConfigPage { name: env!("FERROFIN_PLUGIN_NAME").into(), content: include_bytes!("../web/admin.html").to_vec(), enable_in_main_menu: true }]
    }

    fn tasks() -> Vec<TaskDescriptor> {
        let description = "Resolves franchise references again and repairs franchise collections.";
        vec![TaskDescriptor { id: TASK.into(), name: "Reconcile franchises".into(), description: description.into(), category: env!("FERROFIN_PLUGIN_NAME").into() }]
    }

    fn run_task(id: String) -> Result<(), String> {
        if id != TASK {
            return Err(format!("unknown task {id}"));
        }
        let lines = API.with(|api| api.reconcile(&Server::from_config(), &State)).map_err(|e| e.message)?;
        note(LogLevel::Warn, lines);
        Ok(())
    }

    // Not used by this plugin.
    fn provider_info() -> Option<ProviderDescriptor> {
        None
    }
    fn scan_targets() -> Vec<String> {
        vec![]
    }
    fn scan_media(_: ItemSummary) -> Result<(), String> {
        Ok(())
    }
    fn remote_images(_: ItemSummary) -> Result<Vec<ImageCandidate>, String> {
        Ok(vec![])
    }
    fn metadata_lookup(_: ItemSummary, _: Vec<(String, String)>) -> Result<Option<MetadataResult>, String> {
        Ok(None)
    }
}

bindings::export!(Plugin with_types_in bindings);
