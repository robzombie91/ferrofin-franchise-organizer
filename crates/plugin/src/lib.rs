//! Franchise Organizer for Ferrofin. First step: can a large series be read through the server's own REST API?

#[allow(clippy::too_many_arguments)]
mod bindings {
    wit_bindgen::generate!({ path: "wit", world: "plugin" });
}

use bindings::ferrofin::plugin::host;
use bindings::ferrofin::plugin::types::{HttpRequest, ItemQuery};
use bindings::*;
use std::time::Instant;

struct Plugin;

fn reply(status: u16, body: String) -> PluginResponse {
    PluginResponse { status, headers: vec![("content-type".into(), "application/json".into())], body: body.into_bytes() }
}

fn param<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    query.split('&').filter_map(|p| p.split_once('=')).find(|(k, _)| *k == name).map(|(_, v)| v)
}

/// GET the path in `url` from the server itself, and report time, size and rows.
fn probe(query: &str) -> Result<String, String> {
    let config: serde_json::Value = serde_json::from_str(&host::get_config()).map_err(|e| e.to_string())?;
    let (base, key) = (config["ServerUrl"].as_str().unwrap_or(""), config["ApiKey"].as_str().unwrap_or(""));
    let path = param(query, "path").unwrap_or("").replace("%2F", "/").replace("%3F", "?").replace("%3D", "=").replace("%26", "&").replace("%2C", ",");
    let start = Instant::now();
    let r = host::http_fetch(&HttpRequest {
        method: "GET".into(),
        url: format!("{base}{path}"),
        headers: vec![("Authorization".into(), format!("MediaBrowser Token=\"{key}\""))],
        body: None,
    })?;
    let fetched = start.elapsed();
    let v: serde_json::Value = serde_json::from_slice(&r.body).map_err(|e| format!("status {}: {e}", r.status))?;
    let parsed = start.elapsed() - fetched;
    Ok(serde_json::json!({"status": r.status, "bytes": r.body.len(), "rows": v["Items"].as_array().map(Vec::len), "total": v["TotalRecordCount"],
        "fetchMs": fetched.as_secs_f64() * 1e3, "parseMs": parsed.as_secs_f64() * 1e3, "first": v["Items"][0]}).to_string())
}

/// The same series through query-items, with a user.
fn native(query: &str) -> Result<String, String> {
    let start = Instant::now();
    let items = host::query_items(&ItemQuery {
        kinds: vec!["Episode".into()],
        parent_id: param(query, "parent").map(Into::into),
        search_term: None,
        limit: Some(1000),
        user_id: param(query, "user").map(Into::into),
        is_played: None,
        is_favorite: None,
        is_resumable: None,
        genres: vec![],
        sort_by: None,
        sort_descending: false,
        ids: param(query, "ids").map(|s| s.split(',').map(Into::into).collect()).unwrap_or_default(),
    })?;
    Ok(serde_json::json!({"rows": items.len(), "ms": start.elapsed().as_secs_f64() * 1e3, "first": items.first().map(|i| format!("{i:?}"))}).to_string())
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
    fn config_pages() -> Vec<ConfigPage> {
        vec![]
    }
    fn declared_egress() -> Vec<String> {
        env!("FERROFIN_PLUGIN_EGRESS").split(',').filter(|e| !e.is_empty()).map(str::to_owned).collect()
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
    fn web_transforms() -> Vec<WebTransform> {
        vec![]
    }
    fn handle_request(r: PluginRequest) -> PluginResponse {
        if !r.is_admin {
            return reply(403, "{}".into());
        }
        let result = match r.path.as_str() {
            "/probe" => probe(&r.query),
            "/native" => native(&r.query),
            _ => return reply(404, "{}".into()),
        };
        result.map_or_else(|e| reply(502, serde_json::json!({ "error": e }).to_string()), |b| reply(200, b))
    }
    fn tasks() -> Vec<TaskDescriptor> {
        vec![]
    }
    fn run_task(id: String) -> Result<(), String> {
        Err(id)
    }
    fn on_event(name: String, json: String) {
        host::log(bindings::ferrofin::plugin::types::LogLevel::Info, &format!("event {name}: {}", json.chars().take(400).collect::<String>()));
    }
    fn remote_images(_: ItemSummary) -> Result<Vec<ImageCandidate>, String> {
        Ok(vec![])
    }
    fn metadata_lookup(_: ItemSummary, _: Vec<(String, String)>) -> Result<Option<MetadataResult>, String> {
        Ok(None)
    }
}

bindings::export!(Plugin with_types_in bindings);
