use crate::databases::{NewRow, RowChange};
use crate::db::Db;
use crate::md_store::{write_page_to_md, RecentWrites};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalCalendar {
    pub provider: String, // "icloud" | "google"
    pub id: String,
    pub title: String,
    pub source: String,
    pub writable: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalEvent {
    pub provider: String,
    pub calendar_id: String,
    pub uid: String,
    pub event_identifier: String,
    pub title: String,
    pub start: String,
    pub end: String,
    pub all_day: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct CalendarTarget {
    pub provider: String,
    pub calendar_id: String,
    #[serde(default)]
    pub calendar_name: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarBindings {
    #[serde(default)]
    pub enabled: bool,
    pub tasks_db_id: Option<String>,
    pub projects_db_id: Option<String>,
    pub project_relation_prop_id: Option<String>,
    pub date_prop_id: Option<String>,
    pub fallback_calendar: Option<CalendarTarget>,
    #[serde(default)]
    pub project_calendars: HashMap<String, CalendarTarget>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventLink {
    pub task_page_id: String,
    pub provider: String,
    pub calendar_id: String,
    pub external_uid: String,
    pub event_identifier: String,
    pub last_title: String,
    pub last_start: String,
    pub last_end: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleOAuthConfig {
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    #[serde(default)]
    pub redirect_uri: String,
    #[serde(default)]
    pub refresh_token: String,
    #[serde(default)]
    pub access_token: String,
    #[serde(default)]
    pub expires_at: i64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncReport {
    pub ok: bool,
    pub pulled_created: usize,
    pub pulled_updated: usize,
    pub pushed_upserted: usize,
    pub errors: Vec<String>,
}

fn exe_sibling(name: &str) -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(name)))
        .unwrap_or_else(|| PathBuf::from(name))
}

fn icloud_app() -> PathBuf {
    std::env::var_os("PRAXISDESK_ICLOUD_APP")
        .or_else(|| std::env::var_os("THOUGHTDESK_ICLOUD_APP"))
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let primary = exe_sibling("PraxisDeskCalendarSync.app");
            if primary.exists() {
                return primary;
            }
            let legacy = exe_sibling("ThoughtDeskCalendarSync.app");
            if legacy.exists() {
                legacy
            } else {
                primary
            }
        })
}

fn icloud_bin() -> PathBuf {
    std::env::var_os("PRAXISDESK_ICLOUD_BIN")
        .or_else(|| std::env::var_os("THOUGHTDESK_ICLOUD_BIN"))
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let primary = exe_sibling("pd-icloud-cal");
            if primary.exists() {
                return primary;
            }
            let legacy = exe_sibling("td-icloud-cal");
            if legacy.exists() {
                legacy
            } else {
                primary
            }
        })
}

/// Runs pd-icloud-cal via LaunchServices (`PraxisDeskCalendarSync.app`, falling back to legacy `ThoughtDeskCalendarSync.app`) so macOS TCC
/// attributes kTCCServiceCalendar to our own Info.plist bundle instead of a parent IDE/daemon.
fn run_icloud_cal(args: &[&str]) -> Result<Vec<u8>, String> {
    let app = icloud_app();
    if app.exists() {
        let nonce = format!(
            "{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        let tmp_dir = std::env::temp_dir();
        let out_path = tmp_dir.join(format!("pd_cal_out_{}.json", nonce));
        let err_path = tmp_dir.join(format!("pd_cal_err_{}.json", nonce));
        let mut cmd = Command::new("/usr/bin/open");
        cmd.args([
            "-W",
            "-n",
            "-g",
            "-a",
            app.to_string_lossy().as_ref(),
            "--stdout",
            out_path.to_string_lossy().as_ref(),
            "--stderr",
            err_path.to_string_lossy().as_ref(),
            "--args",
        ]);
        cmd.args(args);
        let status = cmd
            .status()
            .map_err(|e| format!("Failed to launch {}: {}", app.display(), e))?;
        let stdout = std::fs::read(&out_path).unwrap_or_default();
        let stderr = std::fs::read_to_string(&err_path).unwrap_or_default();
        let _ = std::fs::remove_file(&out_path);
        let _ = std::fs::remove_file(&err_path);
        let err_trim = stderr.trim();
        if !status.success() || (stdout.is_empty() && !err_trim.is_empty()) {
            return Err(if err_trim.is_empty() {
                "PraxisDeskCalendarSync.app failed".into()
            } else {
                err_trim.to_string()
            });
        }
        return Ok(stdout);
    }

    let out = Command::new(icloud_bin())
        .args(args)
        .output()
        .map_err(|e| format!("Failed to run td-icloud-cal: {}", e))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            "td-icloud-cal failed".into()
        } else {
            err
        });
    }
    Ok(out.stdout)
}

