use crate::{capture, http};
use base64::engine::general_purpose::{STANDARD_NO_PAD, URL_SAFE_NO_PAD};
use base64::Engine;
use serde_json::{json, Value};
use std::ffi::c_void;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

const KEY_PREFIX: &str = "XKL1.";
const CHANNEL_OFFICIAL: i64 = 5;
const CHANNEL_BILIBILI: i64 = 6;
const LIST_URL: &str = "gf2-gacha-record.sunborngame.com";
const ACCOUNT_URL: &str = "gf2-zoneinfo.sunborngame.com";
const USER_AGENT: &str = "UnityPlayer/2019.4.40f1 (UnityWebRequest/1.0, libcurl/7.80.0-DEV)";
const UNITY_VERSION: &str = "2019.4.40f1";

struct Stash {
    uid: String,
    credential: String,
    channel_id: i64,
}

static STASH: OnceLock<Mutex<Option<Stash>>> = OnceLock::new();

fn stash_slot() -> &'static Mutex<Option<Stash>> {
    STASH.get_or_init(|| Mutex::new(None))
}

struct KeyError {
    kind: String,
    msg: String,
    code: Option<i64>,
}

fn key_error(kind: &str, msg: impl Into<String>, code: Option<i64>) -> KeyError {
    KeyError {
        kind: kind.into(),
        msg: msg.into(),
        code,
    }
}

fn describe_key_error(err: &KeyError) -> String {
    let msg = &err.msg;
    match err.kind.as_str() {
        "token" => format!(
            "凭证已过期或已失效（同账号在其他设备重新登录也会作废）：{msg}。请在游戏里重新打开一次「招募 · 访问详情」页面后再导出"
        ),
        "network" => format!(
            "网络请求失败：{msg}。请检查网络；如果开了其它代理 / 加速器 / VPN，请先关掉"
        ),
        "http" => format!(
            "官方接口异常：{msg}。请稍后重试；若持续失败，请在游戏里重新打开「招募 · 访问详情」页面刷新凭证"
        ),
        "parse" | "api" => format!("官方接口返回异常：{msg}"),
        "internal" => format!("内部异常：{msg}"),
        _ => msg.clone(),
    }
}

fn api_error(err: &KeyError) -> Value {
    let _ = err.code;
    json!({
        "status": "error",
        "code": err.kind,
        "msg": describe_key_error(err),
    })
}


fn get_header(headers: &Value, name: &str) -> String {
    let Some(map) = headers.as_object() else {
        return String::new();
    };
    let lowered = name.to_ascii_lowercase();
    for (k, v) in map {
        if k.to_ascii_lowercase() == lowered {
            return match v {
                Value::String(s) => s.clone(),
                Value::Null => String::new(),
                other => other.to_string(),
            };
        }
    }
    String::new()
}

fn detect_channel(capture: &Value) -> i64 {
    for source in [capture.get("params"), capture.get("body")] {
        if let Some(map) = source.and_then(Value::as_object) {
            for (k, v) in map {
                if k.eq_ignore_ascii_case("game_channel_id") {
                    let text = match v {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    if let Ok(channel) = text.trim().parse::<i64>() {
                        if channel == CHANNEL_OFFICIAL || channel == CHANNEL_BILIBILI {
                            return channel;
                        }
                    }
                }
            }
        }
    }
    CHANNEL_OFFICIAL
}

fn channel_label(channel: i64) -> &'static str {
    if channel == CHANNEL_BILIBILI {
        "B服"
    } else {
        "官服"
    }
}

fn validate_uid(uid: &str) -> Result<(), String> {
    if (4..=32).contains(&uid.len()) && uid.bytes().all(|b| b.is_ascii_digit()) {
        Ok(())
    } else {
        Err("UID 格式不正确（应为 4-32 位数字）".into())
    }
}

fn validate_credential(credential: &str) -> Result<(), String> {
    if credential.trim().is_empty() || credential.len() > 4096 || credential.contains('\r') || credential.contains('\n') {
        Err("凭证格式不正确".into())
    } else {
        Ok(())
    }
}

