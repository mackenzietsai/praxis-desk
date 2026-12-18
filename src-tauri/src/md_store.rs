use crate::databases::{Database, Row, SchemaItem};
use crate::db::{now, Db, MdBatchCommitItem, MdDbRow, MdDbSchema, MdUpsertRecord, Page, PageMeta};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::UNIX_EPOCH;
use tokio::sync::broadcast;

pub type RecentWrites = Arc<Mutex<HashMap<PathBuf, String>>>;

#[derive(Default)]
struct TreeState {
    /// Directory path -> parent page ID
    folder_to_page: HashMap<PathBuf, String>,
    /// Page ID -> current .md path on disk
    page_to_path: HashMap<String, PathBuf>,
}

static TREE_STATE: LazyLock<Mutex<TreeState>> = LazyLock::new(|| Mutex::new(TreeState::default()));

fn is_ignored_dir(name: &str) -> bool {
    name.starts_with('.')
        || matches!(
            name,
            "node_modules" | "target" | "dist" | "build" | "__pycache__"
        )
}

fn clean_stem(stem: &str) -> &str {
    if let Some((base, suffix)) = stem.rsplit_once("__") {
        let is_hex8 = suffix.len() == 8 && suffix.chars().all(|c| c.is_ascii_hexdigit());
        let is_uuid36 =
            suffix.len() == 36 && suffix.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
        if is_hex8 || is_uuid36 {
            return base;
        }
    }
    stem
}

fn folder_name_for_title(title: &str) -> String {
    slugify(title)
}

#[derive(Clone, Debug)]
pub struct MdChangeEvent {
    pub kind: String,
    pub page_id: String,
    pub path: String,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
}

fn file_stat(path: &Path) -> Option<(i64, u64)> {
    let meta = fs::metadata(path).ok()?;
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as i64)
        .unwrap_or(0);
    Some((mtime_ns, meta.len()))
}

fn rel_path_of(md_dir: &Path, path: &Path) -> String {
    path.strip_prefix(md_dir)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn slugify(title: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in title.trim().chars() {
        if ch.is_alphanumeric() || ('\u{4e00}'..='\u{9fff}').contains(&ch) {
            out.push(ch);
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
        if out.chars().count() >= 48 {
            break;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "untitled".to_string()
    } else {
        trimmed
    }
}

pub fn page_filename(title: &str, id: &str) -> String {
    let safe_id: String = id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    format!("{}__{}.md", slugify(title), safe_id)
}

pub fn resolve_page_md_path(db: &Db, md_dir: &Path, id: &str) -> Option<PathBuf> {
    if let Some(p) = TREE_STATE.lock().unwrap().page_to_path.get(id).cloned() {
        if p.exists() {
            return Some(p);
        }
    }
    if let Ok(Some((rel, _, _, _))) = db.get_md_file_state(id) {
        let p = md_dir.join(&rel);
        if p.exists() {
            TREE_STATE
                .lock()
                .unwrap()
                .page_to_path
                .insert(id.to_string(), p.clone());
            return Some(p);
        }
    }
    find_md_by_id(md_dir, id)
}

pub fn find_md_by_id(md_dir: &Path, id: &str) -> Option<PathBuf> {
    if let Some(p) = TREE_STATE.lock().unwrap().page_to_path.get(id).cloned() {
        if p.exists() {
            return Some(p);
        }
    }
    let full_suffix = format!("__{}.md", id);
    let legacy_suffix = format!("__{}.md", id.chars().take(8).collect::<String>());
    let exact = format!("{}.md", id);
    let mut stack = vec![md_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if !is_ignored_dir(&name) {
                    stack.push(p);
                }
            } else if name.ends_with(&full_suffix) || name.ends_with(&legacy_suffix) || name == exact {
                if let Ok(raw) = fs::read_to_string(&p) {
                    if let Some((fm, _)) = split_frontmatter(&raw) {
                        if fm.get("id").map(|v| v == id).unwrap_or(false) {
                            TREE_STATE
                                .lock()
                                .unwrap()
                                .page_to_path
                                .insert(id.to_string(), p.clone());
                            return Some(p);
                        }
                    }
                } else {
                    return Some(p);
                }
            }
        }
    }
    // Second fallback: check files without __8hex suffix via frontmatter id
    let mut stack = vec![md_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if !is_ignored_dir(&name) {
                    stack.push(p);
                }
            } else if name.ends_with(".md")
                && !name.ends_with(&full_suffix)
                && !name.ends_with(&legacy_suffix)
            {
                if let Ok(raw) = fs::read_to_string(&p) {
                    if let Some((fm, _)) = split_frontmatter(&raw) {
                        if fm.get("id").map(|v| v == id).unwrap_or(false) {
                            TREE_STATE
                                .lock()
                                .unwrap()
                                .page_to_path
                                .insert(id.to_string(), p.clone());
                            return Some(p);
                        }
                    }
                }
            }
        }
    }
    None
}

#[derive(Default, Debug)]
pub struct FrontmatterData {
    pub fields: HashMap<String, String>,
    pub row_props: Vec<(String, Value)>,
}

fn decode_yaml_scalar(raw: &str) -> String {
    let t = raw.trim();
    if t.starts_with('"') && t.ends_with('"') && t.len() >= 2 {
        if let Ok(s) = serde_json::from_str::<String>(t) {
            return s;
        }
        return t[1..t.len() - 1]
            .replace("\\\"", "\"")
            .replace("\\\\", "\\");
    }
    if t.starts_with('\'') && t.ends_with('\'') && t.len() >= 2 {
        return t[1..t.len() - 1].replace("''", "'");
    }
    t.to_string()
}

fn decode_yaml_value(raw: &str) -> Value {
    let t = raw.trim();
    if t.is_empty() || t == "null" || t == "~" {
        return Value::Null;
    }
    if let Ok(v) = serde_json::from_str::<Value>(t) {
        return v;
    }
    Value::String(decode_yaml_scalar(t))
}

fn split_yaml_kv(line: &str) -> Option<(&str, &str)> {
    let bytes = line.as_bytes();
    let mut in_dq = false;
    let mut in_sq = false;
    let mut esc = false;
    for (i, &b) in bytes.iter().enumerate() {
        if esc {
            esc = false;
            continue;
        }
        if in_dq {
            if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_dq = false;
            }
            continue;
        }
        if in_sq {
            if b == b'\'' {
                in_sq = false;
            }
            continue;
        }
        match b {
            b'"' => in_dq = true,
            b'\'' => in_sq = true,
            b':' => return Some((&line[..i], &line[i + 1..])),
            _ => {}
        }
    }
    None
}

pub fn split_frontmatter_full(raw: &str) -> Option<(FrontmatterData, &str)> {
    let trimmed = raw.strip_prefix("---\n").or_else(|| raw.strip_prefix("---\r\n"))?;
    let (fm_block, rest_start) = if let Some(end) = trimmed.find("\n---\n") {
        (&trimmed[..end], end + 5)
    } else if let Some(end) = trimmed.find("\r\n---\r\n") {
        (&trimmed[..end], end + 7)
    } else if trimmed.ends_with("\n---") {
        let end = trimmed.len() - 4;
        (&trimmed[..end], trimmed.len())
    } else if trimmed.ends_with("\r\n---") {
        let end = trimmed.len() - 5;
        (&trimmed[..end], trimmed.len())
    } else {
        return None;
    };
    let body = &trimmed[rest_start..];
    let mut data = FrontmatterData::default();
    let mut lines = fm_block.lines().peekable();
    let mut in_props = false;

    while let Some(line) = lines.next() {
        let is_indented = line.starts_with(' ') || line.starts_with('\t');
        if in_props && is_indented {
            if let Some((k, v)) = split_yaml_kv(line.trim()) {
                let key = decode_yaml_scalar(k.trim());
                let val = decode_yaml_value(v.trim());
                data.row_props.push((key, val));
            }
            continue;
        }
        in_props = false;
        if let Some((k, v)) = split_yaml_kv(line) {
            let key = decode_yaml_scalar(k.trim());
            let raw_v = v.trim();
            if key == "properties" && raw_v.is_empty() {
                in_props = true;
                continue;
            }
            if raw_v.starts_with('"')
                && !(raw_v.len() >= 2 && raw_v.ends_with('"') && !raw_v.ends_with("\\\""))
            {
                let mut buf = raw_v[1..].to_string();
                for cont in lines.by_ref() {
                    let ct = cont.trim_end();
                    if ct.ends_with('"') && !ct.ends_with("\\\"") {
                        buf.push('\n');
                        buf.push_str(&ct[..ct.len() - 1]);
                        break;
                    }
                    buf.push('\n');
                    buf.push_str(ct);
                }
                data.fields
                    .insert(key, buf.replace("\\\"", "\"").replace("\\\\", "\\"));
            } else {
                data.fields.insert(key, decode_yaml_scalar(raw_v));
            }
        }
    }
    Some((data, body))
}

pub fn split_frontmatter(raw: &str) -> Option<(HashMap<String, String>, &str)> {
    split_frontmatter_full(raw).map(|(d, b)| (d.fields, b))
}

fn is_yaml_ambiguous_scalar(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "true" | "false" | "null" | "yes" | "no" | "on" | "off"
    ) || s == "~"
        || s.parse::<f64>().is_ok()
}

fn escape_yaml_str(s: &str) -> String {
    if s.is_empty()
        || s.contains(':')
        || s.contains('#')
        || s.contains('"')
        || s.contains('\'')
        || s.contains('\n')
        || s.contains('\r')
        || s.contains('\t')
        || s.starts_with(' ')
        || s.ends_with(' ')
        || s.starts_with('[')
        || s.starts_with('{')
        || is_yaml_ambiguous_scalar(s)
    {
        serde_json::to_string(s).unwrap_or_else(|_| format!("\"{}\"", s))
    } else {
        s.to_string()
    }
}

pub fn render_page_markdown(page: &Page, title_lookup: &HashMap<String, String>) -> String {
    render_page_markdown_full(page, title_lookup, None, None)
}

