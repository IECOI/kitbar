use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use kitbar_core::KitbarPaths;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::Url;

use crate::daemon_bridge::AppBridgeState;

pub const DEFAULT_GITHUB_REPO_URL: &str = "https://github.com/IECOI/kitbar";
pub const ISSUE_TEMPLATE_NAME: &str = "bug_report.yml";

/// Conservative max URL length accepted by GitHub issue creation pages across browsers.
const MAX_ISSUE_URL_LEN: usize = 6000;
const DEFAULT_LOG_LINES: usize = 60;
const MAX_LOG_READ_BYTES: u64 = 64 * 1024;
const MAX_LOG_SECTION_CHARS: usize = 4500;
const MAX_DIAG_SECTION_CHARS: usize = 12000;
const TRUNCATION_NOTICE: &str =
    "> ⚠️ 日志较长，已自动截断以适配 GitHub 链接长度；完整脱敏报告已复制到剪贴板，请直接粘贴补充。\n\n";
const FIELD_TRUNCATED_SUFFIX: &str = "\n…（已截断，完整内容已复制到剪贴板）";

const KNOWN_PLATFORM_OPTIONS: &[&str] = &[
    "macOS (Apple Silicon / arm64)",
    "macOS (Intel / x64)",
    "Windows (x64)",
    "Linux (x64)",
];

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BugReportRequest {
    pub title: String,
    #[serde(default)]
    pub steps: String,
    #[serde(default)]
    pub expected_actual: String,
    #[serde(default = "default_true")]
    pub include_diagnostics: bool,
    #[serde(default = "default_true")]
    pub include_daemon_logs: bool,
    #[serde(default)]
    pub system_id: Option<String>,
    #[serde(default)]
    pub error_hint: Option<String>,
}

const fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BugReportContext {
    pub platform: String,
    pub platform_matches_template: bool,
    pub os: String,
    pub arch: String,
    pub app_version: String,
    pub daemon_version: Option<String>,
    pub repo_url: String,
    pub has_daemon_logs: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BugReportBundle {
    pub issue_url: String,
    pub full_markdown: String,
    pub logs_section: String,
    pub truncated_for_url: bool,
    pub redacted_count: usize,
    pub platform: String,
    pub app_version: String,
}

pub fn detect_platform_label(os: &str, arch: &str) -> String {
    match (os, arch) {
        ("macos", "aarch64") => "macOS (Apple Silicon / arm64)".to_string(),
        ("macos", "x86_64") => "macOS (Intel / x64)".to_string(),
        ("windows", "x86_64") => "Windows (x64)".to_string(),
        ("linux", "x86_64") => "Linux (x64)".to_string(),
        _ => format!("{os} ({arch})"),
    }
}

pub fn current_app_version() -> String {
    format!("v{}", env!("CARGO_PKG_VERSION"))
}

pub async fn get_context(state: &AppBridgeState) -> BugReportContext {
    let platform = detect_platform_label(std::env::consts::OS, std::env::consts::ARCH);
    let platform_matches_template = KNOWN_PLATFORM_OPTIONS.contains(&platform.as_str());
    let daemon_version = state
        .last_snapshot
        .read()
        .await
        .as_ref()
        .map(|s| format!("v{}", s.daemon_version));
    let has_daemon_logs = find_latest_daemon_log(&state.paths.daemon_logs_dir()).is_some();

    BugReportContext {
        platform,
        platform_matches_template,
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        app_version: current_app_version(),
        daemon_version,
        repo_url: DEFAULT_GITHUB_REPO_URL.to_string(),
        has_daemon_logs,
    }
}

pub async fn prepare_report(state: &AppBridgeState, req: &BugReportRequest) -> BugReportBundle {
    let platform = detect_platform_label(std::env::consts::OS, std::env::consts::ARCH);
    let app_version = current_app_version();
    let home_dir = detect_home_dir();
    let kitbar_root = state.paths.root.to_string_lossy().to_string();

    let mut sections: Vec<String> = Vec::new();
    let mut total_redacted = 0usize;

    let clean_error_hint = req
        .error_hint
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(hint) = clean_error_hint {
        let (redacted, count) =
            redact_sensitive_text(hint, home_dir.as_deref(), Some(&kitbar_root));
        total_redacted += count;
        sections.push(format!("[报错信息]\n{redacted}"));
    }

    if req.include_diagnostics {
        let diag = collect_diagnostics_text(state).await;
        let (redacted, count) =
            redact_sensitive_text(&diag, home_dir.as_deref(), Some(&kitbar_root));
        total_redacted += count;
        sections.push(truncate_head_chars(&redacted, MAX_DIAG_SECTION_CHARS));
    }

    if req.include_daemon_logs {
        if let Some((file_name, tail)) =
            read_latest_daemon_log(&state.paths.daemon_logs_dir(), DEFAULT_LOG_LINES)
        {
            let (redacted, count) =
                redact_sensitive_text(&tail, home_dir.as_deref(), Some(&kitbar_root));
            total_redacted += count;
            sections.push(format!(
                "[kitbard 日志尾部 ({file_name})]\n{}",
                truncate_head_chars(&redacted, MAX_LOG_SECTION_CHARS)
            ));
        } else {
            sections.push("[kitbard 日志尾部]\n（未找到 kitbard.log.* 文件）".to_string());
        }
    }

    if let Some(sys_id) = req
        .system_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter(|s| is_safe_system_id(s))
    {
        if let Some(tail) = collect_system_logs(state, sys_id, DEFAULT_LOG_LINES).await {
            let (redacted, count) =
                redact_sensitive_text(&tail, home_dir.as_deref(), Some(&kitbar_root));
            total_redacted += count;
            sections.push(format!(
                "[系统日志尾部 ({sys_id})]\n{}",
                truncate_head_chars(&redacted, MAX_LOG_SECTION_CHARS)
            ));
        } else {
            sections.push(format!("[系统日志尾部 ({sys_id})]\n（暂无日志输出）"));
        }
    }

    let raw_logs_section = sections.join("\n\n");
    let (steps_redacted, steps_cnt) =
        redact_sensitive_text(req.steps.trim(), home_dir.as_deref(), Some(&kitbar_root));
    let (exp_redacted, exp_cnt) = redact_sensitive_text(
        req.expected_actual.trim(),
        home_dir.as_deref(),
        Some(&kitbar_root),
    );
    total_redacted += steps_cnt + exp_cnt;

    let normalized_title = normalize_issue_title(&req.title, clean_error_hint);
    let (title_redacted, title_cnt) =
        redact_sensitive_text(&normalized_title, home_dir.as_deref(), Some(&kitbar_root));
    total_redacted += title_cnt;

    let steps_value = if steps_redacted.is_empty() {
        "1. 从系统托盘打开 Kitbar\n2. ".to_string()
    } else {
        steps_redacted
    };
    let expected_value = if exp_redacted.is_empty() {
        if let Some(hint) = clean_error_hint {
            let (hint_redacted, _) =
                redact_sensitive_text(hint, home_dir.as_deref(), Some(&kitbar_root));
            format!("实际出现错误：{hint_redacted}")
        } else {
            String::new()
        }
    } else {
        exp_redacted
    };

    let (issue_url, truncated_for_url) = build_github_issue_url(
        DEFAULT_GITHUB_REPO_URL,
        &title_redacted,
        &platform,
        &app_version,
        &steps_value,
        &expected_value,
        &raw_logs_section,
        MAX_ISSUE_URL_LEN,
    );

    let full_markdown = format_full_markdown(
        &title_redacted,
        &platform,
        &app_version,
        &steps_value,
        &expected_value,
        &raw_logs_section,
    );

    BugReportBundle {
        issue_url,
        full_markdown,
        logs_section: raw_logs_section,
        truncated_for_url,
        redacted_count: total_redacted,
        platform,
        app_version,
    }
}

fn is_safe_system_id(id: &str) -> bool {
    !id.is_empty()
        && !id.contains("..")
        && !id.contains('/')
        && !id.contains('\\')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn detect_home_dir() -> Option<String> {
    #[cfg(unix)]
    {
        std::env::var_os("HOME").map(|v| v.to_string_lossy().to_string())
    }
    #[cfg(windows)]
    {
        std::env::var_os("USERPROFILE").map(|v| v.to_string_lossy().to_string())
    }
    #[cfg(not(any(unix, windows)))]
    {
        None
    }
}

fn normalize_issue_title(raw_title: &str, error_hint: Option<&str>) -> String {
    let trimmed = raw_title.trim();
    if !trimmed.is_empty() {
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("fix:") || lower.starts_with("fix(") || lower.starts_with("bug:") {
            return trimmed.to_string();
        }
        return format!("fix: {trimmed}");
    }
    if let Some(hint) = error_hint {
        let first_line = hint.lines().next().unwrap_or(hint).trim();
        let short = truncate_prefix_chars(first_line, 64);
        if !short.is_empty() {
            return format!("fix: {short}");
        }
    }
    "fix: Kitbar 客户端异常反馈".to_string()
}

async fn collect_diagnostics_text(state: &AppBridgeState) -> String {
    if let Ok(Ok(v)) = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        state.client.call::<Value>("diagnostics", Value::Null),
    )
    .await
    {
        if let Some(text) = v.get("text").and_then(|t| t.as_str()) {
            if !text.trim().is_empty() {
                return text.to_string();
            }
        }
    }

    // Fallback when kitbard is unreachable/crashed: assemble summary from cached snapshot & local paths.
    let cached = state.last_snapshot.read().await.clone();
    fallback_diagnostics_text(&state.paths, cached.as_ref())
}

fn fallback_diagnostics_text(
    paths: &KitbarPaths,
    snap: Option<&kitbar_protocol::ipc::DaemonSnapshot>,
) -> String {
    let mut out = String::new();
    out.push_str("=== Kitbar 诊断摘要（离线/守护进程未连接降级）===\n");
    out.push_str(&format!(
        "客户端版本: {}\nOS/Arch: {}/{}\nKITBAR_HOME: {}\nIPC: {}\n",
        current_app_version(),
        std::env::consts::OS,
        std::env::consts::ARCH,
        paths.root.display(),
        paths.ipc_endpoint()
    ));
    if let Some(s) = snap {
        out.push_str(&format!(
            "最后快照: 团队={} ({}) | kitbard=v{} | 离线降级={} | 总体状态={:?}\n",
            s.team, s.channel, s.daemon_version, s.offline_mode, s.overall
        ));
        if let Some(err) = &s.sync_error {
            out.push_str(&format!("同步错误: {err}\n"));
        }
        if !s.systems.is_empty() {
            out.push_str("\n[系统列表（最后快照）]\n");
            for sys in &s.systems {
                out.push_str(&format!(
                    "- {} ({:?}) | 状态={:?} | 当前={} | 错误={:?}\n",
                    sys.id,
                    sys.kind,
                    sys.state,
                    sys.installed_version.as_deref().unwrap_or("未安装"),
                    sys.last_error
                ));
            }
        }
    } else {
        out.push_str("最后快照: 无（尚未成功连接 kitbard）\n");
    }
    out
}

async fn collect_system_logs(
    state: &AppBridgeState,
    system_id: &str,
    lines: usize,
) -> Option<String> {
    if let Ok(Ok(res)) = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        state.client.call::<kitbar_protocol::ipc::ReadLogsResponse>(
            "read_logs",
            json!({ "systemId": system_id, "lines": lines }),
        ),
    )
    .await
    {
        if !res.lines.is_empty() {
            return Some(res.lines.join("\n"));
        }
    }

    let log_file = state.paths.service_log_file(system_id);
    read_file_tail(&log_file, lines, MAX_LOG_READ_BYTES)
}

fn find_latest_daemon_log(logs_dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(logs_dir).ok()?;
    let mut best: Option<(std::time::SystemTime, String, PathBuf)> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with("kitbard.log") {
            continue;
        }
        let modified = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        let replace = match &best {
            None => true,
            Some((best_mod, best_name, _)) => {
                modified > *best_mod || (modified == *best_mod && name > *best_name)
            }
        };
        if replace {
            best = Some((modified, name, path));
        }
    }
    best.map(|(_, _, p)| p)
}

