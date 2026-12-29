#[cfg(desktop)]
use futures_util::StreamExt;
use once_cell::sync::Lazy;
use regex::Regex;
use reqwest::header::{ACCEPT, CACHE_CONTROL, USER_AGENT};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[cfg(desktop)]
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
#[cfg(desktop)]
use std::fs::{self, File};
#[cfg(desktop)]
use std::io::{Read, Write};
use std::path::Path;
#[cfg(desktop)]
use std::path::PathBuf;
#[cfg(desktop)]
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
#[cfg(desktop)]
use std::sync::Arc;
#[cfg(desktop)]
use std::time::Instant;
use std::time::Duration;
use url::Url;

use crate::api::now_ms;
use crate::config::{normalize_version, safe_int};
#[cfg(desktop)]
use crate::constants::is_cargo_target_exe;
#[cfg(mobile)]
use crate::constants::GITHUB_REPO;
use crate::constants::{
    CURRENT_VERSION, DEFAULT_UPDATE_URL, GITHUB_RELEASE_API_URL, SERVER_UPDATE_URL,
};

static VERSION_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^\s*v?(\d+(?:\.\d+)*)(?:-([0-9A-Za-z.-]+))?(?:\+[0-9A-Za-z.-]+)?\s*$").unwrap()
});
static SHA256_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[0-9a-fA-F]{64}$").unwrap());
static SHA256_LINE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^\s*([0-9a-fA-F]{64})(?:\s+\*?(.+?))?\s*$").unwrap());

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateCheckResult {
    pub ok: bool,
    pub has_update: bool,
    pub current_version: String,
    pub latest_version: String,
    pub download_url: String,
    pub sha256: String,
    pub sha256_url: String,
    pub size: u64,
    pub notes: String,
    pub force: bool,
    pub published_at: String,
    pub manual: bool,
    pub can_auto_update: bool,
    pub is_packaged: bool,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct ParsedManifest {
    pub latest_version: String,
    pub download_url: String,
    pub android_download_url: String,
    pub release_page_url: String,
    pub sha256: String,
    pub sha256_url: String,
    pub size: u64,
    pub notes: String,
    pub force: bool,
    pub published_at: String,
}

#[derive(Debug, Clone)]
enum PreSeg {
    Num(u64),
    Alpha(String),
}

#[cfg(desktop)]
pub fn is_packaged_app() -> bool {
    std::env::current_exe()
        .map(|p| !is_cargo_target_exe(&p))
        .unwrap_or(false)
}

#[cfg(mobile)]
pub fn is_packaged_app() -> bool {
    true
}

pub fn is_valid_http_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    match Url::parse(trimmed) {
        Ok(u) => (u.scheme() == "http" || u.scheme() == "https") && u.host_str().is_some(),
        Err(_) => false,
    }
}

/// 根据用户选择的更新源解析最终检查地址。
/// `server` 始终使用内置服务器源；`github` 优先使用兼容旧配置的自定义地址，否则使用 GitHub。
pub fn resolve_update_url(source: &str, legacy_update_url: Option<&str>) -> String {
    if source.trim().eq_ignore_ascii_case("server") {
        return SERVER_UPDATE_URL.to_string();
    }
    legacy_update_url
        .map(str::trim)
        .filter(|u| is_valid_http_url(u))
        .map(|u| u.to_string())
        .unwrap_or_else(|| DEFAULT_UPDATE_URL.to_string())
}

pub fn parse_version(version_str: &str) -> Option<(Vec<u64>, Option<Vec<String>>)> {
    let caps = VERSION_RE.captures(version_str)?;
    let core_parts = caps
        .get(1)?
        .as_str()
        .split('.')
        .map(|s| s.parse::<u64>().ok())
        .collect::<Option<Vec<u64>>>()?;
    let pre_parts = caps
        .get(2)
        .map(|m| m.as_str().split('.').map(|s| s.to_string()).collect());
    Some((core_parts, pre_parts))
}

