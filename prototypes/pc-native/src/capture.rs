use crate::exchange;
use serde_json::{json, Value};
use std::ffi::c_void;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const TARGET_DOMAIN: &str = "gf2-gacha-record.sunborngame.com";
pub const HINT_OPEN_GACHA_PAGE: &str =
    "请先打开游戏 → 进入「招募 · 访问详情」页面（进入这一页才会发出抽卡请求），再点『更新记录』。";
const STALE_AFTER_SECONDS: f64 = 30.0 * 60.0;

#[repr(C)]
struct DataBlob {
    cb: u32,
    data: *mut u8,
}

#[link(name = "crypt32")]
extern "system" {
    fn CryptProtectData(
        input: *const DataBlob,
        description: *const u16,
        entropy: *const DataBlob,
        reserved: *mut c_void,
        prompt: *const c_void,
        flags: u32,
        output: *mut DataBlob,
    ) -> i32;
    fn CryptUnprotectData(
        input: *const DataBlob,
        description: *mut *mut u16,
        entropy: *const DataBlob,
        reserved: *mut c_void,
        prompt: *const c_void,
        flags: u32,
        output: *mut DataBlob,
    ) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn LocalFree(h: *mut c_void) -> *mut c_void;
}

fn protect(data: &[u8]) -> std::io::Result<Vec<u8>> {
    let input = DataBlob {
        cb: data.len() as u32,
        data: data.as_ptr() as *mut u8,
    };
    let mut output = DataBlob {
        cb: 0,
        data: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptProtectData(
            &input,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null(),
            0x1,
            &mut output,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let bytes = unsafe { std::slice::from_raw_parts(output.data, output.cb as usize).to_vec() };
    unsafe {
        LocalFree(output.data as *mut c_void);
    }
    Ok(bytes)
}

fn unprotect(data: &[u8]) -> std::io::Result<Vec<u8>> {
    let input = DataBlob {
        cb: data.len() as u32,
        data: data.as_ptr() as *mut u8,
    };
    let mut output = DataBlob {
        cb: 0,
        data: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null(),
            0x1,
            &mut output,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let bytes = unsafe { std::slice::from_raw_parts(output.data, output.cb as usize).to_vec() };
    unsafe {
        LocalFree(output.data as *mut c_void);
    }
    Ok(bytes)
}

pub fn path(cache: &Path) -> PathBuf {
    cache.join("latest_request.dat")
}

pub fn header(data: &Value, name: &str) -> String {
    let Some(headers) = data.get("headers").and_then(Value::as_object) else {
        return String::new();
    };
    if let Some(v) = headers.get(name) {
        return value_text(v);
    }
    let lowered = name.to_ascii_lowercase();
    for (k, v) in headers {
        if k.to_ascii_lowercase() == lowered {
            return value_text(v);
        }
    }
    String::new()
}

fn value_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

pub fn has_authorization(data: &Value) -> bool {
    !header(data, "Authorization").trim().is_empty()
}

pub fn is_replayable(data: &Value) -> bool {
    if !data.is_object() || !has_authorization(data) {
        return false;
    }
    let body_ok = data
        .get("body")
        .and_then(Value::as_object)
        .is_some_and(|m| !m.is_empty());
    if !body_ok {
        return false;
    }
    match data.get("params") {
        None | Some(Value::Null) => true,
        Some(Value::Object(_)) => true,
        _ => false,
    }
}

pub fn load(cache: &Path) -> Option<Value> {
    let bytes = fs::read(path(cache)).ok()?;
    if bytes.is_empty() {
        return None;
    }
    let plain = unprotect(&bytes).ok()?;
    let value: Value = serde_json::from_slice(&plain).ok()?;
    value.is_object().then_some(value)
}

pub fn save(cache: &Path, data: &Value) -> std::result::Result<(), String> {
    if !data.is_object() {
        return Err("数据不是字典".into());
    }
    let mut payload = data.clone();
    let obj = payload.as_object_mut().ok_or("数据不是字典")?;
    obj.entry("headers").or_insert_with(|| json!({}));
    obj.entry("body").or_insert_with(|| json!({}));
    obj.entry("params").or_insert_with(|| json!({}));
    let now = SystemTime::now();
    let ts = now.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64();
    let local = chrono::Local::now();
    obj.insert(
        "captured_at".into(),
        json!(local.format("%Y-%m-%dT%H:%M:%S%:z").to_string()),
    );
    obj.insert("captured_ts".into(), json!(ts));
    obj.insert("capture_source".into(), json!("native-proxy"));
    let old = load(cache);
    if let Some(old) = old {
        if is_replayable(&old) && !is_replayable(&payload) {
            return Err("新请求不可重放（缺少 Authorization / body），保留已有的捕获".into());
        }
    }
    let plain = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
    let encrypted = protect(&plain).map_err(|e| e.to_string())?;
    fs::create_dir_all(cache).map_err(|e| e.to_string())?;
    exchange::atomic(&path(cache), &encrypted).map_err(|e| e.to_string())
}

pub fn clear(cache: &Path) {
    let _ = fs::remove_file(path(cache));
}

fn human_age(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    if s < 60 {
        format!("{s} 秒前")
    } else if s < 3600 {
        format!("{} 分钟前", s / 60)
    } else if s < 86400 {
        format!("{} 小时前", s / 3600)
    } else {
        format!("{} 天前", s / 86400)
    }
}

pub fn describe(cache: &Path) -> Value {
    let p = path(cache);
    let (exists, size) = match fs::metadata(&p) {
        Ok(m) => (true, m.len()),
        Err(_) => (false, 0),
    };
    let data = if exists && size > 0 { load(cache) } else { None };
    let captured_at = data.as_ref().and_then(|d| d.get("captured_at")).cloned();
    let captured_ts = data
        .as_ref()
        .and_then(|d| d.get("captured_ts"))
        .and_then(Value::as_f64);
    let age_seconds = captured_ts.map(|ts| {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64();
        (now - ts).max(0.0)
    });
    let empty = size == 0;
    let parsed = data.is_some();
    let has_authorization = data.as_ref().is_some_and(has_authorization);
    let replayable = data.as_ref().is_some_and(is_replayable);
    let type_id = data
        .as_ref()
        .and_then(|d| d.pointer("/body/type_id"))
        .cloned()
        .unwrap_or(Value::Null);
    let url = data
        .as_ref()
        .and_then(|d| d.get("url"))
        .cloned()
        .unwrap_or(Value::Null);
    let stale = age_seconds.is_some_and(|a| a > STALE_AFTER_SECONDS);
    json!({
        "path": p.display().to_string(),
        "exists": exists,
        "size": size,
        "empty": empty,
        "parsed": parsed,
        "has_authorization": has_authorization,
        "replayable": replayable,
        "captured_at": captured_at.unwrap_or(Value::Null),
        "age_seconds": age_seconds.map(|a| a as i64),
        "age_text": age_seconds.map(human_age),
        "stale": stale,
        "type_id": type_id,
        "url": url,
    })
}

pub fn dpapi_protect(data: &[u8]) -> std::io::Result<Vec<u8>> {
    protect(data)
}

pub fn dpapi_unprotect(data: &[u8]) -> std::io::Result<Vec<u8>> {
    unprotect(data)
}

#[test]
fn capture_dpapi_roundtrip() {
    let cache = std::env::temp_dir().join(format!(
        "xkl-capture-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_millis()
    ));
    let replay = json!({
        "url": "https://gf2-gacha-record.sunborngame.com/list?game_channel_id=5",
        "method": "POST",
        "headers": {"Authorization": "Bearer token", "Content-Type": "application/x-www-form-urlencoded"},
        "body": {"type_id": "3", "limit": "20"},
        "params": {"game_channel_id": "5"}
    });
    save(&cache, &replay).unwrap();
    let raw = fs::read(path(&cache)).unwrap();
    assert!(!String::from_utf8_lossy(&raw).contains("Bearer token"));
    assert!(is_replayable(&load(&cache).unwrap()));
    let bad = json!({"url": "x", "method": "GET", "headers": {}, "body": {}, "params": {}});
    assert!(save(&cache, &bad).is_err());
    assert_eq!(load(&cache).unwrap()["headers"]["Authorization"], "Bearer token");
    let info = describe(&cache);
    assert_eq!(info["replayable"], true);
    assert_eq!(info["type_id"], "3");
    assert!(info["exists"].as_bool().unwrap());
    clear(&cache);
    assert!(!path(&cache).exists());
}
