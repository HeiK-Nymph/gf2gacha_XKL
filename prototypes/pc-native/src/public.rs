use crate::Result;
use serde_json::{json, Value};
use std::{ffi::c_void, ptr::null, ptr::null_mut};
type H = *mut c_void;
#[link(name = "winhttp")]
extern "system" {
    fn WinHttpOpen(
        agent: *const u16,
        access: u32,
        proxy: *const u16,
        bypass: *const u16,
        flags: u32,
    ) -> H;
    fn WinHttpSetTimeouts(h: H, resolve: i32, connect: i32, send: i32, read: i32) -> i32;
    fn WinHttpConnect(h: H, name: *const u16, port: u16, reserved: u32) -> H;
    fn WinHttpOpenRequest(
        h: H,
        verb: *const u16,
        path: *const u16,
        v: *const u16,
        r: *const u16,
        a: *const *const u16,
        flags: u32,
    ) -> H;
    fn WinHttpSendRequest(
        h: H,
        headers: *const u16,
        n: u32,
        data: H,
        len: u32,
        total: u32,
        context: usize,
    ) -> i32;
    fn WinHttpReceiveResponse(h: H, reserved: H) -> i32;
    fn WinHttpQueryHeaders(
        h: H,
        info: u32,
        name: *const u16,
        buf: H,
        len: *mut u32,
        index: *mut u32,
    ) -> i32;
    fn WinHttpReadData(h: H, data: H, n: u32, read: *mut u32) -> i32;
    fn WinHttpCloseHandle(h: H) -> i32;
}
struct Handle(H);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}
fn handle(h: H) -> Result<Handle> {
    if h.is_null() {
        Err(std::io::Error::last_os_error().into())
    } else {
        Ok(Handle(h))
    }
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
// Fixed public metadata endpoints only. No account data or cookies.
fn fetch(path: &str) -> Result<Value> {
    unsafe {
        let session = handle(WinHttpOpen(wide("XKL/2").as_ptr(), 1, null(), null(), 0))?;
        WinHttpSetTimeouts(session.0, 3000, 3000, 3000, 5000);
        let host = handle(WinHttpConnect(
            session.0,
            wide("r2.gf2gacha-xkl.uk").as_ptr(),
            443,
            0,
        ))?;
        let req = handle(WinHttpOpenRequest(
            host.0,
            null(),
            wide(path).as_ptr(),
            null(),
            null(),
            null(),
            0x00800000,
        ))?;
        if WinHttpSendRequest(req.0, null(), 0, null_mut(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(req.0, null_mut()) == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        let mut status = 0u32;
        let mut length = 4u32;
        // WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER
        if WinHttpQueryHeaders(
            req.0,
            19 | 0x20000000,
            null(),
            (&mut status as *mut u32).cast(),
            &mut length,
            null_mut(),
        ) == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        if status != 200 {
            return Err(format!("元数据请求失败 HTTP {status}").into());
        }
        let mut bytes = Vec::new();
        loop {
            let mut buf = [0u8; 8192];
            let mut n = 0;
            if WinHttpReadData(req.0, buf.as_mut_ptr().cast(), 8192, &mut n) == 0 {
                return Err(std::io::Error::last_os_error().into());
            }
            if n == 0 {
                break;
            }
            bytes.extend_from_slice(&buf[..n as usize]);
            if bytes.len() > 1024 * 1024 {
                return Err("元数据超过 1 MiB".into());
            }
        }
        Ok(serde_json::from_slice(&bytes)?)
    }
}
const BASE_URL: &str = "https://r2.gf2gacha-xkl.uk";
const MAX_IMAGES: usize = 6;

fn as_int(value: &Value) -> i64 {
    match value {
        Value::Number(n) => n.as_i64().or_else(|| n.as_u64().map(|v| v as i64)).unwrap_or(0),
        Value::String(s) => s.trim().parse::<i64>().unwrap_or(0),
        _ => 0,
    }
}

fn is_active(value: Option<&Value>) -> bool {
    match value {
        None => true,
        Some(Value::Null) => false,
        Some(Value::Bool(v)) => *v,
        Some(Value::Number(n)) => n.as_i64().map(|v| v != 0).unwrap_or(false),
        Some(Value::String(s)) => !matches!(
            s.trim().to_ascii_lowercase().as_str(),
            "0" | "false" | "no" | "off"
        ),
        _ => false,
    }
}

fn normalize_image_url(raw: &str) -> String {
    let value = raw.trim();
    if value.is_empty() {
        return String::new();
    }
    if let Some(index) = value.find("://") {
        let scheme = value[..index].to_ascii_lowercase();
        let rest = &value[index + 3..];
        let host = rest.split('/').next().unwrap_or("");
        if matches!(scheme.as_str(), "http" | "https") && !host.is_empty() {
            return value.to_string();
        }
        return String::new();
    }
    if value.contains(':') {
        return String::new();
    }
    let path = value.trim_start_matches('/');
    if path.starts_with("announcements/") {
        format!("{BASE_URL}/{path}")
    } else {
        format!("{BASE_URL}/announcements/{path}")
    }
}

fn parse_feed(payload: &Value, now: i64) -> Value {
    let mut items: Vec<Value> = Vec::new();
    if let Some(raw_items) = payload["announcements"].as_array() {
        for raw in raw_items {
            if !raw.is_object() {
                continue;
            }
            if !is_active(raw.get("active")) {
                continue;
            }
            let id = raw["id"].as_str().unwrap_or("").trim().to_string();
            let title = raw["title"].as_str().unwrap_or("").trim().to_string();
            let body = raw["body"].as_str().unwrap_or("").trim().to_string();
            if id.is_empty() || title.is_empty() {
                continue;
            }
            let expires_at = as_int(&raw["expires_at"]);
            if expires_at > 0 && expires_at <= now {
                continue;
            }
            let mut images: Vec<Value> = Vec::new();
            if let Some(raw_images) = raw["images"].as_array() {
                for image in raw_images {
                    if let Some(text) = image.as_str() {
                        let normalized = normalize_image_url(text);
                        if !normalized.is_empty() {
                            images.push(Value::String(normalized));
                            if images.len() >= MAX_IMAGES {
                                break;
                            }
                        }
                    }
                }
            }
            if body.is_empty() && images.is_empty() {
                continue;
            }
            let published_at = as_int(&raw["published_at"]);
            items.push(json!({
                "id": id,
                "title": title,
                "body": body,
                "images": images,
                "published_at": published_at,
                "expires_at": expires_at,
            }));
        }
    }
    items.sort_by(|a, b| {
        let ka = (as_int(&a["published_at"]), a["id"].as_str().unwrap_or(""));
        let kb = (as_int(&b["published_at"]), b["id"].as_str().unwrap_or(""));
        kb.cmp(&ka)
    });
    let latest = items.into_iter().next().unwrap_or(Value::Null);
    latest
}

pub fn announcement(seen: &str) -> Result<Value> {
    let payload = fetch("/announcements/manifest.json")?;
    let latest = parse_feed(&payload, chrono::Utc::now().timestamp());
    let unread = !latest.is_null() && latest["id"].as_str().unwrap_or("") != seen;
    Ok(json!({
        "status": "success",
        "announcement": latest,
        "unread": unread,
        "stale": false,
        "cached": false,
        "warning": "",
    }))
}

pub fn version() -> Result<Value> {
    let v = fetch("/version.json")?;
    let remote = v["current_version"].as_str().ok_or("版本清单无效")?;
    let current = env!("CARGO_PKG_VERSION");
    Ok(
        json!({"status":"success","current_version":current,"latest_version":remote,
        "has_update":is_newer(current,remote)?,"notes":v["update_info"]}),
    )
}

fn is_newer(current: &str, remote: &str) -> Result<bool> {
    let current = semver::Version::parse(current)?;
    let remote = semver::Version::parse(remote)?;
    Ok((!current.pre.is_empty() || remote.pre.is_empty())
        && remote.cmp_precedence(&current).is_gt())
}

#[test]
fn announcement_normalizes_relative_images_and_filters() {
    let feed = json!({
        "schema": 1,
        "updated_at": 1792694603,
        "announcements": [
            {
                "id": "old", "active": "false", "title": "隐藏公告", "body": "x",
                "images": [], "published_at": 100, "expires_at": 0
            },
            {
                "id": "expired", "active": true, "title": "过期公告", "body": "x",
                "images": [], "published_at": 200, "expires_at": 1000
            },
            {
                "id": "2026-10-23-wechat-miniapp-launch", "active": true,
                "title": "「夏克里助手」微信小程序正式上线", "body": "",
                "images": [
                    "images/announcement-wechat-miniapp-launch.png",
                    "/images/announcement-wechat-miniapp-card.jpg",
                    "https://r2.gf2gacha-xkl.uk/announcements/images/absolute.png",
                    "javascript:alert(1)"
                ],
                "published_at": 1792694603, "expires_at": 0
            }
        ]
    });
    let latest = parse_feed(&feed, 1792695000);
    assert_eq!(latest["id"], "2026-10-23-wechat-miniapp-launch");
    assert_eq!(latest["body"], "");
    assert_eq!(
        latest["images"],
        json!([
            "https://r2.gf2gacha-xkl.uk/announcements/images/announcement-wechat-miniapp-launch.png",
            "https://r2.gf2gacha-xkl.uk/announcements/images/announcement-wechat-miniapp-card.jpg",
            "https://r2.gf2gacha-xkl.uk/announcements/images/absolute.png"
        ])
    );
    assert_eq!(latest["published_at"], 1792694603);
    let expired = json!({"announcements": [{
        "id": "expired", "active": true, "title": "过期", "body": "x",
        "images": [], "published_at": 1, "expires_at": 100
    }]});
    assert!(parse_feed(&expired, 200).is_null());
}

#[test]
fn version_channels() {
    for (local, remote, want) in [
        ("2.0.0-beta.4", "2.0.0-beta.10", true),
        ("2.0.0-beta.4", "2.0.0-rc.1", true),
        ("2.0.0-rc.1", "2.0.0", true),
        ("2.0.0", "2.0.0", false),
        ("2.0.0", "2.0.0+build.2", false),
        ("2.0.0", "2.0.1-beta.1", false),
        ("2.0.0", "2.0.1", true),
        ("2.0.0-beta.4", "1.1.18", false),
    ] {
        assert_eq!(is_newer(local, remote).unwrap(), want);
    }
    assert!(is_newer("2.0.0", "2.bad.5").is_err());
}