pub fn compare_versions(version_a: &str, version_b: &str) -> Result<Ordering, String> {
    let (core_a, pre_a) =
        parse_version(version_a).ok_or_else(|| format!("无效版本号: {version_a:?}"))?;
    let (core_b, pre_b) =
        parse_version(version_b).ok_or_else(|| format!("无效版本号: {version_b:?}"))?;

    let max_len = core_a.len().max(core_b.len());
    for i in 0..max_len {
        let a = *core_a.get(i).unwrap_or(&0);
        let b = *core_b.get(i).unwrap_or(&0);
        if a != b {
            return Ok(a.cmp(&b));
        }
    }

    match (pre_a, pre_b) {
        (None, None) => Ok(Ordering::Equal),
        (None, Some(_)) => Ok(Ordering::Greater),
        (Some(_), None) => Ok(Ordering::Less),
        (Some(pa), Some(pb)) => {
            for (sa, sb) in pa.iter().zip(pb.iter()) {
                let seg_a = parse_pre_seg(sa);
                let seg_b = parse_pre_seg(sb);
                let ord = match (seg_a, seg_b) {
                    (PreSeg::Num(na), PreSeg::Num(nb)) => na.cmp(&nb),
                    (PreSeg::Num(_), PreSeg::Alpha(_)) => Ordering::Less,
                    (PreSeg::Alpha(_), PreSeg::Num(_)) => Ordering::Greater,
                    (PreSeg::Alpha(aa), PreSeg::Alpha(ab)) => aa.cmp(&ab),
                };
                if ord != Ordering::Equal {
                    return Ok(ord);
                }
            }
            Ok(pa.len().cmp(&pb.len()))
        }
    }
}

fn parse_pre_seg(s: &str) -> PreSeg {
    if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) {
        if let Ok(n) = s.parse::<u64>() {
            return PreSeg::Num(n);
        }
    }
    PreSeg::Alpha(s.to_string())
}

pub fn is_newer_version(latest: &str, current: &str) -> bool {
    compare_versions(latest, current)
        .map(|ord| ord == Ordering::Greater)
        .unwrap_or(false)
}

pub fn parse_sha256_text(text: &str, preferred_filenames: &[&str]) -> String {
    let mut candidates = Vec::new();
    let targets: Vec<String> = preferred_filenames
        .iter()
        .filter_map(|f| {
            Path::new(f)
                .file_name()
                .map(|n| n.to_string_lossy().to_lowercase())
        })
        .collect();

    for line in text.lines() {
        let Some(caps) = SHA256_LINE_RE.captures(line) else {
            continue;
        };
        let digest = caps.get(1).unwrap().as_str().to_lowercase();
        let name = caps
            .get(2)
            .map(|m| m.as_str().trim())
            .unwrap_or_default();
        if !name.is_empty() {
            if let Some(base) = Path::new(name).file_name() {
                let base_lower = base.to_string_lossy().to_lowercase();
                if targets.iter().any(|t| t == &base_lower) {
                    return digest;
                }
            }
        }
        candidates.push((name.to_lowercase(), digest));
    }

    if candidates.len() == 1 {
        return candidates[0].1.clone();
    }
    String::new()
}

fn resolve_url(raw: &str, base_url: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let resolved = if !base_url.is_empty() {
        Url::parse(base_url)
            .and_then(|b| b.join(trimmed))
            .map(|u| u.to_string())
            .unwrap_or_else(|_| trimmed.to_string())
    } else {
        trimmed.to_string()
    };
    if is_valid_http_url(&resolved) {
        resolved
    } else {
        String::new()
    }
}