fn decode_token_payload(credential: &str) -> Option<Value> {
    let part = credential.split_once('.').map(|x| x.0)?;
    let trimmed = part.trim_end_matches('=');
    for engine in [&URL_SAFE_NO_PAD, &STANDARD_NO_PAD] {
        if let Ok(bytes) = engine.decode(trimmed) {
            if let Ok(value) = serde_json::from_slice::<Value>(&bytes) {
                if value.is_object() {
                    return Some(value);
                }
            }
        }
    }
    None
}

fn token_expires_at(credential: &str) -> Option<i64> {
    let payload = decode_token_payload(credential)?;
    let expires = payload.get("expires")?;
    if let Some(n) = expires.as_i64() {
        (n > 0).then_some(n)
    } else {
        let f = expires.as_f64()?;
        (f > 0.0).then_some(f as i64)
    }
}

fn describe_expiry(credential: &str) -> Value {
    let Some(expires_at) = token_expires_at(credential) else {
        return json!({"expires_at": Value::Null, "expired": Value::Null, "remaining_text": Value::Null});
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let remaining = expires_at - now;
    let text = if remaining <= 0 {
        "已过期".to_string()
    } else if remaining < 3600 {
        format!("约 {} 分钟后过期", (remaining / 60).max(1))
    } else if remaining < 86400 {
        format!("约 {} 小时后过期", remaining / 3600)
    } else {
        format!("约 {} 天后过期", remaining / 86400)
    };
    json!({
        "expires_at": expires_at,
        "expired": remaining <= 0,
        "remaining_text": text,
    })
}

pub fn status(cache: &Path) -> Value {
    let info = capture::describe(cache);
    let data = capture::load(cache);
    let authorization = data
        .as_ref()
        .map(|d| get_header(d.get("headers").unwrap_or(&Value::Null), "Authorization"))
        .unwrap_or_default()
        .trim()
        .to_string();
    let channel_id = data.as_ref().map(detect_channel).unwrap_or(CHANNEL_OFFICIAL);
    let mut result = json!({
        "ok": true,
        "capture": {
            "exists": info["exists"],
            "replayable": info["replayable"],
            "has_authorization": info["has_authorization"],
            "age_text": info["age_text"],
            "stale": info["stale"],
        },
        "has_credential": !authorization.is_empty(),
        "channel_id": channel_id,
        "channel_label": channel_label(channel_id),
        "needs_manual_uid": channel_id == CHANNEL_BILIBILI,
        "verified": false,
    });
    if !authorization.is_empty() {
        if let (Some(obj), Some(exp)) = (result.as_object_mut(), describe_expiry(&authorization).as_object()) {
            for (k, v) in exp {
                obj.insert(k.clone(), v.clone());
            }
        }
    }
    result
}

struct OfficialError {
    kind: String,
    msg: String,
    code: Option<i64>,
}

fn preview_text(text: &str) -> String {
    text.trim().replace('\n', " ").chars().take(120).collect()
}

fn parse_official_response(response: &http::Response) -> Result<Value, OfficialError> {
    let text = String::from_utf8_lossy(&response.body);
    if response.status != 200 {
        return Err(OfficialError {
            kind: if response.status == 401 {
                "token".into()
            } else {
                "http".into()
            },
            msg: format!("服务器返回 HTTP {} {}", response.status, preview_text(&text)),
            code: Some(response.status as i64),
        });
    }
    let payload: Value = serde_json::from_str(&text).map_err(|_| OfficialError {
        kind: "parse".into(),
        msg: format!("返回内容不是 JSON: {}", preview_text(&text)),
        code: None,
    })?;
    if !payload.is_object() {
        return Err(OfficialError {
            kind: "parse".into(),
            msg: "返回内容结构异常".into(),
            code: None,
        });
    }
    let code = payload.get("code").and_then(Value::as_i64).unwrap_or(-1);
    if code != 0 {
        let detail = payload
            .get("msg")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                payload
                    .get("message")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
            })
            .map(str::to_owned)
            .unwrap_or_else(|| format!("接口返回 code={}", payload.get("code").unwrap_or(&Value::Null)));
        let lower = detail.to_ascii_lowercase();
        let token_like = code == 401
            || lower.contains("token")
            || ((detail.contains("过期") || detail.contains("失效"))
                && (detail.contains("登录") || detail.contains("凭证")));
        return Err(OfficialError {
            kind: if token_like { "token".into() } else { "api".into() },
            msg: detail,
            code: Some(code),
        });
    }
    Ok(payload)
}

