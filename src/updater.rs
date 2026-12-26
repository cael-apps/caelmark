use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const REPO_OWNER: &str = "cael-apps";
pub const REPO_NAME: &str = "caelmark";
pub const REPO_URL: &str = "https://github.com/cael-apps/caelmark";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

const MAX_RESPONSE_BYTES: usize = 512 * 1024;
pub const SUCCESS_COOLDOWN: Duration = Duration::from_secs(300);
pub const ERROR_COOLDOWN: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Serialize)]
pub struct UpdateCheckResult {
    pub status: &'static str,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub release_url: Option<String>,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_after_secs: Option<u64>,
}

struct CachedEntry {
    result: UpdateCheckResult,
    expires_at: Instant,
}

#[derive(Default)]
struct ThrottleState {
    in_flight: HashSet<String>,
    cache: HashMap<String, CachedEntry>,
}

#[derive(Default)]
pub(crate) struct UpdateThrottle {
    state: Mutex<ThrottleState>,
}

struct InFlightGuard<'a> {
    throttle: &'a UpdateThrottle,
    key: String,
    active: bool,
}

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        if self.active {
            let mut st = self
                .throttle
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            st.in_flight.remove(&self.key);
        }
    }
}

impl UpdateThrottle {
    pub(crate) fn check_with_throttle<F>(
        &self,
        key: &str,
        current_version: &str,
        now: Instant,
        fetch: F,
    ) -> UpdateCheckResult
    where
        F: FnOnce() -> UpdateCheckResult,
    {
        {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(entry) = st.cache.get(key) {
                if entry.expires_at > now {
                    let mut res = entry.result.clone();
                    res.retry_after_secs = Some(
                        entry
                            .expires_at
                            .saturating_duration_since(now)
                            .as_secs()
                            .max(1),
                    );
                    return res;
                }
            }
            if !st.in_flight.insert(key.to_string()) {
                return UpdateCheckResult {
                    status: "in_progress",
                    current_version: current_version.to_string(),
                    latest_version: None,
                    release_url: None,
                    message: "Update check already in progress…".to_string(),
                    retry_after_secs: Some(5),
                };
            }
        }

        let mut guard = InFlightGuard {
            throttle: self,
            key: key.to_string(),
            active: true,
        };

        let mut result = fetch();

        let ttl = match result.status {
            "up_to_date" | "update_available" => Some(SUCCESS_COOLDOWN),
            "error" => Some(ERROR_COOLDOWN),
            _ => None,
        };

        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ttl) = ttl {
            result.retry_after_secs = Some(ttl.as_secs());
            st.cache.insert(
                key.to_string(),
                CachedEntry {
                    result: result.clone(),
                    expires_at: now + ttl,
                },
            );
        }
        st.in_flight.remove(key);
        guard.active = false;
        result
    }
}

fn global_throttle() -> &'static UpdateThrottle {
    static GLOBAL: OnceLock<UpdateThrottle> = OnceLock::new();
    GLOBAL.get_or_init(UpdateThrottle::default)
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: Option<String>,
    html_url: Option<String>,
}

pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64, bool)> {
    let trimmed = raw.trim();
    let no_v = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let (core, is_prerelease) = match no_v.split_once('-') {
        Some((c, _pre)) => (c, true),
        None => (no_v, false),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch, is_prerelease))
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    let Some((cmaj, cmin, cpat, cpre)) = parse_semver(current) else {
        return false;
    };
    let Some((lmaj, lmin, lpat, lpre)) = parse_semver(latest) else {
        return false;
    };
    (lmaj, lmin, lpat, !lpre) > (cmaj, cmin, cpat, !cpre)
}

