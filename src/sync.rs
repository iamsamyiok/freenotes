// ============================================================
// freenotes sync.rs — 同步引擎 v3(APK 同款语义)
// 状态: name → {remoteSha, localFnv}
//   指纹变 → 推; sha 变且指纹没变 → 拉; 双没变 → 跳过
//   本地有远端无 → 推(POST); 远端有本地无 → 拉
//   删除: 状态有而盘上无 → 云端同删 + 清状态
//   推/拉后立即用服务端新 sha 回写状态(防 churn 死循环)
// ============================================================
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const NOTES_DIR: &str = "notes";
pub const KB_DIR: &str = "kb";

#[derive(Default, Clone)]
pub struct Entry {
    pub remote_sha: String,
    pub local_fnv: String,
}

pub type StateMap = BTreeMap<String, Entry>;

pub fn fnv1a(data: &str) -> String {
    let mut hash: u32 = 0x811c9dc5;
    for b in data.as_bytes() {
        hash ^= *b as u32;
        hash = hash.wrapping_mul(16777619);
    }
    format!("{:08x}", hash)
}

pub fn state_path() -> PathBuf {
    home().join(".freenotes/sync_state.json")
}

pub fn home() -> PathBuf {
    // Windows: USERPROFILE; 兜底 exe 目录
    std::env::var("USERPROFILE").map(PathBuf::from).unwrap_or_else(|_| {
        std::env::current_exe().unwrap_or_else(|_| PathBuf::from(".")).parent().map(|p| p.to_path_buf()).unwrap_or_default()
    })
}

pub fn notes_local_dir() -> PathBuf {
    home().join("FreeNotes/notes")
}

pub fn kb_local_dir() -> PathBuf {
    home().join("FreeNotes/kb")
}

pub fn load_state() -> StateMap {
    let mut m = StateMap::new();
    if let Ok(txt) = std::fs::read_to_string(state_path()) {
        if let Ok(v) = serde_json::from_str::<Value>(&txt) {
            if let Some(obj) = v.as_object() {
                for (name, e) in obj {
                    m.insert(
                        name.clone(),
                        Entry {
                            remote_sha: e["sha"].as_str().unwrap_or("").to_string(),
                            local_fnv: e["fnv"].as_str().unwrap_or("").to_string(),
                        },
                    );
                }
            }
        }
    }
    m
}

pub fn save_state(m: &StateMap) {
    let mut root = serde_json::Map::new();
    for (name, e) in m {
        root.insert(
            name.clone(),
            json!({"sha": e.remote_sha, "fnv": e.local_fnv}),
        );
    }
    if let Some(dir) = state_path().parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(state_path(), serde_json::to_string_pretty(&json!(root)).unwrap_or_default());
}

pub fn set_state(m: &mut StateMap, name: &str, sha: &str, content: &str) {
    m.insert(
        name.to_string(),
        Entry { remote_sha: sha.to_string(), local_fnv: fnv1a(content) },
    );
}

/// 规范名匹配: NFKC + 剥全角/半角 ?(Gitee 服务端剥全角？！, 本地跟随)
pub fn norm_name(name: &str) -> String {
    clean_title(name)
}

use crate::gitee::clean_title;
