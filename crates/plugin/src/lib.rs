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
use franchise_rest::Fetch;
use std::hash::{BuildHasher, RandomState};

struct Plugin;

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
    fn get(&self, path: &str) -> Result<(u16, Vec<u8>), String> {
        if self.key.is_empty() || self.url.is_empty() {
            return Err("ServerUrl and ApiKey are not set in the plugin's configuration.".into());
        }
        let headers = vec![("Authorization".into(), format!("MediaBrowser Token=\"{}\"", self.key))];
        host::http_fetch(&HttpRequest { method: "GET".into(), url: format!("{}{path}", self.url), headers, body: None }).map(|r| (r.status, r.body))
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
const FILES: &[(&str, &str)] =
    files!["main.js", "browser.js", "library.js", "dom.js", "order.js", "routes.js", "seasons.js", "episodes.js", "prefs.js", "navigate.js", "sorting.js", "franchise.css"];

fn client(name: &str) -> PluginResponse {
    let Some((_, text)) = FILES.iter().find(|(n, _)| *n == name) else { return reply(404, "text/plain", vec![]) };
    reply(200, if name.ends_with(".css") { "text/css; charset=utf-8" } else { "application/javascript; charset=utf-8" }, text.as_bytes().to_vec())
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
            user: r.user_id.as_deref().and_then(|u| u.parse().ok()),
            is_admin: r.is_admin,
            is_authenticated: r.is_authenticated,
        };
        let answer = API.with(|api| api.handle(&request, &Server::from_config(), &State));
        if let Some(why) = answer.log {
            host::log(LogLevel::Warn, &format!("{} {} failed: {why}", r.method, r.path));
        }
        reply(answer.status, "application/json; charset=utf-8", answer.body)
    }

    fn on_event(name: String, _: String) {
        if name == "LibraryChanged" {
            API.with(|api| api.cache.library_changed());
        }
    }

    fn declared_egress() -> Vec<String> {
        env!("FERROFIN_PLUGIN_EGRESS").split(',').filter(|e| !e.is_empty()).map(str::to_owned).collect()
    }

    // Not used by this plugin.
    fn config_pages() -> Vec<ConfigPage> {
        vec![]
    }
    fn provider_info() -> Option<ProviderDescriptor> {
        None
    }
    fn scan_targets() -> Vec<String> {
        vec![]
    }
    fn scan_media(_: ItemSummary) -> Result<(), String> {
        Ok(())
    }
    fn tasks() -> Vec<TaskDescriptor> {
        vec![]
    }
    fn run_task(id: String) -> Result<(), String> {
        Err(format!("unknown task {id}"))
    }
    fn remote_images(_: ItemSummary) -> Result<Vec<ImageCandidate>, String> {
        Ok(vec![])
    }
    fn metadata_lookup(_: ItemSummary, _: Vec<(String, String)>) -> Result<Option<MetadataResult>, String> {
        Ok(None)
    }
}

bindings::export!(Plugin with_types_in bindings);
