use crate::db::{now, Db, Page, PagePatch};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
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
        if suffix.len() == 8 && suffix.chars().all(|c| c.is_ascii_hexdigit()) {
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
    let short_id: String = id.chars().take(8).collect();
    format!("{}__{}.md", slugify(title), short_id)
}

pub fn find_md_by_id(md_dir: &Path, id: &str) -> Option<PathBuf> {
    if let Some(p) = TREE_STATE.lock().unwrap().page_to_path.get(id).cloned() {
        if p.exists() {
            return Some(p);
        }
    }
    let suffix = format!("__{}.md", id.chars().take(8).collect::<String>());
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
            } else if name.ends_with(&suffix) || name == exact {
                return Some(p);
            } else if name.ends_with(".md") {
                if let Ok(raw) = fs::read_to_string(&p) {
                    if let Some((fm, _)) = split_frontmatter(&raw) {
                        if fm.get("id").map(|v| v == id).unwrap_or(false) {
                            return Some(p);
                        }
                    }
                }
            }
        }
    }
    None
}

pub fn split_frontmatter(raw: &str) -> Option<(HashMap<String, String>, &str)> {
    let trimmed = raw.strip_prefix("---\n").or_else(|| raw.strip_prefix("---\r\n"))?;
    let end = trimmed.find("\n---\n").or_else(|| trimmed.find("\r\n---\r\n"))?;
    let fm_block = &trimmed[..end];
    let rest_start = end + if trimmed[end..].starts_with("\r\n") { 7 } else { 5 };
    let body = &trimmed[rest_start..];
    let mut map = HashMap::new();
    let mut lines = fm_block.lines().peekable();
    while let Some(line) = lines.next() {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_string();
            let raw_v = v.trim();
            if raw_v.starts_with('"') && !(raw_v.len() >= 2 && raw_v.ends_with('"') && !raw_v.ends_with("\\\"")) {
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
                map.insert(key, buf.replace("\\\"", "\"").replace("\\\\", "\\"));
            } else {
                let val = raw_v.trim_matches('"').trim_matches('\'').to_string();
                map.insert(key, val);
            }
        }
    }
    Some((map, body))
}

fn escape_yaml_str(s: &str) -> String {
    if s.is_empty() || s.contains(':') || s.contains('#') || s.contains('"') || s.starts_with(' ') {
        format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        s.to_string()
    }
}