fn read_latest_daemon_log(logs_dir: &Path, max_lines: usize) -> Option<(String, String)> {
    let path = find_latest_daemon_log(logs_dir)?;
    let name = path.file_name()?.to_string_lossy().to_string();
    let tail = read_file_tail(&path, max_lines, MAX_LOG_READ_BYTES)?;
    if tail.trim().is_empty() {
        return None;
    }
    Some((name, tail))
}

fn read_file_tail(path: &Path, max_lines: usize, max_bytes: u64) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len == 0 {
        return None;
    }
    let truncated_head = len > max_bytes;
    let start = len.saturating_sub(max_bytes);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::with_capacity((len - start) as usize);
    file.read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);

    let mut lines: Vec<&str> = text.lines().collect();
    if truncated_head && lines.len() > 1 {
        lines.remove(0);
    }
    let keep_from = lines.len().saturating_sub(max_lines);
    let selected = lines[keep_from..].join("\n");
    if selected.trim().is_empty() {
        None
    } else {
        Some(selected)
    }
}

fn choose_markdown_fence(content: &str) -> String {
    let mut max_run = 0usize;
    let mut cur_run = 0usize;
    for ch in content.chars() {
        if ch == '`' {
            cur_run += 1;
            max_run = max_run.max(cur_run);
        } else {
            cur_run = 0;
        }
    }
    "`".repeat(max_run.max(2) + 1)
}

fn format_full_markdown(
    title: &str,
    platform: &str,
    app_version: &str,
    steps: &str,
    expected_actual: &str,
    logs: &str,
) -> String {
    let mut out = String::new();
    out.push_str(&format!("# {title}\n\n"));
    out.push_str(&format!("### 操作系统与架构\n{platform}\n\n"));
    out.push_str(&format!("### Kitbar 版本\n{app_version}\n\n"));
    out.push_str(&format!("### 复现步骤\n{steps}\n\n"));
    out.push_str(&format!("### 期望行为与实际结果\n{expected_actual}\n\n"));
    if !logs.trim().is_empty() {
        let trimmed = logs.trim();
        let fence = choose_markdown_fence(trimmed);
        out.push_str(&format!("### 相关日志或环境体检摘要\n{fence}text\n"));
        out.push_str(trimmed);
        out.push_str(&format!("\n{fence}\n"));
    }
    out
}

#[allow(clippy::too_many_arguments)]
pub fn build_github_issue_url(
    repo_url: &str,
    title: &str,
    platform: &str,
    version: &str,
    steps: &str,
    expected_actual: &str,
    logs: &str,
    max_url_len: usize,
) -> (String, bool) {
    let base = format!("{}/issues/new", repo_url.trim_end_matches('/'));
    let encode_url = |t: &str, st: &str, exp: &str, logs_val: &str| -> String {
        let mut url = Url::parse(&base).expect("static GitHub repo URL must be valid");
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("template", ISSUE_TEMPLATE_NAME);
            pairs.append_pair("labels", "bug");
            pairs.append_pair("title", t);
            pairs.append_pair("platform", platform);
            pairs.append_pair("version", version);
            pairs.append_pair("steps", st);
            pairs.append_pair("expected_actual", exp);
            if !logs_val.trim().is_empty() {
                pairs.append_pair("logs", logs_val);
            }
        }
        url.to_string()
    };

    let full_url = encode_url(title, steps, expected_actual, logs);
    if full_url.len() <= max_url_len {
        return (full_url, false);
    }

    // 1. First try trimming only `logs` from the front (keeping the newest tail).
    let notice = TRUNCATION_NOTICE.trim();
    if encode_url(title, steps, expected_actual, notice).len() <= max_url_len {
        let total_chars = logs.chars().count();
        let mut lo = 0usize;
        let mut hi = total_chars;
        let mut best_url = encode_url(title, steps, expected_actual, notice);

        while lo <= hi {
            let mid = (lo + hi) / 2;
            let snippet = format!("{TRUNCATION_NOTICE}{}", take_last_chars(logs, mid));
            let candidate = encode_url(title, steps, expected_actual, &snippet);
            if candidate.len() <= max_url_len {
                best_url = candidate;
                lo = mid + 1;
            } else if mid == 0 {
                break;
            } else {
                hi = mid - 1;
            }
        }
        return (best_url, true);
    }

    // 2. Non-log fields alone exceed `max_url_len`; drop logs and shrink title / expected / steps.
    let mut cur_title = if title.chars().count() > 120 {
        format!("{}…", truncate_prefix_chars(title, 119))
    } else {
        title.to_string()
    };
    let cur_steps = steps;
    let cur_exp = expected_actual;

    let logs_note = if logs.trim().is_empty() { "" } else { notice };
    if encode_url(&cur_title, cur_steps, cur_exp, logs_note).len() <= max_url_len {
        return (encode_url(&cur_title, cur_steps, cur_exp, logs_note), true);
    }

    // Binary search a shared char cap for steps and expected_actual.
    let mut lo = 0usize;
    let mut hi = cur_steps.chars().count().max(cur_exp.chars().count());
    let mut best_url = encode_url(&cur_title, "", "", logs_note);
    if best_url.len() > max_url_len {
        cur_title = truncate_prefix_chars(&cur_title, 48);
        best_url = encode_url(&cur_title, "", "", "");
    }

    while lo <= hi {
        let mid = (lo + hi) / 2;
        let st_cand = shrink_with_suffix(cur_steps, mid);
        let exp_cand = shrink_with_suffix(cur_exp, mid);
        let candidate = encode_url(&cur_title, &st_cand, &exp_cand, logs_note);
        if candidate.len() <= max_url_len {
            best_url = candidate;
            lo = mid + 1;
        } else if mid == 0 {
            if logs_note.is_empty() {
                break;
            }
            let without_logs = encode_url(&cur_title, &st_cand, &exp_cand, "");
            if without_logs.len() <= max_url_len {
                best_url = without_logs;
            }
            break;
        } else {
            hi = mid - 1;
        }
    }

    (best_url, true)
}

