use crate::{capture, http, proxy};
use serde_json::{json, Value};
use std::path::Path;

const BASE_URL_HOST: &str = "gf2-gacha-record.sunborngame.com";
const MAX_PAGES: usize = 200;
const POOLS: [(&str, &str, &str); 5] = [
    ("1", "常驻池", "permanent_pool"),
    ("3", "角色池", "character_pool"),
    ("4", "武器池", "weapon_pool"),
    ("6", "自选角色池", "custom_character_pool"),
    ("7", "自选武器池", "custom_weapon_pool"),
];

fn error_value(kind: &str, msg: &str) -> Value {
    json!({"kind": kind, "msg": msg, "status": Value::Null, "code": Value::Null})
}

fn with_page(mut error: Value, pool: &str, page: usize, ok_pages: usize) -> Value {
    if let Some(obj) = error.as_object_mut() {
        obj.insert("pool".into(), json!(pool));
        obj.insert("page".into(), json!(page));
        obj.insert("ok_pages".into(), json!(ok_pages));
    }
    error
}

fn describe_replay_error(error: &Value, info: &Value) -> String {
    let kind = error["kind"].as_str().unwrap_or("");
    let pool = error["pool"].as_str();
    let prefix = match kind {
        "network" => "网络请求失败",
        "http" => "服务器返回异常状态码",
        "parse" => "接口返回内容异常",
        "api" => "接口返回错误",
        "pagination" => "分页数据异常",
        "internal" => "内部异常",
        _ => "获取抽卡记录失败",
    };
    let msg = format!(
        "{prefix}：{}",
        error["msg"].as_str().unwrap_or("无描述")
    );
    let mut msg = match pool {
        Some(pool) => format!("{pool}：{msg}"),
        None => msg,
    };
    if let Some(page) = error["page"].as_u64() {
        msg.push_str(&format!(
            "（中断于第 {page} 页，之前已成功 {} 页）",
            error["ok_pages"].as_u64().unwrap_or(0)
        ));
    }
    let mut hints: Vec<String> = Vec::new();
    match kind {
        "api" => hints.push(
            "Authorization 可能已过期，请在游戏里重新打开一次「招募 · 访问详情」页面，再点『更新记录』"
                .into(),
        ),
        "http" => hints.push(
            "请先在游戏里重新打开「招募 · 访问详情」页面刷新 token；若仍失败，可能是接口有变动"
                .into(),
        ),
        "network" => {
            hints.push("请检查网络；如果开了其它代理 / 加速器 / VPN，请先关掉".into())
        }
        _ => {}
    }
    if let Some(age) = info["age_text"].as_str() {
        hints.push(format!("当前这份请求捕获于 {age}"));
    }
    if hints.is_empty() {
        msg
    } else {
        format!("{msg}（{}）", hints.join("；"))
    }
}