pub fn load_bindings(data_dir: &Path) -> CalendarBindings {
    let p = data_dir.join("calendar_bindings.json");
    std::fs::read_to_string(p)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_bindings(data_dir: &Path, b: &CalendarBindings) -> Result<(), String> {
    let p = data_dir.join("calendar_bindings.json");
    let tmp = p.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(b).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &p).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn load_links(data_dir: &Path) -> HashMap<String, EventLink> {
    let p = data_dir.join("calendar_links.json");
    std::fs::read_to_string(p)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_links(data_dir: &Path, links: &HashMap<String, EventLink>) -> Result<(), String> {
    let p = data_dir.join("calendar_links.json");
    let tmp = p.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(links).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &p).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn load_google_config(data_dir: &Path) -> GoogleOAuthConfig {
    let p = data_dir.join("google_calendar.json");
    let mut cfg: GoogleOAuthConfig = std::fs::read_to_string(p)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    if cfg.client_id.is_empty() {
        if let Ok(v) = std::env::var("GOOGLE_CALENDAR_CLIENT_ID") {
            cfg.client_id = v;
        }
    }
    if cfg.client_secret.is_empty() {
        if let Ok(v) = std::env::var("GOOGLE_CALENDAR_CLIENT_SECRET") {
            cfg.client_secret = v;
        }
    }
    if cfg.refresh_token.is_empty() {
        if let Ok(v) = std::env::var("GOOGLE_CALENDAR_REFRESH_TOKEN") {
            cfg.refresh_token = v;
        }
    }
    cfg
}

pub fn save_google_config(data_dir: &Path, cfg: &GoogleOAuthConfig) -> Result<(), String> {
    let p = data_dir.join("google_calendar.json");
    let tmp = p.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &p).map_err(|e| e.to_string())?;
    Ok(())
}

// ------------------------------------------------------------------ iCloud EventKit

pub fn icloud_list_calendars() -> Result<Vec<ExternalCalendar>, String> {
    let stdout = run_icloud_cal(&["calendars"])?;
    let items: Vec<Value> = serde_json::from_slice(&stdout).map_err(|e| e.to_string())?;
    Ok(items
        .into_iter()
        .map(|v| ExternalCalendar {
            provider: "icloud".into(),
            id: v["id"].as_str().unwrap_or("").to_string(),
            title: v["title"].as_str().unwrap_or("").to_string(),
            source: v["source"].as_str().unwrap_or("iCloud").to_string(),
            writable: v["writable"].as_bool().unwrap_or(true),
        })
        .collect())
}

pub fn icloud_list_events(cal_id: &str) -> Result<Vec<ExternalEvent>, String> {
    let stdout = run_icloud_cal(&["events", "--calendar", cal_id])?;
    let items: Vec<Value> = serde_json::from_slice(&stdout).map_err(|e| e.to_string())?;
    Ok(items
        .into_iter()
        .map(|v| ExternalEvent {
            provider: "icloud".into(),
            calendar_id: cal_id.to_string(),
            uid: v["uid"].as_str().unwrap_or("").to_string(),
            event_identifier: v["eventIdentifier"].as_str().unwrap_or("").to_string(),
            title: v["title"].as_str().unwrap_or("").to_string(),
            start: v["start"].as_str().unwrap_or("").to_string(),
            end: v["end"].as_str().unwrap_or("").to_string(),
            all_day: v["allDay"].as_bool().unwrap_or(false),
        })
        .collect())
}

pub fn icloud_upsert_event(
    cal_id: &str,
    uid: Option<&str>,
    ev_id: Option<&str>,
    title: &str,
    start: &str,
    end: &str,
    all_day: bool,
) -> Result<(String, String), String> {
    let all_day_str = if all_day { "true" } else { "false" };
    let mut args = vec![
        "upsert",
        "--calendar",
        cal_id,
        "--title",
        title,
        "--start",
        start,
        "--end",
        end,
        "--all-day",
        all_day_str,
    ];
    if let Some(u) = uid.filter(|s| !s.is_empty()) {
        args.push("--uid");
        args.push(u);
    }
    if let Some(e) = ev_id.filter(|s| !s.is_empty()) {
        args.push("--event-id");
        args.push(e);
    }
    let stdout = run_icloud_cal(&args)?;
    let v: Value = serde_json::from_slice(&stdout).map_err(|e| e.to_string())?;
    Ok((
        v["uid"].as_str().unwrap_or("").to_string(),
        v["eventIdentifier"].as_str().unwrap_or("").to_string(),
    ))
}

pub fn icloud_delete_event(cal_id: &str, ev_id: &str) -> Result<(), String> {
    if ev_id.is_empty() {
        return Ok(());
    }
    let _ = run_icloud_cal(&["delete", "--calendar", cal_id, "--event-id", ev_id]);
    Ok(())
}

// ------------------------------------------------------------------ Google Calendar REST v3

pub async fn google_ensure_token(data_dir: &Path) -> Result<String, String> {
    let mut cfg = load_google_config(data_dir);
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    if !cfg.access_token.is_empty() && cfg.expires_at > now_secs + 60 {
        return Ok(cfg.access_token);
    }
    if cfg.client_id.is_empty() || cfg.client_secret.is_empty() || cfg.refresh_token.is_empty() {
        return Err("Google Calendar not connected (missing client_id/client_secret/refresh_token)".into());
    }

    let client = reqwest::Client::new();
    let res = client
        .post("https://oauth2.googleapis.com/token")
        .form(&[
            ("client_id", cfg.client_id.as_str()),
            ("client_secret", cfg.client_secret.as_str()),
            ("refresh_token", cfg.refresh_token.as_str()),
            ("grant_type", "refresh_token"),
        ])
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = res.status();
    let data: Value = res.json().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!("Google token refresh failed: {}", data));
    }
    let token = data["access_token"]
        .as_str()
        .ok_or_else(|| "Missing access_token in Google response".to_string())?
        .to_string();
    let expires_in = data["expires_in"].as_i64().unwrap_or(3600);
    cfg.access_token = token.clone();
    cfg.expires_at = now_secs + expires_in;
    let _ = save_google_config(data_dir, &cfg);
    Ok(token)
}

