// ============================================================
// freenotes — 本地服务版: exe 起本地 HTTP 服务(仅 127.0.0.1)+自动打开浏览器
// 浏览器渲染不依赖 GPU/OpenGL — RDP/服务器/裸机全可用
// API: /api/notes /api/note /api/save /api/delete /api/sync /api/kb /api/kbfile /api/status
// ============================================================
mod gitee;
mod sync;

use gitee::Gitee;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use sync::{kb_local_dir, load_state, notes_local_dir, save_state, set_state, state_path, Entry, KB_DIR, NOTES_DIR, StateMap};

static SYNCING: AtomicBool = AtomicBool::new(false);
static LAST_REPORT: Mutex<String> = Mutex::new(String::new());

fn config_path() -> PathBuf {
    sync::home().join(".freenotes/config.json")
}

fn load_token() -> String {
    std::fs::read_to_string(config_path())
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v["token"].as_str().map(|s| s.to_string()))
        .unwrap_or_default()
}

fn save_token(token: &str) {
    let p = config_path();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(p, json!({"token": token}).to_string());
}

fn scan_notes() -> Vec<(String, std::time::SystemTime)> {
    let dir = notes_local_dir();
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().map(|x| x == "md").unwrap_or(false) {
                let mtime = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                out.push((e.file_name().to_string_lossy().into_owned(), mtime));
            }
        }
    }
    out.sort_by(|a, b| b.1.cmp(&a.1));
    out
}

/// Unix 秒(+8h 由调用方先加)→ (年, 月, 日)
fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let z = days + 719468;
    let era = z / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

fn fmt_time(t: &std::time::SystemTime) -> String {
    let secs = t.duration_since(std::time::SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let local = secs + 8 * 3600;
    let days = local / 86400;
    let rem = local % 86400;
    let (h, mi, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let (y, m, d) = civil_from_days(days);
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", y, m, d, h, mi, s)
}

fn stamp_now() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) + 8 * 3600;
    let days = secs / 86400;
    let rem = secs % 86400;
    let (y, m, d) = civil_from_days(days);
    format!("{:04}-{:02}-{:02}_{:02}{:02}", y, m, d, rem / 3600, (rem % 3600) / 60)
}

// ---------------- 同步全链(kb 镜像 + notes 双向 + 删除同步) ----------------

fn sync_all(g: &Gitee, report: &mut Vec<String>) -> Result<(), String> {
    let mut state = load_state();
    std::fs::create_dir_all(notes_local_dir()).ok();

    mirror_kb(g)?;

    let remote = g.list_dir(NOTES_DIR)?;
    let mut remote_map: BTreeMap<String, (String, u64)> = BTreeMap::new();
    for f in &remote {
        if f["type"].as_str() == Some("file") {
            if let (Some(name), Some(sha)) = (f["name"].as_str(), f["sha"].as_str()) {
                remote_map.insert(name.to_string(), (sha.to_string(), f["size"].as_u64().unwrap_or(0)));
            }
        }
    }

    let mut pulled = 0usize;
    let mut pushed = 0usize;
    let mut deleted = 0usize;

    for (server_name, (sha, _size)) in &remote_map {
        let local_path = notes_local_dir().join(server_name);
        // 盘上无 = 删除意图 → 删云端(绝不推空内容)
        if !local_path.exists() {
            let esha = e_sha(&state, server_name, sha);
            if let Some(es) = esha {
                if g.delete_file(NOTES_DIR, server_name, &es).is_ok() {
                    deleted += 1;
                    state.remove(server_name);
                } else {
                    report.push(format!("删除失败: {}", server_name));
                }
            }
            continue;
        }
        let st = state.get(server_name).cloned();
        match st {
            None => {
                let content = g.get_file(NOTES_DIR, server_name)?;
                std::fs::write(&local_path, &content).map_err(|e| format!("写 {} 失败: {}", server_name, e))?;
                set_state(&mut state, server_name, sha, &content);
                pulled += 1;
            }
            Some(e) => {
                let local_content = std::fs::read_to_string(&local_path).unwrap_or_default();
                let local_fnv = sync::fnv1a(&local_content);
                if local_fnv != e.local_fnv {
                    let (sname, nsha) = g.put_file(NOTES_DIR, server_name, &local_content, Some(sha))
                        .map_err(|e| format!("[推 {}] {}", server_name, e))?;
                    if sname != *server_name {
                        let np = notes_local_dir().join(&sname);
                        std::fs::rename(&local_path, np).ok();
                    }
                    set_state(&mut state, &sname, &nsha, &local_content);
                    pushed += 1;
                } else if *sha != e.remote_sha {
                    let content = g.get_file(NOTES_DIR, server_name)?;
                    std::fs::write(&local_path, &content).ok();
                    set_state(&mut state, server_name, sha, &content);
                    pulled += 1;
                }
            }
        }
    }

    if let Ok(rd) = std::fs::read_dir(notes_local_dir()) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().map(|x| x == "md").unwrap_or(false) {
                let name = e.file_name().to_string_lossy().into_owned();
                if !remote_map.contains_key(&name) && !state.contains_key(&name) {
                    let content = std::fs::read_to_string(&p)
                        .map_err(|e| format!("[读 {}] {}", name, e))?;
                    let (sname, nsha) = g.put_file(NOTES_DIR, &name, &content, None)
                        .map_err(|e| format!("[推 {}] {}", name, e))?;
                    if sname != name {
                        std::fs::rename(&p, notes_local_dir().join(&sname)).ok();
                    }
                    set_state(&mut state, &sname, &nsha, &content);
                    pushed += 1;
                }
            }
        }
    }

    let stale: Vec<String> = state
        .keys()
        .filter(|name| !notes_local_dir().join(name).exists())
        .cloned()
        .collect();
    for name in stale {
        if let Some((sha, _)) = remote_map.get(&name) {
            let sha = sha.clone();
            if g.delete_file(NOTES_DIR, &name, &sha).is_ok() {
                deleted += 1;
            } else {
                report.push(format!("删除失败: {}", name));
            }
        }
        state.remove(&name);
    }

    save_state(&state);
    if pulled + pushed + deleted == 0 {
        report.push("无变更".into());
    } else {
        report.push(format!("拉 {} 推 {} 删 {}", pulled, pushed, deleted));
    }
    Ok(())
}