pub fn parse_github_release_json(body: &str, current_version: &str) -> UpdateCheckResult {
    let Ok(rel) = serde_json::from_str::<GitHubRelease>(body) else {
        return UpdateCheckResult {
            status: "error",
            current_version: current_version.to_string(),
            latest_version: None,
            release_url: None,
            message: "Received unexpected response format from GitHub.".to_string(),
            retry_after_secs: None,
        };
    };

    let Some(tag) = rel.tag_name.filter(|t| !t.trim().is_empty()) else {
        return UpdateCheckResult {
            status: "error",
            current_version: current_version.to_string(),
            latest_version: None,
            release_url: None,
            message: "Latest release tag was missing in GitHub response.".to_string(),
            retry_after_secs: None,
        };
    };

    let release_url = rel
        .html_url
        .filter(|u| u.starts_with("https://github.com/cael-apps/caelmark/"));

    if is_newer_version(current_version, &tag) {
        UpdateCheckResult {
            status: "update_available",
            current_version: current_version.to_string(),
            latest_version: Some(tag.clone()),
            release_url,
            message: format!("Update available: {tag} (current: v{current_version})."),
            retry_after_secs: None,
        }
    } else {
        UpdateCheckResult {
            status: "up_to_date",
            current_version: current_version.to_string(),
            latest_version: Some(tag),
            release_url,
            message: format!("You are up to date (v{current_version})."),
            retry_after_secs: None,
        }
    }
}

#[cfg(target_os = "windows")]
fn fetch_https_json(host: &str, path: &str) -> Result<String, String> {
    use crate::util::to_wide_null;
    use std::ffi::c_void;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
        WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
        WinHttpSendRequest, WinHttpSetTimeouts, INTERNET_DEFAULT_HTTPS_PORT,
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
        WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    };

    struct WinHttpHandle(*mut c_void);

    impl Drop for WinHttpHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    let ua = to_wide_null(&format!("CaelMark/{CURRENT_VERSION}"));
    let mut raw_session = unsafe {
        WinHttpOpen(
            PCWSTR(ua.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    };
    if raw_session.is_null() {
        raw_session = unsafe {
            WinHttpOpen(
                PCWSTR(ua.as_ptr()),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            )
        };
    }
    if raw_session.is_null() {
        return Err("Unable to initialize WinHTTP session.".to_string());
    }
    let session = WinHttpHandle(raw_session);

    let _ = unsafe { WinHttpSetTimeouts(session.0, 5000, 5000, 5000, 8000) };

    let host_w = to_wide_null(host);
    let raw_conn = unsafe {
        WinHttpConnect(
            session.0,
            PCWSTR(host_w.as_ptr()),
            INTERNET_DEFAULT_HTTPS_PORT,
            0,
        )
    };
    if raw_conn.is_null() {
        return Err("Could not connect to GitHub API.".to_string());
    }
    let conn = WinHttpHandle(raw_conn);

    let path_w = to_wide_null(path);
    let raw_req = unsafe {
        WinHttpOpenRequest(
            conn.0,
            w!("GET"),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        )
    };
    if raw_req.is_null() {
        return Err("Could not open HTTPS request.".to_string());
    }
    let req = WinHttpHandle(raw_req);

    let headers: Vec<u16> = "Accept: application/vnd.github+json\r\n"
        .encode_utf16()
        .collect();
    unsafe {
        WinHttpSendRequest(req.0, Some(&headers), None, 0, 0, 0)
            .map_err(|_| "Network request failed (offline or blocked).".to_string())?;
        WinHttpReceiveResponse(req.0, std::ptr::null_mut())
            .map_err(|_| "No response received from GitHub.".to_string())?;
    }

    let mut status_code = 0u32;
    let mut len = std::mem::size_of::<u32>() as u32;
    let mut index = 0u32;
    unsafe {
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status_code as *mut u32 as *mut c_void),
            &mut len,
            &mut index,
        )
        .map_err(|_| "Failed to read HTTP response status.".to_string())?;
    }

    if status_code == 404 {
        return Err("No published GitHub releases found yet.".to_string());
    }
    if status_code == 403 {
        return Err("GitHub API rate limit reached; try again later.".to_string());
    }
    if status_code != 200 {
        return Err(format!("GitHub returned HTTP {status_code}."));
    }

    let mut body = Vec::new();
    while body.len() < MAX_RESPONSE_BYTES {
        let mut avail = 0u32;
        unsafe {
            WinHttpQueryDataAvailable(req.0, &mut avail)
                .map_err(|_| "Failed while reading response stream.".to_string())?;
        }
        if avail == 0 {
            break;
        }
        let to_read = (avail as usize).min(MAX_RESPONSE_BYTES - body.len());
        let mut chunk = vec![0u8; to_read];
        let mut read = 0u32;
        unsafe {
            WinHttpReadData(
                req.0,
                chunk.as_mut_ptr() as *mut c_void,
                to_read as u32,
                &mut read,
            )
            .map_err(|_| "Failed while reading response body.".to_string())?;
        }
        if read == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..read as usize]);
    }

    String::from_utf8(body).map_err(|_| "Response was not valid UTF-8.".to_string())
}