pub async fn google_exchange_code(data_dir: &Path, code: &str, redirect_uri: &str) -> Result<(), String> {
    let mut cfg = load_google_config(data_dir);
    if cfg.client_id.is_empty() || cfg.client_secret.is_empty() {
        return Err("Missing Google client_id/client_secret".into());
    }
    let redir = if redirect_uri.is_empty() {
        cfg.redirect_uri.clone()
    } else {
        redirect_uri.to_string()
    };
    let client = reqwest::Client::new();
    let res = client
        .post("https://oauth2.googleapis.com/token")
        .form(&[
            ("code", code),
            ("client_id", cfg.client_id.as_str()),
            ("client_secret", cfg.client_secret.as_str()),
            ("redirect_uri", redir.as_str()),
            ("grant_type", "authorization_code"),
        ])
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = res.status();
    let data: Value = res.json().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!("Google OAuth exchange failed: {}", data));
    }
    if let Some(rt) = data["refresh_token"].as_str() {
        cfg.refresh_token = rt.to_string();
    }
    if let Some(at) = data["access_token"].as_str() {
        cfg.access_token = at.to_string();
        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        cfg.expires_at = now_secs + data["expires_in"].as_i64().unwrap_or(3600);
    }
    save_google_config(data_dir, &cfg)
}

pub async fn google_list_calendars(data_dir: &Path) -> Result<Vec<ExternalCalendar>, String> {
    let token = google_ensure_token(data_dir).await?;
    let client = reqwest::Client::new();
    let res = client
        .get("https://www.googleapis.com/calendar/v3/users/me/calendarList")
        .bearer_auth(&token)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = res.status();
    let data: Value = res.json().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!("Google calendarList failed: {}", data));
    }
    let items = data["items"].as_array().cloned().unwrap_or_default();
    Ok(items
        .into_iter()
        .map(|v| {
            let role = v["accessRole"].as_str().unwrap_or("");
            ExternalCalendar {
                provider: "google".into(),
                id: v["id"].as_str().unwrap_or("").to_string(),
                title: v["summary"].as_str().unwrap_or("").to_string(),
                source: "Google Calendar".into(),
                writable: role == "owner" || role == "writer",
            }
        })
        .collect())
}

