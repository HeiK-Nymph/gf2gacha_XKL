use crate::{capture, exchange, http};
use base64::engine::general_purpose::{STANDARD_NO_PAD, URL_SAFE_NO_PAD};
use base64::Engine;
use chrono::TimeZone;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const API_HOST: &str = "gf2-bbs-api.exiliumgf.com";
const DEFAULT_PLAN: [(i64, i64); 5] = [(5, 1), (1, 2), (2, 1), (3, 1), (4, 1)];
const CODE_SIGNED_TODAY: i64 = 30010;
const COMMENT_TOPIC_ID: i64 = 228;
const COMMENT_CONTENT: &str = "<p><img class=\"emoji\" src=\"https://community-cdn.exiliumgf.com/prod/emoji/开心.png\" alt=\"\" data-href=\"\"></p>";

static PROGRESS: Mutex<String> = Mutex::new(String::new());
static RUNNING: AtomicBool = AtomicBool::new(false);

#[derive(Debug)]
struct CErr {
    message: String,
    code: Option<i64>,
}

impl CErr {
    fn new(message: impl Into<String>, code: Option<i64>) -> Self {
        Self {
            message: message.into(),
            code,
        }
    }
}

fn api_error(err: &CErr) -> Value {
    json!({
        "status": "error",
        "code": err.code,
        "msg": err.message,
    })
}

fn stage(label: &str) {
    if let Ok(mut p) = PROGRESS.lock() {
        *p = label.to_string();
    }
}

pub fn current_progress() -> Value {
    PROGRESS
        .lock()
        .map(|p| Value::String(p.clone()))
        .unwrap_or(Value::String(String::new()))
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().unwrap_or(0.0) != 0.0,
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
        Value::Null => false,
    }
}

fn as_i64(v: &Value) -> i64 {
    v.as_i64()
        .or_else(|| v.as_u64().and_then(|n| i64::try_from(n).ok()))
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
        .or_else(|| v.as_f64().map(|f| f as i64))
        .unwrap_or(0)
}

fn as_string(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hex_decode(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() / 2);
    for i in (0..text.len()).step_by(2) {
        out.push(u8::from_str_radix(&text[i..i + 2], 16).ok()?);
    }
    Some(out)
}

fn data_dir(root: &Path) -> std::path::PathBuf {
    root.join("localdata")
}

fn account_path(root: &Path) -> std::path::PathBuf {
    data_dir(root).join("community.json")
}

pub fn migrate_legacy(root: &Path, legacy_dirs: &[std::path::PathBuf]) {
    let target = account_path(root);
    if target.exists() {
        return;
    }
    for legacy in legacy_dirs {
        let source = legacy.join("localdata").join("community.json");
        if source.is_file() {
            if let Ok(bytes) = fs::read(&source) {
                if let Some(parent) = target.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                let _ = exchange::atomic(&target, &bytes);
            }
            return;
        }
    }
}

fn load_account(root: &Path) -> Map<String, Value> {
    let Ok(text) = fs::read_to_string(account_path(root)) else {
        return Map::new();
    };
    let Ok(Value::Object(mut map)) = serde_json::from_str::<Value>(&text) else {
        return Map::new();
    };
    if let Some(token) = map.get("token").and_then(Value::as_str).map(str::to_owned) {
        if let Some(encoded) = token.strip_prefix("dpapi:") {
            let plain = hex_decode(encoded)
                .and_then(|bytes| capture::dpapi_unprotect(&bytes).ok())
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .unwrap_or_default();
            map.insert("token".into(), Value::String(plain));
        }
    }
    map
}

fn save_account(root: &Path, record: &Map<String, Value>) -> Result<(), CErr> {
    let mut map = record.clone();
    if let Some(token) = map.get("token").and_then(Value::as_str).map(str::to_owned) {
        if !token.is_empty() && !token.starts_with("dpapi:") {
            let protected = capture::dpapi_protect(token.as_bytes())
                .map_err(|e| CErr::new(format!("保存社区账号失败: {e}"), None))?;
            map.insert(
                "token".into(),
                Value::String(format!("dpapi:{}", hex_encode(&protected))),
            );
        }
    }
    map.insert("saved_at".into(), json!(now_secs()));
    let bytes = serde_json::to_vec_pretty(&Value::Object(map))
        .map_err(|e| CErr::new(format!("保存社区账号失败: {e}"), None))?;
    fs::create_dir_all(data_dir(root))
        .map_err(|e| CErr::new(format!("保存社区账号失败: {e}"), None))?;
    exchange::atomic(&account_path(root), &bytes)
        .map_err(|e| CErr::new(format!("保存社区账号失败: {e}"), None))
}

fn jwt_payload(token: &str) -> Map<String, Value> {
    let part = token.split('.').nth(1).unwrap_or("");
    let trimmed = part.trim_end_matches('=');
    for engine in [&URL_SAFE_NO_PAD, &STANDARD_NO_PAD] {
        if let Ok(bytes) = engine.decode(trimmed) {
            if let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(&bytes) {
                return map;
            }
        }
    }
    Map::new()
}