fn shrink_with_suffix(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    if max_chars == 0 {
        return String::new();
    }
    format!(
        "{}{FIELD_TRUNCATED_SUFFIX}",
        truncate_prefix_chars(s, max_chars)
    )
}

fn take_last_chars(s: &str, count: usize) -> &str {
    if count == 0 {
        return "";
    }
    let total = s.chars().count();
    if count >= total {
        return s;
    }
    let skip = total - count;
    let byte_idx = s.char_indices().nth(skip).map(|(i, _)| i).unwrap_or(0);
    &s[byte_idx..]
}

fn truncate_head_chars(s: &str, max_chars: usize) -> String {
    let total = s.chars().count();
    if total <= max_chars {
        return s.to_string();
    }
    format!(
        "...(已截断前 {} 字符)...\n{}",
        total - max_chars,
        take_last_chars(s, max_chars)
    )
}

fn truncate_prefix_chars(s: &str, max_chars: usize) -> String {
    let mut end = s.len();
    for (idx, (byte_i, _)) in s.char_indices().enumerate() {
        if idx == max_chars {
            end = byte_i;
            break;
        }
    }
    s[..end].to_string()
}

/// Redacts home paths (with path boundary safety), user directories, URL userinfo,
/// auth headers, Bearer tokens, CLI secret flags, JSON/KV secrets, and known token prefixes.
pub fn redact_sensitive_text(
    input: &str,
    home_dir: Option<&str>,
    kitbar_root: Option<&str>,
) -> (String, usize) {
    let mut text = input.to_string();
    let mut count = 0usize;

    // 1. Replace explicit home / kitbar root paths only at path boundaries.
    if let Some(root) = kitbar_root
        .map(str::trim)
        .filter(|s| s.len() > 3)
        .map(|s| s.trim_end_matches(['/', '\\']))
    {
        let normalized = root.replace('\\', "/");
        if let Some(home) = home_dir
            .map(str::trim)
            .filter(|s| s.len() > 3)
            .map(|s| s.trim_end_matches(['/', '\\']))
        {
            let home_slash = home.replace('\\', "/");
            if let Some(rel) = normalized.strip_prefix(&home_slash) {
                if rel.is_empty() || rel.starts_with('/') {
                    let repl = format!("~{rel}");
                    let (next, c) = replace_path_bounded(&text, root, &repl);
                    text = next;
                    count += c;
                    if normalized != root {
                        let (next, c) = replace_path_bounded(&text, &normalized, &repl);
                        text = next;
                        count += c;
                    }
                }
            }
        }
    }

    if let Some(home) = home_dir
        .map(str::trim)
        .filter(|s| s.len() > 3)
        .map(|s| s.trim_end_matches(['/', '\\']))
    {
        let (next, c) = replace_path_bounded(&text, home, "~");
        text = next;
        count += c;
        let slash = home.replace('\\', "/");
        if slash != home {
            let (next, c) = replace_path_bounded(&text, &slash, "~");
            text = next;
            count += c;
        }
    }

    // 2. Replace generic user path segments (/Users/<name>/, /home/<name>/, C:\Users\<name>\).
    for prefix in ["/Users/", "/home/", "C:\\Users\\", "C:/Users/"] {
        let (next, c) = redact_user_path_segments(&text, prefix);
        text = next;
        count += c;
    }

    // 3. Redact multi-line PEM private key blocks.
    let (next, c) = redact_pem_blocks(&text);
    text = next;
    count += c;

    // 4. Redact URL userinfo (scheme://user:pass@host).
    let (next, c) = redact_url_userinfo(&text);
    text = next;
    count += c;

    // 5. Redact headers, JSON/KV secrets, CLI secret flags, and bare Bearer tokens line by line.
    let mut lines = Vec::new();
    for line in text.split('\n') {
        let (next_line, c) = redact_sensitive_line(line);
        count += c;
        lines.push(next_line);
    }
    text = lines.join("\n");

    // 6. Redact well-known token prefixes.
    for (prefix, min_tail) in [
        ("github_pat_", 12usize),
        ("ghp_", 12),
        ("gho_", 12),
        ("ghu_", 12),
        ("ghs_", 12),
        ("ghr_", 12),
        ("glpat-", 12),
        ("xoxb-", 12),
        ("xoxp-", 12),
        ("AKIA", 12),
        ("sk-", 16),
    ] {
        let (next, c) = redact_token_prefix(&text, prefix, min_tail);
        text = next;
        count += c;
    }

    (text, count)
}

fn is_path_boundary_after(s: &str) -> bool {
    match s.chars().next() {
        None => true,
        Some(c) => {
            c == '/'
                || c == '\\'
                || c.is_whitespace()
                || matches!(c, '"' | '\'' | ')' | ']' | '}' | ',' | ';' | ':')
        }
    }
}

fn is_path_boundary_before(s: &str) -> bool {
    match s.chars().next_back() {
        None => true,
        Some(c) => {
            c.is_whitespace()
                || matches!(
                    c,
                    '=' | ':' | '"' | '\'' | '(' | '[' | '{' | ',' | ';' | '@' | '>' | '|' | '<'
                )
        }
    }
}

fn replace_path_bounded(haystack: &str, needle: &str, replacement: &str) -> (String, usize) {
    if needle.is_empty() {
        return (haystack.to_string(), 0);
    }
    let mut out = String::with_capacity(haystack.len());
    let mut rest = haystack;
    let mut count = 0usize;

    while let Some(pos) = rest.find(needle) {
        let before = &rest[..pos];
        let after = &rest[pos + needle.len()..];
        if is_path_boundary_before(before) && is_path_boundary_after(after) {
            out.push_str(before);
            out.push_str(replacement);
            rest = after;
            count += 1;
        } else {
            let advance = pos + needle.len();
            out.push_str(&rest[..advance]);
            rest = after;
        }
    }
    out.push_str(rest);
    (out, count)
}

