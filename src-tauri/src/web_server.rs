mod calendar_sync;
mod cards;
mod chats;
mod cowork;
mod databases;
mod db;
mod export;
mod import;
mod library;
mod md_store;
mod organize;
mod planner;
#[cfg(test)]
mod testutil;

mod sync {
    impl crate::db::Db {
        pub(crate) fn sync_on_open(&self) -> crate::db::Result<()> {
            Ok(())
        }
    }
}

mod files {
    pub fn is_valid_name(name: &str) -> bool {
        let stem = name.split('.').next().unwrap_or("");
        let up = stem.to_ascii_uppercase();
        let is_dev = matches!(up.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || ["COM", "LPT"].iter().any(|p| {
                up.strip_prefix(p)
                    .is_some_and(|n| matches!(n.as_bytes(), [b'1'..=b'9']))
            });
        !name.is_empty()
            && name.len() <= 64
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '.')
            && !name.starts_with('.')
            && !name.ends_with(['.', ' '])
            && !name.to_ascii_lowercase().ends_with(".part")
            && !is_dev
    }
}

use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, Path as AxumPath, Query, State},
    http::{HeaderMap, StatusCode},
    response::{
        sse::{Event as SseEvent, KeepAlive, Sse},
        Html, IntoResponse, Response,
    },
    routing::{get, post},
    Json, Router,
};
use databases::{DatabaseInput, NewRow, RowChange, SchemaItem};
use db::{Db, PagePatch, Table};
use md_store::{
    atomic_write_md, get_page_live, hydrate_workspace_from_md, materialize_missing_pages_to_md,
    remove_page_md_and_state, resolve_page_md_path, spawn_md_watcher, sync_md_file_to_db,
    write_page_to_md, MdChangeEvent, RecentWrites,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    convert::Infallible,
    net::SocketAddr,
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tokio::sync::broadcast;
use tokio_stream::{wrappers::BroadcastStream, StreamExt};
use tower_http::{
    cors::CorsLayer,
    services::{ServeDir, ServeFile},
};

#[derive(Clone)]
struct AppState {
    db: Arc<Db>,
    md_dir: PathBuf,
    data_dir: PathBuf,
    dist_dir: PathBuf,
    prefs_path: PathBuf,
    recent_writes: RecentWrites,
    events_tx: broadcast::Sender<MdChangeEvent>,
    import: Arc<import::Import>,
    export: Arc<export::Export>,
}

async fn serve_spa_index(State(st): State<AppState>) -> Response {
    let idx = st.dist_dir.join("index.html");
    match tokio::fs::read_to_string(&idx).await {
        Ok(html) => Html(html).into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "index.html not found").into_response(),
    }
}

fn json_ok<T: serde::Serialize>(val: T) -> Response {
    (StatusCode::OK, Json(json!(val))).into_response()
}

fn json_err(msg: impl ToString) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({ "error": msg.to_string() })),
    )
        .into_response()
}