#[cfg(any(not(target_os = "windows"), test))]
pub(crate) fn parse_curl_response(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim_end_matches(['\r', '\n']);
    let (body, status_str) = match trimmed.rsplit_once('\n') {
        Some((b, s)) => (b, s.trim()),
        None => ("", trimmed.trim()),
    };
    let status_code = status_str
        .parse::<u16>()
        .map_err(|_| "Failed to read HTTP response status.".to_string())?;
    if status_code == 404 {
        return Err("No published GitHub releases found yet.".to_string());
    }
    if status_code == 403 {
        return Err("GitHub API rate limit reached; try again later.".to_string());
    }
    if status_code != 200 {
        return Err(format!("GitHub returned HTTP {status_code}."));
    }
    if body.len() > MAX_RESPONSE_BYTES {
        return Err("GitHub response exceeded size limit.".to_string());
    }
    Ok(body.to_string())
}

#[cfg(not(target_os = "windows"))]
fn fetch_https_json(host: &str, path: &str) -> Result<String, String> {
    use std::io::Read;
    use std::process::Stdio;
    let url = format!("https://{host}{path}");
    let max_size = MAX_RESPONSE_BYTES.to_string();
    let user_agent = format!("CaelMark/{CURRENT_VERSION}");
    let mut cmd = std::process::Command::new("curl");
    crate::util::scrub_child_env(&mut cmd);
    let mut child = cmd
        .args([
            "-sS",
            "--proto",
            "=https",
            "--tlsv1.2",
            "--connect-timeout",
            "5",
            "--max-time",
            "10",
            "--max-filesize",
            &max_size,
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            "X-GitHub-Api-Version: 2022-11-28",
            "-A",
            &user_agent,
            "-w",
            "\n%{http_code}",
            &url,
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Unable to run curl to check for updates.".to_string())?;

    // Bound stdout read strictly even when chunked transfer encoding omits Content-Length.
    let cap = (MAX_RESPONSE_BYTES + 64) as u64;
    let mut stdout_bytes = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        let _ = stdout.take(cap + 1).read_to_end(&mut stdout_bytes);
    }
    if stdout_bytes.len() as u64 > cap {
        let _ = child.kill();
        let _ = child.wait();
        return Err("GitHub response exceeded size limit.".to_string());
    }
    let status = child
        .wait()
        .map_err(|_| "Unable to wait for curl update check.".to_string())?;

    if !status.success() && stdout_bytes.is_empty() {
        return Err("Network request failed (offline or blocked).".to_string());
    }

    let text =
        String::from_utf8(stdout_bytes).map_err(|_| "Response was not valid UTF-8.".to_string())?;
    parse_curl_response(&text)
}

pub fn check_for_updates() -> UpdateCheckResult {
    check_for_updates_for(REPO_OWNER, REPO_NAME)
}

fn check_for_updates_for(owner: &str, repo: &str) -> UpdateCheckResult {
    if owner == "OWNER" {
        return UpdateCheckResult {
            status: "not_configured",
            current_version: CURRENT_VERSION.to_string(),
            latest_version: None,
            release_url: Some(REPO_URL.to_string()),
            message: "GitHub repository is not configured yet (update REPO_OWNER in src/updater.rs before public release).".to_string(),
            retry_after_secs: None,
        };
    }

    let key = format!("{owner}/{repo}/{CURRENT_VERSION}");
    let path = format!("/repos/{owner}/{repo}/releases/latest");
    global_throttle().check_with_throttle(&key, CURRENT_VERSION, Instant::now(), || {
        match fetch_https_json("api.github.com", &path) {
            Ok(body) => parse_github_release_json(&body, CURRENT_VERSION),
            Err(msg) => UpdateCheckResult {
                status: "error",
                current_version: CURRENT_VERSION.to_string(),
                latest_version: None,
                release_url: None,
                message: msg,
                retry_after_secs: None,
            },
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_semver_comparison() {
        assert!(is_newer_version("0.1.0", "v0.2.0"));
        assert!(is_newer_version("0.1.0", "0.1.1"));
        assert!(is_newer_version("0.1.0", "1.0.0"));
        assert!(is_newer_version("0.1.0-beta.1", "0.1.0"));
        assert!(!is_newer_version("0.1.0", "v0.1.0"));
        assert!(!is_newer_version("0.2.0", "v0.1.9"));
        assert!(!is_newer_version("0.1.0", "0.1.0-rc.1"));
        assert!(!is_newer_version("0.1.0", "not-a-version"));
    }

    #[test]
    fn test_parse_github_release_json_update_available_and_up_to_date() {
        let newer = r#"{"tag_name": "v0.2.0", "html_url": "https://github.com/cael-apps/caelmark/releases/tag/v0.2.0"}"#;
        let res = parse_github_release_json(newer, "0.1.0");
        assert_eq!(res.status, "update_available");
        assert_eq!(res.latest_version.as_deref(), Some("v0.2.0"));
        assert_eq!(
            res.release_url.as_deref(),
            Some("https://github.com/cael-apps/caelmark/releases/tag/v0.2.0")
        );

        let foreign = r#"{"tag_name": "v9.9.9", "html_url": "https://github.com/other/repo/releases/tag/v9.9.9"}"#;
        let res_foreign = parse_github_release_json(foreign, "0.1.0");
        assert_eq!(res_foreign.release_url, None);

        let same = r#"{"tag_name": "v0.1.0", "html_url": "https://github.com/cael-apps/caelmark/releases/tag/v0.1.0"}"#;
        let res_same = parse_github_release_json(same, "0.1.0");
        assert_eq!(res_same.status, "up_to_date");

        let bad = parse_github_release_json("{}", "0.1.0");
        assert_eq!(bad.status, "error");
    }

    #[test]
    fn test_check_for_updates_when_owner_placeholder_does_no_network() {
        let res = check_for_updates_for("OWNER", REPO_NAME);
        assert_eq!(res.status, "not_configured");
        assert_eq!(REPO_OWNER, "cael-apps");
        assert_eq!(REPO_NAME, "caelmark");
        assert_eq!(REPO_URL, "https://github.com/cael-apps/caelmark");
    }

    #[test]
    fn test_parse_curl_response_handles_status_codes() {
        assert_eq!(
            parse_curl_response("{\"tag_name\":\"v0.2.0\"}\n200").unwrap(),
            "{\"tag_name\":\"v0.2.0\"}"
        );
        assert!(parse_curl_response("not found\n404")
            .unwrap_err()
            .contains("No published"));
        assert!(parse_curl_response("rate limit\n403")
            .unwrap_err()
            .contains("rate limit"));
        assert!(parse_curl_response("err\n502").unwrap_err().contains("502"));
    }

    #[test]
    fn test_update_throttle_caches_success_and_expires() {
        let throttle = UpdateThrottle::default();
        let t0 = Instant::now();
        let mut calls = 0usize;

        let r1 = throttle.check_with_throttle("cael-apps/caelmark/0.12.0", "0.12.0", t0, || {
            calls += 1;
            UpdateCheckResult {
                status: "up_to_date",
                current_version: "0.12.0".to_string(),
                latest_version: Some("v0.12.0".to_string()),
                release_url: None,
                message: "ok".to_string(),
                retry_after_secs: None,
            }
        });
        assert_eq!(calls, 1);
        assert_eq!(r1.retry_after_secs, Some(300));

        let r2 = throttle.check_with_throttle(
            "cael-apps/caelmark/0.12.0",
            "0.12.0",
            t0 + Duration::from_secs(120),
            || {
                calls += 1;
                unreachable!("should serve cached success")
            },
        );
        assert_eq!(calls, 1);
        assert_eq!(r2.status, "up_to_date");
        assert_eq!(r2.retry_after_secs, Some(180));

        let r3 = throttle.check_with_throttle(
            "cael-apps/caelmark/0.12.0",
            "0.12.0",
            t0 + Duration::from_secs(301),
            || {
                calls += 1;
                UpdateCheckResult {
                    status: "up_to_date",
                    current_version: "0.12.0".to_string(),
                    latest_version: Some("v0.12.0".to_string()),
                    release_url: None,
                    message: "ok2".to_string(),
                    retry_after_secs: None,
                }
            },
        );
        assert_eq!(calls, 2);
        assert_eq!(r3.message, "ok2");
    }

    #[test]
    fn test_update_throttle_caches_errors_for_60s() {
        let throttle = UpdateThrottle::default();
        let t0 = Instant::now();
        let mut calls = 0usize;

        let r1 = throttle.check_with_throttle("cael-apps/caelmark/0.12.0", "0.12.0", t0, || {
            calls += 1;
            UpdateCheckResult {
                status: "error",
                current_version: "0.12.0".to_string(),
                latest_version: None,
                release_url: None,
                message: "offline".to_string(),
                retry_after_secs: None,
            }
        });
        assert_eq!(calls, 1);
        assert_eq!(r1.retry_after_secs, Some(60));

        let r2 = throttle.check_with_throttle(
            "cael-apps/caelmark/0.12.0",
            "0.12.0",
            t0 + Duration::from_secs(30),
            || {
                calls += 1;
                unreachable!("should serve cached error")
            },
        );
        assert_eq!(calls, 1);
        assert_eq!(r2.status, "error");
        assert_eq!(r2.retry_after_secs, Some(30));

        let _r3 = throttle.check_with_throttle(
            "cael-apps/caelmark/0.12.0",
            "0.12.0",
            t0 + Duration::from_secs(61),
            || {
                calls += 1;
                UpdateCheckResult {
                    status: "up_to_date",
                    current_version: "0.12.0".to_string(),
                    latest_version: Some("v0.12.0".to_string()),
                    release_url: None,
                    message: "recovered".to_string(),
                    retry_after_secs: None,
                }
            },
        );
        assert_eq!(calls, 2);
    }

    #[test]
    fn test_update_throttle_blocks_concurrent_inflight_and_recovers_from_panic() {
        let throttle = UpdateThrottle::default();
        let t0 = Instant::now();

        {
            let mut st = throttle.state.lock().unwrap();
            st.in_flight.insert("cael-apps/caelmark/0.12.0".to_string());
        }
        let r_busy =
            throttle.check_with_throttle("cael-apps/caelmark/0.12.0", "0.12.0", t0, || {
                unreachable!("should block while in flight")
            });
        assert_eq!(r_busy.status, "in_progress");
        assert_eq!(r_busy.retry_after_secs, Some(5));

        {
            let mut st = throttle.state.lock().unwrap();
            st.in_flight.remove("cael-apps/caelmark/0.12.0");
        }
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            throttle.check_with_throttle("cael-apps/caelmark/0.12.0", "0.12.0", t0, || {
                panic!("boom");
            })
        }));
        assert!(panicked.is_err());

        let r_after =
            throttle.check_with_throttle("cael-apps/caelmark/0.12.0", "0.12.0", t0, || {
                UpdateCheckResult {
                    status: "up_to_date",
                    current_version: "0.12.0".to_string(),
                    latest_version: Some("v0.12.0".to_string()),
                    release_url: None,
                    message: "after panic".to_string(),
                    retry_after_secs: None,
                }
            });
        assert_eq!(r_after.status, "up_to_date");
        assert_eq!(r_after.message, "after panic");
    }
}