fn redact_pem_blocks(input: &str) -> (String, usize) {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    let mut count = 0usize;

    while let Some(start) = rest.find("-----BEGIN ") {
        let Some(rel) = rest[start + 11..].find("-----") else {
            out.push_str(&rest[..start + 11]);
            rest = &rest[start + 11..];
            continue;
        };
        let hdr_end = start + 11 + rel + 5;
        let header = &rest[start..hdr_end];
        if !header.contains("PRIVATE KEY") {
            out.push_str(&rest[..hdr_end]);
            rest = &rest[hdr_end..];
            continue;
        }
        out.push_str(&rest[..start]);
        out.push_str("[REDACTED_PRIVATE_KEY]");
        count += 1;
        if let Some(end_marker) = rest[hdr_end..].find("-----END ") {
            let after_end_kw = hdr_end + end_marker + 9;
            if let Some(close_rel) = rest[after_end_kw..].find("-----") {
                rest = &rest[after_end_kw + close_rel + 5..];
            } else {
                rest = "";
            }
        } else {
            rest = "";
        }
    }
    out.push_str(rest);
    (out, count)
}

fn redact_user_path_segments(input: &str, prefix: &str) -> (String, usize) {
    let sep = if prefix.contains('\\') { '\\' } else { '/' };
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    let mut count = 0usize;

    while let Some(pos) = rest.find(prefix) {
        out.push_str(&rest[..pos]);
        out.push_str(prefix);
        let after = &rest[pos + prefix.len()..];
        let seg_end = after
            .find(|c: char| {
                c == sep
                    || c.is_whitespace()
                    || matches!(c, '"' | '\'' | ')' | ']' | '}' | ',' | ';' | ':')
            })
            .unwrap_or(after.len());
        let seg = &after[..seg_end];
        if !seg.is_empty() && seg != "<user>" && seg != "Shared" && seg != "Public" {
            out.push_str("<user>");
            count += 1;
        } else {
            out.push_str(seg);
        }
        rest = &after[seg_end..];
    }
    out.push_str(rest);
    (out, count)
}

fn redact_url_userinfo(input: &str) -> (String, usize) {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    let mut count = 0usize;

    while let Some(pos) = rest.find("://") {
        let after_scheme = pos + 3;
        out.push_str(&rest[..after_scheme]);
        let authority_and_rest = &rest[after_scheme..];
        let auth_end = authority_and_rest
            .find(|c: char| {
                c.is_whitespace()
                    || matches!(c, '/' | '?' | '#' | '"' | '\'' | ')' | ']' | '}' | ',' | ';')
            })
            .unwrap_or(authority_and_rest.len());
        let authority = &authority_and_rest[..auth_end];
        if let Some(at_pos) = authority.rfind('@') {
            let userinfo = &authority[..at_pos];
            if !userinfo.is_empty() && userinfo != "[REDACTED]" {
                out.push_str("[REDACTED]");
                out.push_str(&authority[at_pos..]);
                count += 1;
            } else {
                out.push_str(authority);
            }
        } else {
            out.push_str(authority);
        }
        rest = &authority_and_rest[auth_end..];
    }
    out.push_str(rest);
    (out, count)
}