fn verify_credential(authorization: &str, channel_id: i64) -> Result<Value, OfficialError> {
    let path = format!("/list?game_channel_id={channel_id}&type_id=3");
    let headers = vec![
        ("User-Agent".to_string(), USER_AGENT.to_string()),
        ("X-Unity-Version".to_string(), UNITY_VERSION.to_string()),
        ("Accept".to_string(), "*/*".to_string()),
        ("Authorization".to_string(), authorization.to_string()),
        (
            "Content-Type".to_string(),
            "application/x-www-form-urlencoded".to_string(),
        ),
    ];
    let response = http::request(
        "POST",
        LIST_URL,
        443,
        true,
        &path,
        &headers,
        Some(b"type_id=3&limit=20"),
        10000,
    )
    .map_err(|e| OfficialError {
        kind: "network".into(),
        msg: format!("请求失败: {e}"),
        code: None,
    })?;
    parse_official_response(&response)
}

fn fetch_account_uid(authorization: &str, channel_id: i64) -> Result<String, OfficialError> {
    let path = format!("/account/info?game_channel_id={channel_id}&type_id=3");
    let headers = vec![
        ("User-Agent".to_string(), USER_AGENT.to_string()),
        ("X-Unity-Version".to_string(), UNITY_VERSION.to_string()),
        ("Accept".to_string(), "*/*".to_string()),
        ("Content-Type".to_string(), "application/json".to_string()),
        ("Authorization".to_string(), authorization.to_string()),
    ];
    let response = http::request(
        "POST",
        ACCOUNT_URL,
        443,
        true,
        &path,
        &headers,
        Some(b"{}"),
        10000,
    )
    .map_err(|e| OfficialError {
        kind: "network".into(),
        msg: format!("请求失败: {e}"),
        code: None,
    })?;
    let payload = parse_official_response(&response)?;
    let uid = match payload.pointer("/data/uid") {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    };
    if validate_uid(&uid).is_err() {
        return Err(OfficialError {
            kind: "parse".into(),
            msg: "官方返回的 UID 不合法".into(),
            code: None,
        });
    }
    Ok(uid)
}

fn map_official_error(err: OfficialError) -> KeyError {
    KeyError {
        kind: err.kind,
        msg: err.msg,
        code: err.code,
    }
}