fn s_arg(args: &Value, key: &str) -> String {
    args.get(key)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

fn opt_s(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

async fn health(State(st): State<AppState>) -> impl IntoResponse {
    Json(json!({
        "ok": true,
        "service": "praxis-desk-web",
        "md_dir": st.md_dir.to_string_lossy(),
    }))
}

async fn get_prefs(State(st): State<AppState>) -> impl IntoResponse {
    let val = tokio::fs::read_to_string(&st.prefs_path)
        .await
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .filter(|v| v.is_object())
        .unwrap_or_else(|| json!({}));
    Json(val)
}

async fn save_prefs(State(st): State<AppState>, Json(body): Json<Value>) -> Response {
    if !body.is_object() {
        return json_err("prefs body must be a JSON object");
    }
    let tmp = st.prefs_path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(&body).unwrap_or_else(|_| "{}".into());
    if let Err(e) = tokio::fs::write(&tmp, text.as_bytes()).await {
        return json_err(e);
    }
    if let Err(e) = tokio::fs::rename(&tmp, &st.prefs_path).await {
        return json_err(e);
    }
    json_ok(json!({ "ok": true }))
}

async fn upload_import_zip(State(st): State<AppState>, bytes: Bytes) -> Response {
    let dir = st.data_dir.join("uploads");
    if let Err(e) = tokio::fs::create_dir_all(&dir).await {
        return json_err(e);
    }
    let path = dir.join(format!("{}.zip", uuid::Uuid::new_v4()));
    if let Err(e) = tokio::fs::write(&path, &bytes).await {
        return json_err(e);
    }
    json_ok(json!({ "path": path.to_string_lossy() }))
}

async fn calendar_status(State(st): State<AppState>) -> impl IntoResponse {
    let (icloud_cals, icloud_err) = match calendar_sync::icloud_list_calendars() {
        Ok(c) => (c, None),
        Err(e) => (vec![], Some(e)),
    };
    let g_cfg = calendar_sync::load_google_config(&st.data_dir);
    let (google_cals, google_err) = if !g_cfg.refresh_token.is_empty() {
        match calendar_sync::google_list_calendars(&st.data_dir).await {
            Ok(c) => (c, None),
            Err(e) => (vec![], Some(e)),
        }
    } else {
        (vec![], None)
    };
    let bindings = calendar_sync::load_bindings(&st.data_dir);
    let links = calendar_sync::load_links(&st.data_dir);
    Json(json!({
        "icloud": {
            "available": icloud_err.is_none(),
            "calendars": icloud_cals,
            "error": icloud_err,
        },
        "google": {
            "hasClientConfig": !g_cfg.client_id.is_empty() && !g_cfg.client_secret.is_empty(),
            "connected": !g_cfg.refresh_token.is_empty() && google_err.is_none(),
            "calendars": google_cals,
            "error": google_err,
        },
        "bindings": bindings,
        "linkedCount": links.len(),
    }))
}

async fn get_calendar_bindings(State(st): State<AppState>) -> impl IntoResponse {
    Json(calendar_sync::load_bindings(&st.data_dir))
}

async fn save_calendar_bindings(
    State(st): State<AppState>,
    Json(body): Json<calendar_sync::CalendarBindings>,
) -> Response {
    match calendar_sync::save_bindings(&st.data_dir, &body) {
        Ok(()) => json_ok(json!({ "ok": true })),
        Err(e) => json_err(e),
    }
}

async fn save_google_config_handler(
    State(st): State<AppState>,
    Json(body): Json<calendar_sync::GoogleOAuthConfig>,
) -> Response {
    let mut cfg = calendar_sync::load_google_config(&st.data_dir);
    if !body.client_id.is_empty() {
        cfg.client_id = body.client_id;
    }
    if !body.client_secret.is_empty() {
        cfg.client_secret = body.client_secret;
    }
    if !body.redirect_uri.is_empty() {
        cfg.redirect_uri = body.redirect_uri;
    }
    if !body.refresh_token.is_empty() {
        cfg.refresh_token = body.refresh_token;
    }
    match calendar_sync::save_google_config(&st.data_dir, &cfg) {
        Ok(()) => json_ok(json!({ "ok": true })),
        Err(e) => json_err(e),
    }
}

async fn google_auth_url(
    State(st): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let mut cfg = calendar_sync::load_google_config(&st.data_dir);
    if cfg.client_id.is_empty() {
        return json_err("Configure Google Client ID & Secret first");
    }
    let redirect = q
        .get("redirect_uri")
        .cloned()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if cfg.redirect_uri.is_empty() {
                "http://127.0.0.1:3230/api/calendar/google/callback".to_string()
            } else {
                cfg.redirect_uri.clone()
            }
        });
    cfg.redirect_uri = redirect.clone();
    let _ = calendar_sync::save_google_config(&st.data_dir, &cfg);
    let url = format!(
        "https://accounts.google.com/o/oauth2/v2/auth?client_id={}&redirect_uri={}&response_type=code&scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fcalendar&access_type=offline&prompt=consent",
        cfg.client_id,
        redirect
    );
    json_ok(json!({ "url": url }))
}

async fn google_oauth_callback(
    State(st): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    let Some(code) = q.get("code") else {
        return Html("<h3>Missing authorization code</h3>".to_string());
    };
    match calendar_sync::google_exchange_code(&st.data_dir, code, "").await {
        Ok(()) => Html("<h3>Google Calendar connected! You can close this window and click Sync Now in Praxis Desk.</h3>".to_string()),
        Err(e) => Html(format!("<h3>Google OAuth failed: {}</h3>", e)),
    }
}

async fn calendar_sync_now(State(st): State<AppState>) -> impl IntoResponse {
    let report =
        calendar_sync::run_full_sync(&st.db, &st.md_dir, &st.data_dir, &st.recent_writes).await;
    if report.pulled_created > 0 || report.pulled_updated > 0 {
        let _ = st.events_tx.send(MdChangeEvent {
            kind: "md-changed".to_string(),
            page_id: "".to_string(),
            path: "".to_string(),
        });
    }
    Json(report)
}