fn redact_sensitive_line(line: &str) -> (String, usize) {
    const HEADER_KEYS: &[&str] = &[
        "proxy-authorization",
        "authorization",
        "set-cookie",
        "cookie",
        "x-api-key",
        "x-auth-token",
    ];
    const KV_KEYS: &[&str] = &[
        "proxy-authorization",
        "authorization",
        "secret_access_key",
        "secret-access-key",
        "secretaccesskey",
        "access_token",
        "access-token",
        "accesstoken",
        "refresh_token",
        "refresh-token",
        "refreshtoken",
        "client_secret",
        "client-secret",
        "clientsecret",
        "private_key",
        "private-key",
        "privatekey",
        "secret_key",
        "secret-key",
        "secretkey",
        "access_key",
        "access-key",
        "accesskey",
        "x-api-key",
        "x-auth-token",
        "api_key",
        "api-key",
        "apikey",
        "auth_token",
        "auth-token",
        "authtoken",
        "set-cookie",
        "password",
        "passwd",
        "secret",
        "token",
        "cookie",
    ];
    const CLI_FLAGS: &[&str] = &[
        "--access-token",
        "--refresh-token",
        "--client-secret",
        "--private-key",
        "--auth-token",
        "--api-key",
        "--password",
        "--passwd",
        "--secret",
        "--token",
    ];

    let lower = line.to_ascii_lowercase();
    let trimmed_start = lower.trim_start();
    for key in HEADER_KEYS {
        if let Some(after_key) = trimmed_start.strip_prefix(key) {
            if after_key.trim_start().starts_with(':') {
                let leading_ws = line.len() - line.trim_start().len();
                let colon_rel = line[leading_ws..].find(':').unwrap_or(0);
                let colon_idx = leading_ws + colon_rel;
                let existing = line[colon_idx + 1..].trim();
                if !existing.is_empty() && existing != "[REDACTED]" {
                    return (format!("{}: [REDACTED]", &line[..colon_idx]), 1);
                }
                return (line.to_string(), 0);
            }
        }
    }

    let mut out = String::with_capacity(line.len());
    let mut idx = 0usize;
    let mut count = 0usize;

    while idx < line.len() {
        // Check CLI secret flag followed by whitespace (`--token abc`) or `=` (`--password=abc`).
        let mut cli_matched: Option<usize> = None;
        for flag in CLI_FLAGS {
            if lower[idx..].starts_with(flag) {
                let prev_ok = idx == 0
                    || line[..idx]
                        .chars()
                        .next_back()
                        .map(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '(' | '['))
                        .unwrap_or(true);
                if !prev_ok {
                    continue;
                }
                let after_flag = idx + flag.len();
                if line[after_flag..].starts_with('=') {
                    let after_eq = after_flag + 1;
                    let ws_len = line[after_eq..]
                        .bytes()
                        .take_while(|b| *b == b' ' || *b == b'\t')
                        .count();
                    if after_eq + ws_len < line.len() {
                        cli_matched = Some(after_eq + ws_len);
                        break;
                    }
                }
                let ws_len = line[after_flag..]
                    .bytes()
                    .take_while(|b| *b == b' ' || *b == b'\t')
                    .count();
                if ws_len > 0 && after_flag + ws_len < line.len() {
                    cli_matched = Some(after_flag + ws_len);
                    break;
                }
            }
        }
        if let Some(val_pos) = cli_matched {
            out.push_str(&line[idx..val_pos]);
            let (next_idx, replaced) = redact_value_at(&mut out, line, val_pos);
            if replaced {
                count += 1;
            }
            idx = next_idx;
            continue;
        }

        // Check bare `Bearer <token>`.
        if lower[idx..].starts_with("bearer ") {
            let prev_ok = idx == 0
                || line[..idx]
                    .chars()
                    .next_back()
                    .map(|c| !c.is_ascii_alphanumeric() && c != '_')
                    .unwrap_or(true);
            if prev_ok {
                let after_kw = idx + 7;
                let ws_len = line[after_kw..]
                    .bytes()
                    .take_while(|b| *b == b' ' || *b == b'\t')
                    .count();
                let tok_start = after_kw + ws_len;
                let tok_len = line[tok_start..]
                    .bytes()
                    .take_while(|b| {
                        b.is_ascii_alphanumeric() || matches!(*b, b'.' | b'_' | b'-' | b'+' | b'/' | b'=')
                    })
                    .count();
                let tok = &line[tok_start..tok_start + tok_len];
                if tok_len >= 8 && tok != "[REDACTED]" {
                    out.push_str(&line[idx..tok_start]);
                    out.push_str("[REDACTED]");
                    idx = tok_start + tok_len;
                    count += 1;
                    continue;
                }
            }
        }

        // Check KV, env-var (`DB_PASSWORD=x`), camelCase (`"accessToken":"x"`),
        // and JSON-style quoted keys (`"token": "x"`, `'api-key': 'x'`).
        let mut matched_kv: Option<(usize, &str)> = None;
        for key in KV_KEYS {
            if lower[idx..].starts_with(key) {
                let prev_ok = match line[..idx].chars().next_back() {
                    None => true,
                    Some(c) if !c.is_ascii_alphanumeric() => true,
                    Some(c) if c.is_ascii_lowercase() => line[idx..]
                        .chars()
                        .next()
                        .map(|n| n.is_ascii_uppercase())
                        .unwrap_or(false),
                    _ => false,
                };
                if !prev_ok {
                    continue;
                }
                let mut cursor = idx + key.len();
                // Allow optional closing quote for JSON/JS object keys: `"password": "..."`.
                if let Some(q) = line[cursor..].chars().next() {
                    if q == '"' || q == '\'' {
                        cursor += 1;
                    }
                }
                let ws_len = line[cursor..]
                    .bytes()
                    .take_while(|b| *b == b' ' || *b == b'\t')
                    .count();
                let delim_idx = cursor + ws_len;
                if let Some(delim) = line[delim_idx..].chars().next() {
                    if delim == '=' || delim == ':' {
                        matched_kv = Some((delim_idx, *key));
                        break;
                    }
                }
            }
        }

        if let Some((delim_idx, matched_key)) = matched_kv {
            let value_start = delim_idx + 1;
            out.push_str(&line[idx..value_start]);
            let ws_after = line[value_start..]
                .bytes()
                .take_while(|b| *b == b' ' || *b == b'\t')
                .count();
            out.push_str(&line[value_start..value_start + ws_after]);
            let val_pos = value_start + ws_after;
            let (next_idx, replaced) = match matched_key {
                "authorization" | "proxy-authorization" => {
                    redact_auth_value_at(&mut out, line, val_pos)
                }
                "cookie" | "set-cookie" => redact_cookie_value_at(&mut out, line, val_pos),
                _ => redact_value_at(&mut out, line, val_pos),
            };
            if replaced {
                count += 1;
            }
            idx = next_idx;
        } else {
            let ch = line[idx..].chars().next().unwrap();
            out.push(ch);
            idx += ch.len_utf8();
        }
    }

    (out, count)
}

fn redact_auth_value_at(out: &mut String, line: &str, val_pos: usize) -> (usize, bool) {
    let rest = &line[val_pos..];
    if rest.starts_with('"') || rest.starts_with('\'') {
        return redact_value_at(out, line, val_pos);
    }
    let end_offset = rest
        .find([',', ';', ')', ']', '}'])
        .unwrap_or(rest.len());
    let slice = rest[..end_offset].trim_end();
    if slice.is_empty() || slice == "[REDACTED]" {
        out.push_str(&rest[..end_offset]);
        return (val_pos + end_offset, false);
    }
    let lower_slice = slice.to_ascii_lowercase();
    let has_scheme = ["bearer ", "basic ", "digest ", "token "]
        .iter()
        .any(|p| lower_slice.starts_with(p));
    if has_scheme {
        out.push_str("[REDACTED]");
        let trailing_ws = rest[..end_offset].len() - slice.len();
        out.push_str(&rest[slice.len()..slice.len() + trailing_ws]);
        (val_pos + end_offset, true)
    } else {
        redact_value_at(out, line, val_pos)
    }
}

fn redact_cookie_value_at(out: &mut String, line: &str, val_pos: usize) -> (usize, bool) {
    let rest = &line[val_pos..];
    if rest.starts_with('"') || rest.starts_with('\'') {
        return redact_value_at(out, line, val_pos);
    }
    let end_offset = rest
        .find([')', ']', '}'])
        .unwrap_or(rest.len());
    let slice = rest[..end_offset].trim_end();
    if slice.is_empty() || slice == "[REDACTED]" {
        out.push_str(&rest[..end_offset]);
        return (val_pos + end_offset, false);
    }
    out.push_str("[REDACTED]");
    let trailing_ws = rest[..end_offset].len() - slice.len();
    out.push_str(&rest[slice.len()..slice.len() + trailing_ws]);
    (val_pos + end_offset, true)
}