/// 状态里记录的 sha 优先(删除用), 否则用远端列表的
fn e_sha(state: &StateMap, name: &str, remote_sha: &str) -> Option<String> {
    state
        .get(name)
        .map(|e| e.remote_sha.clone())
        .filter(|s| !s.is_empty())
        .or_else(|| Some(remote_sha.to_string()))
}

/// kb/ 递归镜像(sha 缓存增量, 本地清理远端已删项)
fn mirror_kb(g: &Gitee) -> Result<(), String> {
    fn walk(g: &Gitee, rel: &str, out: &mut Vec<(String, String, u64)>) -> Result<(), String> {
        for f in g.list_dir(&format!("{}/{}", sync::KB_DIR, rel))? {
            let name = f["name"].as_str().unwrap_or("").to_string();
            let ftype = f["type"].as_str().unwrap_or("file").to_string();
            let child = if rel.is_empty() { name.clone() } else { format!("{}/{}", rel, name) };
            if ftype == "dir" {
                walk(g, &child, out)?;
            } else {
                out.push((child, f["sha"].as_str().unwrap_or("").to_string(), f["size"].as_u64().unwrap_or(0)));
            }
        }
        Ok(())
    }
    let mut all = Vec::new();
    walk(g, "", &mut all)?;
    let cache_path = sync::home().join(".freenotes/kb_sha.json");
    let mut cache: BTreeMap<String, String> = BTreeMap::new();
    if let Ok(t) = std::fs::read_to_string(&cache_path) {
        if let Ok(v) = serde_json::from_str::<Value>(&t) {
            if let Some(o) = v.as_object() {
                for (k, x) in o {
                    cache.insert(k.clone(), x.as_str().unwrap_or("").to_string());
                }
            }
        }
    }
    std::fs::create_dir_all(kb_local_dir()).ok();
    for (rel, sha, _size) in &all {
        if cache.get(rel).map(|s| s == sha).unwrap_or(false) {
            continue;
        }
        let content = g.get_file(sync::KB_DIR, rel)?;
        let lp = kb_local_dir().join(rel);
        if let Some(dir) = lp.parent() {
            std::fs::create_dir_all(dir).ok();
        }
        std::fs::write(&lp, &content).ok();
        cache.insert(rel.clone(), sha.clone());
    }
    let live: std::collections::HashSet<String> = all.iter().map(|(r, _, _)| r.clone()).collect();
    let dead: Vec<String> = cache.keys().filter(|k| !live.contains(*k)).cloned().collect();
    for k in &dead {
        let lp = kb_local_dir().join(k);
        if lp.exists() {
            std::fs::remove_file(&lp).ok();
        }
        cache.remove(k);
    }
    let mut root = serde_json::Map::new();
    for (k, v) in &cache {
        root.insert(k.clone(), json!(v));
    }
    let _ = std::fs::write(&cache_path, serde_json::to_string_pretty(&json!(root)).unwrap_or_default());
    Ok(())
}

