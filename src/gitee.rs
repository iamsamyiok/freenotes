// ============================================================
// freenotes gitee.rs — Gitee REST API(全部 K 坑照搬 APK 版经验)
// 中文路径 URL 编码 / NFKC 规范化 / 全角标点剥离 / 服务端名为准 /
// 单文件 GET 未命中返回目录列表 200 的探测 / 更新必须 PUT+sha
// ============================================================
use serde_json::{json, Value};
use unicode_normalization::UnicodeNormalization;

pub const OWNER: &str = "muxinyide";
pub const REPO: &str = "personal-notes";
pub const BRANCH: &str = "master";

pub struct Gitee {
    pub token: String,
}

/// 标题净化: NFKC 规范化 + 剥全角？！(Gitee 服务端会剥, 本地必须同步剥才匹配)
pub fn clean_title(name: &str) -> String {
    let nf = name.nfkc().collect::<String>();
    nf.replace('？', "").replace('?', "")
}

/// URL 编码中文路径(保留 /)
pub fn enc_path(p: &str) -> String {
    let mut out = String::new();
    for b in p.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' => out.push(b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

impl Gitee {
    pub fn new(token: impl Into<String>) -> Self {
        Self { token: token.into() }
    }

    fn agent() -> ureq::Agent {
        ureq::AgentBuilder::new()
            .timeout_connect(std::time::Duration::from_secs(15))
            .timeout_read(std::time::Duration::from_secs(60))
            .build()
    }

    fn get_json(&self, url: &str) -> Result<Value, String> {
        let r = Self::agent()
            .get(url)
            .set("Authorization", &format!("token {}", self.token))
            .call()
            .map_err(|e| match e {
                ureq::Error::Status(code, resp) => format!("HTTP {} {}", code, resp.into_string().unwrap_or_default().chars().take(200).collect::<String>()),
                other => format!("网络错误: {}", other),
            })?;
        r.into_json::<Value>().map_err(|e| format!("JSON 解析失败: {}", e))
    }

    /// 目录列表(含 name/sha/type/size)
    pub fn list_dir(&self, dir: &str) -> Result<Vec<Value>, String> {
        let url = format!(
            "https://gitee.com/api/v5/repos/{}/{}/contents/{}?access_token={}&ref={}",
            OWNER, REPO, enc_path(dir), self.token, BRANCH
        );
        let v = self.get_json(&url)?;
        if v.is_array() {
            Ok(v.as_array().unwrap().clone())
        } else {
            Err(format!("{} 不是目录: {}", dir, v.to_string().chars().take(120).collect::<String>()))
        }
    }

    /// 读文件内容(base64 解码)。注意: 单文件 GET 未命中时 Gitee 返回"目录列表 200"——
    /// 因此这里用列表接口核对存在性, 由调用方保证。
    pub fn get_file(&self, dir: &str, name: &str) -> Result<String, String> {
        let url = format!(
            "https://gitee.com/api/v5/repos/{}/{}/contents/{}?access_token={}&ref={}",
            OWNER, REPO, enc_path(&format!("{}/{}", dir, name)), self.token, BRANCH
        );
        let v = self.get_json(&url)?;
        // 未命中时返回数组(目录列表) → 明确报错
        if v.is_array() {
            return Err(format!("{}/{} 不存在(Gitee 返回了目录列表)", dir, name));
        }
        let content = v["content"]
            .as_str()
            .ok_or_else(|| format!("{}/{} 无 content 字段", dir, name))?;
        let content = content.replace('\n', "");
        // base64 手工解码(零依赖)
        let table = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut buf = Vec::new();
        let mut bits = 0u32;
        let mut acc = 0u32;
        for c in content.bytes() {
            if c == b'=' { break; }
            if let Some(pos) = table.iter().position(|&t| t == c) {
                acc = (acc << 6) | pos as u32;
                bits += 6;
                if bits >= 8 {
                    bits -= 8;
                    buf.push((acc >> bits) as u8);
                }
            }
        }
        String::from_utf8(buf).map_err(|_| "UTF-8 解码失败(文件非文本?)".to_string())
    }

    /// 写文件: 存在→PUT(带 sha), 不存在→POST。返回服务端最终名与 blob sha。
    pub fn put_file(&self, dir: &str, name: &str, content: &str, existing_sha: Option<&str>) -> Result<(String, String), String> {
        let url = format!("https://gitee.com/api/v5/repos/{}/{}/contents/{}", OWNER, REPO, enc_path(&format!("{}/{}", dir, name)));
        let mut body = json!({
            "access_token": self.token,
            "content": base64_encode(content.as_bytes()),
            "message": format!("freenotes: {}", name),
            "branch": BRANCH,
        });
        let method = if let Some(sha) = existing_sha {
            body["sha"] = json!(sha);
            "PUT"
        } else {
            "POST"
        };
        let r = Self::agent()
            .request(method, &url)
            .set("Content-Type", "application/json")
            .send_string(&body.to_string())
            .map_err(|e| match e {
                ureq::Error::Status(code, resp) => format!("HTTP {} {}", code, resp.into_string().unwrap_or_default().chars().take(200).collect::<String>()),
                other => format!("网络错误: {}", other),
            })?;
        let v: Value = r.into_json().map_err(|e| format!("JSON 解析失败: {}", e))?;
        let server_name = v["content"]["name"].as_str().map(|s| s.to_string()).unwrap_or_else(|| name.to_string());
        let sha = v["content"]["sha"].as_str().unwrap_or("").to_string();
        // 服务端名为准: 本地跟随(全角剥离导致的漂移在此根治)
        Ok((server_name, sha))
    }

    pub fn delete_file(&self, dir: &str, name: &str, sha: &str) -> Result<(), String> {
        let url = format!("https://gitee.com/api/v5/repos/{}/{}/contents/{}", OWNER, REPO, enc_path(&format!("{}/{}", dir, name)));
        let body = json!({
            "access_token": self.token,
            "sha": sha,
            "message": format!("freenotes: 删除 {}", name),
            "branch": BRANCH,
        });
        let resp = Self::agent()
            .request("DELETE", &url)
            .set("Content-Type", "application/json")
            .send_string(&body.to_string())
            .map_err(|e| match e {
                ureq::Error::Status(code, r) => format!("HTTP {} {}", code, r.into_string().unwrap_or_default().chars().take(200).collect::<String>()),
                other => format!("网络错误: {}", other),
            })?;
        if resp.status() == 200 {
            Ok(())
        } else {
            Err(format!("删除失败 HTTP {}", resp.status()))
        }
    }
}

fn base64_encode(data: &[u8]) -> String {
    let table = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(table[(n >> 18) as usize & 63] as char);
        out.push(table[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { table[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { table[n as usize & 63] as char } else { '=' });
    }
    out
}