pub fn render_page_markdown_full(
    page: &Page,
    title_lookup: &HashMap<String, String>,
    db_schema: Option<(&Database, i64)>,
    row_info: Option<(&Row, &HashMap<String, String>)>,
) -> String {
    let mut out = String::new();
    out.push_str("---\n");
    out.push_str(&format!("id: {}\n", page.meta.id));
    out.push_str(&format!("title: {}\n", escape_yaml_str(&page.meta.title)));
    if !page.meta.icon.is_empty() {
        out.push_str(&format!("icon: {}\n", escape_yaml_str(&page.meta.icon)));
    }
    if let Some(pid) = &page.meta.parent_id {
        out.push_str(&format!("parent_id: {}\n", pid));
    }
    out.push_str(&format!("position: {}\n", page.meta.position));
    if page.meta.favorite > 0 {
        out.push_str(&format!("favorite: {}\n", page.meta.favorite));
    }
    if page.meta.full_width {
        out.push_str("full_width: true\n");
    }
    if !page.meta.tags.is_empty() {
        out.push_str(&format!(
            "tags: {}\n",
            serde_json::to_string(&page.meta.tags).unwrap_or_else(|_| "[]".into())
        ));
    }
    if !page.meta.kind.is_empty() {
        out.push_str(&format!("kind: {}\n", escape_yaml_str(&page.meta.kind)));
    }
    if let Some(cov) = &page.meta.cover {
        if !cov.is_empty() {
            out.push_str(&format!("cover: {}\n", escape_yaml_str(cov)));
        }
    }
    if let Some(cpos) = page.meta.cover_pos {
        out.push_str(&format!("cover_pos: {}\n", cpos));
    }
    out.push_str(&format!("created_at: {}\n", page.meta.created_at));
    out.push_str(&format!("updated_at: {}\n", page.meta.updated_at));

    if let Some((db, next_number)) = db_schema {
        if !db.description.is_empty() {
            out.push_str(&format!(
                "db_description: {}\n",
                escape_yaml_str(&db.description)
            ));
        }
        out.push_str(&format!("db_next_number: {}\n", next_number));
        if db.page_layout.as_object().map(|m| !m.is_empty()).unwrap_or(false) {
            out.push_str(&format!(
                "db_page_layout: {}\n",
                serde_json::to_string(&db.page_layout).unwrap_or_else(|_| "{}".into())
            ));
        }
        out.push_str(&format!(
            "db_properties: {}\n",
            serde_json::to_string(&db.properties).unwrap_or_else(|_| "[]".into())
        ));
        out.push_str(&format!(
            "db_views: {}\n",
            serde_json::to_string(&db.views).unwrap_or_else(|_| "[]".into())
        ));
        if !db.automations.is_empty() {
            out.push_str(&format!(
                "db_automations: {}\n",
                serde_json::to_string(&db.automations).unwrap_or_else(|_| "[]".into())
            ));
        }
    }

    if let Some((row, prop_names)) = row_info {
        out.push_str(&format!("db_id: {}\n", row.db_id));
        if !row.sort_key.is_empty() {
            out.push_str(&format!("row_sort_key: {}\n", escape_yaml_str(&row.sort_key)));
        }
        if row.number > 0 {
            out.push_str(&format!("row_number: {}\n", row.number));
        }
        if row.template {
            out.push_str("row_template: true\n");
        }
        if let Some(rcov) = &row.cover {
            if !rcov.is_empty() {
                out.push_str(&format!("row_cover: {}\n", escape_yaml_str(rcov)));
            }
        }
        if !row.cells.is_empty() {
            out.push_str("properties:\n");
            let mut entries: Vec<(&String, &Value)> = row.cells.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            for (pid, val) in entries {
                if val.is_null() {
                    continue;
                }
                let kname = prop_names.get(pid).map(|s| s.as_str()).unwrap_or(pid.as_str());
                let val_s = match val {
                    Value::String(s) => escape_yaml_str(s),
                    other => serde_json::to_string(other).unwrap_or_else(|_| "null".into()),
                };
                out.push_str(&format!("  {}: {}\n", escape_yaml_str(kname), val_s));
            }
        }
    }

    out.push_str("---\n\n");

    let body = content_to_markdown(&page.content, title_lookup);
    out.push_str(&body);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

pub fn content_to_markdown(content: &str, title_lookup: &HashMap<String, String>) -> String {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.starts_with('{') {
        if let Ok(doc) = serde_json::from_str::<Value>(trimmed) {
            if let Some(nodes) = doc.get("content").and_then(|c| c.as_array()) {
                return nodes_to_md(nodes, title_lookup).trim_end().to_string();
            }
        }
    }
    // Fallback: strip simple HTML tags for legacy HTML seeds
    let mut plain = trimmed
        .replace("</p>", "\n\n")
        .replace("</h2>", "\n\n")
        .replace("</h1>", "\n\n")
        .replace("</h3>", "\n\n")
        .replace("</li>", "\n")
        .replace("<p>", "")
        .replace("<h1>", "# ")
        .replace("<h2>", "## ")
        .replace("<h3>", "### ")
        .replace("<li>", "- ");
    while let (Some(a), Some(b)) = (plain.find('<'), plain.find('>')) {
        if b > a {
            plain.replace_range(a..=b, "");
        } else {
            break;
        }
    }
    plain.trim().to_string()
}

fn plain_text_of_nodes(nodes: &[Value]) -> String {
    let mut out = String::new();
    for n in nodes {
        if let Some(t) = n.get("text").and_then(|v| v.as_str()) {
            out.push_str(t);
        } else if n.get("type").and_then(|t| t.as_str()) == Some("hardBreak") {
            out.push('\n');
        } else if let Some(sub) = n.get("content").and_then(|c| c.as_array()) {
            out.push_str(&plain_text_of_nodes(sub));
        }
    }
    out
}

fn inline_to_md(nodes: &[Value], title_lookup: &HashMap<String, String>) -> String {
    let mut out = String::new();
    for n in nodes {
        let ntype = n.get("type").and_then(|t| t.as_str()).unwrap_or("");
        match ntype {
            "text" => {
                let mut text = n
                    .get("text")
                    .and_then(|t| t.as_str())
                    .unwrap_or("")
                    .to_string();
                if let Some(marks) = n.get("marks").and_then(|m| m.as_array()) {
                    let mut link_href: Option<String> = None;
                    for m in marks {
                        let mt = m.get("type").and_then(|t| t.as_str()).unwrap_or("");
                        match mt {
                            "code" => text = format!("`{}`", text),
                            "bold" => text = format!("**{}**", text),
                            "italic" => text = format!("*{}*", text),
                            "strike" => text = format!("~~{}~~", text),
                            "highlight" => text = format!("=={}==", text),
                            "underline" => text = format!("<u>{}</u>", text),
                            "link" => {
                                link_href = m
                                    .get("attrs")
                                    .and_then(|a| a.get("href"))
                                    .and_then(|h| h.as_str())
                                    .map(|s| s.to_string());
                            }
                            _ => {}
                        }
                    }
                    if let Some(href) = link_href {
                        text = format!("[{}]({})", text, href);
                    }
                }
                out.push_str(&text);
            }
            "hardBreak" => out.push_str("  \n"),
            "mention" => {
                let attrs = n.get("attrs");
                let kind = attrs
                    .and_then(|a| a.get("kind"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("page");
                let id = attrs
                    .and_then(|a| a.get("id"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let date = attrs
                    .and_then(|a| a.get("date"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let attr_label = attrs
                    .and_then(|a| a.get("label"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if kind == "date" && !date.is_empty() {
                    out.push_str(&format!("[[@date|{}]]", date));
                } else {
                    let label = if !attr_label.is_empty() {
                        attr_label
                    } else {
                        title_lookup.get(id).map(|s| s.as_str()).unwrap_or(id)
                    };
                    if !id.is_empty() && label != id {
                        out.push_str(&format!("[[{}|{}]]", label.replace('|', " "), id));
                    } else if !id.is_empty() {
                        out.push_str(&format!("[[{}]]", id));
                    } else if !label.is_empty() {
                        out.push_str(&format!("[[{}]]", label));
                    }
                }
            }
            "inlineMath" => {
                let latex = n
                    .get("attrs")
                    .and_then(|a| a.get("latex"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if !latex.trim().is_empty() {
                    out.push_str(&format!("${}$", latex.trim()));
                }
            }
            "image" => {
                let src = n
                    .get("attrs")
                    .and_then(|a| a.get("src"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let alt = n
                    .get("attrs")
                    .and_then(|a| a.get("alt"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                out.push_str(&format!("![{}]({})", alt, src));
            }
            _ => {
                if let Some(sub) = n.get("content").and_then(|c| c.as_array()) {
                    out.push_str(&inline_to_md(sub, title_lookup));
                }
            }
        }
    }
    out
}

fn nodes_to_md(nodes: &[Value], title_lookup: &HashMap<String, String>) -> String {
    let mut parts: Vec<String> = Vec::new();
    for n in nodes {
        let ntype = n.get("type").and_then(|t| t.as_str()).unwrap_or("");
        let children = n
            .get("content")
            .and_then(|c| c.as_array())
            .map(|v| v.as_slice())
            .unwrap_or(&[]);
        match ntype {
            "paragraph" => {
                let s = inline_to_md(children, title_lookup);
                if s.trim_start().starts_with("![") {
                    parts.push(format!("\\{}", s));
                } else {
                    parts.push(s);
                }
            }
            "heading" => {
                let level = n
                    .get("attrs")
                    .and_then(|a| a.get("level"))
                    .and_then(|l| l.as_u64())
                    .unwrap_or(1)
                    .clamp(1, 6) as usize;
                parts.push(format!(
                    "{} {}",
                    "#".repeat(level),
                    inline_to_md(children, title_lookup)
                ));
            }
            "bulletList" => {
                let mut lines = Vec::new();
                for item in children {
                    let sub = item
                        .get("content")
                        .and_then(|c| c.as_array())
                        .map(|v| v.as_slice())
                        .unwrap_or(&[]);
                    let inner = nodes_to_md(sub, title_lookup);
                    if inner.is_empty() {
                        lines.push("- ".to_string());
                    } else {
                        let mut first = true;
                        for l in inner.lines() {
                            if first {
                                lines.push(format!("- {}", l));
                                first = false;
                            } else {
                                lines.push(format!("  {}", l));
                            }
                        }
                    }
                }
                parts.push(lines.join("\n"));
            }
            "orderedList" => {
                let start = n
                    .get("attrs")
                    .and_then(|a| a.get("start"))
                    .and_then(|s| s.as_u64())
                    .unwrap_or(1) as usize;
                let mut lines = Vec::new();
                for (i, item) in children.iter().enumerate() {
                    let sub = item
                        .get("content")
                        .and_then(|c| c.as_array())
                        .map(|v| v.as_slice())
                        .unwrap_or(&[]);
                    let inner = nodes_to_md(sub, title_lookup);
                    if inner.is_empty() {
                        lines.push(format!("{}. ", start + i));
                    } else {
                        let mut first = true;
                        for l in inner.lines() {
                            if first {
                                lines.push(format!("{}. {}", start + i, l));
                                first = false;
                            } else {
                                lines.push(format!("   {}", l));
                            }
                        }
                    }
                }
                parts.push(lines.join("\n"));
            }
            "taskList" => {
                let mut lines = Vec::new();
                for item in children {
                    let checked = item
                        .get("attrs")
                        .and_then(|a| a.get("checked"))
                        .and_then(|b| b.as_bool())
                        .unwrap_or(false);
                    let sub = item
                        .get("content")
                        .and_then(|c| c.as_array())
                        .map(|v| v.as_slice())
                        .unwrap_or(&[]);
                    let inner = nodes_to_md(sub, title_lookup).replace('\n', " ");
                    lines.push(format!(
                        "- [{}] {}",
                        if checked { "x" } else { " " },
                        inner.trim()
                    ));
                }
                parts.push(lines.join("\n"));
            }
            "blockquote" => {
                let inner = nodes_to_md(children, title_lookup);
                let quoted: Vec<String> = inner.lines().map(|l| format!("> {}", l)).collect();
                parts.push(quoted.join("\n"));
            }
            "codeBlock" => {
                let lang = n
                    .get("attrs")
                    .and_then(|a| a.get("language"))
                    .and_then(|l| l.as_str())
                    .unwrap_or("");
                let code = plain_text_of_nodes(children);
                parts.push(format!("```{}\n{}\n```", lang, code));
            }
            "horizontalRule" => parts.push("---".to_string()),
            "image" => {
                let src = n
                    .get("attrs")
                    .and_then(|a| a.get("src"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let alt = n
                    .get("attrs")
                    .and_then(|a| a.get("alt"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                parts.push(format!("![{}]({})", alt, src));
            }
            "callout" => {
                let attrs = n.get("attrs");
                let icon = attrs
                    .and_then(|a| a.get("icon"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("💡");
                let color = attrs
                    .and_then(|a| a.get("color"))
                    .and_then(|v| v.as_str())
                    .filter(|c| !c.is_empty() && *c != "default");
                let inner = nodes_to_md(children, title_lookup);
                if let Some(c) = color {
                    parts.push(format!(
                        ":::callout{{icon=\"{}\" color=\"{}\"}}\n{}\n:::",
                        icon, c, inner
                    ));
                } else {
                    parts.push(format!(":::callout{{icon=\"{}\"}}\n{}\n:::", icon, inner));
                }
            }
            "details" => {
                let heading_level = n
                    .get("attrs")
                    .and_then(|a| a.get("headingLevel"))
                    .and_then(|v| v.as_u64());
                let is_open = n
                    .get("attrs")
                    .and_then(|a| a.get("open"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let mut summary = String::from("Toggle");
                let mut body_nodes: Vec<Value> = Vec::new();
                for ch in children {
                    if ch.get("type").and_then(|t| t.as_str()) == Some("detailsSummary") {
                        let s_ch = ch
                            .get("content")
                            .and_then(|c| c.as_array())
                            .map(|v| v.as_slice())
                            .unwrap_or(&[]);
                        summary = inline_to_md(s_ch, title_lookup);
                    } else {
                        body_nodes.push(ch.clone());
                    }
                }
                let inner = nodes_to_md(&body_nodes, title_lookup);
                let mut tag = String::from("<details");
                if let Some(h @ 1..=3) = heading_level {
                    tag.push_str(&format!(" data-heading=\"{}\"", h));
                }
                if is_open {
                    tag.push_str(" open");
                }
                tag.push('>');
                parts.push(format!(
                    "{}\n<summary>{}</summary>\n\n{}\n</details>",
                    tag, summary, inner
                ));
            }
            "tableOfContents" => parts.push(":::toc".to_string()),
            "breadcrumb" => parts.push(":::breadcrumb".to_string()),
            "webBookmark" => {
                let url = n
                    .get("attrs")
                    .and_then(|a| a.get("url"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let title = n
                    .get("attrs")
                    .and_then(|a| a.get("title"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                parts.push(format!(
                    ":::bookmark{{url=\"{}\" title=\"{}\"}}",
                    url, title
                ));
            }
            "embedBlock" => {
                let url = n
                    .get("attrs")
                    .and_then(|a| a.get("url"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let kind = n
                    .get("attrs")
                    .and_then(|a| a.get("kind"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("embed");
                parts.push(format!(":::embed{{kind=\"{}\" url=\"{}\"}}", kind, url));
            }
            "mathBlock" => {
                let latex = n
                    .get("attrs")
                    .and_then(|a| a.get("latex"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                parts.push(format!("$$\n{}\n$$", latex));
            }
            "databaseBlock" => {
                let db_id = n
                    .get("attrs")
                    .and_then(|a| a.get("id"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let view = n
                    .get("attrs")
                    .and_then(|a| a.get("view"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let sources = n
                    .get("attrs")
                    .and_then(|a| a.get("sources"))
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_str())
                            .collect::<Vec<_>>()
                            .join(",")
                    })
                    .unwrap_or_default();
                if !db_id.is_empty() {
                    let mut attrs_s = format!("id=\"{}\"", db_id);
                    if !view.is_empty() {
                        attrs_s.push_str(&format!(" view=\"{}\"", view));
                    }
                    if !sources.is_empty() {
                        attrs_s.push_str(&format!(" sources=\"{}\"", sources));
                    }
                    parts.push(format!(":::database{{{}}}", attrs_s));
                }
            }
            "pageLink" => {
                let pid = n
                    .get("attrs")
                    .and_then(|a| a.get("id"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if !pid.is_empty() {
                    parts.push(format!(":::page{{id=\"{}\"}}", pid));
                }
            }
            "columnList" => {
                let mut col_blocks = Vec::new();
                for col in children {
                    if col.get("type").and_then(|t| t.as_str()) != Some("column") {
                        continue;
                    }
                    let ratio = col
                        .get("attrs")
                        .and_then(|a| a.get("ratio"))
                        .and_then(|r| r.as_f64())
                        .unwrap_or(1.0);
                    let col_children = col
                        .get("content")
                        .and_then(|c| c.as_array())
                        .map(|v| v.as_slice())
                        .unwrap_or(&[]);
                    let inner = nodes_to_md(col_children, title_lookup);
                    col_blocks.push(format!(":::column{{ratio={}}}\n{}", ratio, inner));
                }
                if !col_blocks.is_empty() {
                    parts.push(format!(":::columns\n{}\n:::", col_blocks.join("\n")));
                }
            }
            "table" => {
                let mut rows_md = Vec::new();
                for (r_idx, row) in children.iter().enumerate() {
                    let cells = row
                        .get("content")
                        .and_then(|c| c.as_array())
                        .map(|v| v.as_slice())
                        .unwrap_or(&[]);
                    let mut cols = Vec::new();
                    for cell in cells {
                        let c_sub = cell
                            .get("content")
                            .and_then(|c| c.as_array())
                            .map(|v| v.as_slice())
                            .unwrap_or(&[]);
                        let cell_txt = nodes_to_md(c_sub, title_lookup)
                            .replace('\n', " ")
                            .trim()
                            .replace('|', "\\|");
                        cols.push(cell_txt);
                    }
                    rows_md.push(format!("| {} |", cols.join(" | ")));
                    if r_idx == 0 {
                        let sep = vec!["---"; cols.len().max(1)];
                        rows_md.push(format!("| {} |", sep.join(" | ")));
                    }
                }
                parts.push(rows_md.join("\n"));
            }
            _ => {
                let inner = nodes_to_md(children, title_lookup);
                if !inner.is_empty() {
                    parts.push(inner);
                }
            }
        }
    }
    parts.join("\n\n")
}

fn push_text_node_with_marks(out: &mut Vec<Value>, text: &str, marks: &[Value]) {
    if text.is_empty() {
        return;
    }
    let mut node = Map::new();
    node.insert("type".to_string(), json!("text"));
    node.insert("text".to_string(), json!(text));
    if !marks.is_empty() {
        node.insert("marks".to_string(), Value::Array(marks.to_vec()));
    }
    out.push(Value::Object(node));
}

fn parse_inline_md(line: &str, title_to_id: Option<&HashMap<String, String>>) -> Vec<Value> {
    parse_inline_md_marks(line, title_to_id, &[])
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn looks_like_uuid(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 36
        && b[8] == b'-'
        && b[13] == b'-'
        && b[18] == b'-'
        && b[23] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, &c)| matches!(i, 8 | 13 | 18 | 23) || c.is_ascii_hexdigit())
}

fn parse_inline_md_marks(
    line: &str,
    title_to_id: Option<&HashMap<String, String>>,
    outer_marks: &[Value],
) -> Vec<Value> {
    if line.is_empty() {
        return vec![];
    }
    let mut out: Vec<Value> = Vec::new();
    let mut rest = line;
    let mut plain = String::new();

    let flush_plain = |out: &mut Vec<Value>, plain: &mut String| {
        if !plain.is_empty() {
            push_text_node_with_marks(out, plain, outer_marks);
            plain.clear();
        }
    };

    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('`') {
            if let Some(end) = after.find('`') {
                flush_plain(&mut out, &mut plain);
                let mut m = outer_marks.to_vec();
                m.push(json!({ "type": "code" }));
                push_text_node_with_marks(&mut out, &after[..end], &m);
                rest = &after[end + 1..];
                continue;
            }
        }
        if let Some(after) = rest.strip_prefix("[[") {
            if let Some(end) = after.find("]]") {
                let inside = &after[..end];
                if !inside.is_empty() && !inside.contains('\n') {
                    if let Some((left, right)) = inside.rsplit_once('|') {
                        if left == "@date" && !right.is_empty() {
                            flush_plain(&mut out, &mut plain);
                            out.push(json!({
                                "type": "mention",
                                "attrs": { "kind": "date", "date": right }
                            }));
                            rest = &after[end + 2..];
                            continue;
                        }
                        if looks_like_uuid(right) {
                            flush_plain(&mut out, &mut plain);
                            out.push(json!({
                                "type": "mention",
                                "attrs": { "kind": "page", "id": right, "label": left }
                            }));
                            rest = &after[end + 2..];
                            continue;
                        }
                    }
                    if looks_like_uuid(inside) {
                        flush_plain(&mut out, &mut plain);
                        out.push(json!({
                            "type": "mention",
                            "attrs": { "kind": "page", "id": inside }
                        }));
                        rest = &after[end + 2..];
                        continue;
                    }
                    if let Some(pid) =
                        title_to_id.and_then(|m| m.get(inside).or_else(|| m.get(&inside.to_lowercase())))
                    {
                        flush_plain(&mut out, &mut plain);
                        out.push(json!({
                            "type": "mention",
                            "attrs": { "kind": "page", "id": pid, "label": inside }
                        }));
                        rest = &after[end + 2..];
                        continue;
                    }
                }
            }
        }
        if let Some(after) = rest.strip_prefix("<u>") {
            if let Some(end) = after.find("</u>") {
                if end > 0 {
                    flush_plain(&mut out, &mut plain);
                    let mut m = outer_marks.to_vec();
                    m.push(json!({ "type": "underline" }));
                    out.extend(parse_inline_md_marks(&after[..end], title_to_id, &m));
                    rest = &after[end + 4..];
                    continue;
                }
            }
        }
        if let Some(after) = rest.strip_prefix("**") {
            if let Some(end) = after.find("**") {
                if end > 0 {
                    flush_plain(&mut out, &mut plain);
                    let mut m = outer_marks.to_vec();
                    m.push(json!({ "type": "bold" }));
                    out.extend(parse_inline_md_marks(&after[..end], title_to_id, &m));
                    rest = &after[end + 2..];
                    continue;
                }
            }
        }
        if let Some(after) = rest.strip_prefix('*') {
            if !after.starts_with('*') {
                if let Some(end) = after.find('*') {
                    if end > 0 {
                        flush_plain(&mut out, &mut plain);
                        let mut m = outer_marks.to_vec();
                        m.push(json!({ "type": "italic" }));
                        out.extend(parse_inline_md_marks(&after[..end], title_to_id, &m));
                        rest = &after[end + 1..];
                        continue;
                    }
                }
            }
        }
        if let Some(after) = rest.strip_prefix('_') {
            let prev_is_word = plain.as_bytes().last().copied().map(is_word_byte).unwrap_or(false);
            if !prev_is_word && !after.starts_with('_') {
                if let Some(end) = after.find('_') {
                    let next_is_word = after.as_bytes().get(end + 1).copied().map(is_word_byte).unwrap_or(false);
                    if end > 0 && !next_is_word {
                        flush_plain(&mut out, &mut plain);
                        let mut m = outer_marks.to_vec();
                        m.push(json!({ "type": "italic" }));
                        out.extend(parse_inline_md_marks(&after[..end], title_to_id, &m));
                        rest = &after[end + 1..];
                        continue;
                    }
                }
            }
        }
        if let Some(after) = rest.strip_prefix("~~") {
            if let Some(end) = after.find("~~") {
                if end > 0 {
                    flush_plain(&mut out, &mut plain);
                    let mut m = outer_marks.to_vec();
                    m.push(json!({ "type": "strike" }));
                    out.extend(parse_inline_md_marks(&after[..end], title_to_id, &m));
                    rest = &after[end + 2..];
                    continue;
                }
            }
        }
        if let Some(after) = rest.strip_prefix("==") {
            if let Some(end) = after.find("==") {
                if end > 0 {
                    flush_plain(&mut out, &mut plain);
                    let mut m = outer_marks.to_vec();
                    m.push(json!({ "type": "highlight" }));
                    out.extend(parse_inline_md_marks(&after[..end], title_to_id, &m));
                    rest = &after[end + 2..];
                    continue;
                }
            }
        }
        if let Some(after) = rest.strip_prefix('[') {
            if !after.starts_with('[') {
                if let Some(mid) = after.find("](") {
                    let label = &after[..mid];
                    let after_mid = &after[mid + 2..];
                    if let Some(close) = after_mid.find(')') {
                        let href = &after_mid[..close];
                        if !href.is_empty() && !label.contains('\n') {
                            flush_plain(&mut out, &mut plain);
                            let mut m = outer_marks.to_vec();
                            m.push(json!({ "type": "link", "attrs": { "href": href } }));
                            out.extend(parse_inline_md_marks(label, title_to_id, &m));
                            rest = &after_mid[close + 1..];
                            continue;
                        }
                    }
                }
            }
        }
        let ch = rest.chars().next().unwrap();
        plain.push(ch);
        rest = &rest[ch.len_utf8()..];
    }
    flush_plain(&mut out, &mut plain);
    out
}

fn is_table_separator(line: &str) -> bool {
    let t = line.trim();
    if !t.contains('|') && !t.contains('-') {
        return false;
    }
    let inner = t.trim_matches('|').trim();
    if inner.is_empty() {
        return false;
    }
    inner.split('|').all(|cell| {
        let c = cell.trim();
        !c.is_empty()
            && c.contains('-')
            && c.chars().all(|ch| matches!(ch, '-' | ':' | ' '))
    })
}

fn split_table_cells(line: &str) -> Vec<String> {
    let mut t = line.trim();
    if let Some(s) = t.strip_prefix('|') {
        t = s;
    }
    if let Some(s) = t.strip_suffix('|') {
        t = s;
    }
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && chars.peek() == Some(&'|') {
            chars.next();
            cur.push('|');
        } else if c == '|' {
            cells.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    cells.push(cur.trim().to_string());
    cells
}

fn parse_img_only(line: &str) -> Option<(String, String)> {
    let t = line.trim();
    let after = t.strip_prefix("![")?;
    let mid = after.find("](")?;
    let alt = after[..mid].to_string();
    let rest = &after[mid + 2..];
    if !rest.ends_with(')') {
        return None;
    }
    let src = rest[..rest.len() - 1].trim().to_string();
    if src.is_empty() {
        None
    } else {
        Some((src, alt))
    }
}

fn parse_ordered_item(line: &str) -> Option<(usize, &str)> {
    let t = line.trim();
    let dot = t.find(". ")?;
    if dot == 0 || dot > 4 {
        return None;
    }
    if let Ok(num) = t[..dot].parse::<usize>() {
        Some((num, &t[dot + 2..]))
    } else {
        None
    }
}

fn parse_sub_blocks(
    md: &str,
    plain_lines: &mut Vec<String>,
    title_to_id: Option<&HashMap<String, String>>,
) -> Vec<Value> {
    let (sub_str, sub_plain) = markdown_to_tiptap_json_with_links(md, title_to_id);
    if !sub_plain.is_empty() {
        plain_lines.push(sub_plain);
    }
    serde_json::from_str::<Value>(&sub_str)
        .ok()
        .and_then(|v| v.get("content").and_then(|c| c.as_array()).cloned())
        .filter(|a| !a.is_empty())
        .unwrap_or_else(|| vec![json!({ "type": "paragraph", "content": [] })])
}

fn is_emoji_lead(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else { return false };
    first as u32 >= 0x2000 && s.chars().count() <= 3
}

pub fn markdown_to_tiptap_json(md_body: &str) -> (String, String) {
    markdown_to_tiptap_json_with_links(md_body, None)
}

pub fn markdown_to_tiptap_json_with_links(
    md_body: &str,
    title_to_id: Option<&HashMap<String, String>>,
) -> (String, String) {
    let mut nodes: Vec<Value> = Vec::new();
    let mut plain_lines: Vec<String> = Vec::new();
    let lines: Vec<&str> = md_body.lines().collect();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();

        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        // Code block
        if trimmed.starts_with("```") {
            let lang = trimmed.trim_start_matches('`').trim();
            i += 1;
            let mut code_lines = Vec::new();
            while i < lines.len() && !lines[i].trim().starts_with("```") {
                code_lines.push(lines[i]);
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            let code_text = code_lines.join("\n");
            plain_lines.push(code_text.clone());
            nodes.push(json!({
                "type": "codeBlock",
                "attrs": { "language": if lang.is_empty() { Value::Null } else { json!(lang) } },
                "content": if code_text.is_empty() { vec![] } else { vec![json!({ "type": "text", "text": code_text })] }
            }));
            continue;
        }

        // Inline Database block :::database{id="..." view="..."}
        if trimmed.starts_with(":::database") {
            let id = trimmed
                .split("id=\"")
                .nth(1)
                .and_then(|s| s.split('"').next())
                .unwrap_or("");
            let view = trimmed
                .split("view=\"")
                .nth(1)
                .and_then(|s| s.split('"').next());
            let sources: Vec<String> = trimmed
                .split("sources=\"")
                .nth(1)
                .and_then(|s| s.split('"').next())
                .map(|s| {
                    s.split(',')
                        .map(|x| x.trim().to_string())
                        .filter(|x| !x.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            if !id.is_empty() {
                let mut obj = Map::new();
                obj.insert("id".to_string(), json!(id));
                if let Some(v) = view {
                    if !v.is_empty() {
                        obj.insert("view".to_string(), json!(v));
                    }
                }
                if !sources.is_empty() {
                    obj.insert("sources".to_string(), json!(sources));
                }
                nodes.push(json!({ "type": "databaseBlock", "attrs": Value::Object(obj) }));
            }
            i += 1;
            continue;
        }

        // Inline Page link block :::page{id="..."}
        if trimmed.starts_with(":::page") {
            let id = trimmed
                .split("id=\"")
                .nth(1)
                .and_then(|s| s.split('"').next())
                .unwrap_or("");
            if !id.is_empty() {
                nodes.push(json!({ "type": "pageLink", "attrs": { "id": id } }));
            }
            i += 1;
            continue;
        }

        if trimmed == ":::toc" {
            nodes.push(json!({ "type": "tableOfContents" }));
            i += 1;
            continue;
        }
        if trimmed == ":::breadcrumb" {
            nodes.push(json!({ "type": "breadcrumb" }));
            i += 1;
            continue;
        }
        if trimmed.starts_with(":::bookmark") {
            let url = trimmed
                .split("url=\"")
                .nth(1)
                .and_then(|s| s.split('"').next())
                .unwrap_or("");
            let title = trimmed
                .split("title=\"")
                .nth(1)
                .and_then(|s| s.split('"').next())
                .unwrap_or("");
            nodes.push(json!({ "type": "webBookmark", "attrs": { "url": url, "title": title } }));
            i += 1;
            continue;
        }
        if trimmed.starts_with(":::embed") {
            let url = trimmed
                .split("url=\"")
                .nth(1)
                .and_then(|s| s.split('"').next())
                .unwrap_or("");
            let kind = trimmed
                .split("kind=\"")
                .nth(1)
                .and_then(|s| s.split('"').next())
                .unwrap_or("embed");
            nodes.push(json!({ "type": "embedBlock", "attrs": { "url": url, "kind": kind } }));
            i += 1;
            continue;
        }

        // Multi-column block :::columns ... :::column{ratio=...} ... :::
        if trimmed == ":::columns" {
            i += 1;
            let mut columns_json: Vec<Value> = Vec::new();
            let mut cur_ratio: f64 = 1.0;
            let mut cur_lines: Vec<&str> = Vec::new();
            let mut in_col = false;
            let mut nested_fence = 0usize;
            let mut in_code = false;

            while i < lines.len() {
                let l = lines[i];
                let t = l.trim();
                if t.starts_with("```") {
                    in_code = !in_code;
                    cur_lines.push(l);
                    i += 1;
                    continue;
                }
                if !in_code && (t.starts_with(":::callout") || t == ":::columns") {
                    nested_fence += 1;
                    cur_lines.push(l);
                    i += 1;
                    continue;
                }
                if !in_code && t == ":::" {
                    if nested_fence > 0 {
                        nested_fence -= 1;
                        cur_lines.push(l);
                        i += 1;
                        continue;
                    }
                    i += 1;
                    break;
                }
                if !in_code && nested_fence == 0 && t.starts_with(":::column") {
                    if in_col {
                        let col_md = cur_lines.join("\n");
                        let col_content = parse_sub_blocks(&col_md, &mut plain_lines, title_to_id);
                        columns_json.push(json!({
                            "type": "column",
                            "attrs": { "ratio": cur_ratio },
                            "content": col_content
                        }));
                        cur_lines.clear();
                    }
                    in_col = true;
                    cur_ratio = t
                        .split("ratio=")
                        .nth(1)
                        .and_then(|s| s.split(['}', ' ']).next())
                        .and_then(|s| s.parse::<f64>().ok())
                        .filter(|r| r.is_finite() && *r > 0.0)
                        .unwrap_or(1.0);
                    i += 1;
                    continue;
                }
                cur_lines.push(l);
                i += 1;
            }
            if in_col {
                let col_md = cur_lines.join("\n");
                let col_content = parse_sub_blocks(&col_md, &mut plain_lines, title_to_id);
                columns_json.push(json!({
                    "type": "column",
                    "attrs": { "ratio": cur_ratio },
                    "content": col_content
                }));
            }
            if !columns_json.is_empty() {
                nodes.push(json!({ "type": "columnList", "content": columns_json }));
            }
            continue;
        }

        // Callout block :::callout{...}
        if trimmed.starts_with(":::callout") {
            let icon = trimmed
                .split("icon=\"")
                .nth(1)
                .and_then(|s| s.split('"').next())
                .unwrap_or("💡");
            let color = trimmed
                .split("color=\"")
                .nth(1)
                .and_then(|s| s.split('"').next())
                .unwrap_or("default");
            i += 1;
            let mut inner_lines = Vec::new();
            let mut nested = 0usize;
            let mut in_code = false;
            while i < lines.len() {
                let t = lines[i].trim();
                if t.starts_with("```") {
                    in_code = !in_code;
                }
                if !in_code && (t.starts_with(":::callout") || t == ":::columns") {
                    nested += 1;
                } else if !in_code && t == ":::" {
                    if nested == 0 {
                        i += 1;
                        break;
                    }
                    nested -= 1;
                }
                inner_lines.push(lines[i]);
                i += 1;
            }
            let inner_md = inner_lines.join("\n");
            let inner_blocks = parse_sub_blocks(&inner_md, &mut plain_lines, title_to_id);
            let mut attrs = json!({ "icon": icon });
            if !color.is_empty() && color != "default" {
                attrs["color"] = json!(color);
            }
            nodes.push(json!({
                "type": "callout",
                "attrs": attrs,
                "content": inner_blocks
            }));
            continue;
        }

        // Notion-export callout block <aside>...</aside>
        if trimmed.starts_with("<aside") {
            i += 1;
            let mut inner_lines = Vec::new();
            while i < lines.len() && !lines[i].trim().starts_with("</aside>") {
                inner_lines.push(lines[i]);
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            let mut icon = String::from("💡");
            let mut body_lines: Vec<&str> = Vec::new();
            let mut checked_icon = false;
            for l in &inner_lines {
                let s = l.trim();
                if s.is_empty() {
                    if checked_icon {
                        body_lines.push(*l);
                    }
                    continue;
                }
                if !checked_icon {
                    checked_icon = true;
                    if s.starts_with("<img") {
                        continue;
                    }
                    if is_emoji_lead(s) {
                        icon = s.to_string();
                        continue;
                    }
                }
                body_lines.push(*l);
            }
            let inner_md = body_lines.join("\n");
            let inner_blocks = parse_sub_blocks(&inner_md, &mut plain_lines, title_to_id);
            nodes.push(json!({
                "type": "callout",
                "attrs": { "icon": icon },
                "content": inner_blocks
            }));
            continue;
        }

        // Collapsible details / toggle <details ...><summary>...</summary>...</details>
        if trimmed.starts_with("<details") {
            fn count_details_outside_backticks(line: &str) -> (usize, usize) {
                let mut opens = 0usize;
                let mut closes = 0usize;
                let mut in_tick = false;
                let bytes = line.as_bytes();
                let mut k = 0usize;
                while k < bytes.len() {
                    if bytes[k] == b'`' {
                        in_tick = !in_tick;
                        k += 1;
                        continue;
                    }
                    if !in_tick {
                        if let Some(sub) = bytes.get(k..k + 8) {
                            if sub.eq_ignore_ascii_case(b"<details") {
                                let next = bytes.get(k + 8).copied();
                                if matches!(next, None | Some(b'>') | Some(b' ') | Some(b'\t')) {
                                    opens += 1;
                                    k += 8;
                                    continue;
                                }
                            }
                        }
                        if let Some(sub) = bytes.get(k..k + 9) {
                            if sub.eq_ignore_ascii_case(b"</details") {
                                let next = bytes.get(k + 9).copied();
                                if matches!(next, None | Some(b'>') | Some(b' ') | Some(b'\t')) {
                                    closes += 1;
                                    k += 9;
                                    continue;
                                }
                            }
                        }
                    }
                    k += 1;
                }
                (opens, closes)
            }
            let heading_level: Option<u64> = trimmed
                .split("data-heading=\"")
                .nth(1)
                .and_then(|s| s.split('"').next())
                .and_then(|s| s.parse::<u64>().ok())
                .filter(|h| (1..=3).contains(h));
            let is_open = trimmed.contains(" open");
            let mut inner_buf = Vec::new();
            let mut depth = 0usize;
            let mut in_code = false;
            while i < lines.len() {
                let l = lines[i];
                let t = l.trim();
                if t.starts_with("```") || t.starts_with("~~~") {
                    in_code = !in_code;
                }
                if !in_code {
                    let (opens, closes) = count_details_outside_backticks(l);
                    depth += opens;
                    inner_buf.push(l);
                    i += 1;
                    if depth > 0 && closes >= depth {
                        break;
                    }
                    depth = depth.saturating_sub(closes);
                } else {
                    inner_buf.push(l);
                    i += 1;
                }
            }
            let joined = inner_buf.join("\n");
            let after_open = joined.find('>').map(|p| &joined[p + 1..]).unwrap_or(&joined);
            let inner_body = if let Some(cpos) = after_open.to_lowercase().rfind("</details>") {
                &after_open[..cpos]
            } else {
                after_open
            };
            let mut summary_txt = String::from("Toggle");
            let low_body = inner_body.to_lowercase();
            let rest_after_sum = if let Some(sa) = low_body.find("<summary>") {
                let after_open_sum = &inner_body[sa + 9..];
                let line_end = after_open_sum.find('\n').unwrap_or(after_open_sum.len());
                let sb_rel = after_open_sum[..line_end]
                    .to_lowercase()
                    .rfind("</summary>")
                    .or_else(|| after_open_sum.to_lowercase().find("</summary>"));
                if let Some(rel_end) = sb_rel {
                    summary_txt = after_open_sum[..rel_end].trim().to_string();
                    plain_lines.push(summary_txt.clone());
                    let tail_start = sa + 9 + rel_end + 10;
                    let mut combined = inner_body[..sa].to_string();
                    combined.push('\n');
                    combined.push_str(inner_body.get(tail_start..).unwrap_or(""));
                    combined
                } else {
                    inner_body.to_string()
                }
            } else {
                inner_body.to_string()
            };
            let body_blocks = parse_sub_blocks(&rest_after_sum, &mut plain_lines, title_to_id);
            let mut attrs = json!({ "open": is_open });
            if let Some(hl) = heading_level {
                attrs["headingLevel"] = json!(hl);
            }
            nodes.push(json!({
                "type": "details",
                "attrs": attrs,
                "content": [
                    { "type": "detailsSummary", "content": parse_inline_md(&summary_txt, title_to_id) },
                    { "type": "detailsContent", "content": body_blocks }
                ]
            }));
            continue;
        }

        // Markdown Table | h1 | h2 | followed by | --- | --- |
        if trimmed.starts_with('|') && i + 1 < lines.len() && is_table_separator(lines[i + 1]) {
            let mut raw_rows: Vec<&str> = Vec::new();
            raw_rows.push(lines[i]);
            i += 2; // skip header & separator
            while i < lines.len() && lines[i].trim().starts_with('|') {
                raw_rows.push(lines[i]);
                i += 1;
            }
            let mut t_rows: Vec<Value> = Vec::new();
            for (r_idx, r_line) in raw_rows.into_iter().enumerate() {
                let c_type = if r_idx == 0 { "tableHeader" } else { "tableCell" };
                let cells = split_table_cells(r_line);
                let cell_nodes: Vec<Value> = cells
                    .into_iter()
                    .map(|c_txt| {
                        plain_lines.push(c_txt.clone());
                        json!({
                            "type": c_type,
                            "attrs": { "colspan": 1, "rowspan": 1, "colwidth": Value::Null },
                            "content": [{ "type": "paragraph", "content": parse_inline_md(&c_txt, title_to_id) }]
                        })
                    })
                    .collect();
                t_rows.push(json!({ "type": "tableRow", "content": cell_nodes }));
            }
            nodes.push(json!({ "type": "table", "content": t_rows }));
            continue;
        }

        // Standalone image ![alt](src)
        if let Some((src, alt)) = parse_img_only(trimmed) {
            if !alt.is_empty() {
                plain_lines.push(alt.clone());
            }
            nodes.push(json!({
                "type": "image",
                "attrs": { "src": src, "alt": alt }
            }));
            i += 1;
            continue;
        }

        // Math block $$
        if trimmed == "$$" {
            i += 1;
            let mut math_lines = Vec::new();
            while i < lines.len() && lines[i].trim() != "$$" {
                math_lines.push(lines[i]);
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            let latex = math_lines.join("\n");
            plain_lines.push(latex.clone());
            nodes.push(json!({
                "type": "mathBlock",
                "attrs": { "latex": latex }
            }));
            continue;
        }

        // Horizontal rule
        if trimmed == "---" || trimmed == "***" {
            nodes.push(json!({ "type": "horizontalRule" }));
            i += 1;
            continue;
        }

        // Headings # .. ######
        let hashes = trimmed.chars().take_while(|c| *c == '#').count();
        if (1..=6).contains(&hashes) && trimmed.chars().nth(hashes) == Some(' ') {
            let text = trimmed[hashes + 1..].trim();
            plain_lines.push(text.to_string());
            nodes.push(json!({
                "type": "heading",
                "attrs": { "level": hashes },
                "content": parse_inline_md(text, title_to_id)
            }));
            i += 1;
            continue;
        }

        // Task list
        if trimmed.starts_with("- [ ] ")
            || trimmed.starts_with("- [x] ")
            || trimmed.starts_with("- [X] ")
        {
            let mut items = Vec::new();
            while i < lines.len() {
                let t = lines[i].trim();
                if t.starts_with("- [ ] ") || t.starts_with("- [x] ") || t.starts_with("- [X] ") {
                    let checked = t.starts_with("- [x] ") || t.starts_with("- [X] ");
                    let txt = &t[6..];
                    plain_lines.push(txt.to_string());
                    items.push(json!({
                        "type": "taskItem",
                        "attrs": { "checked": checked },
                        "content": [{ "type": "paragraph", "content": parse_inline_md(txt, title_to_id) }]
                    }));
                    i += 1;
                } else {
                    break;
                }
            }
            nodes.push(json!({ "type": "taskList", "content": items }));
            continue;
        }

        // Bullet list
        if trimmed.starts_with("- ") || trimmed.starts_with("* ") {
            let mut items = Vec::new();
            while i < lines.len() {
                let t = lines[i].trim();
                let is_task =
                    t.starts_with("- [ ] ") || t.starts_with("- [x] ") || t.starts_with("- [X] ");
                if (t.starts_with("- ") || t.starts_with("* ")) && !is_task {
                    let txt = &t[2..];
                    plain_lines.push(txt.to_string());
                    items.push(json!({
                        "type": "listItem",
                        "content": [{ "type": "paragraph", "content": parse_inline_md(txt, title_to_id) }]
                    }));
                    i += 1;
                } else {
                    break;
                }
            }
            nodes.push(json!({ "type": "bulletList", "content": items }));
            continue;
        }

        // Blockquote
        if trimmed.starts_with("> ") || trimmed == ">" {
            let mut q_raw: Vec<&str> = Vec::new();
            while i < lines.len() {
                let t = lines[i].trim();
                if let Some(rest) = t.strip_prefix("> ") {
                    q_raw.push(rest);
                } else if t == ">" {
                    q_raw.push("");
                } else {
                    break;
                }
                i += 1;
            }
            let inner_md = q_raw.join("\n");
            let inner_blocks = parse_sub_blocks(&inner_md, &mut plain_lines, title_to_id);
            nodes.push(json!({ "type": "blockquote", "content": inner_blocks }));
            continue;
        }

        // Ordered list
        if let Some((first_num, _)) = parse_ordered_item(trimmed) {
            let mut items = Vec::new();
            while i < lines.len() {
                if let Some((_, txt)) = parse_ordered_item(lines[i].trim()) {
                    plain_lines.push(txt.to_string());
                    items.push(json!({
                        "type": "listItem",
                        "content": [{ "type": "paragraph", "content": parse_inline_md(txt, title_to_id) }]
                    }));
                    i += 1;
                } else {
                    break;
                }
            }
            let mut list_obj = json!({ "type": "orderedList", "content": items });
            if first_num != 1 {
                list_obj["attrs"] = json!({ "start": first_num });
            }
            nodes.push(list_obj);
            continue;
        }

        // Paragraph
        let para_txt = if let Some(rest) = trimmed.strip_prefix("\\![") {
            format!("![{}", rest)
        } else {
            trimmed.to_string()
        };
        plain_lines.push(para_txt.clone());
        nodes.push(json!({
            "type": "paragraph",
            "content": parse_inline_md(&para_txt, title_to_id)
        }));
        i += 1;
    }

    if nodes.is_empty() {
        nodes.push(json!({ "type": "paragraph", "content": [] }));
    }

    let doc = json!({ "type": "doc", "content": nodes });
    (doc.to_string(), plain_lines.join("\n"))
}

pub fn atomic_write_md(path: &Path, content: &str, recent: &RecentWrites) -> std::io::Result<String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let hash = sha256_hex(content.as_bytes());
    {
        let mut map = recent.lock().unwrap();
        map.insert(path.to_path_buf(), hash.clone());
    }
    let tmp = path.with_extension("md.tmp");
    fs::write(&tmp, content.as_bytes())?;
    fs::rename(&tmp, path)?;
    Ok(hash)
}

fn find_matching_subdir(parent_dir: &Path, title: &str) -> Option<PathBuf> {
    let target_slug = slugify(title);
    let entries = fs::read_dir(parent_dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if is_ignored_dir(&name) {
            continue;
        }
        if name == title || slugify(&name) == target_slug {
            return Some(p);
        }
    }
    None
}

fn find_sibling_parent_md(dir: &Path) -> Option<PathBuf> {
    let parent_dir = dir.parent()?;
    let dir_name = dir.file_name()?.to_string_lossy().to_string();
    let dir_slug = slugify(&dir_name);
    let entries = fs::read_dir(parent_dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            continue;
        }
        let fname = entry.file_name().to_string_lossy().to_string();
        if !fname.ends_with(".md") {
            continue;
        }
        let stem = p.file_stem()?.to_string_lossy().to_string();
        let base = clean_stem(&stem);
        if base == dir_name || slugify(base) == dir_slug {
            return Some(p);
        }
    }
    None
}

fn desired_dir_from_map(
    by_id: &HashMap<String, PageMeta>,
    md_dir: &Path,
    page: &PageMeta,
) -> PathBuf {
    let mut ancestors = Vec::new();
    let mut cur_parent = page.parent_id.clone();
    let mut guard = 0;
    while let Some(pid) = cur_parent {
        if guard > 32 {
            break;
        }
        guard += 1;
        if let Some(pm) = by_id.get(&pid) {
            ancestors.push(pm.clone());
            cur_parent = pm.parent_id.clone();
        } else {
            break;
        }
    }
    ancestors.reverse();
    let mut dir = md_dir.to_path_buf();
    for anc in ancestors {
        let fast = dir.join(folder_name_for_title(&anc.title));
        let next = if fast.is_dir() {
            fast
        } else {
            find_matching_subdir(&dir, &anc.title).unwrap_or(fast)
        };
        TREE_STATE
            .lock()
            .unwrap()
            .folder_to_page
            .insert(next.clone(), anc.id.clone());
        dir = next;
    }
    dir
}

fn update_tree_paths_after_dir_rename(old_dir: &Path, new_dir: &Path, parent_id: &str) {
    let mut st = TREE_STATE.lock().unwrap();
    let mut folder_updates = Vec::new();
    for (k, v) in st.folder_to_page.iter() {
        if let Ok(rel) = k.strip_prefix(old_dir) {
            folder_updates.push((k.clone(), new_dir.join(rel), v.clone()));
        }
    }
    for (old_k, new_k, v) in folder_updates {
        st.folder_to_page.remove(&old_k);
        st.folder_to_page.insert(new_k, v);
    }
    st.folder_to_page
        .insert(new_dir.to_path_buf(), parent_id.to_string());

    let mut page_updates = Vec::new();
    for (pid, ppath) in st.page_to_path.iter() {
        if let Ok(rel) = ppath.strip_prefix(old_dir) {
            page_updates.push((pid.clone(), new_dir.join(rel)));
        }
    }
    for (pid, new_p) in page_updates {
        st.page_to_path.insert(pid, new_p);
    }
}

pub fn write_page_to_md(db: &Db, md_dir: &Path, recent: &RecentWrites, page_id: &str) {
    let Ok(page) = db.get_page(page_id) else { return };
    if page.meta.deleted_at.is_some() {
        remove_page_md_and_state(db, md_dir, page_id);
        return;
    }
    let pages = db.list_pages().unwrap_or_default();
    let mut by_id = HashMap::with_capacity(pages.len());
    let mut title_lookup = HashMap::with_capacity(pages.len());
    for p in pages {
        title_lookup.insert(p.id.clone(), p.title.clone());
        by_id.insert(p.id.clone(), p);
    }
    let db_schema = if page.meta.kind == "database" {
        db.get_database_full(page_id).ok().flatten()
    } else {
        None
    };
    let row_full = db.row_by_id_opt(page_id).ok().flatten();
    let row_prop_names: HashMap<String, String> = if let Some(ref r) = row_full {
        if !r.db_id.is_empty() {
            db.get_database_full(&r.db_id)
                .ok()
                .flatten()
                .map(|(d, _)| {
                    d.properties
                        .into_iter()
                        .map(|p| (p.id, p.name))
                        .collect()
                })
                .unwrap_or_default()
        } else {
            HashMap::new()
        }
    } else {
        HashMap::new()
    };

    write_page_to_md_preloaded(
        db,
        md_dir,
        recent,
        &page,
        &by_id,
        &title_lookup,
        db_schema.as_ref().map(|(d, n)| (d, *n)),
        row_full.as_ref().map(|r| (r, &row_prop_names)),
        None,
    );
}

fn write_page_to_md_preloaded(
    db: &Db,
    md_dir: &Path,
    recent: &RecentWrites,
    page: &Page,
    by_id: &HashMap<String, PageMeta>,
    title_lookup: &HashMap<String, String>,
    db_schema: Option<(&Database, i64)>,
    row_info: Option<(&Row, &HashMap<String, String>)>,
    batch_states: Option<&mut Vec<(String, String, i64, u64, String)>>,
) {
    let md_text = render_page_markdown_full(page, title_lookup, db_schema, row_info);
    let target_dir = desired_dir_from_map(by_id, md_dir, &page.meta);
    let desired = target_dir.join(page_filename(&page.meta.title, &page.meta.id));

    let existing_opt = if let Some(p) = TREE_STATE
        .lock()
        .unwrap()
        .page_to_path
        .get(&page.meta.id)
        .cloned()
        .filter(|p| p.exists())
    {
        Some(p)
    } else if batch_states.is_none() {
        db.get_md_file_state(&page.meta.id)
            .ok()
            .flatten()
            .map(|(rel, _, _, _)| md_dir.join(rel))
            .filter(|p| p.exists())
    } else {
        None
    };
    if let Some(existing) = existing_opt {
        if existing != desired {
            if let (Some(old_pdir), Some(old_stem)) = (
                existing.parent(),
                existing.file_stem().and_then(|s| s.to_str()),
            ) {
                let old_clean = clean_stem(old_stem).to_string();
                let new_clean = slugify(&page.meta.title);
                if old_pdir == target_dir && old_clean != new_clean {
                    if let Some(old_sub) = find_matching_subdir(old_pdir, &old_clean) {
                        let new_folder = target_dir.join(folder_name_for_title(&page.meta.title));
                        if !new_folder.exists() && fs::rename(&old_sub, &new_folder).is_ok() {
                            update_tree_paths_after_dir_rename(&old_sub, &new_folder, &page.meta.id);
                        }
                    }
                }
            }
            let _ = fs::remove_file(&existing);
        }
    }
    if let Ok(hash) = atomic_write_md(&desired, &md_text, recent) {
        if let Some((mtime_ns, size)) = file_stat(&desired) {
            let rel = rel_path_of(md_dir, &desired);
            if let Some(bs) = batch_states {
                bs.push((page.meta.id.clone(), rel, mtime_ns, size, hash));
            } else {
                let _ = db.set_md_file_state(&page.meta.id, &rel, mtime_ns, size, &hash);
            }
        }
        TREE_STATE
            .lock()
            .unwrap()
            .page_to_path
            .insert(page.meta.id.clone(), desired);
    }
}

pub fn remove_page_md(md_dir: &Path, page_id: &str) {
    if let Some(existing) = find_md_by_id(md_dir, page_id) {
        let _ = fs::remove_file(existing);
    }
    TREE_STATE.lock().unwrap().page_to_path.remove(page_id);
}

pub fn remove_page_md_and_state(db: &Db, md_dir: &Path, page_id: &str) {
    if let Some(existing) = resolve_page_md_path(db, md_dir, page_id) {
        let _ = fs::remove_file(existing);
    }
    TREE_STATE.lock().unwrap().page_to_path.remove(page_id);
    let _ = db.remove_md_file_state(page_id);
}

/// Direct read: checks disk `.md` stat `(mtime_ns, size)` against `md_files` derived cache.
/// If the `.md` file on disk changed (even without updating YAML `updated_at`), it synchronously
/// re-parses the disk `.md` and updates the SQLite derived cache BEFORE returning.
pub fn get_page_live(
    db: &Db,
    md_dir: &Path,
    recent: &RecentWrites,
    id: &str,
) -> crate::db::Result<Page> {
    if let Some(path) = resolve_page_md_path(db, md_dir, id) {
        if let Some((mtime_ns, size)) = file_stat(&path) {
            let up_to_date = db
                .get_md_file_state(id)
                .ok()
                .flatten()
                .map(|(_, cmtime, csize, _)| cmtime == mtime_ns && csize == size)
                .unwrap_or(false);
            if !up_to_date {
                let _ = sync_md_file_force(db, md_dir, &path, recent, None, true);
            }
        }
        return db.get_page(id);
    }
    // Page exists in SQLite (e.g. freshly imported) but hasn't been materialized on disk yet
    let page = db.get_page(id)?;
    if page.meta.deleted_at.is_none() {
        write_page_to_md(db, md_dir, recent, id);
    }
    Ok(page)
}

fn resolve_row_cells(
    row_props: &[(String, Value)],
    db_props: &[SchemaItem],
) -> Map<String, Value> {
    let mut name_to_id: HashMap<&str, &str> = HashMap::new();
    let mut id_set: HashSet<&str> = HashSet::new();
    for p in db_props {
        name_to_id.insert(p.name.as_str(), p.id.as_str());
        id_set.insert(p.id.as_str());
    }
    let mut cells = Map::new();
    for (k, v) in row_props {
        if v.is_null() {
            continue;
        }
        if let Some(pid) = name_to_id.get(k.as_str()) {
            cells.insert((*pid).to_string(), v.clone());
        } else if id_set.contains(k.as_str()) {
            cells.insert(k.clone(), v.clone());
        } else {
            // Preserve unknown/soft-deleted property keys without losing data
            cells.insert(k.clone(), v.clone());
        }
    }
    cells
}

struct SyncParseOut {
    page_id: String,
    desired_parent: Option<String>,
    unresolved_title_links: bool,
}

fn sync_md_file_inner(
    db: &Db,
    md_dir: &Path,
    path: &Path,
    recent: &RecentWrites,
    override_parent: Option<Option<String>>,
) -> Option<String> {
    sync_md_file_force(db, md_dir, path, recent, override_parent, false).map(|o| o.page_id)
}

fn sync_md_file_force(
    db: &Db,
    md_dir: &Path,
    path: &Path,
    recent: &RecentWrites,
    override_parent: Option<Option<String>>,
    ignore_recent: bool,
) -> Option<SyncParseOut> {
    let raw_bytes = fs::read(path).ok()?;
    let hash = sha256_hex(&raw_bytes);
    if !ignore_recent {
        let map = recent.lock().unwrap();
        if map.get(path).map(|h| h == &hash).unwrap_or(false) {
            return None;
        }
    }
    let raw = String::from_utf8(raw_bytes).ok()?;
    let (mtime_ns, file_size) = file_stat(path).unwrap_or((0, raw.len() as u64));

    let (fm_data, body) = match split_frontmatter_full(&raw) {
        Some((d, b)) => (d, b),
        None => (FrontmatterData::default(), raw.as_str()),
    };
    let fm = &fm_data.fields;

    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Untitled");
    let had_id = fm.get("id").map(|s| !s.is_empty()).unwrap_or(false);
    let id = fm
        .get("id")
        .cloned()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if let Some((_, suffix)) = stem.rsplit_once("__") {
                if !suffix.is_empty() && suffix.len() == 36 {
                    return suffix.to_string();
                }
            }
            uuid::Uuid::new_v4().to_string()
        });

    if !ignore_recent {
        if let Ok(Some((_, _, _, cached_hash))) = db.get_md_file_state(&id) {
            if cached_hash == hash {
                let rel = rel_path_of(md_dir, path);
                let _ = db.set_md_file_state(&id, &rel, mtime_ns, file_size, &hash);
                TREE_STATE
                    .lock()
                    .unwrap()
                    .page_to_path
                    .insert(id.clone(), path.to_path_buf());
                return None;
            }
        }
    }

    let default_title = clean_stem(stem).replace('-', " ");
    let title = fm
        .get("title")
        .cloned()
        .filter(|s| !s.is_empty())
        .unwrap_or(default_title);
    let icon = fm.get("icon").cloned().unwrap_or_default();
    let fm_parent = fm
        .get("parent_id")
        .filter(|s| !s.is_empty() && *s != "null")
        .cloned();
    let parent_id = fm_parent.or_else(|| override_parent.flatten());
    let position = fm
        .get("position")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0);
    let favorite = fm
        .get("favorite")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0);
    let full_width = fm.get("full_width").map(|s| s == "true").unwrap_or(false);
    let tags_json = fm.get("tags").cloned().unwrap_or_else(|| "[]".to_string());
    let kind = fm.get("kind").map(|s| s.as_str()).unwrap_or("");
    let cover = fm
        .get("cover")
        .filter(|s| !s.is_empty() && *s != "null")
        .map(|s| s.as_str());
    let cover_pos = fm.get("cover_pos").and_then(|s| s.parse::<f64>().ok());
    let now_ts = now();
    let updated_at = fm
        .get("updated_at")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(now_ts);
    let created_at = fm
        .get("created_at")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(updated_at);

    // Optional Database schema from frontmatter
    let db_schema = if kind == "database" || fm.contains_key("db_properties") {
        let description = fm.get("db_description").cloned().unwrap_or_default();
        let next_number = fm
            .get("db_next_number")
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(1);
        let page_layout = fm
            .get("db_page_layout")
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .unwrap_or_else(|| json!({}));
        let properties: Vec<SchemaItem> = fm
            .get("db_properties")
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        let views: Vec<SchemaItem> = fm
            .get("db_views")
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        let automations: Vec<SchemaItem> = fm
            .get("db_automations")
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        Some(MdDbSchema {
            description,
            next_number,
            page_layout,
            properties,
            views,
            automations,
        })
    } else {
        None
    };

    // Optional Database Row properties
    let row_db_id = fm
        .get("db_id")
        .filter(|s| !s.is_empty() && *s != "null")
        .cloned()
        .or_else(|| {
            if !fm_data.row_props.is_empty() {
                parent_id.clone()
            } else {
                None
            }
        });
    let db_row = if let Some(rdb_id) = row_db_id {
        let db_props = db
            .get_database_full(&rdb_id)
            .ok()
            .flatten()
            .map(|(d, _)| d.properties)
            .unwrap_or_default();
        let cells = resolve_row_cells(&fm_data.row_props, &db_props);
        let sort_key = fm
            .get("row_sort_key")
            .cloned()
            .unwrap_or_else(|| "a0".to_string());
        let number = fm.get("row_number").and_then(|s| s.parse::<i64>().ok());
        let template = fm.get("row_template").map(|s| s == "true").unwrap_or(false);
        let rcover = fm
            .get("row_cover")
            .filter(|s| !s.is_empty() && *s != "null")
            .cloned();
        Some(MdDbRow {
            db_id: rdb_id,
            sort_key,
            number,
            cells,
            template,
            cover: rcover,
        })
    } else {
        None
    };

    let has_plain_wiki = body.contains("[[") && !body.contains('|');
    let (tiptap_json, plain_text) = if has_plain_wiki {
        let mut title_map: HashMap<String, String> = HashMap::new();
        if let Ok(pages) = db.list_pages() {
            for p in pages {
                if p.deleted_at.is_none() && !p.title.is_empty() {
                    title_map
                        .entry(p.title.clone())
                        .or_insert_with(|| p.id.clone());
                    title_map.entry(p.title.to_lowercase()).or_insert(p.id);
                }
            }
        }
        markdown_to_tiptap_json_with_links(body, Some(&title_map))
    } else {
        markdown_to_tiptap_json(body)
    };

    if let Err(e) = db.upsert_md_page_full(MdUpsertRecord {
        id: &id,
        parent_id: parent_id.as_deref(),
        title: &title,
        icon: &icon,
        kind,
        cover,
        cover_pos,
        content: &tiptap_json,
        plain_text: &plain_text,
        position,
        favorite,
        full_width,
        tags_json: &tags_json,
        created_at,
        updated_at: now_ts.max(updated_at),
        db_schema,
        db_row,
        auto_create_row_from_parent: !had_id,
    }) {
        eprintln!(
            "[md_store] upsert_md_page_full error for {}: {}",
            path.display(),
            e.0
        );
        return None;
    }

    // Check if this .md file was renamed in Finder -> rename matching sibling folder
    let old_path_opt = TREE_STATE.lock().unwrap().page_to_path.get(&id).cloned();
    if let Some(old_path) = old_path_opt {
        if old_path != path && old_path.parent() == path.parent() {
            if let (Some(pdir), Some(old_stem), Some(new_stem)) = (
                path.parent(),
                old_path.file_stem().and_then(|s| s.to_str()),
                path.file_stem().and_then(|s| s.to_str()),
            ) {
                let old_clean = clean_stem(old_stem).to_string();
                let new_clean = clean_stem(new_stem).to_string();
                if slugify(&old_clean) != slugify(&new_clean) {
                    let new_dir = pdir.join(&new_clean);
                    if !new_dir.exists() {
                        if let Some(old_dir) = find_matching_subdir(pdir, &old_clean) {
                            if fs::rename(&old_dir, &new_dir).is_ok() {
                                update_tree_paths_after_dir_rename(&old_dir, &new_dir, &id);
                            }
                        }
                    }
                }
            }
        }
    }

    TREE_STATE
        .lock()
        .unwrap()
        .page_to_path
        .insert(id.clone(), path.to_path_buf());

    let mut final_mtime = mtime_ns;
    let mut final_size = file_size;
    let mut final_hash = hash;

    // Assign permanent UUID frontmatter cleanly onto brand-new raw .md files without altering filename
    if !had_id {
        if let Ok(page) = db.get_page(&id) {
            let pages = db.list_pages().unwrap_or_default();
            let lookup: HashMap<String, String> =
                pages.into_iter().map(|p| (p.id, p.title)).collect();
            let db_schema = if page.meta.kind == "database" {
                db.get_database_full(&id).ok().flatten()
            } else {
                None
            };
            let row_full = db.row_by_id_opt(&id).ok().flatten();
            let row_prop_names: HashMap<String, String> = if let Some(ref r) = row_full {
                db.get_database_full(&r.db_id)
                    .ok()
                    .flatten()
                    .map(|(d, _)| d.properties.into_iter().map(|p| (p.id, p.name)).collect())
                    .unwrap_or_default()
            } else {
                HashMap::new()
            };
            let canonical = render_page_markdown_full(
                &page,
                &lookup,
                db_schema.as_ref().map(|(d, n)| (d, *n)),
                row_full.as_ref().map(|r| (r, &row_prop_names)),
            );
            if let Ok(h) = atomic_write_md(path, &canonical, recent) {
                final_hash = h;
                if let Some((m, s)) = file_stat(path) {
                    final_mtime = m;
                    final_size = s;
                }
            }
        }
    }

    let rel = rel_path_of(md_dir, path);
    let _ = db.set_md_file_state(&id, &rel, final_mtime, final_size, &final_hash);

    Some(SyncParseOut {
        page_id: id,
        desired_parent: parent_id,
        unresolved_title_links: has_plain_wiki,
    })
}

pub fn sync_md_file_to_db(db: &Db, md_dir: &Path, path: &Path, recent: &RecentWrites) -> Option<String> {
    sync_md_file_inner(db, md_dir, path, recent, None)
}

fn ensure_dir_parent_id(
    db: &Db,
    md_dir: &Path,
    dir: &Path,
    outer_parent_id: Option<&str>,
    recent: &RecentWrites,
) -> Option<String> {
    if let Some(existing) = TREE_STATE.lock().unwrap().folder_to_page.get(dir).cloned() {
        return Some(existing);
    }
    if let Some(sib_md) = find_sibling_parent_md(dir) {
        let existing_id = TREE_STATE
            .lock()
            .unwrap()
            .page_to_path
            .iter()
            .find(|(_, p)| p.as_path() == sib_md.as_path())
            .map(|(id, _)| id.clone())
            .or_else(|| {
                fs::read_to_string(&sib_md)
                    .ok()
                    .and_then(|raw| split_frontmatter(&raw).and_then(|(fm, _)| fm.get("id").cloned()))
            });
        let id = existing_id.or_else(|| {
            sync_md_file_inner(db, md_dir, &sib_md, recent, Some(outer_parent_id.map(str::to_string)))
        });
        if let Some(id) = id {
            TREE_STATE
                .lock()
                .unwrap()
                .folder_to_page
                .insert(dir.to_path_buf(), id.clone());
            return Some(id);
        }
    }
    let dir_title = dir.file_name()?.to_string_lossy().to_string();
    let norm = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(|c| c.to_lowercase())
            .collect()
    };
    let want = norm(&dir_title);
    if !want.is_empty() {
        if let Ok(pages) = db.list_pages() {
            if let Some(found) = pages
                .iter()
                .filter(|p| p.deleted_at.is_none() && p.parent_id.as_deref() == outer_parent_id)
                .find(|p| norm(&p.title) == want)
            {
                TREE_STATE
                    .lock()
                    .unwrap()
                    .folder_to_page
                    .insert(dir.to_path_buf(), found.id.clone());
                return Some(found.id.clone());
            }
        }
    }
    let meta = db.create_page(outer_parent_id, None, &dir_title, "").ok()?;
    TREE_STATE
        .lock()
        .unwrap()
        .folder_to_page
        .insert(dir.to_path_buf(), meta.id.clone());
    write_page_to_md(db, md_dir, recent, &meta.id);
    Some(meta.id)
}

/// Fast O(N) materialization of all live pages/databases/rows not yet present on disk.
pub fn materialize_missing_pages_to_md(
    db: &Db,
    md_dir: &Path,
    recent: &RecentWrites,
) -> (usize, usize) {
    let Ok(pages) = db.list_pages() else {
        return (0, 0);
    };
    let tracked = db.list_md_file_states().unwrap_or_default();
    let tracked_ids: HashSet<String> = tracked.into_values().map(|v| v.0).collect();

    let mut by_id: HashMap<String, PageMeta> = HashMap::with_capacity(pages.len());
    let mut title_lookup: HashMap<String, String> = HashMap::with_capacity(pages.len());
    let mut live_ids: Vec<String> = Vec::new();
    for p in &pages {
        by_id.insert(p.id.clone(), p.clone());
        title_lookup.insert(p.id.clone(), p.title.clone());
        if p.deleted_at.is_none() && !tracked_ids.contains(&p.id) {
            live_ids.push(p.id.clone());
        }
    }
    if live_ids.is_empty() {
        return (0, 0);
    }

    let dbs_full = db.list_databases_full().unwrap_or_default();
    let rows_map = db.list_all_rows_map().unwrap_or_default();
    let mut prop_names_by_db: HashMap<String, HashMap<String, String>> = HashMap::new();
    for (db_id, (d, _)) in &dbs_full {
        prop_names_by_db.insert(
            db_id.clone(),
            d.properties
                .iter()
                .map(|p| (p.id.clone(), p.name.clone()))
                .collect(),
        );
    }

    let mut written = 0usize;
    let mut skipped = 0usize;
    for chunk in live_ids.chunks(1000) {
        let contents: HashMap<String, String> = db
            .page_contents(chunk)
            .unwrap_or_default()
            .into_iter()
            .map(|pc| (pc.id, pc.content))
            .collect();
        let mut batch_states = Vec::with_capacity(chunk.len());
        for pid in chunk {
            let Some(meta) = by_id.get(pid) else {
                skipped += 1;
                continue;
            };
            let content = contents.get(pid).cloned().unwrap_or_default();
            let page = Page {
                meta: meta.clone(),
                content,
            };
            let db_schema = if meta.kind == "database" {
                dbs_full.get(pid).map(|(d, n)| (d, *n))
            } else {
                None
            };
            let row_info = rows_map.get(pid).and_then(|r| {
                prop_names_by_db
                    .get(&r.db_id)
                    .map(|pnames| (r, pnames))
            });
            write_page_to_md_preloaded(
                db,
                md_dir,
                recent,
                &page,
                &by_id,
                &title_lookup,
                db_schema,
                row_info,
                Some(&mut batch_states),
            );
            written += 1;
        }
        let _ = db.set_md_file_states_batch(&batch_states);
    }
    (written, skipped)
}

fn parse_db_schema_from_fm(fm: &HashMap<String, String>) -> Option<MdDbSchema> {
    let kind = fm.get("kind").map(|s| s.as_str()).unwrap_or("");
    if kind == "database" || fm.contains_key("db_properties") {
        let description = fm.get("db_description").cloned().unwrap_or_default();
        let next_number = fm
            .get("db_next_number")
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(1);
        let page_layout = fm
            .get("db_page_layout")
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .unwrap_or_else(|| json!({}));
        let properties: Vec<SchemaItem> = fm
            .get("db_properties")
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        let views: Vec<SchemaItem> = fm
            .get("db_views")
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        let automations: Vec<SchemaItem> = fm
            .get("db_automations")
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        Some(MdDbSchema {
            description,
            next_number,
            page_layout,
            properties,
            views,
            automations,
        })
    } else {
        None
    }
}

pub fn hydrate_workspace_from_md(db: &Db, md_dir: &Path, recent: &RecentWrites) {
    let _ = fs::create_dir_all(md_dir);
    let cached_states = db.list_md_file_states().unwrap_or_default();
    let mut seen_rel_paths: HashSet<String> = HashSet::new();
    let mut to_sync: Vec<(PathBuf, String, i64, u64, Option<String>)> = Vec::new();
    let mut has_any_md = false;

    let mut queue: VecDeque<(PathBuf, Option<String>)> = VecDeque::new();
    queue.push_back((md_dir.to_path_buf(), None));

    // Level-order BFS so directory hierarchy maps cleanly before hydration
    while let Some((dir, dir_parent_id)) = queue.pop_front() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        let mut files = Vec::new();
        let mut subdirs = Vec::new();
        for entry in entries.flatten() {
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if !is_ignored_dir(&name) {
                    subdirs.push(p);
                }
            } else if name.ends_with(".md") {
                has_any_md = true;
                files.push(p);
            }
        }
        files.sort();
        subdirs.sort();

        for f in files {
            let rel = rel_path_of(md_dir, &f);
            seen_rel_paths.insert(rel.clone());
            if let (Some((pid, cmtime, csize, _)), Some((mtime_ns, size))) =
                (cached_states.get(&rel), file_stat(&f))
            {
                if *cmtime == mtime_ns && *csize == size {
                    TREE_STATE
                        .lock()
                        .unwrap()
                        .page_to_path
                        .insert(pid.clone(), f);
                    continue;
                }
                to_sync.push((f, rel, mtime_ns, size, dir_parent_id.clone()));
            } else if let Some((mtime_ns, size)) = file_stat(&f) {
                to_sync.push((f, rel, mtime_ns, size, dir_parent_id.clone()));
            }
        }
        for sub in subdirs {
            let sub_pid = ensure_dir_parent_id(db, md_dir, &sub, dir_parent_id.as_deref(), recent);
            queue.push_back((sub, sub_pid));
        }
    }

    if !to_sync.is_empty() {
        let mut title_map: HashMap<String, String> = HashMap::new();
        if let Ok(existing_pages) = db.list_pages() {
            for p in existing_pages {
                if p.deleted_at.is_none() && !p.title.is_empty() {
                    title_map.entry(p.title.clone()).or_insert_with(|| p.id.clone());
                    title_map.entry(p.title.to_lowercase()).or_insert(p.id);
                }
            }
        }
        let mut db_props_cache: HashMap<String, Vec<SchemaItem>> = db
            .list_databases_full()
            .unwrap_or_default()
            .into_iter()
            .map(|(id, (d, _))| (id, d.properties))
            .collect();

        // Pass 1A: inspect frontmatter for titles, database schemas, and DB-vs-row ordering
        let mut non_rows: Vec<(usize, String)> = Vec::new();
        let mut row_entries: Vec<usize> = Vec::new();
        for (idx, (f, _, _, _, _)) in to_sync.iter().enumerate() {
            let Ok(raw_bytes) = fs::read(f) else { continue };
            let Ok(raw) = String::from_utf8(raw_bytes) else { continue };
            let fm_opt = split_frontmatter_full(&raw);
            let stem = f.file_stem().and_then(|s| s.to_str()).unwrap_or("Untitled");
            let fallback_title = clean_stem(stem).replace('-', " ");
            let (id, title, is_row, schema_opt, had_fm) = if let Some((ref fm_data, _)) = fm_opt {
                let fm = &fm_data.fields;
                let id = fm
                    .get("id")
                    .cloned()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| {
                        if let Some((_, suffix)) = stem.rsplit_once("__") {
                            if suffix.len() == 36 {
                                return suffix.to_string();
                            }
                        }
                        String::new()
                    });
                let title = fm.get("title").cloned().unwrap_or(fallback_title);
                let schema_opt = parse_db_schema_from_fm(fm);
                let is_row = fm
                    .get("db_id")
                    .map(|s| !s.is_empty() && s != "null")
                    .unwrap_or(false)
                    || !fm_data.row_props.is_empty();
                (id, title, is_row, schema_opt, true)
            } else {
                (String::new(), fallback_title, false, None, false)
            };
            if !id.is_empty() && !title.is_empty() {
                title_map.entry(title.clone()).or_insert_with(|| id.clone());
                title_map.entry(title.to_lowercase()).or_insert_with(|| id.clone());
            }
            if let Some(ref s) = schema_opt {
                if !id.is_empty() {
                    db_props_cache.insert(id.clone(), s.properties.clone());
                }
            }
            if is_row {
                row_entries.push(idx);
            } else {
                non_rows.push((idx, if had_fm { id } else { String::new() }));
            }
        }

        let ordered_indices: Vec<usize> = non_rows
            .into_iter()
            .map(|(i, _)| i)
            .chain(row_entries)
            .collect();
        let mut pending_parents: Vec<(String, String)> = Vec::new();
        let mut stamp_uuid_ids: Vec<String> = Vec::new();
        let mut hydrated_ids: HashSet<String> = HashSet::new();
        let now_ts = now();

        for chunk in ordered_indices.chunks(1000) {
            let mut batch: Vec<MdBatchCommitItem> = Vec::with_capacity(chunk.len());
            for &idx in chunk {
                let (ref path, ref rel, mtime_ns, file_size, ref dir_parent_id) = to_sync[idx];
                let Ok(raw_bytes) = fs::read(path) else { continue };
                let hash = sha256_hex(&raw_bytes);
                let Ok(raw) = String::from_utf8(raw_bytes) else { continue };
                let (fm_data, body) = match split_frontmatter_full(&raw) {
                    Some((d, b)) => (d, b),
                    None => (FrontmatterData::default(), raw.as_str()),
                };
                let fm = &fm_data.fields;
                let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Untitled");
                let had_id = fm.get("id").map(|s| !s.is_empty()).unwrap_or(false);
                let id = fm
                    .get("id")
                    .cloned()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| {
                        if let Some((_, suffix)) = stem.rsplit_once("__") {
                            if suffix.len() == 36 {
                                return suffix.to_string();
                            }
                        }
                        uuid::Uuid::new_v4().to_string()
                    });
                let default_title = clean_stem(stem).replace('-', " ");
                let title = fm.get("title").cloned().unwrap_or(default_title);
                let icon = fm.get("icon").cloned().unwrap_or_default();
                let fm_parent = fm
                    .get("parent_id")
                    .filter(|s| !s.is_empty() && *s != "null")
                    .cloned();
                let parent_id = fm_parent.or_else(|| dir_parent_id.clone());
                let position = fm.get("position").and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
                let favorite = fm.get("favorite").and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
                let full_width = fm.get("full_width").map(|s| s == "true").unwrap_or(false);
                let tags_json = fm.get("tags").cloned().unwrap_or_else(|| "[]".to_string());
                let kind = fm.get("kind").cloned().unwrap_or_default();
                let cover = fm.get("cover").filter(|s| !s.is_empty() && *s != "null").cloned();
                let cover_pos = fm.get("cover_pos").and_then(|s| s.parse::<f64>().ok());
                let updated_at = fm
                    .get("updated_at")
                    .and_then(|s| s.parse::<i64>().ok())
                    .unwrap_or(now_ts);
                let created_at = fm
                    .get("created_at")
                    .and_then(|s| s.parse::<i64>().ok())
                    .unwrap_or(updated_at);
                let db_schema = parse_db_schema_from_fm(fm);
                let row_db_id = fm
                    .get("db_id")
                    .filter(|s| !s.is_empty() && *s != "null")
                    .cloned()
                    .or_else(|| if !fm_data.row_props.is_empty() { parent_id.clone() } else { None });
                let db_row = row_db_id.map(|rdb_id| {
                    let db_props = db_props_cache.get(&rdb_id).map(|v| v.as_slice()).unwrap_or(&[]);
                    let cells = resolve_row_cells(&fm_data.row_props, db_props);
                    let sort_key = fm.get("row_sort_key").cloned().unwrap_or_else(|| "a0".to_string());
                    let number = fm.get("row_number").and_then(|s| s.parse::<i64>().ok());
                    let template = fm.get("row_template").map(|s| s == "true").unwrap_or(false);
                    let rcover = fm.get("row_cover").filter(|s| !s.is_empty() && *s != "null").cloned();
                    MdDbRow {
                        db_id: rdb_id,
                        sort_key,
                        number,
                        cells,
                        template,
                        cover: rcover,
                    }
                });
                let (tiptap_json, plain_text) = if body.contains("[[") && !body.contains('|') {
                    markdown_to_tiptap_json_with_links(body, Some(&title_map))
                } else {
                    markdown_to_tiptap_json(body)
                };
                if let Some(ref pid) = parent_id {
                    pending_parents.push((id.clone(), pid.clone()));
                }
                if !had_id {
                    stamp_uuid_ids.push(id.clone());
                }
                TREE_STATE
                    .lock()
                    .unwrap()
                    .page_to_path
                    .insert(id.clone(), path.clone());
                hydrated_ids.insert(id.clone());
                batch.push(MdBatchCommitItem {
                    id,
                    parent_id,
                    title,
                    icon,
                    kind,
                    cover,
                    cover_pos,
                    content: tiptap_json,
                    plain_text,
                    position,
                    favorite,
                    full_width,
                    tags_json,
                    created_at,
                    updated_at: now_ts.max(updated_at),
                    db_schema,
                    db_row,
                    auto_create_row_from_parent: !had_id,
                    rel_path: rel.clone(),
                    mtime_ns,
                    size: file_size,
                    sha256: hash,
                });
            }
            if let Err(e) = db.apply_md_hydrate_batch(batch) {
                eprintln!("[md_store] hydrate batch error: {}", e.0);
            }
        }

        let _ = db.set_parents_if_exist_batch(&pending_parents);
        for id in stamp_uuid_ids {
            write_page_to_md(db, md_dir, recent, &id);
        }
        if cached_states.is_empty() && has_any_md {
            let _ = db.prune_untracked_seed_welcome(&hydrated_ids);
        }
    }

    // Trash pages whose tracked .md files were intentionally deleted on disk while server was offline
    if has_any_md {
        for (rel, (pid, _, _, _)) in &cached_states {
            if !seen_rel_paths.contains(rel) {
                let _ = db.trash_page(pid);
                let _ = db.remove_md_file_state(pid);
                TREE_STATE.lock().unwrap().page_to_path.remove(pid);
            }
        }
    }

    // Materialize any DB pages not yet backed by a .md file (e.g. initial DB -> .md cutover)
    let _ = materialize_missing_pages_to_md(db, md_dir, recent);
}

fn try_handle_folder_rename(
    db: &Db,
    md_dir: &Path,
    new_dir: &Path,
    recent: &RecentWrites,
    tx: &broadcast::Sender<MdChangeEvent>,
) -> Option<String> {
    if !new_dir.is_dir() {
        return None;
    }
    if let Some(existing_id) = TREE_STATE.lock().unwrap().folder_to_page.get(new_dir).cloned() {
        return Some(existing_id);
    }
    if find_sibling_parent_md(new_dir).is_some() {
        return None;
    }
    let parent_dir = new_dir.parent()?;
    let missing_old: Option<(PathBuf, String)> = {
        let st = TREE_STATE.lock().unwrap();
        st.folder_to_page
            .iter()
            .find(|(k, _)| k.parent() == Some(parent_dir) && !k.exists())
            .map(|(k, v)| (k.clone(), v.clone()))
    };
    let (old_dir, parent_page_id) = missing_old?;
    let new_dir_name = new_dir.file_name()?.to_string_lossy().to_string();

    update_tree_paths_after_dir_rename(&old_dir, new_dir, &parent_page_id);

    let old_md = TREE_STATE
        .lock()
        .unwrap()
        .page_to_path
        .get(&parent_page_id)
        .cloned();
    if let Some(old_md_path) = old_md {
        if old_md_path.exists() && old_md_path.parent() == Some(parent_dir) {
            let old_stem = old_md_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            let new_md_name = if let Some((_, suffix)) = old_stem.rsplit_once("__") {
                if (suffix.len() == 8 && suffix.chars().all(|c| c.is_ascii_hexdigit()))
                    || (suffix.len() == 36
                        && suffix.chars().all(|c| c.is_ascii_hexdigit() || c == '-'))
                {
                    format!("{}__{}.md", folder_name_for_title(&new_dir_name), suffix)
                } else {
                    format!("{}.md", new_dir_name)
                }
            } else {
                format!("{}.md", new_dir_name)
            };
            let new_md_path = parent_dir.join(new_md_name);
            if !new_md_path.exists() && fs::rename(&old_md_path, &new_md_path).is_ok() {
                let _ = db.update_page(
                    &parent_page_id,
                    crate::db::PagePatch {
                        title: Some(new_dir_name.clone()),
                        ..Default::default()
                    },
                );
                if let Ok(page) = db.get_page(&parent_page_id) {
                    let pages = db.list_pages().unwrap_or_default();
                    let lookup: HashMap<String, String> =
                        pages.into_iter().map(|p| (p.id, p.title)).collect();
                    let db_schema = if page.meta.kind == "database" {
                        db.get_database_full(&parent_page_id).ok().flatten()
                    } else {
                        None
                    };
                    let md_text = render_page_markdown_full(
                        &page,
                        &lookup,
                        db_schema.as_ref().map(|(d, n)| (d, *n)),
                        None,
                    );
                    if let Ok(hash) = atomic_write_md(&new_md_path, &md_text, recent) {
                        if let Some((m, s)) = file_stat(&new_md_path) {
                            let rel = rel_path_of(md_dir, &new_md_path);
                            let _ = db.set_md_file_state(&parent_page_id, &rel, m, s, &hash);
                        }
                    }
                }
                TREE_STATE
                    .lock()
                    .unwrap()
                    .page_to_path
                    .insert(parent_page_id.clone(), new_md_path.clone());
                let _ = tx.send(MdChangeEvent {
                    kind: "md-changed".to_string(),
                    page_id: parent_page_id.clone(),
                    path: new_md_path.to_string_lossy().to_string(),
                });
            }
        }
    }
    Some(parent_page_id)
}

pub fn spawn_md_watcher(
    db: Arc<Db>,
    md_dir: PathBuf,
    recent: RecentWrites,
    tx: broadcast::Sender<MdChangeEvent>,
) -> notify::Result<RecommendedWatcher> {
    let watch_dir = md_dir.clone();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
        let Ok(ev) = res else { return };
        match ev.kind {
            EventKind::Create(_) | EventKind::Modify(_) => {
                let mut paths = ev.paths;
                paths.sort_by_key(|p| (p.components().count(), p.is_dir()));
                for path in paths {
                    let is_ignored = path
                        .strip_prefix(&md_dir)
                        .ok()
                        .map(|rel| {
                            rel.components()
                                .any(|c| is_ignored_dir(&c.as_os_str().to_string_lossy()))
                        })
                        .unwrap_or(false);
                    if is_ignored {
                        continue;
                    }
                    if path.is_dir() {
                        if try_handle_folder_rename(&db, &md_dir, &path, &recent, &tx).is_none() {
                            let outer = path.parent().and_then(|op| {
                                if op == md_dir {
                                    None
                                } else {
                                    TREE_STATE.lock().unwrap().folder_to_page.get(op).cloned()
                                }
                            });
                            let _ = ensure_dir_parent_id(&db, &md_dir, &path, outer.as_deref(), &recent);
                        }
                        continue;
                    }
                    if path.extension().and_then(|e| e.to_str()) == Some("md") && path.exists() {
                        let parent_override = if let Some(pdir) = path.parent() {
                            if pdir == md_dir {
                                Some(None)
                            } else {
                                let pid = try_handle_folder_rename(&db, &md_dir, pdir, &recent, &tx)
                                    .or_else(|| {
                                        let outer = pdir.parent().and_then(|op| {
                                            TREE_STATE.lock().unwrap().folder_to_page.get(op).cloned()
                                        });
                                        ensure_dir_parent_id(&db, &md_dir, pdir, outer.as_deref(), &recent)
                                    });
                                Some(pid)
                            }
                        } else {
                            None
                        };
                        if let Some(page_id) =
                            sync_md_file_inner(&db, &md_dir, &path, &recent, parent_override)
                        {
                            let _ = tx.send(MdChangeEvent {
                                kind: "md-changed".to_string(),
                                page_id,
                                path: path.to_string_lossy().to_string(),
                            });
                        }
                    }
                }
            }
            EventKind::Remove(_) => {
                for path in ev.paths {
                    if path.extension().and_then(|e| e.to_str()) != Some("md") {
                        continue;
                    }
                    let rel = rel_path_of(&md_dir, &path);
                    let removed_id = {
                        let st = TREE_STATE.lock().unwrap();
                        st.page_to_path
                            .iter()
                            .find(|(_, p)| *p == &path)
                            .map(|(id, _)| id.clone())
                    }
                    .or_else(|| {
                        db.list_md_file_states()
                            .ok()
                            .and_then(|m| m.get(&rel).map(|v| v.0.clone()))
                    });
                    if let Some(pid) = removed_id {
                        if !path.exists() {
                            let _ = db.trash_page(&pid);
                            let _ = db.remove_md_file_state(&pid);
                            TREE_STATE.lock().unwrap().page_to_path.remove(&pid);
                            let _ = tx.send(MdChangeEvent {
                                kind: "md-changed".to_string(),
                                page_id: pid,
                                path: path.to_string_lossy().to_string(),
                            });
                        }
                    }
                }
            }
            _ => {}
        }
    })?;
    watcher.watch(&watch_dir, RecursiveMode::Recursive)?;
    Ok(watcher)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::databases::{DatabaseInput, NewRow, SchemaItem};
    use crate::testutil::{TempDb, TempDir};

    #[test]
    fn roundtrip_details_aside_table_image_and_frontmatter() {
        let raw = "---\nid: abc-123\ntitle: \"Line one\nLine two: subtitle\"\nupdated_at: 123456\n---\n\n<details data-heading=\"2\" open>\n<summary>Quick Access</summary>\n\n<aside>\n💡\nInner note\n</aside>\n\n</details>\n\n| Name | Value |\n| --- | --- |\n| **Alpha** | `42` |\n\n![pic](/api/files/a.png)\n\n1. First item\n2. Second item\n";
        let (fm, body) = split_frontmatter(raw).expect("frontmatter");
        assert_eq!(
            fm.get("title").map(|s| s.as_str()),
            Some("Line one\nLine two: subtitle")
        );
        assert_eq!(fm.get("updated_at").map(|s| s.as_str()), Some("123456"));

        let (doc_str, _) = markdown_to_tiptap_json(body);
        let doc: Value = serde_json::from_str(&doc_str).unwrap();
        let top = doc["content"].as_array().unwrap();
        assert_eq!(top[0]["type"], "details");
        assert_eq!(top[0]["attrs"]["headingLevel"], 2);
        assert_eq!(top[0]["attrs"]["open"], true);
        assert_eq!(top[0]["content"][1]["content"][0]["type"], "callout");
        assert_eq!(top[1]["type"], "table");
        assert_eq!(top[1]["content"][0]["content"][0]["type"], "tableHeader");
        assert_eq!(
            top[1]["content"][1]["content"][0]["content"][0]["content"][0]["marks"][0]["type"],
            "bold"
        );
        assert_eq!(top[2]["type"], "image");
        assert_eq!(top[2]["attrs"]["src"], "/api/files/a.png");
        assert_eq!(top[3]["type"], "orderedList");
    }

    #[test]
    fn roundtrip_mentions_marks_columns_and_database_block() {
        let target_uuid = "41f35fad-9ae9-802b-9ef9-f9e359cd23ce";
        let db_uuid = "0fd35fad-9ae9-83c6-a7f3-012fd6ebdd1c";
        let raw_doc = json!({
            "type": "doc",
            "content": [
                {
                    "type": "paragraph",
                    "content": [
                        { "type": "text", "text": "See " },
                        { "type": "mention", "attrs": { "kind": "page", "id": target_uuid, "label": "10X Goal" } },
                        { "type": "text", "text": " and " },
                        { "type": "text", "text": "BoldLink", "marks": [{ "type": "bold" }, { "type": "link", "attrs": { "href": "https://example.com" } }] },
                        { "type": "text", "text": " plus " },
                        { "type": "text", "text": "under", "marks": [{ "type": "underline" }] },
                        { "type": "text", "text": " and " },
                        { "type": "text", "text": "ital", "marks": [{ "type": "italic" }] }
                    ]
                },
                {
                    "type": "columnList",
                    "content": [
                        {
                            "type": "column",
                            "attrs": { "ratio": 0.5 },
                            "content": [
                                {
                                    "type": "callout",
                                    "attrs": { "icon": "🔥", "color": "yellow" },
                                    "content": [
                                        { "type": "databaseBlock", "attrs": { "id": db_uuid, "view": "table", "sources": [db_uuid] } }
                                    ]
                                }
                            ]
                        }
                    ]
                }
            ]
        });
        let lookup = HashMap::from([(target_uuid.to_string(), "10X Goal".to_string())]);
        let md = content_to_markdown(&raw_doc.to_string(), &lookup);
        assert!(md.contains(&format!("[[10X Goal|{target_uuid}]]")));
        assert!(md.contains("[**BoldLink**](https://example.com)"));
        assert!(md.contains("<u>under</u>"));
        assert!(md.contains("*ital*"));
        let (re_json, _) = markdown_to_tiptap_json(&md);
        let re_doc: Value = serde_json::from_str(&re_json).unwrap();
        let p_inlines = re_doc["content"][0]["content"].as_array().unwrap();
        assert_eq!(p_inlines[1]["type"], "mention");
        assert_eq!(p_inlines[1]["attrs"]["id"], target_uuid);
        assert_eq!(re_doc["content"][1]["type"], "columnList");
        assert_eq!(
            re_doc["content"][1]["content"][0]["content"][0]["type"],
            "callout"
        );
        assert_eq!(
            re_doc["content"][1]["content"][0]["content"][0]["content"][0]["type"],
            "databaseBlock"
        );
    }

    #[test]
    fn direct_md_edit_without_touching_updated_at_and_full_db_rebuild_from_md() {
        let tdb = TempDb::new("pd-md-direct");
        let md_dir = TempDir::new("pd-md-dir");
        let recent: RecentWrites = Arc::new(Mutex::new(HashMap::new()));

        let created = tdb
            .create_database(
                None,
                "Tasks",
                "✅",
                DatabaseInput {
                    description: "Main tasks".into(),
                    properties: vec![
                        SchemaItem {
                            id: "title".into(),
                            name: "Name".into(),
                            kind: "title".into(),
                            config: json!({}),
                            sort_key: "a0".into(),
                        },
                        SchemaItem {
                            id: "status".into(),
                            name: "Status".into(),
                            kind: "select".into(),
                            config: json!({ "options": [{ "id": "todo", "name": "Todo" }, { "id": "done", "name": "Done" }] }),
                            sort_key: "a1".into(),
                        },
                    ],
                    views: vec![SchemaItem {
                        id: "table".into(),
                        name: "All".into(),
                        kind: "table".into(),
                        config: json!({}),
                        sort_key: "a0".into(),
                    }],
                    automations: vec![],
                    rows: vec![NewRow {
                        title: "Ship Single Source".into(),
                        icon: String::new(),
                        sort_key: "a0".into(),
                        cells: serde_json::from_value(json!({ "status": "todo" })).unwrap(),
                        ..Default::default()
                    }],
                },
            )
            .unwrap();

        let db_id = created.database.id.clone();
        let row_id = created.rows[0].page.id.clone();
        write_page_to_md(&tdb, &md_dir, &recent, &db_id);
        write_page_to_md(&tdb, &md_dir, &recent, &row_id);

        // Edit the row .md directly on disk WITHOUT touching `updated_at` in YAML frontmatter!
        let row_path = resolve_page_md_path(&tdb, &md_dir, &row_id).unwrap();
        let orig = fs::read_to_string(&row_path).unwrap();
        assert!(orig.contains("Status: todo"));
        let edited = orig.replace("Status: todo", "Status: done")
            + "\n## Direct Agent Edit\n\nWritten directly to markdown!\n";
        fs::write(&row_path, &edited).unwrap();

        // get_page_live must immediately reflect the external .md edit (no updated_at bump needed!)
        let live_page = get_page_live(&tdb, &md_dir, &recent, &row_id).unwrap();
        assert!(live_page.content.contains("Direct Agent Edit"));
        let live_row = tdb.row_by_id_opt(&row_id).unwrap().unwrap();
        assert_eq!(live_row.cells.get("status").and_then(|v| v.as_str()), Some("done"));

        // Now wipe SQLite completely and rebuild from .md files ONLY!
        let fresh_dir = TempDir::new("pd-fresh-db");
        let fresh_db = Db::open(&fresh_dir).unwrap();
        let fresh_recent: RecentWrites = Arc::new(Mutex::new(HashMap::new()));
        hydrate_workspace_from_md(&fresh_db, &md_dir, &fresh_recent);

        let rebuilt_dbs = fresh_db.list_databases().unwrap();
        assert!(rebuilt_dbs.iter().any(|d| d.id == db_id && d.description == "Main tasks" && d.properties.len() == 2));
        let rebuilt_row = fresh_db.row_by_id_opt(&row_id).unwrap().unwrap();
        assert_eq!(rebuilt_row.cells.get("status").and_then(|v| v.as_str()), Some("done"));
        let rebuilt_page = get_page_live(&fresh_db, &md_dir, &fresh_recent, &row_id).unwrap();
        assert!(rebuilt_page.content.contains("Written directly to markdown!"));
    }

    #[test]
    #[ignore]
    fn audit_real_workspace_lossless_roundtrip() {
        let Some(src_dir) = std::env::var_os("PRAXIS_AUDIT_DATA_DIR") else {
            eprintln!("PRAXIS_AUDIT_DATA_DIR not set; skipping");
            return;
        };
        let src_dir = PathBuf::from(src_dir);
        let t0 = std::time::Instant::now();
        let src_db = Db::open(&src_dir).expect("open audit source db");
        let pages = src_db.list_pages().expect("list_pages");
        let dbs_full = src_db.list_databases_full().expect("list_databases_full");
        let rows_map = src_db.list_all_rows_map().expect("list_all_rows_map");
        let mut title_lookup = HashMap::with_capacity(pages.len());
        let mut by_id = HashMap::with_capacity(pages.len());
        let mut live_ids = Vec::new();
        for p in &pages {
            title_lookup.insert(p.id.clone(), p.title.clone());
            by_id.insert(p.id.clone(), p.clone());
            if p.deleted_at.is_none() {
                live_ids.push(p.id.clone());
            }
        }
        let mut prop_names_by_db: HashMap<String, HashMap<String, String>> = HashMap::new();
        let mut db_props_by_db: HashMap<String, Vec<crate::databases::SchemaItem>> = HashMap::new();
        for (db_id, (d, _)) in &dbs_full {
            prop_names_by_db.insert(
                db_id.clone(),
                d.properties.iter().map(|p| (p.id.clone(), p.name.clone())).collect(),
            );
            db_props_by_db.insert(db_id.clone(), d.properties.clone());
        }

        let shadow_root = TempDir::new("pd-real-audit");
        let md_dir = shadow_root.join("md");
        fs::create_dir_all(&md_dir).unwrap();
        let recent: RecentWrites = Arc::new(Mutex::new(HashMap::new()));

        let mut fm_failures = 0usize;
        let mut db_mismatches = Vec::new();
        let mut row_mismatches = Vec::new();
        let mut structural_diffs = Vec::new();

        fn count_types(v: &Value, map: &mut HashMap<String, usize>) {
            if let Some(t) = v.get("type").and_then(|x| x.as_str()) {
                *map.entry(t.to_string()).or_insert(0) += 1;
            }
            if let Some(arr) = v.get("content").and_then(|x| x.as_array()) {
                for c in arr {
                    count_types(c, map);
                }
            }
        }

        // Batch load and round-trip + materialize to shadow md_dir
        for chunk in live_ids.chunks(500) {
            let contents: HashMap<String, String> = src_db
                .page_contents(chunk)
                .expect("page_contents")
                .into_iter()
                .map(|pc| (pc.id, pc.content))
                .collect();
            for pid in chunk {
                let meta = by_id.get(pid).expect("meta");
                let page = Page {
                    meta: meta.clone(),
                    content: contents.get(pid).cloned().unwrap_or_default(),
                };
                let db_schema = dbs_full.get(&page.meta.id).map(|(d, n)| (d, *n));
                let row_info = rows_map.get(&page.meta.id).and_then(|r| {
                    prop_names_by_db.get(&r.db_id).map(|m| (r, m))
                });
                let md_text = render_page_markdown_full(&page, &title_lookup, db_schema, row_info);
                let target_dir = desired_dir_from_map(&by_id, &md_dir, &page.meta);
                let path = target_dir.join(page_filename(&page.meta.title, &page.meta.id));
                atomic_write_md(&path, &md_text, &recent).expect("write shadow md");

                let Some((fm, body)) = split_frontmatter_full(&md_text) else {
                    fm_failures += 1;
                    continue;
                };
                let g = |k: &str| fm.fields.get(k).map(|s| s.as_str());
                if g("id") != Some(page.meta.id.as_str())
                    || g("title") != Some(page.meta.title.as_str())
                    || g("kind").unwrap_or("") != page.meta.kind.as_str()
                {
                    structural_diffs.push(format!(
                        "FM meta mismatch on {} ({}): title={:?} vs {:?}, kind={:?} vs {:?}",
                        page.meta.id, page.meta.title,
                        g("title"), page.meta.title,
                        g("kind").unwrap_or(""), page.meta.kind
                    ));
                }
                if let Some((orig_d, orig_next)) = db_schema {
                    let parsed_props: Vec<crate::databases::SchemaItem> = g("db_properties")
                        .and_then(|s| serde_json::from_str(s).ok())
                        .unwrap_or_default();
                    let parsed_views: Vec<crate::databases::SchemaItem> = g("db_views")
                        .and_then(|s| serde_json::from_str(s).ok())
                        .unwrap_or_default();
                    let parsed_next = g("db_next_number").and_then(|s| s.parse::<i64>().ok());
                    let parsed_layout = g("db_page_layout")
                        .and_then(|s| serde_json::from_str::<Value>(s).ok())
                        .unwrap_or_else(|| json!({}));
                    if parsed_next != Some(orig_next)
                        || parsed_props.len() != orig_d.properties.len()
                        || parsed_views.len() != orig_d.views.len()
                        || parsed_layout != orig_d.page_layout
                        || g("db_description").unwrap_or("") != orig_d.description.as_str()
                    {
                        db_mismatches.push(format!(
                            "DB {} ({}): next {}!={:?}, props {}!={}, views {}!={}, layout {}!={}, desc {}!={}",
                            orig_d.id, page.meta.title, orig_next, parsed_next,
                            orig_d.properties.len(), parsed_props.len(),
                            orig_d.views.len(), parsed_views.len(),
                            orig_d.page_layout, parsed_layout,
                            orig_d.description, g("db_description").unwrap_or("")
                        ));
                    }
                }
                if let Some((orig_r, _)) = row_info {
                    let db_props = db_props_by_db.get(&orig_r.db_id).map(|v| v.as_slice()).unwrap_or(&[]);
                    let parsed_cells = Value::Object(resolve_row_cells(&fm.row_props, db_props));
                    let orig_non_null: serde_json::Map<String, Value> = orig_r
                        .cells
                        .iter()
                        .filter(|(_, v)| !v.is_null())
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect();
                    if g("db_id") != Some(orig_r.db_id.as_str())
                        || Value::Object(orig_non_null) != parsed_cells
                    {
                        row_mismatches.push(format!(
                            "Row {} cells mismatch: orig={} parsed={}",
                            orig_r.id,
                            serde_json::to_string(&orig_r.cells).unwrap_or_default(),
                            parsed_cells
                        ));
                    }
                }
                if !page.content.is_empty() {
                    if let Ok(orig_v) = serde_json::from_str::<Value>(&page.content) {
                        let (rt_json, _) = markdown_to_tiptap_json(body);
                        if let Ok(rt_v) = serde_json::from_str::<Value>(&rt_json) {
                            let mut c1 = HashMap::new();
                            let mut c2 = HashMap::new();
                            count_types(&orig_v, &mut c1);
                            count_types(&rt_v, &mut c2);
                            for k in ["databaseBlock", "columnList", "table", "callout", "details", "image"] {
                                if c1.get(k).copied().unwrap_or(0) != c2.get(k).copied().unwrap_or(0) {
                                    structural_diffs.push(format!(
                                        "{} ({}): node {} count {} != {}",
                                        page.meta.id, page.meta.title, k,
                                        c1.get(k).copied().unwrap_or(0),
                                        c2.get(k).copied().unwrap_or(0)
                                    ));
                                }
                            }
                        }
                    }
                }
            }
        }
        eprintln!(
            "Audit materialized {} pages in {:.2}s: fm_fail={}, db_mismatch={}, row_mismatch={}, struct_diff={}",
            live_ids.len(),
            t0.elapsed().as_secs_f64(),
            fm_failures,
            db_mismatches.len(),
            row_mismatches.len(),
            structural_diffs.len()
        );
        for e in db_mismatches.iter().take(10) { eprintln!("  DB: {e}"); }
        for e in row_mismatches.iter().take(10) { eprintln!("  ROW: {e}"); }
        for e in structural_diffs.iter().take(20) { eprintln!("  STRUCT: {e}"); }

        // Now hydrate a brand-new EMPTY SQLite DB exclusively from those .md files!
        let t1 = std::time::Instant::now();
        let fresh_db_dir = shadow_root.join("fresh-db");
        let fresh_db = Db::open(&fresh_db_dir).expect("open fresh db");
        let fresh_recent: RecentWrites = Arc::new(Mutex::new(HashMap::new()));
        hydrate_workspace_from_md(&fresh_db, &md_dir, &fresh_recent);
        let rebuilt_pages = fresh_db.list_pages().unwrap();
        let rebuilt_dbs = fresh_db.list_databases_full().unwrap();
        let rebuilt_rows = fresh_db.list_all_rows_map().unwrap();
        eprintln!(
            "Hydrated empty DB from {} .md files in {:.2}s -> pages={}, dbs={}, rows={} (orig_rows={})",
            live_ids.len(),
            t1.elapsed().as_secs_f64(),
            rebuilt_pages.len(),
            rebuilt_dbs.len(),
            rebuilt_rows.len(),
            rows_map.len()
        );
        assert_eq!(fm_failures, 0, "frontmatter parse failures");
        assert!(db_mismatches.is_empty(), "db schema mismatches: {:?}", &db_mismatches[..db_mismatches.len().min(5)]);
        assert!(row_mismatches.is_empty(), "row mismatches: {:?}", &row_mismatches[..row_mismatches.len().min(5)]);
        assert!(structural_diffs.is_empty(), "structural diffs: {:?}", &structural_diffs[..structural_diffs.len().min(10)]);
        assert_eq!(rebuilt_pages.len(), live_ids.len(), "rebuilt page count");
        assert_eq!(rebuilt_dbs.len(), dbs_full.len(), "rebuilt db count");
        assert_eq!(rebuilt_rows.len(), rows_map.len(), "rebuilt row count");
    }
}