fn parse_github_release(obj: &serde_json::Map<String, Value>) -> ParsedManifest {
    let latest_version = normalize_version(
        obj.get("tag_name")
            .or_else(|| obj.get("name"))
            .and_then(Value::as_str)
            .unwrap_or(""),
    );
    let assets = obj
        .get("assets")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut exe_asset: Option<&serde_json::Map<String, Value>> = None;
    let mut sums_asset: Option<&serde_json::Map<String, Value>> = None;
    let mut apk_asset: Option<&serde_json::Map<String, Value>> = None;

    for asset in &assets {
        let Some(a) = asset.as_object() else {
            continue;
        };
        let name = a
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_lowercase();
        if name == "autoticket-rs.exe" {
            exe_asset = Some(a);
        } else if name == "autoticket.exe"
            && exe_asset
                .and_then(|e| e.get("name").and_then(Value::as_str))
                .map(|n| n.eq_ignore_ascii_case("autoticket-rs.exe"))
                != Some(true)
        {
            exe_asset = Some(a);
        } else if exe_asset.is_none() && name.ends_with(".exe") {
            exe_asset = Some(a);
        } else if name == "sha256sums.txt" {
            sums_asset = Some(a);
        } else if name.ends_with(".apk") {
            let prefer = name.contains("android");
            if apk_asset.is_none() || prefer {
                apk_asset = Some(a);
            }
        }
    }

    let mut download_url = String::new();
    let mut android_download_url = String::new();
    let mut sha256 = String::new();
    let mut size = 0_u64;

    if let Some(a) = exe_asset {
        let raw_url = a
            .get("browser_download_url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if is_valid_http_url(raw_url) {
            download_url = raw_url.to_string();
        }
        size = safe_int(a.get("size"), 0).max(0) as u64;
        let raw_digest = a
            .get("digest")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_lowercase();
        let trimmed_digest = raw_digest
            .strip_prefix("sha256:")
            .unwrap_or(&raw_digest)
            .trim();
        if SHA256_RE.is_match(trimmed_digest) {
            sha256 = trimmed_digest.to_string();
        }
    }

    if let Some(a) = apk_asset {
        let raw_url = a
            .get("browser_download_url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if is_valid_http_url(raw_url) {
            android_download_url = raw_url.to_string();
        }
    }

    let sha256_url = sums_asset
        .and_then(|a| a.get("browser_download_url").and_then(Value::as_str))
        .map(str::trim)
        .filter(|u| is_valid_http_url(u))
        .unwrap_or("")
        .to_string();

    ParsedManifest {
        latest_version,
        download_url,
        android_download_url,
        release_page_url: obj
            .get("html_url")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|u| is_valid_http_url(u))
            .unwrap_or("")
            .to_string(),
        sha256,
        sha256_url,
        size,
        notes: obj
            .get("body")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string(),
        force: obj.get("force").and_then(Value::as_bool).unwrap_or(false),
        published_at: obj
            .get("published_at")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string(),
    }
}