// ---------------- HTTP 服务 ----------------

fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        if b[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(b[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn do_sync_blocking() -> Value {
    if SYNCING.load(Ordering::SeqCst) {
        return json!({"ok": false, "error": "同步进行中"});
    }
    SYNCING.store(true, Ordering::SeqCst);
    let token = load_token();
    if token.is_empty() {
        SYNCING.store(false, Ordering::SeqCst);
        return json!({"ok": false, "error": "未配置令牌"});
    }
    let g = Gitee::new(token);
    let mut report = Vec::new();
    let r = sync_all(&g, &mut report);
    SYNCING.store(false, Ordering::SeqCst);
    match r {
        Ok(_) => {
            let rep = report.join("; ");
            *LAST_REPORT.lock().unwrap() = rep.clone();
            json!({"ok": true, "report": rep})
        }
        Err(e) => json!({"ok": false, "error": e}),
    }
}

fn handle_api(path: &str, query: &str, body: &str) -> Value {
    let qp: BTreeMap<String, String> = query
        .split('&')
        .filter(|x| !x.is_empty())
        .map(|kv| {
            let mut it = kv.splitn(2, '=');
            (url_decode(it.next().unwrap_or("")), url_decode(it.next().unwrap_or("")))
        })
        .collect();
    match path {
        "/api/notes" => {
            let notes = scan_notes();
            let arr: Vec<Value> = notes
                .into_iter()
                .map(|(name, mt)| json!({"name": name, "time": fmt_time(&mt)}))
                .collect();
            json!({"ok": true, "notes": arr})
        }
        "/api/note" => {
            let name = qp.get("name").cloned().unwrap_or_default();
            let content = std::fs::read_to_string(notes_local_dir().join(&name)).unwrap_or_default();
            json!({"ok": true, "name": name, "content": content})
        }
        "/api/save" => {
            let q: Value = serde_json::from_str(body).unwrap_or(json!({}));
            let name = q["name"].as_str().unwrap_or("");
            let title = crate::gitee::clean_title(q["title"].as_str().unwrap_or(""));
            let content = q["content"].as_str().unwrap_or("");
            let final_name = if name.is_empty() && !title.is_empty() {
                format!("{}_{}.md", stamp_now(), title)
            } else {
                name.to_string()
            };
            std::fs::write(notes_local_dir().join(&final_name), content).ok();
            json!({"ok": true, "name": final_name})
        }
        "/api/delete" => {
            let q: Value = serde_json::from_str(body).unwrap_or(json!({}));
            let name = q["name"].as_str().unwrap_or("");
            std::fs::remove_file(notes_local_dir().join(name)).ok();
            json!({"ok": true})
        }
        "/api/settoken" => {
            let q: Value = serde_json::from_str(body).unwrap_or(json!({}));
            let t = q["token"].as_str().unwrap_or("").trim().to_string();
            save_token(&t);
            json!({"ok": true})
        }
        "/api/sync" => do_sync_blocking(),
        "/api/status" => json!({"ok": true, "token_set": !load_token().is_empty(), "last": LAST_REPORT.lock().unwrap().clone()}),
        "/api/kb" => {
            let rel = qp.get("path").cloned().unwrap_or_default();
            let dir = if rel.is_empty() { kb_local_dir() } else { kb_local_dir().join(&rel) };
            let mut items = Vec::new();
            if let Ok(rd) = std::fs::read_dir(&dir) {
                for e in rd.flatten() {
                    let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
                    let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                    items.push(json!({"name": e.file_name().to_string_lossy(), "dir": is_dir, "size": size}));
                }
            }
            items.sort_by(|a, b| {
                b["dir"].as_bool().cmp(&a["dir"].as_bool()).then(a["name"].as_str().cmp(&b["name"].as_str()))
            });
            json!({"ok": true, "path": rel, "items": items})
        }
        "/api/kbfile" => {
            let rel = qp.get("path").cloned().unwrap_or_default();
            let content = std::fs::read_to_string(kb_local_dir().join(&rel)).unwrap_or_default();
            json!({"ok": true, "path": rel, "content": content})
        }
        _ => json!({"ok": false, "error": "unknown api"}),
    }
}

const UI_HTML: &str = include_str!("ui.html");

fn handle_client(mut stream: std::net::TcpStream) {
    let mut req = Vec::new();
    let mut buf = [0u8; 8192];
    let mut total = 0usize;
    let mut header_end = None;
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                req.extend_from_slice(&buf[..n]);
                total += n;
                if header_end.is_none() {
                    if let Some(pos) = req.windows(4).position(|w| w == b"\r\n\r\n") {
                        header_end = Some(pos + 4);
                    }
                }
                if let Some(he) = header_end {
                    // body 已读够(按 content-length)或无 body
                    let head = String::from_utf8_lossy(&req[..he]).to_lowercase();
                    let cl: usize = head.lines().find(|l| l.starts_with("content-length:")).and_then(|l| l.split(':').nth(1)).and_then(|v| v.trim().parse().ok()).unwrap_or(0);
                    if total >= he + cl {
                        break;
                    }
                }
                if total > 1_000_000 { break; }
            }
            Err(_) => break,
        }
    }
    let req_str = String::from_utf8_lossy(&req).into_owned();
    let first_line = req_str.lines().next().unwrap_or("GET / HTTP/1.1");
    let mut parts = first_line.split_whitespace();
    let _method = parts.next().unwrap_or("GET");
    let target = parts.next().unwrap_or("/");
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (target.to_string(), String::new()),
    };
    let body = header_end
        .map(|he| String::from_utf8_lossy(&req[he..]).into_owned())
        .unwrap_or_default();

    let (ctype, payload): (&str, Vec<u8>) = if path == "/" || path == "/index.html" {
        ("text/html; charset=utf-8", UI_HTML.as_bytes().to_vec())
    } else if let Some(api) = path.strip_prefix("/api/") {
        let v = handle_api(&format!("/api/{}", api), &query, body.trim());
        ("application/json; charset=utf-8", v.to_string().into_bytes())
    } else {
        ("text/plain; charset=utf-8", b"not found".to_vec())
    };

    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        ctype,
        payload.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&payload);
    let _ = stream.flush();
}