pub fn start(cache: &Path, uid_override: Option<&str>) -> Value {
    let data = match capture::load(cache) {
        Some(d) => d,
        None => {
            return api_error(&key_error(
                "no_capture",
                format!("还没有捕获到游戏请求。{}", capture::HINT_OPEN_GACHA_PAGE),
                None,
            ))
        }
    };
    let headers = data.get("headers").unwrap_or(&Value::Null);
    let authorization = get_header(headers, "Authorization").trim().to_string();
    if authorization.is_empty() {
        return api_error(&key_error(
            "bad_capture",
            "捕获异常：缺少 Authorization，请重新在游戏里打开「招募 · 访问详情」页面",
            None,
        ));
    }
    if let Err(e) = validate_credential(&authorization) {
        return api_error(&key_error("bad_capture", format!("捕获的凭证不可用：{e}"), None));
    }
    let uid_override = uid_override.map(str::trim).filter(|s| !s.is_empty());
    if let Some(uid) = uid_override {
        if let Err(e) = validate_uid(uid) {
            return api_error(&key_error("format", e, None));
        }
    }
    let channel_id = detect_channel(&data);
    if let Err(e) = verify_credential(&authorization, channel_id) {
        return api_error(&map_official_error(e));
    }
    let uid = if channel_id == CHANNEL_OFFICIAL {
        let uid = match fetch_account_uid(&authorization, channel_id) {
            Ok(uid) => uid,
            Err(e) => return api_error(&map_official_error(e)),
        };
        if let Some(override_uid) = uid_override {
            if override_uid != uid {
                return api_error(&key_error(
                    "uid_mismatch",
                    format!("填写的 UID（{override_uid}）与凭证对应的账号（{uid}）不一致"),
                    None,
                ));
            }
        }
        uid
    } else {
        let Some(override_uid) = uid_override else {
            return api_error(&key_error(
                "uid_required",
                "B服钥匙需要填写游戏 UID（游戏内个人信息页可见）后才能导出",
                None,
            ));
        };
        override_uid.to_string()
    };
    let fresh_auth = capture::load(cache)
        .map(|d| get_header(d.get("headers").unwrap_or(&Value::Null), "Authorization"))
        .unwrap_or_default()
        .trim()
        .to_string();
    if fresh_auth != authorization {
        return api_error(&key_error(
            "capture_changed",
            "核验期间捕获到新的游戏请求（可能在游戏里切换了账号），已放弃本次导出，请重试",
            None,
        ));
    }
    let expiry = describe_expiry(&authorization);
    *stash_slot().lock().unwrap() = Some(Stash {
        uid: uid.clone(),
        credential: authorization.clone(),
        channel_id,
    });
    let mut data = json!({
        "status": "success",
        "msg": "凭证核验通过",
        "data": {
            "uid": uid,
            "channel_id": channel_id,
            "channel_label": channel_label(channel_id),
            "needs_manual_uid": channel_id == CHANNEL_BILIBILI,
        }
    });
    if let (Some(obj), Some(exp)) = (
        data["data"].as_object_mut(),
        expiry.as_object(),
    ) {
        for (k, v) in exp {
            obj.insert(k.clone(), v.clone());
        }
    }
    data
}

fn encode_key(uid: &str, credential: &str, channel_id: i64) -> Result<String, String> {
    validate_uid(uid)?;
    validate_credential(credential)?;
    if channel_id != CHANNEL_OFFICIAL && channel_id != CHANNEL_BILIBILI {
        return Err("游戏渠道不正确".into());
    }
    let q = |s: &str| serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into());
    let payload = format!(
        "{{\"version\":1,\"uid\":{},\"credential\":{},\"game_channel_id\":{}}}",
        q(uid),
        q(credential),
        channel_id
    );
    Ok(format!(
        "{KEY_PREFIX}{}",
        URL_SAFE_NO_PAD.encode(payload.as_bytes())
    ))
}

#[link(name = "user32")]
extern "system" {
    fn OpenClipboard(hwnd: *mut c_void) -> i32;
    fn EmptyClipboard() -> i32;
    fn SetClipboardData(format: u32, mem: *mut c_void) -> *mut c_void;
    fn CloseClipboard() -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GlobalAlloc(flags: u32, bytes: usize) -> *mut c_void;
    fn GlobalLock(mem: *mut c_void) -> *mut c_void;
    fn GlobalUnlock(mem: *mut c_void) -> i32;
    fn GlobalFree(mem: *mut c_void) -> *mut c_void;
}