pub fn parse_update_manifest(payload: &Value, base_url: &str) -> Result<ParsedManifest, String> {
    let Some(root) = payload.as_object() else {
        return Err("更新清单格式错误：顶层不是 JSON 对象".to_string());
    };

    if root.contains_key("tag_name") && root.get("assets").map(Value::is_array).unwrap_or(false) {
        return Ok(parse_github_release(root));
    }

    let data = if root.contains_key("code") && root.contains_key("data") {
        if root.get("code").and_then(Value::as_i64) != Some(0) {
            let msg = root
                .get("msg")
                .and_then(Value::as_str)
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("更新服务返回错误 code={:?}", root.get("code")));
            return Err(msg);
        }
        root.get("data")
            .and_then(Value::as_object)
            .ok_or_else(|| "更新清单格式错误：data 字段无效".to_string())?
    } else {
        root
    };

    let latest_version = normalize_version(
        data.get("version")
            .or_else(|| data.get("tag_name"))
            .and_then(Value::as_str)
            .unwrap_or(""),
    );
    let raw_download = data
        .get("download_url")
        .or_else(|| data.get("url"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let download_url = resolve_url(raw_download, base_url);
    let raw_android_download = data
        .get("android_download_url")
        .or_else(|| data.get("apk_url"))
        .or_else(|| data.get("android_url"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let android_download_url = resolve_url(raw_android_download, base_url);
    let raw_release_page = data
        .get("release_url")
        .or_else(|| data.get("html_url"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let release_page_url = resolve_url(raw_release_page, base_url);

    let raw_sha = data
        .get("sha256")
        .or_else(|| data.get("checksum"))
        .or_else(|| data.get("sha256sum"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_lowercase();
    let sha256 = if SHA256_RE.is_match(&raw_sha) {
        raw_sha
    } else {
        String::new()
    };

    let raw_sha_url = data
        .get("sha256_url")
        .or_else(|| data.get("checksum_url"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let sha256_url = resolve_url(raw_sha_url, base_url);

    let size = safe_int(data.get("size"), 0).max(0) as u64;
    let notes = data
        .get("notes")
        .or_else(|| data.get("changelog"))
        .or_else(|| data.get("release_notes"))
        .or_else(|| data.get("body"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();

    Ok(ParsedManifest {
        latest_version,
        download_url,
        android_download_url,
        release_page_url,
        sha256,
        sha256_url,
        size,
        notes,
        force: data.get("force").and_then(Value::as_bool).unwrap_or(false),
        published_at: data
            .get("published_at")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string(),
    })
}

fn build_updater_client(timeout_secs: u64) -> Client {
    Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .connect_timeout(Duration::from_secs(8))
        .build()
        .unwrap_or_else(|_| Client::new())
}

async fn fetch_json(
    client: &Client,
    url: &str,
    current_version: &str,
    use_cache_buster: bool,
) -> Result<(Value, String, Option<u16>), String> {
    let mut parsed_url = Url::parse(url).map_err(|e| format!("无效的更新检查地址: {e}"))?;
    if use_cache_buster {
        parsed_url
            .query_pairs_mut()
            .append_pair("t", &(now_ms() / 1000).to_string());
    }
    let resp = client
        .get(parsed_url)
        .header(CACHE_CONTROL, "no-cache, no-store, must-revalidate")
        .header("Pragma", "no-cache")
        .header("Expires", "0")
        .header(ACCEPT, "application/vnd.github+json, application/json")
        .header(USER_AGENT, format!("AutoTicket/{current_version}"))
        .send()
        .await
        .map_err(|e| {
            if e.is_timeout() {
                "连接更新服务器超时，请稍后重试".to_string()
            } else {
                format!("网络请求失败: {e}")
            }
        })?;

    let status = resp.status();
    let final_url = resp.url().to_string();
    if !status.is_success() {
        return Err(format!("HTTP:{}", status.as_u16()));
    }
    let json_val = resp
        .json::<Value>()
        .await
        .map_err(|e| format!("更新清单 JSON 解析失败: {e}"))?;
    Ok((json_val, final_url, Some(status.as_u16())))
}

pub async fn check_for_updates(
    server_url_override: Option<&str>,
    current_version_override: Option<&str>,
    manual: bool,
) -> UpdateCheckResult {
    let current_version =
        normalize_version(current_version_override.unwrap_or(CURRENT_VERSION));
    let server_url = server_url_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_UPDATE_URL)
        .to_string();
    let packaged = is_packaged_app();

    let make_err = |msg: String| UpdateCheckResult {
        ok: false,
        has_update: false,
        current_version: current_version.clone(),
        latest_version: String::new(),
        download_url: String::new(),
        sha256: String::new(),
        sha256_url: String::new(),
        size: 0,
        notes: String::new(),
        force: false,
        published_at: String::new(),
        manual,
        can_auto_update: false,
        is_packaged: packaged,
        message: msg,
    };

    if !is_valid_http_url(&server_url) {
        return make_err(format!("无效的更新检查地址: {server_url}"));
    }

    let client = build_updater_client(8);
    let allow_api_fallback = server_url == DEFAULT_UPDATE_URL;

    let (raw_json, final_url) = match fetch_json(&client, &server_url, &current_version, true).await
    {
        Ok((v, u, _)) => (v, u),
        Err(err) if err == "HTTP:404" && allow_api_fallback => {
            match fetch_json(&client, GITHUB_RELEASE_API_URL, &current_version, false).await {
                Ok((v, u, _)) => (v, u),
                Err(e2) => {
                    if e2 == "HTTP:404" {
                        return make_err("GitHub 仓库暂无已发布的 Release 版本".to_string());
                    }
                    if let Some(code) = e2.strip_prefix("HTTP:") {
                        return make_err(format!("更新服务器返回 HTTP {code}"));
                    }
                    return make_err(e2);
                }
            }
        }
        Err(err) => {
            if err == "HTTP:404" {
                return make_err("GitHub 仓库暂无已发布的 Release 版本".to_string());
            }
            if let Some(code) = err.strip_prefix("HTTP:") {
                return make_err(format!("更新服务器返回 HTTP {code}"));
            }
            return make_err(err);
        }
    };

    let mut manifest = match parse_update_manifest(&raw_json, &final_url) {
        Ok(m) => m,
        Err(e) => return make_err(e),
    };

    if parse_version(&manifest.latest_version).is_none() {
        return make_err(format!(
            "服务端返回的版本号格式无效: {:?}",
            manifest.latest_version
        ));
    }

    let has_update = is_newer_version(&manifest.latest_version, &current_version);
    if has_update && manifest.sha256.is_empty() && !manifest.sha256_url.is_empty() {
        if let Ok(resp) = client
            .get(&manifest.sha256_url)
            .header(CACHE_CONTROL, "no-cache")
            .header(USER_AGENT, format!("AutoTicket/{current_version}"))
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(text) = resp.text().await {
                    manifest.sha256 =
                        parse_sha256_text(&text, &["AutoTicket-rs.exe", "AutoTicket.exe"]);
                }
            }
        }
    }

    #[cfg(desktop)]
    let download_url = manifest.download_url.clone();
    #[cfg(mobile)]
    let download_url = if !manifest.android_download_url.is_empty() {
        manifest.android_download_url.clone()
    } else if manifest
        .download_url
        .to_ascii_lowercase()
        .ends_with(".apk")
    {
        manifest.download_url.clone()
    } else if !manifest.release_page_url.is_empty() {
        manifest.release_page_url.clone()
    } else {
        format!("https://github.com/{GITHUB_REPO}/releases/latest")
    };

    #[cfg(desktop)]
    let can_auto_update =
        packaged && !download_url.is_empty() && !manifest.sha256.is_empty();
    #[cfg(mobile)]
    let can_auto_update = false;

    UpdateCheckResult {
        ok: true,
        has_update,
        current_version,
        latest_version: manifest.latest_version,
        download_url,
        sha256: manifest.sha256,
        sha256_url: manifest.sha256_url,
        size: manifest.size,
        notes: manifest.notes,
        force: manifest.force,
        published_at: manifest.published_at,
        manual,
        can_auto_update,
        is_packaged: packaged,
        message: if has_update {
            "发现新版本".to_string()
        } else {
            "当前已是最新版本".to_string()
        },
    }
}

#[cfg(desktop)]
pub async fn download_and_verify_update<F>(
    download_url: &str,
    expected_sha256: &str,
    target_exe: Option<&Path>,
    expected_size: u64,
    cancel_flag: Arc<AtomicBool>,
    mut on_progress: F,
) -> Result<PathBuf, String>
where
    F: FnMut(u64, u64, &str),
{
    let url = download_url.trim();
    if !is_valid_http_url(url) {
        return Err("下载地址无效，必须是 http/https 链接".to_string());
    }
    let expected_sha = expected_sha256.trim().to_lowercase();
    if !SHA256_RE.is_match(&expected_sha) {
        return Err("更新清单缺少有效的 SHA256 校验值，已拒绝自动下载".to_string());
    }

    let resolved_target = match target_exe {
        Some(p) => p.to_path_buf(),
        None => std::env::current_exe().map_err(|e| format!("无法获取当前可执行文件路径: {e}"))?,
    };
    let tmp_path = PathBuf::from(format!("{}.downloading", resolved_target.to_string_lossy()));
    let staged_path = PathBuf::from(format!("{}.new", resolved_target.to_string_lossy()));

    if let Some(parent) = resolved_target.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建更新目录失败: {e}"))?;
    }

    on_progress(0, expected_size, "正在连接下载服务器...");
    let client = build_updater_client(60);
    let resp = client
        .get(url)
        .header(CACHE_CONTROL, "no-cache")
        .header(USER_AGENT, format!("AutoTicket/{CURRENT_VERSION}"))
        .send()
        .await
        .map_err(|e| {
            if e.is_timeout() {
                "下载超时，请检查网络后重试".to_string()
            } else {
                format!("下载失败: {e}")
            }
        })?;

    if !resp.status().is_success() {
        return Err(format!("下载失败: HTTP {}", resp.status().as_u16()));
    }

    let header_size = resp.content_length().unwrap_or(0);
    let total_bytes = if header_size > 0 {
        header_size
    } else {
        expected_size
    };

    let mut file = File::create(&tmp_path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            "当前程序目录无写入权限，请移动程序目录或改用浏览器手动下载".to_string()
        } else {
            format!("创建临时下载文件失败: {e}")
        }
    })?;

    let result: Result<PathBuf, String> = async {
        let mut stream = resp.bytes_stream();
        let mut hasher = Sha256::new();
        let mut downloaded = 0_u64;
        let mut last_emit = Instant::now() - Duration::from_secs(1);

        on_progress(0, total_bytes, "正在下载更新包...");

        while let Some(chunk_res) = stream.next().await {
            if cancel_flag.load(AtomicOrdering::Relaxed) {
                return Err("已取消下载".to_string());
            }
            let chunk = chunk_res.map_err(|e| format!("下载流中断: {e}"))?;
            if chunk.is_empty() {
                continue;
            }
            file.write_all(&chunk)
                .map_err(|e| format!("写入临时更新文件失败: {e}"))?;
            hasher.update(&chunk);
            downloaded += chunk.len() as u64;
            if last_emit.elapsed() >= Duration::from_millis(80)
                || (total_bytes > 0 && downloaded >= total_bytes)
            {
                on_progress(downloaded, total_bytes, "正在下载更新包...");
                last_emit = Instant::now();
            }
        }
        file.flush().map_err(|e| format!("刷新文件失败: {e}"))?;
        drop(file);

        if cancel_flag.load(AtomicOrdering::Relaxed) {
            return Err("已取消下载".to_string());
        }
        if downloaded == 0 {
            return Err("下载文件为空".to_string());
        }
        if header_size > 0 && downloaded != header_size {
            return Err(format!(
                "下载不完整（预期 {header_size} 字节，实际 {downloaded} 字节）"
            ));
        }

        if resolved_target
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("exe"))
            .unwrap_or(false)
        {
            let mut check_f =
                File::open(&tmp_path).map_err(|e| format!("读取校验文件失败: {e}"))?;
            let mut magic = [0_u8; 2];
            if check_f.read_exact(&mut magic).is_err() || &magic != b"MZ" {
                return Err("下载内容不是有效的 Windows 可执行文件".to_string());
            }
        }

        on_progress(
            downloaded,
            total_bytes.max(downloaded),
            "正在校验 SHA256 完整性...",
        );
        let actual_sha = hex::encode(hasher.finalize());
        if actual_sha != expected_sha {
            return Err(format!(
                "SHA256 校验失败（期望 {}...，实际 {}...）",
                &expected_sha[..12],
                &actual_sha[..12]
            ));
        }

        if staged_path.exists() {
            let _ = fs::remove_file(&staged_path);
        }
        fs::rename(&tmp_path, &staged_path).map_err(|e| format!("保存更新包失败: {e}"))?;
        on_progress(
            downloaded,
            total_bytes.max(downloaded),
            "校验通过，准备替换并重启...",
        );
        Ok(staged_path)
    }
    .await;

    if result.is_err() && tmp_path.exists() {
        let _ = fs::remove_file(&tmp_path);
    }
    result
}

#[cfg(desktop)]
pub fn build_windows_updater_script() -> String {
    [
        "param(",
        "    [int]$ParentPid,",
        "    [string]$TargetExe,",
        "    [string]$StagedExe,",
        "    [string]$BackupExe,",
        "    [string]$LaunchTarget = '1'",
        ")",
        "$ErrorActionPreference = 'Stop'",
        "if (-not (Test-Path -LiteralPath $StagedExe)) {",
        "    Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue",
        "    exit 1",
        "}",
        "if ($ParentPid -gt 0) {",
        "    for ($i = 0; $i -lt 50; $i++) {",
        "        if (-not (Get-Process -Id $ParentPid -ErrorAction SilentlyContinue)) { break }",
        "        Start-Sleep -Milliseconds 300",
        "    }",
        "}",
        "$replaced = $false",
        "for ($i = 0; $i -lt 50; $i++) {",
        "    try {",
        "        if (Test-Path -LiteralPath $TargetExe) {",
        "            if (Test-Path -LiteralPath $BackupExe) {",
        "                Remove-Item -LiteralPath $BackupExe -Force -ErrorAction SilentlyContinue",
        "            }",
        "            Move-Item -LiteralPath $TargetExe -Destination $BackupExe -Force",
        "        }",
        "        Move-Item -LiteralPath $StagedExe -Destination $TargetExe -Force",
        "        $replaced = $true",
        "        break",
        "    } catch {",
        "        if ((-not (Test-Path -LiteralPath $TargetExe)) -and (Test-Path -LiteralPath $BackupExe)) {",
        "            Move-Item -LiteralPath $BackupExe -Destination $TargetExe -Force -ErrorAction SilentlyContinue",
        "        }",
        "        Start-Sleep -Milliseconds 300",
        "    }",
        "}",
        "if ($replaced) {",
        "    Remove-Item -LiteralPath $BackupExe -Force -ErrorAction SilentlyContinue",
        "    if ($LaunchTarget -eq '1') {",
        "        $workDir = Split-Path -LiteralPath $TargetExe -Parent",
        "        Start-Process -FilePath $TargetExe -WorkingDirectory $workDir",
        "    }",
        "}",
        "Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue",
        "if ($replaced) { exit 0 } else { exit 2 }",
        "",
    ]
    .join("\n")
}

#[cfg(all(desktop, windows))]
pub fn launch_windows_self_update(
    staged_exe: &Path,
    target_exe: Option<&Path>,
    pid: Option<u32>,
    launch_target: bool,
) -> Result<std::process::Child, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

    if !staged_exe.is_file() {
        return Err(format!("待更新文件不存在: {}", staged_exe.display()));
    }
    let resolved_target = match target_exe {
        Some(p) => p.to_path_buf(),
        None => std::env::current_exe().map_err(|e| format!("获取当前路径失败: {e}"))?,
    };
    let backup_exe = PathBuf::from(format!("{}.bak", resolved_target.to_string_lossy()));
    let wait_pid = pid.unwrap_or_else(std::process::id);

    let ps_bin = {
        let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
        let candidate = PathBuf::from(sys_root)
            .join("System32")
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe");
        if candidate.is_file() {
            candidate
        } else {
            PathBuf::from("powershell.exe")
        }
    };

    let script_path = std::env::temp_dir().join(format!(
        "autoticket_update_{}_{}.ps1",
        std::process::id(),
        now_ms()
    ));
    fs::write(&script_path, build_windows_updater_script())
        .map_err(|e| format!("写入更新脚本失败: {e}"))?;

    let mut cmd = std::process::Command::new(&ps_bin);
    cmd.args([
        "-NoProfile",
        "-ExecutionPolicy",
        "Bypass",
        "-WindowStyle",
        "Hidden",
        "-File",
    ])
    .arg(&script_path)
    .arg(wait_pid.to_string())
    .arg(&resolved_target)
    .arg(staged_exe)
    .arg(&backup_exe)
    .arg(if launch_target { "1" } else { "0" })
    .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);

    cmd.spawn().map_err(|e| {
        let _ = fs::remove_file(&script_path);
        format!("启动更新进程失败: {e}")
    })
}

#[cfg(all(desktop, not(windows)))]
pub fn launch_windows_self_update(
    _staged_exe: &Path,
    _target_exe: Option<&Path>,
    _pid: Option<u32>,
    _launch_target: bool,
) -> Result<std::process::Child, String> {
    Err("自动替换重启仅支持 Windows 平台".to_string())
}

#[cfg(desktop)]
pub fn cleanup_stale_update_files() {
    if !is_packaged_app() {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        let base = exe.to_string_lossy();
        for suffix in [".downloading", ".new", ".bak"] {
            let p = PathBuf::from(format!("{base}{suffix}"));
            if p.exists() {
                let _ = fs::remove_file(p);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn test_version_parsing_and_semver() {
        assert_eq!(normalize_version(" v2.0.1 "), "2.0.1");
        assert_eq!(compare_versions("v2.0.1", "2.0.0").unwrap(), Ordering::Greater);
        assert_eq!(
            compare_versions("2.0.1", "2.0.1-beta.2").unwrap(),
            Ordering::Greater
        );
        assert_eq!(
            compare_versions("2.0.1-beta.2", "2.0.1-beta.1").unwrap(),
            Ordering::Greater
        );
        assert_eq!(
            compare_versions("2.0.1-alpha", "2.0.1-1").unwrap(),
            Ordering::Greater
        );
        assert!(is_newer_version("v2.0.1", "2.0.0"));
        assert!(!is_newer_version("2.0.1-rc.1", "2.0.1"));
        assert!(!is_newer_version("", "2.0.0"));
    }

    #[test]
    fn test_resolve_update_url_sources() {
        assert_eq!(resolve_update_url("server", None), SERVER_UPDATE_URL);
        assert_eq!(
            resolve_update_url("server", Some("https://mirror.example/latest.json")),
            SERVER_UPDATE_URL
        );
        assert_eq!(resolve_update_url("github", None), DEFAULT_UPDATE_URL);
        assert_eq!(
            resolve_update_url("github", Some("https://mirror.example/latest.json")),
            "https://mirror.example/latest.json"
        );
        assert_eq!(
            resolve_update_url("github", Some("not-a-url")),
            DEFAULT_UPDATE_URL
        );
    }

    #[test]
    fn test_sha256_and_manifest_parsing() {
        let digest = "a".repeat(64);
        let sums = format!("{}  other.zip\n{digest} *AutoTicket.exe\n", "b".repeat(64));
        assert_eq!(parse_sha256_text(&sums, &["AutoTicket-rs.exe", "AutoTicket.exe"]), digest);
        assert_eq!(parse_sha256_text(&digest.to_uppercase(), &["AutoTicket.exe"]), digest);

        let wrapped = serde_json::json!({
            "code": 0,
            "msg": "ok",
            "data": {
                "version": "v2.0.5",
                "download_url": "AutoTicket.exe",
                "sha256": digest.to_uppercase(),
                "size": "12345",
                "changelog": "修复若干问题"
            }
        });
        let parsed = parse_update_manifest(
            &wrapped,
            "https://github.com/BAOfanTing/AutoTicket/releases/latest/download/latest.json",
        )
        .unwrap();
        assert_eq!(parsed.latest_version, "2.0.5");
        assert_eq!(
            parsed.download_url,
            "https://github.com/BAOfanTing/AutoTicket/releases/latest/download/AutoTicket.exe"
        );
        assert_eq!(parsed.sha256, digest);
        assert_eq!(parsed.size, 12345);
        assert_eq!(parsed.notes, "修复若干问题");
    }

    #[cfg(all(desktop, windows))]
    #[test]
    fn test_windows_self_update_replacement_unicode_path() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("autoticket_rs_upd_{nanos}_中文 目录 (Test)"));
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("AutoTicket-rs.exe");
        let staged = dir.join("AutoTicket-rs.exe.new");
        let backup = dir.join("AutoTicket-rs.exe.bak");

        fs::write(&target, b"OLD_BINARY").unwrap();
        fs::write(&staged, b"NEW_BINARY").unwrap();

        let mut child = launch_windows_self_update(&staged, Some(&target), Some(0), false).unwrap();
        let status = child.wait().unwrap();
        assert!(status.success());
        assert_eq!(fs::read(&target).unwrap(), b"NEW_BINARY");
        assert!(!staged.exists());
        assert!(!backup.exists());

        assert!(launch_windows_self_update(&staged, Some(&target), Some(0), false).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(desktop)]
    #[tokio::test]
    async fn test_download_and_verify_update_flows() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let mut pe_payload = Vec::from(&b"MZ"[..]);
        pe_payload.extend_from_slice(&b"ATKT".repeat(4096));
        let pe_sha = hex::encode(Sha256::digest(&pe_payload));
        let html_payload = b"<html>error</html>".to_vec();
        let html_sha = hex::encode(Sha256::digest(&html_payload));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let pe_clone = pe_payload.clone();
        let html_clone = html_payload.clone();
        let server_task = tokio::spawn(async move {
            for _ in 0..3 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0_u8; 1024];
                let n = sock.read(&mut buf).await.unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                let body = if req.contains("/not_exe.exe") {
                    &html_clone
                } else {
                    &pe_clone
                };
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                sock.write_all(header.as_bytes()).await.unwrap();
                sock.write_all(body).await.unwrap();
            }
        });

        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("autoticket_rs_dl_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        let target_exe = dir.join("AutoTicket-rs.exe");
        let base = format!("http://{addr}");

        // 1. Valid PE + valid SHA256
        let staged = download_and_verify_update(
            &format!("{base}/AutoTicket-rs.exe"),
            &pe_sha,
            Some(&target_exe),
            pe_payload.len() as u64,
            Arc::new(AtomicBool::new(false)),
            |_, _, _| {},
        )
        .await
        .unwrap();
        assert_eq!(fs::read(&staged).unwrap(), pe_payload);
        fs::remove_file(&staged).unwrap();

        // 2. Mismatched SHA256 rejected
        let bad_sha = download_and_verify_update(
            &format!("{base}/AutoTicket-rs.exe"),
            &"f".repeat(64),
            Some(&target_exe),
            0,
            Arc::new(AtomicBool::new(false)),
            |_, _, _| {},
        )
        .await;
        assert!(bad_sha.unwrap_err().contains("SHA256"));

        // 3. Non-PE payload rejected
        let not_exe = download_and_verify_update(
            &format!("{base}/not_exe.exe"),
            &html_sha,
            Some(&target_exe),
            0,
            Arc::new(AtomicBool::new(false)),
            |_, _, _| {},
        )
        .await;
        assert!(not_exe.unwrap_err().contains("可执行文件"));

        server_task.await.unwrap();
        let _ = fs::remove_dir_all(&dir);
    }
}