fn main() {
    let argv: Vec<String> = std::env::args().collect();
    // --sync 模式: 无浏览器直跑同步(自动化/服务器)
    if argv.iter().any(|a| a == "--sync") {
        let token = load_token();
        if token.is_empty() {
            eprintln!("错误: 未配置令牌(先启动一次, 在设置页保存令牌)");
            std::process::exit(2);
        }
        let g = Gitee::new(token);
        let mut report = Vec::new();
        std::fs::create_dir_all(notes_local_dir()).ok();
        match sync_all(&g, &mut report) {
            Ok(_) => println!("同步完成: {}", report.join("; ")),
            Err(e) => {
                eprintln!("同步失败: {}", e);
                std::process::exit(1);
            }
        }
        std::process::exit(0);
    }

    std::fs::create_dir_all(notes_local_dir()).ok();
    std::fs::create_dir_all(kb_local_dir()).ok();

    let port = 8620u16;
    let listener = match std::net::TcpListener::bind(("127.0.0.1", port)) {
        Ok(l) => l,
        Err(_) => {
            // 端口占用 = 已有实例在跑 → 直接打开浏览器指向它
            let _ = std::process::Command::new("cmd").args(["/c", "start", "", &format!("http://127.0.0.1:{}", port)]).spawn();
            eprintln!("[freenotes] 已有实例在运行, 已打开浏览器");
            std::process::exit(0);
        }
    };
    let url = format!("http://127.0.0.1:{}", port);
    let _ = std::process::Command::new("cmd").args(["/c", "start", "", &url]).spawn();

    eprintln!("[freenotes] 服务已启动: {} (关闭此窗口或 Ctrl+C 即退出)", url);
    for stream in listener.incoming() {
        if let Ok(s) = stream {
            std::thread::spawn(move || handle_client(s));
        }
    }
}