pub fn copy_text_to_clipboard(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    let mut opened = false;
    for _ in 0..10 {
        if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
            opened = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    if !opened {
        return false;
    }
    let mut ok = false;
    unsafe {
        if EmptyClipboard() != 0 {
            let mut data: Vec<u16> = text.encode_utf16().collect();
            data.push(0);
            let bytes = data.len() * 2;
            let handle = GlobalAlloc(0x0002, bytes);
            if !handle.is_null() {
                let ptr = GlobalLock(handle);
                if !ptr.is_null() {
                    std::ptr::copy_nonoverlapping(data.as_ptr() as *const u8, ptr as *mut u8, bytes);
                    GlobalUnlock(handle);
                    if SetClipboardData(13, handle).is_null() {
                        GlobalFree(handle);
                    } else {
                        ok = true;
                    }
                } else {
                    GlobalFree(handle);
                }
            }
        }
        CloseClipboard();
    }
    ok
}

pub fn copy(cache: &Path) -> Value {
    let stash = stash_slot().lock().unwrap().take();
    let Some(stash) = stash else {
        return api_error(&key_error(
            "no_verified",
            "还没有完成核验，请先点「生成导出钥匙」",
            None,
        ));
    };
    let fresh = capture::load(cache)
        .map(|d| get_header(d.get("headers").unwrap_or(&Value::Null), "Authorization"))
        .unwrap_or_default()
        .trim()
        .to_string();
    if fresh != stash.credential {
        return api_error(&key_error(
            "capture_changed",
            "捕获已被新的游戏请求覆盖（可能切换了账号），请重新导出",
            None,
        ));
    }
    let key = match encode_key(&stash.uid, &stash.credential, stash.channel_id) {
        Ok(k) => k,
        Err(e) => {
            *stash_slot().lock().unwrap() = Some(stash);
            return api_error(&key_error("format", e, None));
        }
    };
    if !copy_text_to_clipboard(&key) {
        *stash_slot().lock().unwrap() = Some(stash);
        return api_error(&key_error("clipboard", "写入剪贴板失败，请重试", None));
    }
    json!({
        "status": "success",
        "msg": "钥匙已复制到剪贴板。打开微信小程序「夏克里助手」→ 抽卡分析 → 粘贴即可导入（钥匙是短期凭证，导入完成后不要保存）",
    })
}

#[test]
fn key_format_and_expiry() {
    let token = "eyJleHBpcmVzIjogMTcwMDAwMDAwMCwgInVpZCI6ICIxMDAxIn0.sig";
    let decoded = decode_token_payload(token).unwrap();
    assert_eq!(decoded["uid"], "1001");
    assert_eq!(token_expires_at(token), Some(1700000000));
    let key = encode_key("1001", "abc.def", 5).unwrap();
    assert!(key.starts_with("XKL1."));
    let raw = URL_SAFE_NO_PAD
        .decode(key.trim_start_matches("XKL1."))
        .unwrap();
    assert_eq!(
        String::from_utf8(raw).unwrap(),
        "{\"version\":1,\"uid\":\"1001\",\"credential\":\"abc.def\",\"game_channel_id\":5}"
    );
    assert!(encode_key("12", "abc", 5).is_err());
    assert!(encode_key("1001", "abc", 7).is_err());
}

#[test]
fn key_status_contract() {
    let cache = std::env::temp_dir().join(format!(
        "xkl-keystatus-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_millis()
    ));
    let token = "eyJleHBpcmVzIjoxNzAwMDAwMDAwLCJ1aWQiOiIxMDAxIn0.sig";
    let data = json!({
        "url": "https://gf2-gacha-record.sunborngame.com/list?game_channel_id=6",
        "method": "POST",
        "headers": {"Authorization": token},
        "body": {"type_id": "3"},
        "params": {"game_channel_id": "6"}
    });
    capture::save(&cache, &data).unwrap();
    let status = status(&cache);
    assert_eq!(status["ok"], true);
    assert_eq!(status["has_credential"], true);
    assert_eq!(status["channel_id"], 6);
    assert_eq!(status["channel_label"], "B服");
    assert_eq!(status["needs_manual_uid"], true);
    assert_eq!(status["expires_at"], 1700000000);
    let copy_res = copy(&cache);
    assert_eq!(copy_res["status"], "error");
    assert_eq!(copy_res["code"], "no_verified");
    capture::clear(&cache);
}