async fn sse_events(
    State(st): State<AppState>,
) -> Sse<impl tokio_stream::Stream<Item = Result<SseEvent, Infallible>>> {
    let rx = st.events_tx.subscribe();
    let stream = BroadcastStream::new(rx).filter_map(|msg| match msg {
        Ok(ev) => Some(Ok(SseEvent::default().event(ev.kind).data(
            json!({ "pageId": ev.page_id, "path": ev.path }).to_string(),
        ))),
        Err(_) => None,
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

async fn get_page_markdown(
    State(st): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let Ok(page) = get_page_live(&st.db, &st.md_dir, &st.recent_writes, &id) else {
        return json_err("page not found");
    };
    let path = resolve_page_md_path(&st.db, &st.md_dir, &id).or_else(|| {
        write_page_to_md(&st.db, &st.md_dir, &st.recent_writes, &id);
        resolve_page_md_path(&st.db, &st.md_dir, &id)
    });
    let Some(path) = path else {
        return json_err("markdown path not found");
    };
    match tokio::fs::read_to_string(&path).await {
        Ok(raw) => (
            StatusCode::OK,
            [
                (axum::http::header::CONTENT_TYPE, "text/markdown; charset=utf-8"),
                (
                    axum::http::header::HeaderName::from_static("x-page-id"),
                    Box::leak(page.meta.id.into_boxed_str()),
                ),
                (
                    axum::http::header::HeaderName::from_static("x-page-path"),
                    Box::leak(path.to_string_lossy().to_string().into_boxed_str()),
                ),
            ],
            raw,
        )
            .into_response(),
        Err(e) => json_err(e),
    }
}

async fn put_page_markdown(
    State(st): State<AppState>,
    AxumPath(id): AxumPath<String>,
    body: String,
) -> Response {
    let path = resolve_page_md_path(&st.db, &st.md_dir, &id).or_else(|| {
        write_page_to_md(&st.db, &st.md_dir, &st.recent_writes, &id);
        resolve_page_md_path(&st.db, &st.md_dir, &id)
    });
    let Some(path) = path else {
        return json_err("page not found");
    };
    let final_md = if body.starts_with("---\n") || body.starts_with("---\r\n") {
        body
    } else if let Ok(existing_raw) = std::fs::read_to_string(&path) {
        if let Some(rest_idx) = existing_raw.strip_prefix("---\n").and_then(|s| s.find("\n---")) {
            let fm_end = 4 + rest_idx + 4;
            let fm = existing_raw[..fm_end].trim_end_matches(['\r', '\n']);
            format!("{fm}\n\n{body}")
        } else {
            format!("---\nid: {id}\n---\n\n{body}")
        }
    } else {
        format!("---\nid: {id}\n---\n\n{body}")
    };
    if let Err(e) = atomic_write_md(&path, &final_md, &st.recent_writes) {
        return json_err(e);
    }
    let _ = sync_md_file_to_db(&st.db, &st.md_dir, &path, &st.recent_writes);
    let _ = st.events_tx.send(MdChangeEvent {
        kind: "md-changed".to_string(),
        page_id: id.clone(),
        path: path.to_string_lossy().to_string(),
    });
    match get_page_live(&st.db, &st.md_dir, &st.recent_writes, &id) {
        Ok(page) => json_ok(page),
        Err(e) => json_err(e.0),
    }
}

async fn materialize_workspace(State(st): State<AppState>) -> Response {
    let db = Arc::clone(&st.db);
    let md_dir = st.md_dir.clone();
    let recent = Arc::clone(&st.recent_writes);
    match tokio::task::spawn_blocking(move || materialize_missing_pages_to_md(&db, &md_dir, &recent))
        .await
    {
        Ok((written, skipped)) => json_ok(json!({ "written": written, "skipped": skipped })),
        Err(e) => json_err(e),
    }
}

async fn serve_library_file(
    State(st): State<AppState>,
    AxumPath(stored): AxumPath<String>,
) -> Response {
    if !files::is_valid_name(&stored) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let path = st.db.files_dir.join(&stored);
    match tokio::fs::read(&path).await {
        Ok(bytes) => {
            let mime = library::mime_for(&stored);
            ([(axum::http::header::CONTENT_TYPE, mime)], bytes).into_response()
        }
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn rpc_dispatch(
    State(st): State<AppState>,
    AxumPath(cmd): AxumPath<String>,
    _headers: HeaderMap,
    body: Option<Json<Value>>,
) -> Response {
    let args = body.map(|b| b.0).unwrap_or_else(|| json!({}));
    let db = &st.db;
    let md_dir = &st.md_dir;
    let recent = &st.recent_writes;

    match cmd.as_str() {
        // ---- Pages (.md Source of Truth + SQLite Derived Index) ----
        "list_pages" => match db.list_pages() {
            Ok(v) => json_ok(v),
            Err(e) => json_err(e.0),
        },
        "get_page" => {
            let id = s_arg(&args, "id");
            match get_page_live(db, md_dir, recent, &id) {
                Ok(v) => json_ok(v),
                Err(e) => json_err(e.0),
            }
        }
        "create_page" => {
            let parent_id = opt_s(&args, "parentId").or_else(|| opt_s(&args, "parent_id"));
            let index = args.get("index").and_then(|v| v.as_u64()).map(|n| n as usize);
            let title = s_arg(&args, "title");
            let icon = s_arg(&args, "icon");
            match db.create_page(parent_id.as_deref(), index, &title, &icon) {
                Ok(meta) => {
                    write_page_to_md(db, md_dir, recent, &meta.id);
                    json_ok(meta)
                }
                Err(e) => json_err(e.0),
            }
        }
        "update_page" => {
            let id = s_arg(&args, "id");
            let patch: PagePatch = serde_json::from_value(
                args.get("patch").cloned().unwrap_or_else(|| json!({})),
            )
            .unwrap_or_default();
            let renamed = patch.title.is_some();
            match db.update_page(&id, patch) {
                Ok(ts) => {
                    write_page_to_md(db, md_dir, recent, &id);
                    if renamed {
                        if let Ok(subs) = db.list_live_subtree_ids(&id) {
                            for sid in subs {
                                if sid != id {
                                    write_page_to_md(db, md_dir, recent, &sid);
                                }
                            }
                        }
                    }
                    json_ok(ts)
                }
                Err(e) => json_err(e.0),
            }
        }
        "move_page" => {
            let id = s_arg(&args, "id");
            let parent_id = opt_s(&args, "parentId").or_else(|| opt_s(&args, "parent_id"));
            let index = args.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            match db.move_page(&id, parent_id.as_deref(), index) {
                Ok(()) => {
                    if let Ok(subs) = db.list_live_subtree_ids(&id) {
                        for sid in subs {
                            write_page_to_md(db, md_dir, recent, &sid);
                        }
                    } else {
                        write_page_to_md(db, md_dir, recent, &id);
                    }
                    json_ok(Value::Null)
                }
                Err(e) => json_err(e.0),
            }
        }
        "duplicate_page" => {
            let id = s_arg(&args, "id");
            match db.duplicate_page(&id) {
                Ok(meta) => {
                    write_page_to_md(db, md_dir, recent, &meta.id);
                    json_ok(meta)
                }
                Err(e) => json_err(e.0),
            }
        }
        "trash_page" => {
            let id = s_arg(&args, "id");
            let subtree = db
                .list_live_subtree_ids(&id)
                .unwrap_or_else(|_| vec![id.clone()]);
            match db.trash_page(&id) {
                Ok(ts) => {
                    for sid in subtree {
                        remove_page_md_and_state(db, md_dir, &sid);
                    }
                    json_ok(ts)
                }
                Err(e) => json_err(e.0),
            }
        }
        "restore_page" => {
            let id = s_arg(&args, "id");
            match db.restore_page(&id) {
                Ok(()) => {
                    if let Ok(subs) = db.list_live_subtree_ids(&id) {
                        for sid in subs {
                            write_page_to_md(db, md_dir, recent, &sid);
                        }
                    } else {
                        write_page_to_md(db, md_dir, recent, &id);
                    }
                    json_ok(Value::Null)
                }
                Err(e) => json_err(e.0),
            }
        }
        "delete_page" => {
            let id = s_arg(&args, "id");
            let subtree = db
                .list_live_subtree_ids(&id)
                .unwrap_or_else(|_| vec![id.clone()]);
            match db.delete_page(&id) {
                Ok(()) => {
                    for sid in subtree {
                        remove_page_md_and_state(db, md_dir, &sid);
                    }
                    json_ok(Value::Null)
                }
                Err(e) => json_err(e.0),
            }
        }
        "empty_trash" => match db.empty_trash() {
            Ok(()) => json_ok(Value::Null),
            Err(e) => json_err(e.0),
        },
        "search" => {
            let q = s_arg(&args, "query");
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(30) as usize;
            match db.search(&q, limit) {
                Ok(v) => json_ok(v),
                Err(e) => json_err(e.0),
            }
        }
        "page_contents" => {
            let ids: Vec<String> = serde_json::from_value(
                args.get("ids").cloned().unwrap_or_else(|| json!([])),
            )
            .unwrap_or_default();
            match db.page_contents(&ids) {
                Ok(v) => json_ok(v),
                Err(e) => json_err(e.0),
            }
        }
        "page_words" => match db.page_words() {
            Ok(v) => json_ok(v),
            Err(e) => json_err(e.0),
        },
        "backlinks" => {
            let id = s_arg(&args, "id");
            match db.backlinks(&id) {
                Ok(v) => json_ok(v),
                Err(e) => json_err(e.0),
            }
        }
        "link_graph" => match db.link_graph() {
            Ok(v) => json_ok(v),
            Err(e) => json_err(e.0),
        },

        // ---- Databases ----
        "list_databases" => match db.list_databases() {
            Ok(v) => json_ok(v),
            Err(e) => json_err(e.0),
        },
        "create_database" => {
            let parent_id = opt_s(&args, "parentId");
            let title = s_arg(&args, "title");
            let icon = s_arg(&args, "icon");
            let input: DatabaseInput = serde_json::from_value(
                args.get("input").cloned().unwrap_or_else(|| json!({})),
            )
            .unwrap_or(DatabaseInput {
                description: "".into(),
                properties: vec![],
                views: vec![],
                rows: vec![],
                automations: vec![],
            });
            match db.create_database(parent_id.as_deref(), &title, &icon, input) {
                Ok(created) => {
                    write_page_to_md(db, md_dir, recent, &created.page.id);
                    for r in &created.rows {
                        write_page_to_md(db, md_dir, recent, &r.page.id);
                    }
                    json_ok(created)
                }
                Err(e) => json_err(e.0),
            }
        }
        "update_database" => {
            let id = s_arg(&args, "id");
            let desc = s_arg(&args, "description");
            match db.update_database(&id, &desc) {
                Ok(()) => {
                    write_page_to_md(db, md_dir, recent, &id);
                    json_ok(Value::Null)
                }
                Err(e) => json_err(e.0),
            }
        }
        "save_page_layout" => {
            let id = s_arg(&args, "id");
            let layout = args.get("pageLayout").cloned().unwrap_or_else(|| json!({}));
            match db.save_page_layout(&id, &layout) {
                Ok(()) => {
                    write_page_to_md(db, md_dir, recent, &id);
                    json_ok(Value::Null)
                }
                Err(e) => json_err(e.0),
            }
        }
        "get_page_path" => {
            let id = s_arg(&args, "id");
            let path = resolve_page_md_path(db, md_dir, &id).or_else(|| {
                write_page_to_md(db, md_dir, recent, &id);
                resolve_page_md_path(db, md_dir, &id)
            });
            match path {
                Some(p) => json_ok(p.to_string_lossy().to_string()),
                None => json_ok(Value::Null),
            }
        }
        "save_property" => {
            let db_id = s_arg(&args, "dbId");
            let prop: SchemaItem = match serde_json::from_value(
                args.get("property").cloned().unwrap_or_else(|| json!({})),
            ) {
                Ok(p) => p,
                Err(e) => return json_err(e),
            };
            match db.save_property(&db_id, prop) {
                Ok(()) => {
                    write_page_to_md(db, md_dir, recent, &db_id);
                    json_ok(Value::Null)
                }
                Err(e) => json_err(e.0),
            }
        }
        "delete_property" => {
            let db_id = s_arg(&args, "dbId");
            let id = s_arg(&args, "id");
            match db.delete_property(&db_id, &id) {
                Ok(()) => {
                    write_page_to_md(db, md_dir, recent, &db_id);
                    json_ok(Value::Null)
                }
                Err(e) => json_err(e.0),
            }
        }
        "save_view" => {
            let db_id = s_arg(&args, "dbId");
            let view: SchemaItem = match serde_json::from_value(
                args.get("view").cloned().unwrap_or_else(|| json!({})),
            ) {
                Ok(v) => v,
                Err(e) => return json_err(e),
            };
            match db.save_view(&db_id, view) {
                Ok(()) => {
                    write_page_to_md(db, md_dir, recent, &db_id);
                    json_ok(Value::Null)
                }
                Err(e) => json_err(e.0),
            }
        }
        "delete_view" => {
            let db_id = s_arg(&args, "dbId");
            let id = s_arg(&args, "id");
            match db.delete_view(&db_id, &id) {
                Ok(()) => {
                    write_page_to_md(db, md_dir, recent, &db_id);
                    json_ok(Value::Null)
                }
                Err(e) => json_err(e.0),
            }
        }
        "list_rows" => {
            let db_ids: Option<Vec<String>> = args
                .get("dbIds")
                .and_then(|v| serde_json::from_value(v.clone()).ok());
            match db.list_rows_raw(db_ids.as_deref()) {
                Ok(v) => json_ok(v),
                Err(e) => json_err(e.0),
            }
        }
        "set_row_cover" => {
            let page_id = s_arg(&args, "pageId");
            let cover = args.get("cover").and_then(|v| v.as_str()).map(|s| s.to_string());
            match db.set_row_cover(&page_id, cover.as_deref()) {
                Ok(()) => {
                    write_page_to_md(db, md_dir, recent, &page_id);
                    json_ok(Value::Null)
                }
                Err(e) => json_err(e.0),
            }
        }
        "row_counts" => match db.row_counts() {
            Ok(v) => json_ok(v),
            Err(e) => json_err(e.0),
        },
        "list_rows_head" => {
            let db_id = s_arg(&args, "dbId");
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as usize;
            match db.list_rows_head(&db_id, limit) {
                Ok(v) => json_ok(v),
                Err(e) => json_err(e.0),
            }
        }
        "create_rows" => {
            let db_id = s_arg(&args, "dbId");
            let rows: Vec<NewRow> = serde_json::from_value(
                args.get("rows").cloned().unwrap_or_else(|| json!([])),
            )
            .unwrap_or_default();
            match db.create_rows(&db_id, rows) {
                Ok(created) => {
                    write_page_to_md(db, md_dir, recent, &db_id);
                    for r in &created {
                        write_page_to_md(db, md_dir, recent, &r.page.id);
                    }
                    json_ok(created)
                }
                Err(e) => json_err(e.0),
            }
        }
        "update_rows" => {
            let changes: Vec<RowChange> = serde_json::from_value(
                args.get("changes").cloned().unwrap_or_else(|| json!([])),
            )
            .unwrap_or_default();
            let ids: Vec<String> = changes.iter().map(|c| c.id.clone()).collect();
            match db.update_rows(changes) {
                Ok(ts) => {
                    for rid in ids {
                        write_page_to_md(db, md_dir, recent, &rid);
                    }
                    json_ok(ts)
                }
                Err(e) => json_err(e.0),
            }
        }
        "save_automation" => {
            let db_id = s_arg(&args, "dbId");
            let auto: SchemaItem = match serde_json::from_value(
                args.get("automation").cloned().unwrap_or_else(|| json!({})),
            ) {
                Ok(a) => a,
                Err(e) => return json_err(e),
            };
            match db.save_automation(&db_id, auto) {
                Ok(()) => {
                    write_page_to_md(db, md_dir, recent, &db_id);
                    json_ok(Value::Null)
                }
                Err(e) => json_err(e.0),
            }
        }
        "delete_automation" => {
            let db_id = s_arg(&args, "dbId");
            let id = s_arg(&args, "id");
            match db.delete_automation(&db_id, &id) {
                Ok(()) => {
                    write_page_to_md(db, md_dir, recent, &db_id);
                    json_ok(Value::Null)
                }
                Err(e) => json_err(e.0),
            }
        }

        // ---- Tags & Todos & Files ----
        "list_tags" => match db.list_tags() {
            Ok(v) => json_ok(v),
            Err(e) => json_err(e.0),
        },
        "set_tag_color" => {
            let name = s_arg(&args, "name");
            let color = s_arg(&args, "color");
            match db.set_tag_color(&name, &color) {
                Ok(()) => json_ok(Value::Null),
                Err(e) => json_err(e.0),
            }
        }
        "rename_tag" => {
            let old_name = s_arg(&args, "oldName");
            let new_name = opt_s(&args, "newName");
            match db.rename_tag(&old_name, new_name.as_deref()) {
                Ok(()) => json_ok(Value::Null),
                Err(e) => json_err(e.0),
            }
        }
        "list_todos" => match db.list_todos() {
            Ok(v) => json_ok(v),
            Err(e) => json_err(e.0),
        },
        "set_todo" => {
            let page_id = s_arg(&args, "pageId");
            let position = args.get("position").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let key = s_arg(&args, "key");
            let checked = args.get("checked").and_then(|v| v.as_bool()).unwrap_or(false);
            match db.set_todo(&page_id, position, &key, checked) {
                Ok(ts) => {
                    write_page_to_md(db, md_dir, recent, &page_id);
                    json_ok(ts)
                }
                Err(e) => json_err(e.0),
            }
        }
        "list_files" => match db.list_files() {
            Ok(v) => json_ok(v),
            Err(e) => json_err(e.0),
        },
        "file_usage" => match db.file_usage() {
            Ok(v) => json_ok(v),
            Err(e) => json_err(e.0),
        },
        "trash_item" => {
            let table: Table = serde_json::from_value(
                args.get("table").cloned().unwrap_or_else(|| json!("pages")),
            )
            .unwrap_or(Table::Pages);
            let id = s_arg(&args, "id");
            let subtree = if table == Table::Pages {
                db.list_live_subtree_ids(&id)
                    .unwrap_or_else(|_| vec![id.clone()])
            } else {
                vec![]
            };
            match db.trash_item(table, &id) {
                Ok(ts) => {
                    if table == Table::Pages {
                        for sid in subtree {
                            remove_page_md_and_state(db, md_dir, &sid);
                        }
                    }
                    json_ok(ts)
                }
                Err(e) => json_err(e.0),
            }
        }
        "restore_item" => {
            let table: Table = serde_json::from_value(
                args.get("table").cloned().unwrap_or_else(|| json!("pages")),
            )
            .unwrap_or(Table::Pages);
            let id = s_arg(&args, "id");
            match db.restore_item(table, &id) {
                Ok(()) => {
                    if table == Table::Pages {
                        if let Ok(subs) = db.list_live_subtree_ids(&id) {
                            for sid in subs {
                                write_page_to_md(db, md_dir, recent, &sid);
                            }
                        } else {
                            write_page_to_md(db, md_dir, recent, &id);
                        }
                    }
                    json_ok(Value::Null)
                }
                Err(e) => json_err(e.0),
            }
        }
        "delete_item" => {
            let table: Table = serde_json::from_value(
                args.get("table").cloned().unwrap_or_else(|| json!("pages")),
            )
            .unwrap_or(Table::Pages);
            let id = s_arg(&args, "id");
            let subtree = if table == Table::Pages {
                db.list_live_subtree_ids(&id)
                    .unwrap_or_else(|_| vec![id.clone()])
            } else {
                vec![]
            };
            match db.delete_item(table, &id) {
                Ok(()) => {
                    if table == Table::Pages {
                        for sid in subtree {
                            remove_page_md_and_state(db, md_dir, &sid);
                        }
                    }
                    json_ok(Value::Null)
                }
                Err(e) => json_err(e.0),
            }
        }
        "import_begin" => {
            let dir = s_arg(&args, "dir");
            match st.import.begin(std::path::Path::new(&dir)) {
                Ok(v) => json_ok(v),
                Err(e) => json_err(e.0),
            }
        }
        "import_begin_zip" => {
            let path = s_arg(&args, "path");
            match st.import.begin_zip(std::path::Path::new(&path)) {
                Ok(v) => json_ok(v),
                Err(e) => json_err(e.0),
            }
        }
        "import_read" => {
            let paths: Vec<String> = serde_json::from_value(
                args.get("paths").cloned().unwrap_or_else(|| json!([])),
            )
            .unwrap_or_default();
            match st.import.read(&paths) {
                Ok(v) => json_ok(v),
                Err(e) => json_err(e.0),
            }
        }
        "import_end" => {
            st.import.end();
            json_ok(Value::Null)
        }
        "import_attach" => {
            let path = s_arg(&args, "path");
            match st.import.file(&path).and_then(|from| {
                db.import_path(&from, path.rsplit('/').next().unwrap_or_default())
            }) {
                Ok(meta) => json_ok(meta),
                Err(e) => json_err(e.0),
            }
        }
        "data_info" => json_ok(json!({
            "folder": st.md_dir.to_string_lossy(),
            "defaultFolder": st.md_dir.to_string_lossy(),
            "custom": true,
            "dbBytes": 0,
            "filesBytes": 0,
        })),

        // ---- Stubbed Learning / Cloud / Sync / Desktop-only Modules ----
        "list_courses"
        | "list_assignments"
        | "list_events"
        | "list_occurrence_pages"
        | "list_cards"
        | "list_decks"
        | "card_schedule"
        | "list_chats"
        | "sync_files_todo"
        | "sync_file_names"
        | "sync_text_todo" => json_ok(Vec::<Value>::new()),

        "sync_status" => json_ok(json!({
            "on": false,
            "signedIn": false,
            "vaultId": null,
            "lastSync": null,
            "pending": 0
        })),
        "backup_status" => json_ok(json!({
            "folder": st.md_dir.to_string_lossy(),
            "lastBackup": null,
            "count": 0
        })),
        "sync_has_changes" => json_ok(false),
        "get_page_yjs" => json_ok(Vec::<u8>::new()),
        "secret_get" | "get_chat" => json_ok(Value::Null),
        _ => json_ok(Value::Null),
    }
}

#[tokio::main]
async fn main() {
    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(3230);
    let host = std::env::var("HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
    let home_dir = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    let md_dir = PathBuf::from(
        std::env::var("PRAXISDESK_MD_DIR")
            .or_else(|_| std::env::var("THOUGHTDESK_MD_DIR"))
            .unwrap_or_else(|_| format!("{}/.praxis-desk/workspace", home_dir)),
    );
    let data_dir = PathBuf::from(
        std::env::var("PRAXISDESK_DATA_DIR")
            .or_else(|_| std::env::var("THOUGHTDESK_DATA_DIR"))
            .unwrap_or_else(|_| format!("{}/.praxis-desk/index", home_dir)),
    );
    let dist_dir = PathBuf::from(
        std::env::var("PRAXISDESK_DIST_DIR")
            .or_else(|_| std::env::var("THOUGHTDESK_DIST_DIR"))
            .unwrap_or_else(|_| "dist".to_string()),
    );

    std::fs::create_dir_all(&md_dir).expect("create md_dir");
    std::fs::create_dir_all(&data_dir).expect("create data_dir");

    let db = Arc::new(Db::open(&data_dir).expect("open sqlite derived index"));
    let recent_writes: RecentWrites = Arc::new(Mutex::new(HashMap::new()));
    let (events_tx, _) = broadcast::channel::<MdChangeEvent>(64);
    let _watcher_slot: Arc<Mutex<Option<Box<dyn std::any::Any + Send>>>> =
        Arc::new(Mutex::new(None));

    {
        let db_h = Arc::clone(&db);
        let md_h = md_dir.clone();
        let rw_h = Arc::clone(&recent_writes);
        let tx_h = events_tx.clone();
        let ws = Arc::clone(&_watcher_slot);
        tokio::task::spawn_blocking(move || {
            hydrate_workspace_from_md(&db_h, &md_h, &rw_h);
            match spawn_md_watcher(Arc::clone(&db_h), md_h, Arc::clone(&rw_h), tx_h.clone()) {
                Ok(w) => {
                    *ws.lock().unwrap() = Some(Box::new(w));
                }
                Err(e) => eprintln!("[md_store] start watcher failed: {e}"),
            }
            let _ = tx_h.send(MdChangeEvent {
                kind: "md-changed".to_string(),
                page_id: String::new(),
                path: String::new(),
            });
        });
    }

    let st = AppState {
        db,
        md_dir: md_dir.clone(),
        data_dir: data_dir.clone(),
        dist_dir: dist_dir.clone(),
        prefs_path: data_dir.join("prefs.json"),
        recent_writes,
        events_tx,
        import: Arc::new(import::Import::default()),
        export: Arc::new(export::Export::default()),
    };

    let spa_fallback = ServeDir::new(&dist_dir).not_found_service(ServeFile::new(dist_dir.join("index.html")));

    let app = Router::new()
        .route("/api/health", get(health))
        .route("/p/{id}", get(serve_spa_index))
        .route("/page/{id}", get(serve_spa_index))
        .route("/api/prefs", get(get_prefs).post(save_prefs))
        .route("/api/import/upload", post(upload_import_zip))
        .route("/api/calendar/status", get(calendar_status))
        .route("/api/calendar/bindings", get(get_calendar_bindings).post(save_calendar_bindings))
        .route("/api/calendar/google/config", post(save_google_config_handler))
        .route("/api/calendar/google/auth-url", get(google_auth_url))
        .route("/api/calendar/google/callback", get(google_oauth_callback))
        .route("/api/calendar/sync-now", post(calendar_sync_now))
        .route("/api/events", get(sse_events))
        .route(
            "/api/pages/{id}/markdown",
            get(get_page_markdown).put(put_page_markdown),
        )
        .route("/api/workspace/materialize", post(materialize_workspace))
        .route("/api/files/{stored}", get(serve_library_file))
        .route("/api/rpc/{cmd}", post(rpc_dispatch))
        .fallback_service(spa_fallback)
        .layer(DefaultBodyLimit::max(256 * 1024 * 1024))
        .layer(CorsLayer::permissive())
        .layer(tower_http::compression::CompressionLayer::new())
        .with_state(st.clone());

    // Background two-way calendar sync loop (every 30s when enabled)
    let bg = st.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(30));
        loop {
            interval.tick().await;
            let b = calendar_sync::load_bindings(&bg.data_dir);
            if b.enabled {
                let rep = calendar_sync::run_full_sync(
                    &bg.db,
                    &bg.md_dir,
                    &bg.data_dir,
                    &bg.recent_writes,
                )
                .await;
                if rep.pulled_created > 0 || rep.pulled_updated > 0 {
                    let _ = bg.events_tx.send(MdChangeEvent {
                        kind: "md-changed".to_string(),
                        page_id: "".to_string(),
                        path: "".to_string(),
                    });
                }
            }
        }
    });

    let addr: SocketAddr = format!("{}:{}", host, port).parse().expect("valid bind addr");
    println!(
        "[praxis-desk-web] listening on http://{} (md_dir={})",
        addr,
        md_dir.display()
    );
    let listener = tokio::net::TcpListener::bind(addr).await.expect("bind port");
    axum::serve(listener, app).await.expect("serve");
}