pub async fn google_list_events(data_dir: &Path, cal_id: &str) -> Result<Vec<ExternalEvent>, String> {
    let token = google_ensure_token(data_dir).await?;
    let client = reqwest::Client::new();
    let url = format!(
        "https://www.googleapis.com/calendar/v3/calendars/{}/events?singleEvents=true&maxResults=100",
        url_encode(cal_id)
    );
    let res = client
        .get(&url)
        .bearer_auth(&token)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = res.status();
    let data: Value = res.json().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!("Google list events failed: {}", data));
    }
    let items = data["items"].as_array().cloned().unwrap_or_default();
    Ok(items
        .into_iter()
        .filter(|v| v["status"].as_str() != Some("cancelled"))
        .map(|v| {
            let all_day = v["start"]["date"].is_string();
            let start = v["start"]["dateTime"]
                .as_str()
                .or_else(|| v["start"]["date"].as_str())
                .unwrap_or("")
                .to_string();
            let end = v["end"]["dateTime"]
                .as_str()
                .or_else(|| v["end"]["date"].as_str())
                .unwrap_or("")
                .to_string();
            let id = v["id"].as_str().unwrap_or("").to_string();
            ExternalEvent {
                provider: "google".into(),
                calendar_id: cal_id.to_string(),
                uid: v["iCalUID"].as_str().unwrap_or(&id).to_string(),
                event_identifier: id,
                title: v["summary"].as_str().unwrap_or("").to_string(),
                start,
                end,
                all_day,
            }
        })
        .collect())
}

pub async fn google_upsert_event(
    data_dir: &Path,
    cal_id: &str,
    event_id: Option<&str>,
    title: &str,
    start: &str,
    end: &str,
    all_day: bool,
) -> Result<(String, String), String> {
    let token = google_ensure_token(data_dir).await?;
    let client = reqwest::Client::new();
    let start_obj = if all_day {
        json!({ "date": &start[..start.len().min(10)] })
    } else {
        json!({ "dateTime": normalize_rfc3339(start) })
    };
    let end_obj = if all_day {
        json!({ "date": &end[..end.len().min(10)] })
    } else {
        json!({ "dateTime": normalize_rfc3339(end) })
    };
    // Intentionally ONLY summary/start/end — never upload private .md notes
    let body = json!({
        "summary": title,
        "start": start_obj,
        "end": end_obj,
    });
    let res = if let Some(eid) = event_id.filter(|s| !s.is_empty()) {
        let url = format!(
            "https://www.googleapis.com/calendar/v3/calendars/{}/events/{}",
            url_encode(cal_id),
            url_encode(eid)
        );
        client.patch(&url).bearer_auth(&token).json(&body).send().await
    } else {
        let url = format!(
            "https://www.googleapis.com/calendar/v3/calendars/{}/events",
            url_encode(cal_id)
        );
        client.post(&url).bearer_auth(&token).json(&body).send().await
    }
    .map_err(|e| e.to_string())?;
    let status = res.status();
    let data: Value = res.json().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!("Google upsert failed: {}", data));
    }
    let id = data["id"].as_str().unwrap_or("").to_string();
    let uid = data["iCalUID"].as_str().unwrap_or(&id).to_string();
    Ok((uid, id))
}

pub async fn google_delete_event(data_dir: &Path, cal_id: &str, event_id: &str) -> Result<(), String> {
    if event_id.is_empty() {
        return Ok(());
    }
    let token = google_ensure_token(data_dir).await?;
    let client = reqwest::Client::new();
    let url = format!(
        "https://www.googleapis.com/calendar/v3/calendars/{}/events/{}",
        url_encode(cal_id),
        url_encode(event_id)
    );
    let _ = client.delete(&url).bearer_auth(&token).send().await;
    Ok(())
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.' || b == b'~' {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn normalize_rfc3339(s: &str) -> String {
    let t = s.trim();
    if t.len() == 10 {
        format!("{}T09:00:00Z", t)
    } else if t.len() == 16 && t.contains('T') {
        format!("{}:00Z", t)
    } else if t.ends_with('Z') || t.contains('+') {
        t.to_string()
    } else {
        format!("{}Z", t)
    }
}

fn default_end_for_start(start: &str) -> (String, bool) {
    let t = start.trim();
    if t.len() == 10 {
        (t.to_string(), true)
    } else {
        (normalize_rfc3339(t), false)
    }
}