fn jwt_exp(token: &str) -> i64 {
    jwt_payload(token)
        .get("exp")
        .map(as_i64)
        .unwrap_or(0)
}

fn token_valid(account: &Map<String, Value>) -> bool {
    let token = as_string(account.get("token"));
    if token.is_empty() {
        return false;
    }
    jwt_exp(&token) > now_secs() + 120
}

fn fmt_ts(ts: i64) -> String {
    if ts == 0 {
        return "未知".into();
    }
    chrono::Local
        .timestamp_opt(ts, 0)
        .single()
        .map(|d| d.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_else(|| "未知".into())
}

fn api(
    method: &str,
    path: &str,
    token: &str,
    body: Option<&Value>,
    params: Option<&str>,
) -> Result<Value, CErr> {
    let full_path = match params {
        Some(q) if !q.is_empty() => format!("{path}?{q}"),
        _ => path.to_string(),
    };
    let mut headers = vec![
        ("Content-Type".to_string(), "application/json".to_string()),
        ("Accept".to_string(), "application/json".to_string()),
        (
            "User-Agent".to_string(),
            "GF2GachaXKL/1.0 (community)".to_string(),
        ),
    ];
    if !token.is_empty() {
        headers.push(("Authorization".to_string(), token.to_string()));
    }
    let body_text = body.map(|b| b.to_string());
    let response = http::request(
        method,
        API_HOST,
        443,
        true,
        &full_path,
        &headers,
        body_text.as_deref().map(str::as_bytes),
        15000,
    )
    .map_err(|e| CErr::new(format!("社区接口连接失败：{e}"), None))?;
    if response.status == 401 {
        return Err(CErr::new("社区令牌已失效，请重新绑定", Some(401)));
    }
    let text = String::from_utf8_lossy(&response.body).to_string();
    let data: Value = serde_json::from_str(&text).map_err(|_| {
        CErr::new(
            format!("社区接口返回异常（HTTP {}）", response.status),
            None,
        )
    })?;
    let code_raw = data.get("Code").or_else(|| data.get("code"));
    if let Some(code_val) = code_raw {
        if !code_val.is_null() {
            let code = code_val
                .as_i64()
                .or_else(|| code_val.as_str().and_then(|s| s.trim().parse().ok()))
                .unwrap_or(-1);
            if code != 0 {
                let message = data
                    .get("Message")
                    .and_then(Value::as_str)
                    .or_else(|| data.get("message").and_then(Value::as_str))
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("接口返回 {code}"));
                return Err(CErr::new(message, Some(code)));
            }
        }
    }
    Ok(data
        .get("data")
        .filter(|v| v.is_object())
        .cloned()
        .unwrap_or_else(|| json!({})))
}

fn game_token_from_capture(cache: &Path) -> String {
    capture::load(cache)
        .map(|d| capture::header(&d, "Authorization").trim().to_string())
        .unwrap_or_default()
}

fn member_info(token: &str) -> Result<Value, CErr> {
    Ok(api("POST", "/community/member/info", token, Some(&json!({})), None)?
        .get("user")
        .cloned()
        .unwrap_or_else(|| json!({})))
}

fn sign_record(token: &str) -> Result<Value, CErr> {
    api(
        "POST",
        "/community/task/sign_in_record",
        token,
        Some(&json!({})),
        None,
    )
}

fn sign_in(token: &str) -> Result<Value, CErr> {
    api(
        "POST",
        "/community/task/common_sign_in",
        token,
        Some(&json!({})),
        None,
    )
}

fn task_list(token: &str) -> Result<Value, CErr> {
    api(
        "GET",
        "/community/task/get_current_task_list",
        token,
        None,
        None,
    )
}

fn exchange_list(token: &str) -> Result<Vec<Value>, CErr> {
    let data = api("GET", "/community/item/exchange_list", token, None, None)?;
    Ok(data
        .get("list")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default())
}

fn bind(
    root: &Path,
    cache: &Path,
    game_token: Option<&str>,
) -> Result<Map<String, Value>, CErr> {
    let token = game_token
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| game_token_from_capture(cache));
    if token.is_empty() {
        return Err(CErr::new(
            "没有可用的游戏凭证：请先在游戏里打开「招募 · 访问详情」，回到工具点一次『更新记录』",
            None,
        ));
    }
    let data = api(
        "POST",
        "/login/game_skip",
        "",
        Some(&json!({"game_token": token})),
        None,
    )?;
    let account = data.get("account").cloned().unwrap_or_else(|| json!({}));
    let token = account
        .get("token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| CErr::new("社区登录失败：没有拿到令牌", None))?;
    let mut record = Map::new();
    record.insert("token".into(), Value::String(token.clone()));
    for field in ["uid", "platform_id", "channel_id"] {
        record.insert(
            field.into(),
            account.get(field).cloned().unwrap_or(Value::Null),
        );
    }
    record.insert("exp".into(), json!(jwt_exp(&token)));
    record.insert("bound_at".into(), json!(now_secs()));
    save_account(root, &record)?;
    Ok(record)
}