fn redact_value_at(out: &mut String, line: &str, val_pos: usize) -> (usize, bool) {
    let rest = &line[val_pos..];
    let (quote_ch, inner_rest) = match rest.chars().next() {
        Some('"') => (Some('"'), &rest[1..]),
        Some('\'') => (Some('\''), &rest[1..]),
        _ => (None, rest),
    };

    let end_offset = if let Some(q) = quote_ch {
        inner_rest.find(q).unwrap_or(inner_rest.len())
    } else {
        inner_rest
            .find(|c: char| {
                c.is_whitespace() || matches!(c, '&' | ',' | ';' | ')' | ']' | '}')
            })
            .unwrap_or(inner_rest.len())
    };

    let val = &inner_rest[..end_offset];
    if !val.is_empty() && val != "[REDACTED]" {
        if let Some(q) = quote_ch {
            out.push(q);
            out.push_str("[REDACTED]");
            if inner_rest.len() > end_offset {
                out.push(q);
                (val_pos + 1 + end_offset + 1, true)
            } else {
                (val_pos + 1 + end_offset, true)
            }
        } else {
            out.push_str("[REDACTED]");
            (val_pos + end_offset, true)
        }
    } else if quote_ch.is_some() {
        let consumed = (1 + end_offset + usize::from(inner_rest.len() > end_offset))
            .min(line.len() - val_pos);
        out.push_str(&line[val_pos..val_pos + consumed]);
        (val_pos + consumed, false)
    } else {
        out.push_str(val);
        (val_pos + end_offset, false)
    }
}