// ------------------------------------------------------------------ Project-Routed Two-Way Sync

fn resolve_target_for_row(bindings: &CalendarBindings, cells: &Value) -> Option<CalendarTarget> {
    if let Some(rel_prop) = &bindings.project_relation_prop_id {
        if let Some(val) = cells.get(rel_prop) {
            let proj_id = val
                .as_array()
                .and_then(|arr| arr.first())
                .and_then(|v| v.as_str())
                .or_else(|| val.as_str());
            if let Some(pid) = proj_id {
                if let Some(target) = bindings.project_calendars.get(pid) {
                    return Some(target.clone());
                }
            }
        }
    }
    bindings.fallback_calendar.clone()
}

fn calendar_to_project_map(bindings: &CalendarBindings) -> HashMap<(String, String), String> {
    let mut m = HashMap::new();
    for (proj_id, tgt) in &bindings.project_calendars {
        m.entry((tgt.provider.clone(), tgt.calendar_id.clone()))
            .or_insert_with(|| proj_id.clone());
    }
    m
}

pub async fn run_full_sync(
    db: &Db,
    md_dir: &Path,
    data_dir: &Path,
    recent: &RecentWrites,
) -> SyncReport {
    let bindings = load_bindings(data_dir);
    let mut report = SyncReport {
        ok: true,
        pulled_created: 0,
        pulled_updated: 0,
        pushed_upserted: 0,
        errors: vec![],
    };

    let Some(tasks_db_id) = bindings.tasks_db_id.clone() else {
        report.ok = false;
        report.errors.push("No tasks_db_id configured in calendar bindings".into());
        return report;
    };
    let Some(date_prop_id) = bindings.date_prop_id.clone() else {
        report.ok = false;
        report.errors.push("No date_prop_id configured in calendar bindings".into());
        return report;
    };

    let mut links = load_links(data_dir);
    let mut targets: HashSet<CalendarTarget> = bindings.project_calendars.values().cloned().collect();
    if let Some(fb) = &bindings.fallback_calendar {
        targets.insert(fb.clone());
    }
    let cal_to_proj = calendar_to_project_map(&bindings);

    // Build reverse lookup: external_uid -> task_page_id
    let mut uid_to_task: HashMap<String, String> = links
        .values()
        .map(|l| (l.external_uid.clone(), l.task_page_id.clone()))
        .collect();

    // 1. PULL: External Calendars -> Tasks DB + .md
    for tgt in &targets {
        let evs_res = match tgt.provider.as_str() {
            "icloud" => icloud_list_events(&tgt.calendar_id),
            "google" => google_list_events(data_dir, &tgt.calendar_id).await,
            _ => continue,
        };
        let evs = match evs_res {
            Ok(v) => v,
            Err(e) => {
                report.errors.push(format!("{}/{}: {}", tgt.provider, tgt.calendar_id, e));
                continue;
            }
        };

        for ev in evs {
            let date_str = if ev.all_day || ev.start.len() <= 10 {
                ev.start.chars().take(10).collect::<String>()
            } else {
                ev.start.clone()
            };
            if let Some(task_id) = uid_to_task.get(&ev.uid).cloned() {
                if let Some(link) = links.get_mut(&task_id) {
                    if link.last_title != ev.title || link.last_start != ev.start {
                        let _ = db.update_page(
                            &task_id,
                            crate::db::PagePatch {
                                title: Some(ev.title.clone()),
                                ..Default::default()
                            },
                        );
                        let mut cells = serde_json::Map::new();
                        cells.insert(date_prop_id.clone(), json!(date_str));
                        let _ = db.update_rows(vec![RowChange {
                            id: task_id.clone(),
                            cells: Some(cells),
                            sort_key: None,
                        }]);
                        write_page_to_md(db, md_dir, recent, &task_id);
                        link.last_title = ev.title.clone();
                        link.last_start = ev.start.clone();
                        link.last_end = ev.end.clone();
                        report.pulled_updated += 1;
                    }
                }
            } else {
                // New external event -> create Task row + .md file, auto-linked to Project
                let mut cells = serde_json::Map::new();
                cells.insert(date_prop_id.clone(), json!(date_str));
                if let (Some(rel_prop), Some(proj_id)) = (
                    &bindings.project_relation_prop_id,
                    cal_to_proj.get(&(tgt.provider.clone(), tgt.calendar_id.clone())),
                ) {
                    cells.insert(rel_prop.clone(), json!([proj_id]));
                }
                if let Ok(created) = db.create_rows(
                    &tasks_db_id,
                    vec![NewRow {
                        title: ev.title.clone(),
                        icon: "📅".into(),
                        cells,
                        sort_key: String::new(),
                        from_template: String::new(),
                        template: false,
                    }],
                ) {
                    if let Some(row) = created.first() {
                        let tid = row.page.id.clone();
                        write_page_to_md(db, md_dir, recent, &tasks_db_id);
                        write_page_to_md(db, md_dir, recent, &tid);
                        uid_to_task.insert(ev.uid.clone(), tid.clone());
                        links.insert(
                            tid.clone(),
                            EventLink {
                                task_page_id: tid,
                                provider: tgt.provider.clone(),
                                calendar_id: tgt.calendar_id.clone(),
                                external_uid: ev.uid.clone(),
                                event_identifier: ev.event_identifier.clone(),
                                last_title: ev.title.clone(),
                                last_start: ev.start.clone(),
                                last_end: ev.end.clone(),
                            },
                        );
                        report.pulled_created += 1;
                    }
                }
            }
        }
    }

    // 2. PUSH: Tasks DB rows -> Project-Routed External Calendars
    if let Ok(rows) = db.list_rows_raw(Some(&[tasks_db_id.clone()])) {
        let pages: HashMap<String, String> = db
            .list_pages()
            .unwrap_or_default()
            .into_iter()
            .map(|p| (p.id, p.title))
            .collect();

        for row in rows {
            let cells_val: Value =
                serde_json::from_str(row.cells.get()).unwrap_or_else(|_| json!({}));
            let Some(date_val) = cells_val.get(&date_prop_id).and_then(|v| v.as_str()) else {
                continue;
            };
            if date_val.trim().is_empty() {
                continue;
            }
            let Some(target) = resolve_target_for_row(&bindings, &cells_val) else {
                continue;
            };
            let title = pages.get(&row.id).cloned().unwrap_or_else(|| "Untitled".into());
            let (end_val, all_day) = default_end_for_start(date_val);

            let existing = links.get(&row.id).cloned();
            let needs_move = existing
                .as_ref()
                .map(|l| l.provider != target.provider || l.calendar_id != target.calendar_id)
                .unwrap_or(false);
            let needs_upsert = needs_move
                || existing
                    .as_ref()
                    .map(|l| l.last_title != title || l.last_start != date_val)
                    .unwrap_or(true);

            if !needs_upsert {
                continue;
            }

            if needs_move {
                if let Some(old) = &existing {
                    match old.provider.as_str() {
                        "icloud" => {
                            let _ = icloud_delete_event(&old.calendar_id, &old.event_identifier);
                        }
                        "google" => {
                            let _ = google_delete_event(data_dir, &old.calendar_id, &old.event_identifier).await;
                        }
                        _ => {}
                    }
                }
            }

            let cur_ev_id = if needs_move {
                None
            } else {
                existing.as_ref().map(|l| l.event_identifier.as_str())
            };
            let cur_uid = if needs_move {
                None
            } else {
                existing.as_ref().map(|l| l.external_uid.as_str())
            };

            let upsert_res = match target.provider.as_str() {
                "icloud" => icloud_upsert_event(
                    &target.calendar_id,
                    cur_uid,
                    cur_ev_id,
                    &title,
                    date_val,
                    &end_val,
                    all_day,
                ),
                "google" => {
                    google_upsert_event(
                        data_dir,
                        &target.calendar_id,
                        cur_ev_id,
                        &title,
                        date_val,
                        &end_val,
                        all_day,
                    )
                    .await
                }
                _ => continue,
            };

            match upsert_res {
                Ok((uid, ev_id)) => {
                    links.insert(
                        row.id.clone(),
                        EventLink {
                            task_page_id: row.id.clone(),
                            provider: target.provider,
                            calendar_id: target.calendar_id,
                            external_uid: uid,
                            event_identifier: ev_id,
                            last_title: title,
                            last_start: date_val.to_string(),
                            last_end: end_val,
                        },
                    );
                    report.pushed_upserted += 1;
                }
                Err(e) => report.errors.push(format!("push {}: {}", row.id, e)),
            }
        }
    }

    let _ = save_links(data_dir, &links);
    report
}