fn ensure_account(root: &Path, cache: &Path) -> Result<Map<String, Value>, CErr> {
    let account = load_account(root);
    if token_valid(&account) {
        return Ok(account);
    }
    bind(root, cache, None)
}

fn snapshot(
    root: &Path,
    token: &str,
    known_tasks: Option<Value>,
    known_record: Option<Value>,
) -> Result<Value, CErr> {
    let mut errors: Vec<String> = Vec::new();
    let mut push_err = |r: Result<Value, CErr>| -> Result<Option<Value>, CErr> {
        match r {
            Ok(v) => Ok(Some(v)),
            Err(e) => {
                if e.code == Some(401) {
                    return Err(e);
                }
                errors.push(e.message);
                Ok(None)
            }
        }
    };
    let user_res = push_err(member_info(token))?;
    let tasks_res = if known_tasks.is_none() {
        Some(push_err(task_list(token))?)
    } else {
        None
    };
    let record_res = if known_record.is_none() {
        Some(push_err(sign_record(token))?)
    } else {
        None
    };
    let items = exchange_list(token).or_else(|e| {
        if e.code == Some(401) {
            Err(e)
        } else {
            errors.push(e.message);
            Ok(Vec::new())
        }
    })?;
    let user_ok = user_res.is_some();
    let user = user_res.unwrap_or_else(|| json!({}));
    let tasks = known_tasks
        .or_else(|| tasks_res.flatten())
        .unwrap_or_else(|| json!({}));
    let record = known_record
        .or_else(|| record_res.flatten())
        .unwrap_or_else(|| json!({}));
    let normal = record.get("normal").cloned().unwrap_or_else(|| json!({}));
    let exp = jwt_exp(token);
    let mut data = json!({
        "ok": user_ok,
        "bound": true,
        "uid": user.get("uid").cloned().unwrap_or(Value::Null),
        "nick_name": user.get("nick_name").and_then(Value::as_str).filter(|s| !s.is_empty())
            .or_else(|| user.get("game_nick_name").and_then(Value::as_str)).unwrap_or(""),
        "avatar": user.get("avatar").and_then(Value::as_str).unwrap_or(""),
        "score": user.get("score").cloned().unwrap_or(Value::Null),
        "exp": user.get("exp").cloned().unwrap_or(Value::Null),
        "level": user.get("level").cloned().unwrap_or(Value::Null),
        "game_uid": user.get("game_uid").cloned().unwrap_or(Value::Null),
        "game_commander_level": user.get("game_commander_level").cloned().unwrap_or(Value::Null),
        "signed_in": normal.get("today_signed").map(truthy).unwrap_or(false),
        "token_exp": fmt_ts(exp),
        "token_exp_ts": exp,
        "tasks": {
            "daily": tasks.get("daily_task").and_then(Value::as_array).cloned().unwrap_or_default(),
            "more": tasks.get("more_task").and_then(Value::as_array).cloned().unwrap_or_default(),
        },
        "auto_exchange": auto_exchange(root),
        "exchange": items,
    });
    if !errors.is_empty() {
        if let Some(obj) = data.as_object_mut() {
            obj.insert(
                "error".into(),
                json!(errors.iter().take(2).cloned().collect::<Vec<_>>().join("；")),
            );
        }
    }
    Ok(data)
}

fn safe_snapshot(
    root: &Path,
    token: &str,
    known_tasks: Option<Value>,
    known_record: Option<Value>,
) -> Value {
    stage("刷新社区状态");
    match snapshot(root, token, known_tasks, known_record) {
        Ok(data) => data,
        Err(e) => json!({"ok": false, "bound": true, "error": e.message}),
    }
}

pub fn auto_exchange(root: &Path) -> bool {
    !data_dir(root).join("disable_auto_exchange").exists()
}

pub fn set_auto(root: &Path, enabled: bool) -> bool {
    let flag = data_dir(root).join("disable_auto_exchange");
    let _ = fs::create_dir_all(data_dir(root));
    if enabled {
        let _ = fs::remove_file(&flag);
    } else {
        let _ = fs::OpenOptions::new().create(true).write(true).open(&flag);
    }
    auto_exchange(root)
}