fn redact_token_prefix(input: &str, prefix: &str, min_tail: usize) -> (String, usize) {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    let mut count = 0usize;

    while let Some(pos) = rest.find(prefix) {
        let prev_ok = pos == 0
            || rest[..pos]
                .chars()
                .next_back()
                .map(|c| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
                .unwrap_or(true);
        let after = &rest[pos + prefix.len()..];
        let tail_len = after
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
            .count();

        if prev_ok && tail_len >= min_tail && &after[..tail_len] != "[REDACTED]" {
            out.push_str(&rest[..pos]);
            out.push_str(prefix);
            out.push_str("[REDACTED]");
            rest = &after[tail_len..];
            count += 1;
        } else {
            let advance = pos + prefix.len();
            out.push_str(&rest[..advance]);
            rest = &rest[advance..];
        }
    }
    out.push_str(rest);
    (out, count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn maps_platform_labels_to_issue_template_options() {
        assert_eq!(
            detect_platform_label("macos", "aarch64"),
            "macOS (Apple Silicon / arm64)"
        );
        assert_eq!(
            detect_platform_label("macos", "x86_64"),
            "macOS (Intel / x64)"
        );
        assert_eq!(detect_platform_label("windows", "x86_64"), "Windows (x64)");
        assert_eq!(detect_platform_label("linux", "x86_64"), "Linux (x64)");
    }

    #[test]
    fn normalizes_issue_title() {
        assert_eq!(normalize_issue_title("同步失败", None), "fix: 同步失败");
        assert_eq!(
            normalize_issue_title("fix: 已有前缀", None),
            "fix: 已有前缀"
        );
        assert_eq!(
            normalize_issue_title("", Some("连接 kitbard 超时\n详情")),
            "fix: 连接 kitbard 超时"
        );
        assert_eq!(normalize_issue_title("", None), "fix: Kitbar 客户端异常反馈");
    }

    #[test]
    fn redacts_paths_headers_kv_and_tokens() {
        let sample = concat!(
            "KITBAR_HOME=/Users/alice/.kitbar\n",
            "other=/home/bob/work/app\n",
            "win=C:\\Users\\charlie\\AppData\\Local\\Kitbar\n",
            "Authorization: Bearer super_secret_token_value\n",
            "url=https://example.com/api?token=abc123def&mode=fast\n",
            "password=\"hunter2\"\n",
            "ghp_1234567890abcdef123456\n",
            "disk-usage=42%\n",
        );
        let (out, count) =
            redact_sensitive_text(sample, Some("/Users/alice"), Some("/Users/alice/.kitbar"));
        assert!(count >= 6, "expected >=6 redactions, got {count}: {out}");
        assert!(!out.contains("alice"));
        assert!(!out.contains("bob"));
        assert!(!out.contains("charlie"));
        assert!(!out.contains("super_secret_token_value"));
        assert!(!out.contains("abc123def"));
        assert!(!out.contains("hunter2"));
        assert!(!out.contains("1234567890abcdef123456"));
        assert!(out.contains("KITBAR_HOME=~/.kitbar"));
        assert!(out.contains("Authorization: [REDACTED]"));
        assert!(out.contains("token=[REDACTED]&mode=fast"));
        assert!(out.contains("password=\"[REDACTED]\""));
        assert!(out.contains("ghp_[REDACTED]"));
        assert!(out.contains("disk-usage=42%"));
    }

    #[test]
    fn redacts_json_bearer_cli_userinfo_hyphenated_and_path_boundaries() {
        let sample = concat!(
            r#"{"password": "json_secret", "token":"tok_abc", "authorization":"Bearer eyJhbGciOiJIUzI1NiJ9.payload.sig"}"#,
            "\n",
            "error sending Bearer standalone_token_12345\n",
            "cmd --token cli_tok_value --password=cli_pw_value --api-key cli_key_value\n",
            "proxy=https://alice:s3cr3t@proxy.internal:8443/v1\n",
            "x-api-key=hyphen_key_value api-key=\"quoted_hyphen_val\"\n",
            "other_home=/Users/alicesmith/work\n",
        );
        let (out, count) = redact_sensitive_text(sample, Some("/Users/alice"), None);
        assert!(count >= 9, "expected >=9 redactions, got {count}: {out}");
        assert!(!out.contains("json_secret"));
        assert!(!out.contains("tok_abc"));
        assert!(!out.contains("eyJhbGciOiJIUzI1NiJ9"));
        assert!(!out.contains("standalone_token_12345"));
        assert!(!out.contains("cli_tok_value"));
        assert!(!out.contains("cli_pw_value"));
        assert!(!out.contains("cli_key_value"));
        assert!(!out.contains("s3cr3t"));
        assert!(!out.contains("hyphen_key_value"));
        assert!(!out.contains("quoted_hyphen_val"));
        assert!(out.contains("Bearer [REDACTED]"));
        assert!(out.contains("https://[REDACTED]@proxy.internal:8443/v1"));
        assert!(out.contains("x-api-key=[REDACTED]"));
        assert!(out.contains("api-key=\"[REDACTED]\""));
        assert!(out.contains("/Users/<user>/work"));
        assert!(!out.contains("~smith"));
    }

    #[test]
    fn redacts_env_vars_camelcase_midline_auth_pem_and_custom_home_boundaries() {
        let sample = concat!(
            "DB_PASSWORD=hunter2_db\n",
            "STRIPE_API_KEY=sk_live_fake_stripe_value\n",
            "AWS_SECRET_ACCESS_KEY=aws_fake_secret_key\n",
            "GITHUB_TOKEN=custom_non_ghp_token_value\n",
            r#"{"accessToken":"camel_access_val","refreshToken":"camel_refresh_val","clientSecret":"camel_secret_val"}"#,
            "\n",
            "[DEBUG] Authorization: Bearer mid_line_bearer_tok_999\n",
            "headers: Authorization: Basic dXNlcjpwYXNz, trace=ok\n",
            "ctx Cookie: session=sess123; csrf=abc456\n",
            "max_tokens=100 token_count=5\n",
            "user@/data/alice/project\n",
            "-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEAsecretdata\n-----END RSA PRIVATE KEY-----\n",
        );
        let (out, count) = redact_sensitive_text(sample, Some("/data/alice"), None);
        assert!(count >= 12, "expected >=12 redactions, got {count}: {out}");
        assert!(!out.contains("hunter2_db"));
        assert!(!out.contains("sk_live_fake_stripe_value"));
        assert!(!out.contains("aws_fake_secret_key"));
        assert!(!out.contains("custom_non_ghp_token_value"));
        assert!(!out.contains("camel_access_val"));
        assert!(!out.contains("camel_refresh_val"));
        assert!(!out.contains("camel_secret_val"));
        assert!(!out.contains("mid_line_bearer_tok_999"));
        assert!(!out.contains("dXNlcjpwYXNz"));
        assert!(!out.contains("sess123"));
        assert!(!out.contains("abc456"));
        assert!(!out.contains("MIIEowIBAAKCAQEAsecretdata"));
        assert!(out.contains("max_tokens=100 token_count=5"));
        assert!(out.contains("trace=ok"));
        assert!(out.contains("user@~/project"));
        assert!(out.contains("[REDACTED_PRIVATE_KEY]"));
    }

    #[test]
    fn builds_prefilled_url_and_truncates_logs_and_oversized_fields() {
        let (url, truncated) = build_github_issue_url(
            DEFAULT_GITHUB_REPO_URL,
            "fix: 测试",
            "macOS (Apple Silicon / arm64)",
            "v0.1.2",
            "1. 打开",
            "报错",
            "short log line",
            MAX_ISSUE_URL_LEN,
        );
        assert!(!truncated);
        assert!(url.starts_with("https://github.com/IECOI/kitbar/issues/new?"));
        assert!(url.contains("template=bug_report.yml"));
        assert!(url.contains("labels=bug"));
        assert!(url.contains("platform="));
        assert!(url.contains("version=v0.1.2"));

        let huge_logs = "错误日志中文内容 1234567890\n".repeat(1200);
        let (trimmed_url, was_truncated) = build_github_issue_url(
            DEFAULT_GITHUB_REPO_URL,
            "fix: 大日志测试",
            "Linux (x64)",
            "v0.1.2",
            "1. 复现",
            "崩溃",
            &huge_logs,
            MAX_ISSUE_URL_LEN,
        );
        assert!(was_truncated);
        assert!(
            trimmed_url.len() <= MAX_ISSUE_URL_LEN,
            "url len {} exceeded {}",
            trimmed_url.len(),
            MAX_ISSUE_URL_LEN
        );
        assert!(Url::parse(&trimmed_url).is_ok());

        let huge_steps = "步骤中文内容 abcdefghij\n".repeat(800);
        let huge_expected = "期望与实际结果中文内容\n".repeat(800);
        let (shrunk_url, fields_truncated) = build_github_issue_url(
            DEFAULT_GITHUB_REPO_URL,
            &"标题很长".repeat(100),
            "Windows (x64)",
            "v0.1.2",
            &huge_steps,
            &huge_expected,
            "some log",
            MAX_ISSUE_URL_LEN,
        );
        assert!(fields_truncated);
        assert!(
            shrunk_url.len() <= MAX_ISSUE_URL_LEN,
            "shrunk url len {} exceeded {}",
            shrunk_url.len(),
            MAX_ISSUE_URL_LEN
        );
        assert!(Url::parse(&shrunk_url).is_ok());
    }

    #[test]
    fn escapes_markdown_fence_when_logs_contain_backticks() {
        let md = format_full_markdown(
            "fix: test",
            "Linux (x64)",
            "v0.1.2",
            "1. open",
            "fail",
            "before\n```json\n{\"a\":1}\n```\nafter",
        );
        assert!(md.contains("````text\n"));
        assert!(md.contains("\n````\n"));
    }

    #[test]
    fn reads_tail_of_log_file_with_utf8_and_invalid_bytes() {
        let dir =
            std::env::temp_dir().join(format!("kitbar-bug-report-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file_path = dir.join("kitbard.log.2026-12-22");
        let mut f = File::create(&file_path).unwrap();
        for i in 1..=9 {
            writeln!(f, "line {i} 日志消息").unwrap();
        }
        f.write_all(b"line 10 \xff\xfe bad utf8\n").unwrap();
        drop(f);

        let (name, tail) = read_latest_daemon_log(&dir, 3).unwrap();
        assert_eq!(name, "kitbard.log.2026-12-22");
        assert!(tail.starts_with("line 8 日志消息\nline 9 日志消息\nline 10 "));
        assert!(tail.contains("bad utf8"));

        let _ = fs::remove_dir_all(&dir);
    }
}