fn fetch_uid(data: &Value) -> Option<String> {
    let authorization = capture::header(data, "Authorization");
    if authorization.is_empty() {
        return None;
    }
    let headers = vec![
        (
            "User-Agent".to_string(),
            "UnityPlayer/2019.4.40f1 (UnityWebRequest/1.0, libcurl/7.80.0-DEV)".to_string(),
        ),
        ("Accept".to_string(), "*/*".to_string()),
        ("Authorization".to_string(), authorization),
        ("Content-Type".to_string(), "application/json".to_string()),
        ("X-Unity-Version".to_string(), "2019.4.40f1".to_string()),
    ];
    let response = http::request(
        "POST",
        "gf2-zoneinfo.sunborngame.com",
        443,
        true,
        "/account/info",
        &headers,
        Some(b"{}"),
        10000,
    )
    .ok()?;
    if response.status != 200 {
        return None;
    }
    let payload: Value = serde_json::from_slice(&response.body).ok()?;
    if payload["code"].as_i64() != Some(0) {
        return None;
    }
    match payload["data"]["uid"].clone() {
        Value::String(s) if !s.is_empty() => Some(s),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn fetch_pool(base: &Value, pool_id: &str, pool_name: &str) -> Result<Vec<Value>, Value> {
    let mut body = base
        .get("body")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    body.insert("type_id".into(), Value::String(pool_id.to_string()));
    body.insert("limit".into(), Value::String("20".into()));
    body.remove("next");
    let query = proxy::encode_query_params(base.get("params").unwrap_or(&json!({})));
    let path = if query.is_empty() {
        "/list".to_string()
    } else {
        format!("/list?{query}")
    };
    let mut headers: Vec<(String, String)> = base
        .get("headers")
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .map(|(k, v)| {
                    let text = match v {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    (k.clone(), text)
                })
                .collect()
        })
        .unwrap_or_default();
    if !headers
        .iter()
        .any(|(k, _)| k.eq_ignore_ascii_case("Content-Type"))
    {
        headers.push((
            "Content-Type".into(),
            "application/x-www-form-urlencoded".into(),
        ));
    }
    let mut pages: Vec<Value> = Vec::new();
    let mut page = 1usize;
    loop {
        let form = proxy::form_encode(&body);
        let response = match http::request(
            "POST",
            BASE_URL_HOST,
            443,
            true,
            &path,
            &headers,
            Some(form.as_bytes()),
            12000,
        ) {
            Ok(r) => r,
            Err(e) => {
                return Err(with_page(
                    error_value("network", &format!("请求失败: {e}")),
                    pool_name,
                    page,
                    pages.len(),
                ))
            }
        };
        let text = String::from_utf8_lossy(&response.body).to_string();
        if response.status != 200 {
            let preview: String = text
                .trim()
                .replace('\n', " ")
                .chars()
                .take(120)
                .collect();
            let mut err = error_value("http", &format!("服务器返回 HTTP {} {preview}", response.status));
            err["status"] = json!(response.status);
            return Err(with_page(err, pool_name, page, pages.len()));
        }
        let payload: Value = match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(_) => {
                let preview: String = text
                    .trim()
                    .replace('\n', " ")
                    .chars()
                    .take(120)
                    .collect();
                let mut err = error_value(
                    "parse",
                    &format!("返回内容不是 JSON（可能被代理/防火墙改写）: {preview}"),
                );
                err["status"] = json!(response.status);
                return Err(with_page(err, pool_name, page, pages.len()));
            }
        };
        if !payload.is_object() {
            let mut err = error_value("parse", "返回内容结构异常");
            err["status"] = json!(response.status);
            return Err(with_page(err, pool_name, page, pages.len()));
        }
        let code = payload.get("code").cloned().unwrap_or(Value::Null);
        if code.as_i64() != Some(0) {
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
                .unwrap_or("无描述")
                .to_string();
            let mut err = error_value(
                "api",
                &format!("接口返回 code={code}：{detail}"),
            );
            err["status"] = json!(response.status);
            err["code"] = code;
            return Err(with_page(err, pool_name, page, pages.len()));
        }
        let Some(data_obj) = payload.get("data").and_then(Value::as_object) else {
            let mut err = error_value("parse", "返回内容缺少分页字段 next");
            err["status"] = json!(response.status);
            err["code"] = code;
            return Err(with_page(err, pool_name, page, pages.len()));
        };
        if !data_obj.contains_key("next") {
            let mut err = error_value("parse", "返回内容缺少分页字段 next");
            err["status"] = json!(response.status);
            err["code"] = code;
            return Err(with_page(err, pool_name, page, pages.len()));
        }
        let next_value = data_obj
            .get("next")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        pages.push(payload);
        if next_value.is_empty() {
            break;
        }
        body.insert("next".into(), Value::String(next_value));
        page += 1;
        if page > MAX_PAGES {
            return Err(with_page(
                error_value("pagination", &format!("分页超过 {MAX_PAGES} 页，疑似接口异常")),
                pool_name,
                page,
                pages.len(),
            ));
        }
    }
    Ok(pages)
}

pub fn get_gacha(cache: &Path, proxy_status: Value) -> Value {
    let info = capture::describe(cache);
    if !info["replayable"].as_bool().unwrap_or(false) {
        let (code, msg) = if !info["exists"].as_bool().unwrap_or(false)
            || info["size"].as_u64().unwrap_or(0) == 0
        {
            (
                "no_capture",
                format!("还没有抓到游戏请求。{}", capture::HINT_OPEN_GACHA_PAGE),
            )
        } else if !info["has_authorization"].as_bool().unwrap_or(false) {
            (
                "no_auth",
                format!(
                    "捕获到的请求里没有 Authorization（多半是同域名下的其它请求，不是抽卡记录）。{}",
                    capture::HINT_OPEN_GACHA_PAGE
                ),
            )
        } else {
            (
                "bad_capture",
                format!(
                    "捕获到的请求不完整（缺少请求体）。{}",
                    capture::HINT_OPEN_GACHA_PAGE
                ),
            )
        };
        return json!({
            "status": "error",
            "code": code,
            "msg": msg,
            "capture": info,
        });
    }
    let Some(data) = capture::load(cache) else {
        return json!({
            "status": "error",
            "code": "no_capture",
            "msg": format!("还没有抓到游戏请求。{}", capture::HINT_OPEN_GACHA_PAGE),
            "capture": info,
        });
    };
    let uid = fetch_uid(&data);
    let base = std::sync::Arc::new(data);
    let handles: Vec<_> = POOLS
        .iter()
        .map(|(id, name, _)| {
            let base = base.clone();
            let id = id.to_string();
            let name = name.to_string();
            std::thread::spawn(move || fetch_pool(&base, &id, &name))
        })
        .collect();
    let mut gacha = serde_json::Map::new();
    let mut first_error: Option<Value> = None;
    for ((_, _, key), handle) in POOLS.iter().zip(handles) {
        match handle.join() {
            Ok(Ok(pages)) => {
                gacha.insert((*key).to_owned(), Value::Array(pages));
            }
            Ok(Err(error)) => {
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
            Err(_) => {
                if first_error.is_none() {
                    first_error = Some(error_value("internal", "内部异常: 线程异常"));
                }
            }
        }
    }
    if let Some(error) = first_error {
        let msg = describe_replay_error(&error, &info);
        return json!({
            "status": "error",
            "code": error["kind"].as_str().unwrap_or("unknown"),
            "msg": msg,
            "detail": error,
            "capture": info,
            "proxy": proxy_status,
        });
    }
    json!({
        "status": "success",
        "msg": "获取抽卡记录成功",
        "data": {
            "uid": uid,
            "gacha": Value::Object(gacha),
        },
        "capture": info,
        "proxy": proxy_status,
    })
}