pub fn status_api(root: &Path, cache: &Path) -> Value {
    let account = load_account(root);
    if token_valid(&account) {
        let token = as_string(account.get("token"));
        return match snapshot(root, &token, None, None) {
            Ok(data) => json!({"status": "success", "data": data}),
            Err(e) => api_error(&e),
        };
    }
    if account.is_empty() {
        return json!({
            "status": "success",
            "data": {
                "ok": false,
                "bound": false,
                "message": "尚未绑定：先在游戏里打开「招募 · 访问详情」并点一次「更新记录」，再点「绑定社区」。",
            }
        });
    }
    if game_token_from_capture(cache).is_empty() {
        return json!({
            "status": "success",
            "data": {
                "ok": false,
                "bound": false,
                "message": "社区令牌已过期，且没有新的游戏凭证：请在游戏里打开「招募 · 访问详情」，回到工具点「更新记录」后再绑定。",
            }
        });
    }
    let account = match bind(root, cache, None) {
        Ok(a) => a,
        Err(e) => return api_error(&e),
    };
    let token = as_string(account.get("token"));
    match snapshot(root, &token, None, None) {
        Ok(data) => json!({"status": "success", "data": data}),
        Err(e) => api_error(&e),
    }
}

pub fn bind_api(root: &Path, cache: &Path) -> Value {
    let account = match bind(root, cache, None) {
        Ok(a) => a,
        Err(e) => return api_error(&e),
    };
    let token = as_string(account.get("token"));
    match snapshot(root, &token, None, None) {
        Ok(data) => json!({"status": "success", "data": data}),
        Err(e) => api_error(&e),
    }
}

fn attempt<T>(result: Result<T, CErr>) -> (Option<T>, Option<CErr>) {
    match result {
        Ok(v) => (Some(v), None),
        Err(e) => (None, Some(e)),
    }
}

fn topic_list(token: &str) -> Result<Vec<Value>, CErr> {
    let params = "sort_type=1&category_id=1&query_type=1&last_tid=0&pub_time=0&reply_time=0&hot_value=0&update_time=0&is_new_mark=0";
    let data = api("GET", "/community/topic/list", token, None, Some(params))?;
    Ok(data
        .get("list")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default())
}