pub fn render_page_markdown(page: &Page, title_lookup: &HashMap<String, String>) -> String {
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
    out.push_str(&format!("updated_at: {}\n", page.meta.updated_at));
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

fn inline_to_md(nodes: &[Value], title_lookup: &HashMap<String, String>) -> String {
    let mut out = String::new();
    for n in nodes {
        let ntype = n.get("type").and_then(|t| t.as_str()).unwrap_or("");
        match ntype {
            "text" => {
                let mut text = n.get("text").and_then(|t| t.as_str()).unwrap_or("").to_string();
                if let Some(marks) = n.get("marks").and_then(|m| m.as_array()) {
                    let mut link_href: Option<String> = None;
                    for m in marks {
                        let mt = m.get("type").and_then(|t| t.as_str()).unwrap_or("");
                        match mt {
                            "code" => text = format!("`{}`", text),
                            "bold" => text = format!("**{}**", text),
                            "italic" => text = format!("_{}_", text),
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
                let id = n.get("attrs").and_then(|a| a.get("id")).and_then(|v| v.as_str()).unwrap_or("");
                let label = title_lookup.get(id).map(|s| s.as_str()).unwrap_or(id);
                out.push_str(&format!("[[{}]]", label));
            }
            "inlineMath" => {
                let latex = n.get("attrs").and_then(|a| a.get("latex")).and_then(|v| v.as_str()).unwrap_or("");
                if !latex.trim().is_empty() {
                    out.push_str(&format!("${}$", latex.trim()));
                }
            }
            "image" => {
                let src = n.get("attrs").and_then(|a| a.get("src")).and_then(|v| v.as_str()).unwrap_or("");
                let alt = n.get("attrs").and_then(|a| a.get("alt")).and_then(|v| v.as_str()).unwrap_or("");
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
        let children = n.get("content").and_then(|c| c.as_array()).map(|v| v.as_slice()).unwrap_or(&[]);
        match ntype {
            "paragraph" => parts.push(inline_to_md(children, title_lookup)),
            "heading" => {
                let level = n.get("attrs").and_then(|a| a.get("level")).and_then(|l| l.as_u64()).unwrap_or(1).clamp(1, 6) as usize;
                parts.push(format!("{} {}", "#".repeat(level), inline_to_md(children, title_lookup)));
            }
            "bulletList" => {
                let mut lines = Vec::new();
                for item in children {
                    let sub = item.get("content").and_then(|c| c.as_array()).map(|v| v.as_slice()).unwrap_or(&[]);
                    let inner = nodes_to_md(sub, title_lookup);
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
                parts.push(lines.join("\n"));
            }
            "orderedList" => {
                let mut lines = Vec::new();
                for (i, item) in children.iter().enumerate() {
                    let sub = item.get("content").and_then(|c| c.as_array()).map(|v| v.as_slice()).unwrap_or(&[]);
                    let inner = nodes_to_md(sub, title_lookup);
                    let mut first = true;
                    for l in inner.lines() {
                        if first {
                            lines.push(format!("{}. {}", i + 1, l));
                            first = false;
                        } else {
                            lines.push(format!("   {}", l));
                        }
                    }
                }
                parts.push(lines.join("\n"));
            }
            "taskList" => {
                let mut lines = Vec::new();
                for item in children {
                    let checked = item.get("attrs").and_then(|a| a.get("checked")).and_then(|b| b.as_bool()).unwrap_or(false);
                    let sub = item.get("content").and_then(|c| c.as_array()).map(|v| v.as_slice()).unwrap_or(&[]);
                    let inner = nodes_to_md(sub, title_lookup).replace('\n', " ");
                    lines.push(format!("- [{}] {}", if checked { "x" } else { " " }, inner.trim()));
                }
                parts.push(lines.join("\n"));
            }
            "blockquote" => {
                let inner = nodes_to_md(children, title_lookup);
                let quoted: Vec<String> = inner.lines().map(|l| format!("> {}", l)).collect();
                parts.push(quoted.join("\n"));
            }
            "codeBlock" => {
                let lang = n.get("attrs").and_then(|a| a.get("language")).and_then(|l| l.as_str()).unwrap_or("");
                let code = inline_to_md(children, title_lookup);
                parts.push(format!("```{}\n{}\n```", lang, code));
            }
            "horizontalRule" => parts.push("---".to_string()),
      "callout" => {
        let attrs = n.get("attrs");
        let icon = attrs.and_then(|a| a.get("icon")).and_then(|v| v.as_str()).unwrap_or("💡");
        let color = attrs.and_then(|a| a.get("color")).and_then(|v| v.as_str()).filter(|c| !c.is_empty() && *c != "default");
        let inner = nodes_to_md(children, title_lookup);
        if let Some(c) = color {
          parts.push(format!(":::callout{{icon=\"{}\" color=\"{}\"}}\n{}\n:::", icon, c, inner));
        } else {
          parts.push(format!(":::callout{{icon=\"{}\"}}\n{}\n:::", icon, inner));
        }
      }
            "details" => {
                let heading_level = n.get("attrs").and_then(|a| a.get("headingLevel")).and_then(|v| v.as_u64());
                let mut summary = String::from("Toggle");
                let mut body_nodes: Vec<Value> = Vec::new();
                for ch in children {
                    if ch.get("type").and_then(|t| t.as_str()) == Some("detailsSummary") {
                        let s_ch = ch.get("content").and_then(|c| c.as_array()).map(|v| v.as_slice()).unwrap_or(&[]);
                        summary = inline_to_md(s_ch, title_lookup);
                    } else {
                        body_nodes.push(ch.clone());
                    }
                }
                let inner = nodes_to_md(&body_nodes, title_lookup);
                let tag = match heading_level {
                    Some(h @ 1..=3) => format!("<details data-heading=\"{}\">", h),
                    _ => "<details>".to_string(),
                };
                parts.push(format!("{}\n<summary>{}</summary>\n\n{}\n</details>", tag, summary, inner));
            }
            "tableOfContents" => parts.push(":::toc".to_string()),
            "breadcrumb" => parts.push(":::breadcrumb".to_string()),
            "webBookmark" => {
                let url = n.get("attrs").and_then(|a| a.get("url")).and_then(|v| v.as_str()).unwrap_or("");
                let title = n.get("attrs").and_then(|a| a.get("title")).and_then(|v| v.as_str()).unwrap_or("");
                parts.push(format!(":::bookmark{{url=\"{}\" title=\"{}\"}}", url, title));
            }
            "embedBlock" => {
                let url = n.get("attrs").and_then(|a| a.get("url")).and_then(|v| v.as_str()).unwrap_or("");
                let kind = n.get("attrs").and_then(|a| a.get("kind")).and_then(|v| v.as_str()).unwrap_or("embed");
                parts.push(format!(":::embed{{kind=\"{}\" url=\"{}\"}}", kind, url));
            }
            "mathBlock" => {
                let latex = n.get("attrs").and_then(|a| a.get("latex")).and_then(|v| v.as_str()).unwrap_or("");
                parts.push(format!("$$\n{}\n$$", latex));
            }
            "databaseBlock" => {
                let db_id = n.get("attrs").and_then(|a| a.get("id")).and_then(|v| v.as_str()).unwrap_or("");
                let view = n.get("attrs").and_then(|a| a.get("view")).and_then(|v| v.as_str()).unwrap_or("");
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
                let pid = n.get("attrs").and_then(|a| a.get("id")).and_then(|v| v.as_str()).unwrap_or("");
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
                    let cells = row.get("content").and_then(|c| c.as_array()).map(|v| v.as_slice()).unwrap_or(&[]);
                    let mut cols = Vec::new();
                    for cell in cells {
                        let c_sub = cell.get("content").and_then(|c| c.as_array()).map(|v| v.as_slice()).unwrap_or(&[]);
                        cols.push(nodes_to_md(c_sub, title_lookup).replace('\n', " ").trim().to_string());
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

fn push_text_node(out: &mut Vec<Value>, text: &str, marks: &[&str], link_href: Option<&str>) {
    if text.is_empty() {
        return;
    }
    let mut node = serde_json::Map::new();
    node.insert("type".to_string(), json!("text"));
    node.insert("text".to_string(), json!(text));
    let mut m_arr: Vec<Value> = marks.iter().map(|m| json!({ "type": m })).collect();
    if let Some(href) = link_href {
        m_arr.push(json!({ "type": "link", "attrs": { "href": href } }));
    }
    if !m_arr.is_empty() {
        node.insert("marks".to_string(), Value::Array(m_arr));
    }
    out.push(Value::Object(node));
}

fn parse_inline_md(line: &str, title_to_id: Option<&HashMap<String, String>>) -> Vec<Value> {
    if line.is_empty() {
        return vec![];
    }
    let mut out: Vec<Value> = Vec::new();
    let mut rest = line;
    let mut plain = String::new();

    let flush_plain = |out: &mut Vec<Value>, plain: &mut String| {
        if !plain.is_empty() {
            push_text_node(out, plain, &[], None);
            plain.clear();
        }
    };

    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('`') {
            if let Some(end) = after.find('`') {
                flush_plain(&mut out, &mut plain);
                push_text_node(&mut out, &after[..end], &["code"], None);
                rest = &after[end + 1..];
                continue;
            }
        }
        if let Some(after) = rest.strip_prefix("[[") {
            if let Some(end) = after.find("]]") {
                let title = &after[..end];
                if !title.is_empty() && !title.contains('\n') {
                    if let Some(pid) = title_to_id.and_then(|m| m.get(title).or_else(|| m.get(&title.to_lowercase()))) {
                        flush_plain(&mut out, &mut plain);
                        out.push(json!({ "type": "mention", "attrs": { "id": pid } }));
                        rest = &after[end + 2..];
                        continue;
                    }
                }
            }
        }
        if let Some(after) = rest.strip_prefix("**") {
            if let Some(end) = after.find("**") {
                if end > 0 {
                    flush_plain(&mut out, &mut plain);
                    push_text_node(&mut out, &after[..end], &["bold"], None);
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
                        push_text_node(&mut out, &after[..end], &["italic"], None);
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
                    push_text_node(&mut out, &after[..end], &["strike"], None);
                    rest = &after[end + 2..];
                    continue;
                }
            }
        }
        if let Some(after) = rest.strip_prefix("==") {
            if let Some(end) = after.find("==") {
                if end > 0 {
                    flush_plain(&mut out, &mut plain);
                    push_text_node(&mut out, &after[..end], &["highlight"], None);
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
                            push_text_node(&mut out, label, &[], Some(href));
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
    t.split('|').map(|c| c.trim().to_string()).collect()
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

fn parse_ordered_item(line: &str) -> Option<&str> {
    let t = line.trim();
    let dot = t.find(". ")?;
    if dot == 0 || dot > 4 {
        return None;
    }
    if t[..dot].chars().all(|c| c.is_ascii_digit()) {
        Some(&t[dot + 2..])
    } else {
        None
    }
}

fn parse_sub_blocks(md: &str, plain_lines: &mut Vec<String>, title_to_id: Option<&HashMap<String, String>>) -> Vec<Value> {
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

pub fn markdown_to_tiptap_json_with_links(md_body: &str, title_to_id: Option<&HashMap<String, String>>) -> (String, String) {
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
                let mut obj = serde_json::Map::new();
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
            let url = trimmed.split("url=\"").nth(1).and_then(|s| s.split('"').next()).unwrap_or("");
            let title = trimmed.split("title=\"").nth(1).and_then(|s| s.split('"').next()).unwrap_or("");
            nodes.push(json!({ "type": "webBookmark", "attrs": { "url": url, "title": title } }));
            i += 1;
            continue;
        }
        if trimmed.starts_with(":::embed") {
            let url = trimmed.split("url=\"").nth(1).and_then(|s| s.split('"').next()).unwrap_or("");
            let kind = trimmed.split("kind=\"").nth(1).and_then(|s| s.split('"').next()).unwrap_or("embed");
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

            while i < lines.len() {
                let l = lines[i];
                let t = l.trim();
                if t.starts_with(":::callout") {
                    nested_fence += 1;
                    cur_lines.push(l);
                    i += 1;
                    continue;
                }
                if t == ":::" {
                    if nested_fence > 0 {
                        nested_fence -= 1;
                        cur_lines.push(l);
                        i += 1;
                        continue;
                    }
                    i += 1;
                    break;
                }
                if nested_fence == 0 && t.starts_with(":::column") {
                    if in_col {
                        let col_md = cur_lines.join("\n");
                        let (col_doc_str, col_plain) = markdown_to_tiptap_json_with_links(&col_md, title_to_id);
                        if !col_plain.is_empty() {
                            plain_lines.push(col_plain);
                        }
                        let col_content = serde_json::from_str::<Value>(&col_doc_str)
                            .ok()
                            .and_then(|v| v.get("content").cloned())
                            .and_then(|c| c.as_array().cloned())
                            .filter(|a| !a.is_empty())
                            .unwrap_or_else(|| vec![json!({ "type": "paragraph" })]);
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
                let (col_doc_str, col_plain) = markdown_to_tiptap_json_with_links(&col_md, title_to_id);
                if !col_plain.is_empty() {
                    plain_lines.push(col_plain);
                }
                let col_content = serde_json::from_str::<Value>(&col_doc_str)
                    .ok()
                    .and_then(|v| v.get("content").cloned())
                    .and_then(|c| c.as_array().cloned())
                    .filter(|a| !a.is_empty())
                    .unwrap_or_else(|| vec![json!({ "type": "paragraph" })]);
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
            while i < lines.len() && lines[i].trim() != ":::" {
                inner_lines.push(lines[i]);
                i += 1;
            }
            if i < lines.len() {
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
            let heading_level: Option<u64> = trimmed
                .split("data-heading=\"")
                .nth(1)
                .and_then(|s| s.split('"').next())
                .and_then(|s| s.parse::<u64>().ok())
                .filter(|h| (1..=3).contains(h));
            let is_open = trimmed.contains(" open");
            let mut inner_buf = Vec::new();
            let mut depth = 0usize;
            while i < lines.len() {
                let l = lines[i];
                let low = l.to_lowercase();
                depth += low.matches("<details").count();
                let closes = low.matches("</details").count();
                inner_buf.push(l);
                i += 1;
                if closes >= depth {
                    break;
                }
                depth -= closes;
            }
            let joined = inner_buf.join("\n");
            let after_open = joined
                .find('>')
                .map(|p| &joined[p + 1..])
                .unwrap_or(&joined);
            let inner_body = if let Some(cpos) = after_open.to_lowercase().rfind("</details>") {
                &after_open[..cpos]
            } else {
                after_open
            };
            let mut summary_txt = String::from("Toggle");
            let rest_after_sum = if let (Some(sa), Some(sb)) = (
                inner_body.to_lowercase().find("<summary>"),
                inner_body.to_lowercase().find("</summary>"),
            ) {
                if sb > sa + 9 {
                    summary_txt = inner_body[sa + 9..sb].trim().to_string();
                }
                plain_lines.push(summary_txt.clone());
                let tail_start = sb + 10;
                let mut combined = inner_body[..sa].to_string();
                combined.push('\n');
                combined.push_str(inner_body.get(tail_start..).unwrap_or(""));
                combined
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
        if hashes >= 1 && hashes <= 6 && trimmed.chars().nth(hashes) == Some(' ') {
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
        if trimmed.starts_with("- [ ] ") || trimmed.starts_with("- [x] ") || trimmed.starts_with("- [X] ") {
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
                let is_task = t.starts_with("- [ ] ") || t.starts_with("- [x] ") || t.starts_with("- [X] ");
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
        if trimmed.starts_with("> ") {
            let mut q_lines = Vec::new();
            while i < lines.len() && lines[i].trim().starts_with("> ") {
                let txt = lines[i].trim().trim_start_matches("> ");
                plain_lines.push(txt.to_string());
                q_lines.push(json!({ "type": "paragraph", "content": parse_inline_md(txt, title_to_id) }));
                i += 1;
            }
            nodes.push(json!({ "type": "blockquote", "content": q_lines }));
            continue;
        }

        // Ordered list
        if parse_ordered_item(trimmed).is_some() {
            let mut items = Vec::new();
            while i < lines.len() {
                if let Some(txt) = parse_ordered_item(lines[i].trim()) {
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
            nodes.push(json!({ "type": "orderedList", "content": items }));
            continue;
        }

        // Paragraph
        plain_lines.push(trimmed.to_string());
        nodes.push(json!({
            "type": "paragraph",
            "content": parse_inline_md(trimmed, title_to_id)
        }));
        i += 1;
    }

    if nodes.is_empty() {
        nodes.push(json!({ "type": "paragraph", "content": [] }));
    }

    let doc = json!({ "type": "doc", "content": nodes });
    (doc.to_string(), plain_lines.join("\n"))
}

pub fn atomic_write_md(path: &Path, content: &str, recent: &RecentWrites) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let hash = sha256_hex(content.as_bytes());
    {
        let mut map = recent.lock().unwrap();
        map.insert(path.to_path_buf(), hash);
    }
    let tmp = path.with_extension("md.tmp");
    fs::write(&tmp, content.as_bytes())?;
    fs::rename(&tmp, path)?;
    Ok(())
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

fn desired_dir_for_page(db: &Db, md_dir: &Path, page: &Page) -> PathBuf {
    let pages = db.list_pages().unwrap_or_default();
    let by_id: HashMap<String, crate::db::PageMeta> =
        pages.into_iter().map(|p| (p.id.clone(), p)).collect();
    let mut ancestors = Vec::new();
    let mut cur_parent = page.meta.parent_id.clone();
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
        let next = find_matching_subdir(&dir, &anc.title)
            .unwrap_or_else(|| dir.join(folder_name_for_title(&anc.title)));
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
        remove_page_md(md_dir, page_id);
        return;
    }
    let pages = db.list_pages().unwrap_or_default();
    let title_lookup: HashMap<String, String> = pages.into_iter().map(|p| (p.id, p.title)).collect();
    let md_text = render_page_markdown(&page, &title_lookup);

    let target_dir = desired_dir_for_page(db, md_dir, &page);
    let desired = target_dir.join(page_filename(&page.meta.title, &page.meta.id));

    if let Some(existing) = find_md_by_id(md_dir, page_id) {
        if existing != desired {
            // If title changed in same directory, rename sibling folder too (Option A)
            if existing.parent() == Some(target_dir.as_path()) {
                if let Some(old_stem) = existing.file_stem().and_then(|s| s.to_str()) {
                    let old_clean = clean_stem(old_stem).to_string();
                    let new_folder = target_dir.join(folder_name_for_title(&page.meta.title));
                    if !new_folder.exists() {
                        if let Some(old_sub) = find_matching_subdir(&target_dir, &old_clean) {
                            if old_sub != new_folder && fs::rename(&old_sub, &new_folder).is_ok() {
                                update_tree_paths_after_dir_rename(&old_sub, &new_folder, page_id);
                            }
                        }
                    }
                }
            }
            let _ = fs::remove_file(&existing);
        }
    }
    let _ = atomic_write_md(&desired, &md_text, recent);
    TREE_STATE
        .lock()
        .unwrap()
        .page_to_path
        .insert(page_id.to_string(), desired);
}

pub fn remove_page_md(md_dir: &Path, page_id: &str) {
    if let Some(existing) = find_md_by_id(md_dir, page_id) {
        let _ = fs::remove_file(existing);
    }
    TREE_STATE.lock().unwrap().page_to_path.remove(page_id);
}

fn sync_md_file_inner(
    db: &Db,
    path: &Path,
    recent: &RecentWrites,
    override_parent: Option<Option<String>>,
) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    let hash = sha256_hex(raw.as_bytes());
    {
        let map = recent.lock().unwrap();
        if map.get(path).map(|h| h == &hash).unwrap_or(false) {
            return None;
        }
    }

    let (fm, body) = match split_frontmatter(&raw) {
        Some((m, b)) => (m, b),
        None => (HashMap::new(), raw.as_str()),
    };

    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Untitled");
    let id = fm
        .get("id")
        .cloned()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if let Some((_, suffix)) = stem.rsplit_once("__") {
                if !suffix.is_empty() {
                    return suffix.to_string();
                }
            }
            uuid::Uuid::new_v4().to_string()
        });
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
    let position = fm.get("position").and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
    let favorite = fm.get("favorite").and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
    let full_width = fm.get("full_width").map(|s| s == "true").unwrap_or(false);
    let tags_json = fm.get("tags").cloned().unwrap_or_else(|| "[]".to_string());
    let updated_at = fm.get("updated_at").and_then(|s| s.parse::<i64>().ok()).unwrap_or_else(now);

    if let Ok(existing) = db.get_page(&id) {
        if fm.contains_key("updated_at") && existing.meta.updated_at >= updated_at && existing.meta.deleted_at.is_none() {
            TREE_STATE.lock().unwrap().page_to_path.insert(id.clone(), path.to_path_buf());
            return Some(id);
        }
    }

    let (tiptap_json, plain_text) = if body.contains("[[") {
        let mut title_map: HashMap<String, String> = HashMap::new();
        if let Ok(pages) = db.list_pages() {
            for p in pages {
                if p.deleted_at.is_none() && !p.title.is_empty() {
                    title_map.entry(p.title.clone()).or_insert_with(|| p.id.clone());
                    title_map.entry(p.title.to_lowercase()).or_insert(p.id);
                }
            }
        }
        markdown_to_tiptap_json_with_links(body, Some(&title_map))
    } else {
        markdown_to_tiptap_json(body)
    };

    if let Err(e) = db.upsert_md_page(
        &id,
        parent_id.as_deref(),
        &title,
        &icon,
        &tiptap_json,
        &plain_text,
        position,
        favorite,
        full_width,
        &tags_json,
        updated_at,
    ) {
        eprintln!("[md_store] upsert_md_page error for {}: {}", path.display(), e.0);
        return None;
    }

    // Check if this .md file was renamed in Finder -> rename matching sibling folder (Option A)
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

    if !fm.contains_key("id") {
        if let Ok(page) = db.get_page(&id) {
            let pages = db.list_pages().unwrap_or_default();
            let lookup: HashMap<String, String> = pages.into_iter().map(|p| (p.id, p.title)).collect();
            let canonical = render_page_markdown(&page, &lookup);
            let _ = atomic_write_md(path, &canonical, recent);
        }
    }

    Some(id)
}

pub fn sync_md_file_to_db(db: &Db, path: &Path, recent: &RecentWrites) -> Option<String> {
    sync_md_file_inner(db, path, recent, None)
}

fn ensure_dir_parent_id(
    db: &Db,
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
            sync_md_file_inner(db, &sib_md, recent, Some(outer_parent_id.map(str::to_string)))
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
    // Check if an existing live sibling page/database matches this folder's normalized title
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
    // Plain folder without sibling .md or existing DB/page: create a lightweight container page
    let meta = db.create_page(outer_parent_id, None, &dir_title, "").ok()?;
    TREE_STATE
        .lock()
        .unwrap()
        .folder_to_page
        .insert(dir.to_path_buf(), meta.id.clone());
    if let Some(parent_dir) = dir.parent() {
        let target = parent_dir.join(page_filename(&meta.title, &meta.id));
        if let Ok(page) = db.get_page(&meta.id) {
            let pages = db.list_pages().unwrap_or_default();
            let lookup: HashMap<String, String> = pages.into_iter().map(|p| (p.id, p.title)).collect();
            let _ = atomic_write_md(&target, &render_page_markdown(&page, &lookup), recent);
            TREE_STATE
                .lock()
                .unwrap()
                .page_to_path
                .insert(meta.id.clone(), target);
        }
    }
    Some(meta.id)
}

pub fn hydrate_workspace_from_md(db: &Db, md_dir: &Path, recent: &RecentWrites) {
    let _ = fs::create_dir_all(md_dir);
    let mut has_any_md = false;
    let mut queue: VecDeque<(PathBuf, Option<String>)> = VecDeque::new();
    queue.push_back((md_dir.to_path_buf(), None));

    // Level-order BFS so parent .md files are synced before their child folders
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
            let _ = sync_md_file_inner(db, &f, recent, Some(dir_parent_id.clone()));
        }
        for sub in subdirs {
            let sub_pid = ensure_dir_parent_id(db, &sub, dir_parent_id.as_deref(), recent);
            queue.push_back((sub, sub_pid));
        }
    }

    if !has_any_md {
        if let Ok(pages) = db.list_pages() {
            for p in pages {
                if p.deleted_at.is_none() {
                    write_page_to_md(db, md_dir, recent, &p.id);
                }
            }
        }
    }
}

fn try_handle_folder_rename(
    db: &Db,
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
    // Look for a previously tracked folder in the same parent that no longer exists on disk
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

    // Rename the sibling .md file for parent_page_id if it still has the old name
    let old_md = TREE_STATE.lock().unwrap().page_to_path.get(&parent_page_id).cloned();
    if let Some(old_md_path) = old_md {
        if old_md_path.exists() && old_md_path.parent() == Some(parent_dir) {
            let old_stem = old_md_path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            let new_md_name = if let Some((_, suffix)) = old_stem.rsplit_once("__") {
                if suffix.len() == 8 && suffix.chars().all(|c| c.is_ascii_hexdigit()) {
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
                    PagePatch {
                        title: Some(new_dir_name.clone()),
                        ..Default::default()
                    },
                );
                if let Ok(page) = db.get_page(&parent_page_id) {
                    let pages = db.list_pages().unwrap_or_default();
                    let lookup: HashMap<String, String> =
                        pages.into_iter().map(|p| (p.id, p.title)).collect();
                    let _ = atomic_write_md(&new_md_path, &render_page_markdown(&page, &lookup), recent);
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
                            rel.components().any(|c| {
                                is_ignored_dir(&c.as_os_str().to_string_lossy())
                            })
                        })
                        .unwrap_or(false);
                    if is_ignored {
                        continue;
                    }
                    if path.is_dir() {
                        if try_handle_folder_rename(&db, &path, &recent, &tx).is_none() {
                            let outer = path.parent().and_then(|op| {
                                if op == md_dir {
                                    None
                                } else {
                                    TREE_STATE.lock().unwrap().folder_to_page.get(op).cloned()
                                }
                            });
                            let _ = ensure_dir_parent_id(&db, &path, outer.as_deref(), &recent);
                        }
                        continue;
                    }
                    if path.extension().and_then(|e| e.to_str()) == Some("md") && path.exists() {
                        let parent_override = if let Some(pdir) = path.parent() {
                            if pdir == md_dir {
                                Some(None)
                            } else {
                                let pid = try_handle_folder_rename(&db, pdir, &recent, &tx)
                                    .or_else(|| {
                                        let outer = pdir
                                            .parent()
                                            .and_then(|op| TREE_STATE.lock().unwrap().folder_to_page.get(op).cloned());
                                        ensure_dir_parent_id(&db, pdir, outer.as_deref(), &recent)
                                    });
                                Some(pid)
                            }
                        } else {
                            None
                        };
                        if let Some(page_id) = sync_md_file_inner(&db, &path, &recent, parent_override) {
                            let _ = tx.send(MdChangeEvent {
                                kind: "md-changed".to_string(),
                                page_id,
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

    #[test]
    fn roundtrip_details_aside_table_image_and_frontmatter() {
        let raw = "---\nid: abc-123\ntitle: \"Line one\nLine two: subtitle\"\nupdated_at: 123456\n---\n\n<details data-heading=\"2\">\n<summary>Quick Access</summary>\n\n<aside>\n💡\nInner note\n</aside>\n\n</details>\n\n| Name | Value |\n| --- | --- |\n| **Alpha** | `42` |\n\n![pic](/api/files/a.png)\n\n1. First item\n2. Second item\n";
        let (fm, body) = split_frontmatter(raw).expect("frontmatter");
        assert_eq!(fm.get("title").map(|s| s.as_str()), Some("Line one\nLine two: subtitle"));
        assert_eq!(fm.get("updated_at").map(|s| s.as_str()), Some("123456"));

        let (doc_str, _) = markdown_to_tiptap_json(body);
        let doc: Value = serde_json::from_str(&doc_str).unwrap();
        let top = doc["content"].as_array().unwrap();
        assert_eq!(top[0]["type"], "details");
        assert_eq!(top[0]["attrs"]["headingLevel"], 2);
        assert_eq!(top[0]["content"][1]["content"][0]["type"], "callout");
        assert_eq!(top[1]["type"], "table");
        assert_eq!(top[1]["content"][0]["content"][0]["type"], "tableHeader");
        assert_eq!(top[1]["content"][1]["content"][0]["content"][0]["content"][0]["marks"][0]["type"], "bold");
        assert_eq!(top[2]["type"], "image");
        assert_eq!(top[2]["attrs"]["src"], "/api/files/a.png");
        assert_eq!(top[3]["type"], "orderedList");
    }
}