fn usable_topics(token: &str) -> Result<Vec<Value>, CErr> {
    let mut out = Vec::new();
    for item in topic_list(token)? {
        if let Some(tid) = item.get("topic_id").filter(|v| truthy(v)) {
            let _ = tid;
            let status = item.get("status").cloned().unwrap_or(json!(0));
            let status_text = match &status {
                Value::Null => "None".to_string(),
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            if status_text != "0" && status_text != "None" {
                continue;
            }
            out.push(item);
        }
    }
    Ok(out)
}

fn topic_detail(token: &str, tid: i64) -> Result<Value, CErr> {
    api(
        "GET",
        &format!("/community/topic/{tid}"),
        token,
        None,
        Some(&format!("id={tid}")),
    )
}

fn topic_like(token: &str, tid: i64) -> Result<Value, CErr> {
    api(
        "GET",
        &format!("/community/topic/like/{tid}"),
        token,
        None,
        Some(&format!("id={tid}")),
    )
}

fn topic_share(token: &str, tid: i64) -> Result<Value, CErr> {
    api(
        "GET",
        &format!("/community/topic/share/{tid}"),
        token,
        None,
        Some(&format!("id={tid}")),
    )
}

fn topic_comment(token: &str, tid: i64, content: &str) -> Result<Value, CErr> {
    api(
        "POST",
        "/community/comment/reply",
        token,
        Some(&json!({
            "topic_id": tid,
            "content": content,
            "comment_id": 0,
            "comment_sub_id": 0,
            "code": "",
        })),
        None,
    )
}

struct DailyResult {
    actions: Vec<String>,
    skipped: Vec<String>,
    progress: Map<String, Value>,
    tasks: Value,
}

fn complete_daily_tasks(root: &Path, token: &str) -> Result<DailyResult, CErr> {
    stage("查询每日任务");
    let before = task_list(token)?;
    let mut need: HashMap<String, i64> = HashMap::new();
    let mut daily_items = before
        .get("daily_task")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for item in &daily_items {
        let name = as_string(item.get("task_name"));
        let left = as_i64(item.get("max_complete_count").unwrap_or(&json!(0)))
            - as_i64(item.get("complete_count").unwrap_or(&json!(0)));
        need.insert(name, left.max(0));
    }
    let need_topics = ["浏览帖子", "点赞帖子", "分享帖子"]
        .iter()
        .any(|n| need.get(*n).copied().unwrap_or(0) > 0);
    let topics = if need_topics {
        usable_topics(token)?
    } else {
        Vec::new()
    };
    if need_topics && topics.is_empty() {
        return Err(CErr::new("社区帖子列表为空，暂时无法完成任务", None));
    }
    let mut details: BTreeMap<i64, Value> = BTreeMap::new();
    let mut actions: Vec<String> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();
    let my_uid = as_i64(load_account(root).get("uid").unwrap_or(&json!(0)));

    let mut browse_left = need.get("浏览帖子").copied().unwrap_or(0);
    for item in &topics {
        if browse_left <= 0 {
            break;
        }
        let tid = as_i64(item.get("topic_id").unwrap_or(&json!(0)));
        let total_left = need.get("浏览帖子").copied().unwrap_or(0);
        stage(&format!(
            "浏览帖子 {}/{}",
            total_left - browse_left + 1,
            total_left
        ));
        let (detail, exc) = attempt(topic_detail(token, tid));
        match (detail, exc) {
            (Some(detail), _) => {
                details.insert(tid, detail);
                browse_left -= 1;
                actions.push(format!("浏览帖子 {tid}"));
            }
            (None, Some(e)) => skipped.push(format!("浏览 {tid}：{}", e.message)),
            _ => {}
        }
    }

    let mut like_left = need.get("点赞帖子").copied().unwrap_or(0);
    for item in &topics {
        if like_left <= 0 {
            break;
        }
        let tid = as_i64(item.get("topic_id").unwrap_or(&json!(0)));
        if item.get("is_like").map(truthy).unwrap_or(false) {
            continue;
        }
        if my_uid != 0 && as_i64(item.get("user_id").unwrap_or(&json!(0))) == my_uid {
            continue;
        }
        let total_left = need.get("点赞帖子").copied().unwrap_or(0);
        stage(&format!(
            "点赞帖子 {}/{}",
            total_left - like_left + 1,
            total_left
        ));
        let detail = match details.remove(&tid) {
            Some(d) => d,
            None => match attempt(topic_detail(token, tid)) {
                (Some(d), _) => d,
                (None, Some(e)) => {
                    skipped.push(format!("点赞 {tid}：{}", e.message));
                    continue;
                }
                _ => continue,
            },
        };
        if detail.get("is_like").map(truthy).unwrap_or(false) {
            continue;
        }
        let (_, exc) = attempt(topic_like(token, tid));
        if let Some(e) = exc {
            skipped.push(format!("点赞 {tid}：{}", e.message));
            continue;
        }
        let (verified, _) = attempt(topic_detail(token, tid));
        if !verified
            .as_ref()
            .and_then(|v| v.get("is_like"))
            .map(truthy)
            .unwrap_or(false)
        {
            skipped.push(format!("点赞 {tid}：接口成功但未生效"));
            continue;
        }
        like_left -= 1;
        actions.push(format!("点赞帖子 {tid}"));
    }

    if need.get("分享帖子").copied().unwrap_or(0) > 0 {
        for item in &topics {
            let tid = as_i64(item.get("topic_id").unwrap_or(&json!(0)));
            stage("分享帖子");
            let (_, exc) = attempt(topic_share(token, tid));
            if let Some(e) = exc {
                skipped.push(format!("分享 {tid}：{}", e.message));
                continue;
            }
            actions.push(format!("分享帖子 {tid}"));
            break;
        }
    }

    let comment_left: i64 = need
        .iter()
        .filter(|(name, _)| name.contains("评论") || name.contains("发帖"))
        .map(|(_, left)| *left)
        .sum();
    if comment_left > 0 {
        stage("发布评论");
        let (_, exc) = attempt(topic_comment(token, COMMENT_TOPIC_ID, COMMENT_CONTENT));
        if let Some(e) = exc {
            let hint = if matches!(e.code, Some(1008) | Some(20027)) {
                "（社区要求图形验证码，请先在社区页面手动发布）"
            } else {
                ""
            };
            skipped.push(format!("评论 {COMMENT_TOPIC_ID}：{}{hint}", e.message));
        } else {
            actions.push(format!("评论帖子 {COMMENT_TOPIC_ID}"));
        }
    }

    let after = if actions.is_empty() && skipped.is_empty() {
        before.clone()
    } else {
        stage("核对任务进度");
        task_list(token)?
    };
    let mut progress = Map::new();
    let before_items = before
        .get("daily_task")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if let Some(after_items) = after.get("daily_task").and_then(Value::as_array) {
        for item in after_items {
            let name = as_string(item.get("task_name"));
            let done = as_i64(item.get("complete_count").unwrap_or(&json!(0)));
            let total = as_i64(item.get("max_complete_count").unwrap_or(&json!(0)));
            let prev = before_items
                .iter()
                .find(|x| as_string(x.get("task_name")) == name)
                .map(|x| as_i64(x.get("complete_count").unwrap_or(&json!(0))))
                .unwrap_or(0);
            progress.insert(
                name,
                json!({
                    "before": prev,
                    "after": done,
                    "max": total,
                    "gained": done - prev,
                    "done": done >= total,
                }),
            );
        }
    }
    daily_items.clear();
    Ok(DailyResult {
        actions,
        skipped,
        progress,
        tasks: after,
    })
}

fn exchange(token: &str, exchange_id: i64) -> Result<Value, CErr> {
    api(
        "POST",
        "/community/item/exchange",
        token,
        Some(&json!({"exchange_id": exchange_id})),
        None,
    )
}

fn exchange_message(data: &Value) -> String {
    let exchanged = data
        .get("exchanged")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let skipped = data
        .get("skipped")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let reason = |r: &str| -> Vec<Value> {
        skipped
            .iter()
            .filter(|i| i.get("reason").and_then(Value::as_str) == Some(r))
            .cloned()
            .collect()
    };
    let low_score = reason("no_score");
    let sold_out = reason("sold_out");
    let errors = reason("error");
    let name_of = |item: &Value| as_string(item.get("name"));
    let mut parts: Vec<String> = Vec::new();
    if !exchanged.is_empty() {
        let detail = exchanged
            .iter()
            .map(|item| {
                format!(
                    "{}×{}",
                    name_of(item),
                    as_i64(item.get("count").unwrap_or(&json!(0)))
                )
            })
            .collect::<Vec<_>>()
            .join("、");
        parts.push(format!(
            "已兑换 {} 项：{detail}（消耗 {} 分，剩余 {} 分）",
            exchanged.len(),
            as_i64(data.get("spent").unwrap_or(&json!(0))),
            as_i64(data.get("score_left").unwrap_or(&json!(0)))
        ));
        if !low_score.is_empty() {
            parts.push(format!(
                "积分不足，还有 {} 项没换（{} 起）",
                low_score.len(),
                name_of(&low_score[0])
            ));
        }
    } else if !low_score.is_empty() && errors.is_empty() {
        parts.push(format!(
            "积分不足：现有 {} 分，本轮没有可兑换的",
            as_i64(data.get("score_left").unwrap_or(&json!(0)))
        ));
    } else if !sold_out.is_empty() && errors.is_empty() {
        parts.push("今天的兑换次数用完了，明天再来".into());
    }
    if !sold_out.is_empty() && !exchanged.is_empty() {
        parts.push(format!("另有 {} 项本轮兑换次数已用完", sold_out.len()));
    }
    if !errors.is_empty() {
        parts.push(format!(
            "失败：{}",
            errors
                .iter()
                .map(|item| {
                    format!(
                        "{}：{}",
                        name_of(item),
                        as_string(item.get("detail"))
                    )
                })
                .collect::<Vec<_>>()
                .join("；")
        ));
    }
    if parts.is_empty() {
        "没有可兑换的东西".into()
    } else {
        parts.join("；")
    }
}

fn run_exchange_plan(
    token: &str,
    plan: &[(i64, i64)],
    confirmed_cost: Option<i64>,
) -> Result<Value, CErr> {
    let items_list = exchange_list(token)?;
    let mut items: HashMap<i64, Value> = HashMap::new();
    for item in items_list {
        let id = as_i64(item.get("exchange_id").unwrap_or(&json!(0)));
        items.insert(id, item);
    }
    let member = member_info(token)?;
    let score_before = as_i64(member.get("score").unwrap_or(&json!(0)));
    if let Some(confirmed) = confirmed_cost {
        let mut total_cost: i64 = 0;
        for (key, n) in plan {
            let Some(item) = items.get(key) else {
                return Err(CErr::new("兑换次数已变化，请刷新", None));
            };
            let left = as_i64(item.get("max_exchange_count").unwrap_or(&json!(0)))
                - as_i64(item.get("exchange_count").unwrap_or(&json!(0)));
            if *n > left {
                return Err(CErr::new("兑换次数已变化，请刷新", None));
            }
            total_cost += n * as_i64(item.get("use_score").unwrap_or(&json!(0)));
        }
        if total_cost != confirmed || total_cost > score_before {
            return Err(CErr::new("积分不足或价格已变化，请刷新", None));
        }
    }
    let mut score = score_before;
    let mut results: Vec<Value> = Vec::new();
    let mut skipped: Vec<Value> = Vec::new();
    for (exchange_id, times) in plan {
        let Some(item) = items.get(exchange_id) else {
            skipped.push(json!({"exchange_id": exchange_id, "name": format!("#{exchange_id}"), "reason": "missing", "detail": "不在兑换列表"}));
            continue;
        };
        let name = item
            .get("item_name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("#{exchange_id}"));
        let total = as_i64(item.get("max_exchange_count").unwrap_or(&json!(0)));
        let used = as_i64(item.get("exchange_count").unwrap_or(&json!(0)));
        let left = (total - used).max(0);
        let cost = as_i64(item.get("use_score").unwrap_or(&json!(0)));
        let want = (*times).min(left);
        if *exchange_id == 1 && want == 2 && score < cost * 2 {
            skipped.push(json!({"exchange_id": exchange_id, "name": name, "reason": "no_score", "detail": "整份拼图积分不足"}));
            continue;
        }
        if want <= 0 || (*exchange_id == 1 && want != 2) {
            skipped.push(json!({"exchange_id": exchange_id, "name": name, "reason": "sold_out", "detail": format!("本期兑换次数已用完（{used}/{total}）")}));
            continue;
        }
        for _ in 0..want {
            if score < cost {
                skipped.push(json!({"exchange_id": exchange_id, "name": name, "reason": "no_score", "detail": format!("积分不足（{score} < {cost}）")}));
                break;
            }
            if let Err(e) = exchange(token, *exchange_id) {
                skipped.push(json!({"exchange_id": exchange_id, "name": name, "reason": "error", "detail": e.message}));
                break;
            }
            score -= cost;
            results.push(json!({
                "exchange_id": exchange_id,
                "name": name,
                "count": as_i64(item.get("item_count").unwrap_or(&json!(0))),
                "cost": cost,
                "cycle": item.get("cycle").cloned().unwrap_or(Value::Null),
            }));
        }
    }
    Ok(json!({
        "exchanged": results,
        "skipped": skipped,
        "score_before": score_before,
        "score_left": score,
        "spent": score_before - score,
    }))
}

fn signed_days(record: &Value) -> HashSet<i64> {
    let mut set = HashSet::new();
    if let Some(days) = record
        .pointer("/normal/days")
        .and_then(Value::as_array)
    {
        for item in days {
            if item.get("is_signed").map(truthy).unwrap_or(false)
                || item.get("is_repair").map(truthy).unwrap_or(false)
            {
                set.insert(as_i64(item.get("day").unwrap_or(&json!(0))));
            }
        }
    }
    set
}

fn sign_step(before: &Value, after: &Value) -> Value {
    let today_signed = after
        .pointer("/normal/today_signed")
        .map(truthy)
        .unwrap_or(false);
    if !today_signed {
        return json!({"name": "签到", "status": "error", "message": "签到接口返回成功，但签到记录未同步，请稍后刷新状态"});
    }
    let before_days = signed_days(before);
    let after_days = signed_days(after);
    let new_days: HashSet<i64> = after_days.difference(&before_days).copied().collect();
    let mut reward = json!({});
    if let Some(days) = after.pointer("/normal/days").and_then(Value::as_array) {
        for item in days {
            if new_days.contains(&as_i64(item.get("day").unwrap_or(&json!(0)))) {
                reward = item.clone();
                break;
            }
        }
    }
    let mut parts: Vec<String> = Vec::new();
    let item_name = as_string(reward.get("item_name"));
    if !item_name.is_empty() {
        parts.push(format!(
            "{item_name} ×{}",
            as_i64(reward.get("item_count").unwrap_or(&json!(0)))
        ));
    }
    let gained = as_i64(after.get("score").unwrap_or(&json!(0)))
        - as_i64(before.get("score").unwrap_or(&json!(0)));
    if gained > 0 {
        parts.push(format!("+{gained} 积分"));
    }
    let mut message = "签到成功".to_string();
    if !parts.is_empty() {
        message.push_str(&format!("：{}", parts.join("、")));
    }
    json!({"name": "签到", "status": "ok", "message": message})
}

struct RunGuard;
impl Drop for RunGuard {
    fn drop(&mut self) {
        RUNNING.store(false, Ordering::SeqCst);
        stage("");
    }
}

fn one_click_locked(
    root: &Path,
    cache: &Path,
    manual: Option<&Value>,
    cost: i64,
    auto: bool,
) -> Result<Value, CErr> {
    let mut steps: Vec<Value> = Vec::new();
    let account = ensure_account(root, cache)?;
    let token = as_string(account.get("token"));
    if token.is_empty() {
        return Err(CErr::new("社区未绑定：请先更新一次游戏记录以获取凭证", None));
    }
    if let Some(manual) = manual {
        let Some(obj) = manual.as_object() else {
            return Err(CErr::new("请选择兑换数量", None));
        };
        let mut plan = Vec::new();
        for (k, n) in obj {
            let id: i64 = k
                .parse()
                .map_err(|_| CErr::new("请选择兑换数量", None))?;
            let count = n
                .as_i64()
                .filter(|n| *n > 0)
                .ok_or_else(|| CErr::new("请选择兑换数量", None))?;
            plan.push((id, count));
        }
        if plan.is_empty() {
            return Err(CErr::new("请选择兑换数量", None));
        }
        stage("手动兑换");
        let data = run_exchange_plan(&token, &plan, Some(cost))?;
        let failed = data
            .get("skipped")
            .and_then(Value::as_array)
            .map(|a| !a.is_empty())
            .unwrap_or(false);
        let step = json!({
            "name": "手动兑换",
            "status": if failed {"error"} else {"ok"},
            "message": exchange_message(&data),
        });
        steps.push(step);
        return Ok(json!({
            "ok": !failed,
            "steps": steps,
            "account": safe_snapshot(root, &token, None, None),
        }));
    }
    let mut known_record: Option<Value> = None;
    stage("检查签到状态");
    match sign_record(&token) {
        Ok(before) => {
            let signed = before
                .pointer("/normal/today_signed")
                .map(truthy)
                .unwrap_or(false);
            if signed {
                known_record = Some(before);
                steps.push(json!({"name": "签到", "status": "skip", "message": "今天已经签过了"}));
            } else {
                stage("正在签到");
                match sign_in(&token) {
                    Ok(_) => match sign_record(&token) {
                        Ok(record) => {
                            steps.push(sign_step(&before, &record));
                            if record
                                .pointer("/normal/today_signed")
                                .map(truthy)
                                .unwrap_or(false)
                            {
                                known_record = Some(record);
                            }
                        }
                        Err(e) => {
                            steps.push(json!({"name": "签到", "status": "error", "message": e.message}));
                        }
                    },
                    Err(e) => {
                        steps.push(json!({"name": "签到", "status": "error", "message": e.message}));
                    }
                }
            }
        }
        Err(e) => {
            if e.code == Some(CODE_SIGNED_TODAY) {
                steps.push(json!({"name": "签到", "status": "skip", "message": "今天已经签过了"}));
            } else {
                steps.push(json!({"name": "签到", "status": "error", "message": e.message}));
            }
        }
    }
    let mut known_tasks: Option<Value> = None;
    match complete_daily_tasks(root, &token) {
        Ok(data) => {
            known_tasks = Some(data.tasks.clone());
            let mut unfinished: Vec<String> = Vec::new();
            for (name, info) in &data.progress {
                if !info.get("done").map(truthy).unwrap_or(false) {
                    unfinished.push(format!(
                        "{name} {}/{}",
                        as_i64(info.get("after").unwrap_or(&json!(0))),
                        as_i64(info.get("max").unwrap_or(&json!(0)))
                    ));
                }
            }
            let mut message = if !data.actions.is_empty() {
                let mut m = data.actions.join("、");
                if !unfinished.is_empty() {
                    m.push_str(&format!("；未完成：{}", unfinished.join("、")));
                }
                m
            } else if unfinished.is_empty() {
                "今天的任务已经完成了".to_string()
            } else {
                format!("没有可执行的动作：{}", unfinished.join("、"))
            };
            if !data.skipped.is_empty() {
                message.push_str(&format!(
                    "；跳过：{}",
                    data.skipped.iter().take(2).cloned().collect::<Vec<_>>().join("；")
                ));
                if data.skipped.len() > 2 {
                    message.push_str(&format!(" 等 {} 条", data.skipped.len()));
                }
            }
            let status = if !data.actions.is_empty() && unfinished.is_empty() {
                "ok"
            } else if data.actions.is_empty() && unfinished.is_empty() {
                "skip"
            } else {
                "error"
            };
            steps.push(json!({"name": "每日任务", "status": status, "message": message}));
        }
        Err(e) => {
            steps.push(json!({"name": "每日任务", "status": "error", "message": e.message}));
        }
    }
    if auto && auto_exchange(root) {
        stage("自动兑换");
        match run_exchange_plan(&token, &DEFAULT_PLAN, None) {
            Ok(data) => {
                let exchanged = data
                    .get("exchanged")
                    .and_then(Value::as_array)
                    .map(|a| !a.is_empty())
                    .unwrap_or(false);
                steps.push(json!({
                    "name": "兑换",
                    "status": if exchanged {"ok"} else {"skip"},
                    "message": exchange_message(&data),
                }));
            }
            Err(e) => {
                steps.push(json!({"name": "兑换", "status": "error", "message": e.message}));
            }
        }
    }
    let ok = steps
        .iter()
        .all(|s| s.get("status").and_then(Value::as_str) != Some("error"));
    Ok(json!({
        "ok": ok,
        "steps": steps,
        "account": safe_snapshot(root, &token, known_tasks, known_record),
    }))
}

pub fn one_click_api(
    root: &Path,
    cache: &Path,
    manual: Option<&Value>,
    cost: i64,
    auto: bool,
) -> Value {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return api_error(&CErr::new("上一次「一键完成」还在执行，请稍等几秒", None));
    }
    let _guard = RunGuard;
    match one_click_locked(root, cache, manual, cost, auto) {
        Ok(data) => json!({"status": "success", "data": data}),
        Err(e) => api_error(&e),
    }
}

#[test]
fn community_token_storage_is_encrypted() {
    let root = std::env::temp_dir().join(format!(
        "xkl-community-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_millis()
    ));
    fs::create_dir_all(data_dir(&root)).unwrap();
    let payload = URL_SAFE_NO_PAD.encode(b"{\"exp\":9999999999,\"uid\":\"1001\"}");
    let token = format!("header.{payload}.sig");
    let mut record = Map::new();
    record.insert("token".into(), Value::String(token.clone()));
    record.insert("uid".into(), json!("1001"));
    record.insert("exp".into(), json!(9999999999i64));
    save_account(&root, &record).unwrap();
    let raw = fs::read_to_string(account_path(&root)).unwrap();
    assert!(!raw.contains(&token));
    assert!(raw.contains("dpapi:"));
    let loaded = load_account(&root);
    assert_eq!(as_string(loaded.get("token")), token);
    assert!(token_valid(&loaded));
    assert!(auto_exchange(&root));
    assert!(!set_auto(&root, false));
    assert!(!auto_exchange(&root));
    assert!(set_auto(&root, true));
    let _ = fs::remove_dir_all(root);
}
