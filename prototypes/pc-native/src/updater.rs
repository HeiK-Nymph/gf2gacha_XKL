use crate::{exchange, http, Result};
use base64::Engine as _;
use ring::signature::UnparsedPublicKey;
use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{json, Map, Number, Value};
use std::collections::BTreeSet;
use std::fmt;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::windows::fs::MetadataExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use zip::ZipArchive;

pub const KEY_ID: &str = "pc-1";
pub const BUILD: u64 = 20000;
const SINGLE_BINARY: &str = "gf2gacha_XKL.exe";
const MANIFEST_URL: &str = "https://r2.gf2gacha-xkl.uk/version.json";
const MAX_MANIFEST: usize = 65536;
const MAX_PACKAGE: u64 = 128 << 20;
const MAX_BINARY: u64 = 64 << 20;
const MAX_METADATA: u64 = 65536;
const FILES: [&str; 3] = ["gf2gacha_XKL.exe", "WebView2Loader.dll", "package.json"];
const PUBLIC_KEY: &[u8; 32] = include_bytes!("../../../pc-1.pub");
const RUNONCE_KEY_PATH: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\RunOnce";
const RUNONCE_VALUE_NAME: &str = "gf2gacha_XKL_recovery";
const RECOVERABLE_STATES: [&str; 8] = [
    "starting",
    "downloading",
    "verified",
    "backed_up",
    "installing",
    "switched",
    "health_check",
    "failed",
];

struct Strict(Value);

impl<'de> Deserialize<'de> for Strict {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        deserializer.deserialize_any(StrictVisitor)
    }
}

struct StrictVisitor;

impl<'de> Visitor<'de> for StrictVisitor {
    type Value = Strict;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("JSON value")
    }
    fn visit_bool<E>(self, v: bool) -> std::result::Result<Strict, E> {
        Ok(Strict(Value::Bool(v)))
    }
    fn visit_i64<E>(self, v: i64) -> std::result::Result<Strict, E> {
        Ok(Strict(Value::Number(Number::from(v))))
    }
    fn visit_u64<E>(self, v: u64) -> std::result::Result<Strict, E> {
        Ok(Strict(Value::Number(Number::from(v))))
    }
    fn visit_f64<E: de::Error>(self, v: f64) -> std::result::Result<Strict, E> {
        Number::from_f64(v)
            .map(|n| Strict(Value::Number(n)))
            .ok_or_else(|| E::custom("unsupported number"))
    }
    fn visit_str<E: de::Error>(self, v: &str) -> std::result::Result<Strict, E> {
        Ok(Strict(Value::String(v.to_owned())))
    }
    fn visit_string<E>(self, v: String) -> std::result::Result<Strict, E> {
        Ok(Strict(Value::String(v)))
    }
    fn visit_unit<E>(self) -> std::result::Result<Strict, E> {
        Ok(Strict(Value::Null))
    }
    fn visit_none<E>(self) -> std::result::Result<Strict, E> {
        Ok(Strict(Value::Null))
    }
    fn visit_some<D: Deserializer<'de>>(self, d: D) -> std::result::Result<Strict, D::Error> {
        Strict::deserialize(d)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> std::result::Result<Strict, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element::<Strict>()? {
            items.push(item.0);
        }
        Ok(Strict(Value::Array(items)))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<Strict, A::Error> {
        let mut object = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if object.contains_key(&key) {
                return Err(de::Error::custom("JSON 包含重复键"));
            }
            let value: Strict = map.next_value()?;
            object.insert(key, value.0);
        }
        Ok(Strict(Value::Object(object)))
    }
}

fn fail<T>(message: impl Into<String>) -> Result<T> {
    Err(std::io::Error::other(message.into()).into())
}

fn check(condition: bool, message: impl Into<String>) -> Result<()> {
    if condition {
        Ok(())
    } else {
        fail(message)
    }
}

fn parse_strict(raw: &[u8], limit: usize) -> Result<Value> {
    check(raw.len() <= limit, "JSON 数据过大")?;
    let value: Strict = serde_json::from_slice(raw).map_err(|e| format!("JSON 解析失败: {e}"))?;
    Ok(value.0)
}

fn parse_version(text: &str) -> Result<(u64, u64, u64)> {
    let parts: Vec<&str> = text.split('.').collect();
    check(parts.len() == 3, "版本号格式无效")?;
    let mut out = [0u64; 3];
    for (i, part) in parts.iter().enumerate() {
        check(
            !part.is_empty()
                && part.len() <= 6
                && part.bytes().all(|b| b.is_ascii_digit())
                && (part.len() == 1 || !part.starts_with('0')),
            "版本号格式无效",
        )?;
        out[i] = part.parse().map_err(|_| "版本号格式无效")?;
    }
    Ok((out[0], out[1], out[2]))
}

fn sha256_hex(data: &[u8]) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, data);
    digest.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut data = Vec::new();
    file.read_to_end(&mut data)?;
    Ok(sha256_hex(&data))
}

fn now_string() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

fn epoch_f64() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn write_json(path: &Path, value: &Value) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    exchange::atomic(path, &serde_json::to_vec(value)?)?;
    Ok(())
}

fn log_line(log_path: &Path, message: &str) {
    if let Some(parent) = log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(log_path) {
        let _ = writeln!(file, "[{}] {}", now_string(), message);
    }
    let _ = message;
}

struct Paths {
    install_root: PathBuf,
    local_root: PathBuf,
    logs: PathBuf,
    state: PathBuf,
    contract: PathBuf,
    legacy_contract: PathBuf,
    updates: PathBuf,
    log: PathBuf,
}

impl Paths {
    fn new(install_root: &Path, local_root: &Path) -> Self {
        let logs = local_root.join("logs");
        Paths {
            install_root: install_root.to_path_buf(),
            local_root: local_root.to_path_buf(),
            state: logs.join("update_state.json"),
            contract: logs.join("manifest_contract.json"),
            legacy_contract: install_root.join("_internal").join("logs").join("bridge_contract.json"),
            updates: local_root.join("updates"),
            log: logs.join("updater.log"),
            logs,
        }
    }
    fn from_updater_log(updater_log: &Path, install_root: &Path) -> Self {
        let logs = updater_log.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();
        let local_root = logs.parent().map(Path::to_path_buf).unwrap_or_else(|| logs.clone());
        Paths::new(install_root, &local_root)
    }
}

fn loopback_override(name: &str) -> Option<String> {
    let value = std::env::var(name).ok()?;
    let trimmed = value.trim();
    if trimmed.starts_with("http://127.0.0.1:") || trimmed.starts_with("http://localhost:") {
        Some(trimmed.trim_end_matches('/').to_string())
    } else {
        None
    }
}

fn manifest_url() -> String {
    loopback_override("GF2XKL_BRIDGE_TEST_MANIFEST_URL").unwrap_or_else(|| MANIFEST_URL.to_string())
}

fn package_url(channel: &str, version: &str, build: u64) -> String {
    if let Some(origin) = loopback_override("GF2XKL_BRIDGE_TEST_ORIGIN") {
        return format!("{origin}/releases/pc/{channel}/{version}-{build}.zip");
    }
    format!("https://r2.gf2gacha-xkl.uk/releases/pc/{channel}/{version}-{build}.zip")
}

fn split_url(url: &str) -> Result<(String, u16, bool, String)> {
    let (scheme, rest, default_port) = if let Some(rest) = url.strip_prefix("https://") {
        ("https", rest, 443)
    } else if let Some(rest) = url.strip_prefix("http://") {
        ("http", rest, 80)
    } else {
        return fail("不支持的下载地址");
    };
    let (host_port, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    check(!host_port.is_empty(), "下载地址无效")?;
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse::<u16>().map_err(|_| "下载端口无效")?),
        None => (host_port.to_string(), default_port),
    };
    Ok((host, port, scheme == "https", path.to_string()))
}

fn fetch_url(url: &str, limit: usize, timeout_ms: i32) -> Result<Vec<u8>> {
    let (host, port, secure, path) = split_url(url)?;
    let response = http::request("GET", &host, port, secure, &path, &[], None, timeout_ms)?;
    check(response.status == 200, format!("下载失败 HTTP {}", response.status))?;
    check(response.body.len() <= limit, "响应超过大小限制")?;
    Ok(response.body)
}

fn load_accepted_revision(paths: &Paths) -> (u64, bool) {
    let local = read_json(&paths.contract)
        .and_then(|v| v["revision"].as_u64())
        .unwrap_or(0);
    let legacy = read_json(&paths.legacy_contract)
        .and_then(|v| v["revision"].as_u64())
        .unwrap_or(0);
    let accepted = local.max(legacy);
    (accepted, local != accepted)
}

fn save_contract(paths: &Paths, revision: u64, extra: Option<&Value>) -> Result<()> {
    let mut contract = read_json(&paths.contract).unwrap_or_else(|| json!({}));
    let old = contract.get("revision").and_then(Value::as_u64).unwrap_or(0);
    if revision >= old {
        contract["revision"] = json!(revision);
        contract["key_id"] = json!(KEY_ID);
        contract["accepted_at"] = json!(now_string());
        if let Some(extra) = extra {
            if let Some(obj) = extra.as_object() {
                for (k, v) in obj {
                    contract[k] = v.clone();
                }
            }
        }
        write_json(&paths.contract, &contract)?;
    }
    Ok(())
}

fn verify_manifest(raw: &[u8], accepted: u64) -> Result<(Value, u64)> {
    let mut doc = parse_strict(raw, MAX_MANIFEST)?;
    let signature = doc
        .get("signature")
        .and_then(Value::as_str)
        .ok_or("清单缺少签名")?
        .to_string();
    let sig = base64::engine::general_purpose::STANDARD
        .decode(signature.as_bytes())
        .map_err(|_| "签名编码无效")?;
    let object = doc.as_object_mut().ok_or("清单顶层必须是对象")?;
    object.remove("signature");
    let canonical = serde_json::to_vec(&Value::Object(object.clone()))?;
    let key = UnparsedPublicKey::new(&ring::signature::ED25519, PUBLIC_KEY);
    key.verify(&canonical, &sig)
        .map_err(|_| "清单签名校验失败")?;
    check(doc["key_id"].as_str() == Some(KEY_ID), "未知的签名密钥标识")?;
    let revision = doc["revision"]
        .as_u64()
        .filter(|r| *r > 0 && *r < (1u64 << 53))
        .ok_or("修订号无效")?;
    check(revision >= accepted, "清单修订号低于本机已接受版本")?;
    Ok((doc, revision))
}

struct Entry {
    version_text: String,
    version: (u64, u64, u64),
    build: u64,
    size: u64,
    sha256: String,
    download_url: String,
}

fn validate_entry(channel: &str, item: &Value) -> Result<Entry> {
    check(item.is_object(), format!("{channel} 入口不是对象"))?;
    let version_text = item["current_version"].as_str().ok_or("版本号无效")?.to_string();
    let version = parse_version(&version_text)?;
    let build = item["build"]
        .as_u64()
        .filter(|b| *b > 0 && *b < (1u64 << 53))
        .ok_or("build 无效")?;
    check(item["channel"].as_str() == Some(channel), "通道不正确")?;
    let expected = package_url(channel, &version_text, build);
    let download_url = item["download_url"].as_str().ok_or("缺少下载地址")?;
    check(download_url == expected, "下载来源不被允许")?;
    let size = item["size"]
        .as_u64()
        .filter(|s| *s > 0 && *s <= MAX_PACKAGE)
        .ok_or("包大小无效")?;
    let sha256 = item["sha256"].as_str().ok_or("缺少摘要")?.to_string();
    check(
        sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit()),
        "摘要格式无效",
    )?;
    Ok(Entry {
        version_text,
        version,
        build,
        size,
        sha256: sha256.to_ascii_lowercase(),
        download_url: download_url.to_string(),
    })
}

enum Eval {
    Update(Value, Entry, u64),
    Paused(u64),
    None(String),
}

fn evaluate(paths: &Paths, current: &str) -> Result<Eval> {
    let raw = fetch_url(&manifest_url(), MAX_MANIFEST, 15000)?;
    evaluate_raw(paths, &raw, current)
}

fn evaluate_raw(paths: &Paths, raw: &[u8], current: &str) -> Result<Eval> {
    let (accepted, stale_local) = load_accepted_revision(paths);
    let (doc, revision) = verify_manifest(raw, accepted)?;
    if revision > accepted || stale_local {
        save_contract(paths, revision, None)?;
    }
    let latest = doc.get("latest").cloned().ok_or("清单缺少 latest")?;
    check(latest.is_object(), "清单缺少 latest")?;
    if latest["enabled"].as_bool() != Some(true) {
        save_contract(paths, revision, None)?;
        return Ok(Eval::Paused(revision));
    }
    check(latest["package_format"].as_u64() == Some(3), "目标包格式不受支持")?;
    let top = validate_entry("bridge", &doc)?;
    let min_bridge = latest["min_bridge_build"]
        .as_u64()
        .filter(|b| *b > 0 && *b < (1u64 << 53))
        .ok_or("min_bridge_build 无效")?;
    check(
        top.version >= (1, 1, 18) && top.build >= 10118 && 10118 >= min_bridge,
        "桥接版不可达或被暂停",
    )?;
    let stable = validate_entry("stable", &latest)?;
    check(stable.version >= (2, 0, 0), "目标版本低于 2.0.0")?;
    let current_tuple = parse_version(current)?;
    let local_build = crate::version::build();
    check(stable.version >= current_tuple, "目标版本低于当前版本")?;
    check(stable.build >= local_build, "目标构建号未递增")?;
    if stable.version == current_tuple && stable.build == local_build {
        save_contract(paths, revision, None)?;
        return Ok(Eval::None("当前已是最新版本".into()));
    }
    save_contract(
        paths,
        revision,
        Some(&json!({
            "target_version": stable.version_text,
            "target_build": stable.build,
        })),
    )?;
    let entry = stable;
    Ok(Eval::Update(latest, entry, revision))
}

pub fn version_info(updater_log: &Path, install_root: &Path) -> Value {
    let paths = Paths::from_updater_log(updater_log, install_root);
    let current = crate::version::VERSION;
    match evaluate(&paths, current) {
        Ok(Eval::Update(latest, entry, _)) => json!({
            "status": "success",
            "current_version": current,
            "channel": crate::version::CHANNEL,
            "build": crate::version::build(),
            "has_update": true,
            "latest_version": entry.version_text,
            "sha256": entry.sha256,
            "size": entry.size,
            "notes": latest["update_info"].as_str().unwrap_or(""),
            "message": format!("发现新版本 v{}", entry.version_text),
        }),
        Ok(Eval::Paused(_)) => json!({
            "status": "success",
            "current_version": current,
            "channel": crate::version::CHANNEL,
            "build": crate::version::build(),
            "has_update": false,
            "message": "更新已暂停",
        }),
        Ok(Eval::None(message)) => json!({
            "status": "success",
            "current_version": current,
            "channel": crate::version::CHANNEL,
            "build": crate::version::build(),
            "has_update": false,
            "message": message,
        }),
        Err(error) => json!({
            "status": "error",
            "current_version": current,
            "has_update": false,
            "message": error.to_string(),
        }),
    }
}

fn native_health_seconds() -> f64 {
    std::env::var("GF2XKL_BRIDGE_HEALTH_SECONDS")
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| *v > 0.0)
        .unwrap_or(90.0)
}

fn state_fields(
    phase: &str,
    from: &str,
    to: &str,
    target_build: u64,
    txn_id: &str,
    extra: Value,
) -> Value {
    let mut value = json!({
        "phase": phase,
        "mode": "native",
        "from": from,
        "to": to,
        "target_build": target_build,
        "txn_id": txn_id,
        "error": "",
        "updated_at": chrono::Utc::now().to_rfc3339(),
    });
    if let (Some(map), Some(extra_map)) = (value.as_object_mut(), extra.as_object()) {
        for (k, v) in extra_map {
            map.insert(k.clone(), v.clone());
        }
    }
    value
}

fn write_state_checked(paths: &Paths, value: &Value) -> Result<()> {
    write_json(&paths.state, value)
}

/// 非终态阶段写更新状态：失败只记录日志，不中断事务；终态收尾必须使用 write_state_checked。
fn write_state(paths: &Paths, value: &Value) {
    if let Err(error) = write_state_checked(paths, value) {
        log_line(
            &paths.log,
            &format!(
                "写入更新状态失败 txn={} 阶段={} 文件=logs/update_state.json 系统错误={error}",
                value["txn_id"].as_str().unwrap_or(""),
                value["phase"].as_str().unwrap_or("")
            ),
        );
    }
}

fn read_state(paths: &Paths) -> Value {
    read_json(&paths.state).unwrap_or_else(|| json!({"phase": "idle"}))
}

fn txn_dir(paths: &Paths, txn_id: &str) -> PathBuf {
    paths.updates.join(txn_id)
}

fn journal_path(paths: &Paths, txn_id: &str) -> PathBuf {
    txn_dir(paths, txn_id).join("journal.json")
}

fn write_journal_file(paths: &Paths, txn_id: &str, journal: &Value) -> Result<()> {
    write_json(&journal_path(paths, txn_id), journal)
}

fn write_current_index(paths: &Paths, txn_id: &str, state: &str) -> Result<()> {
    write_json(
        &paths.updates.join("current.json"),
        &json!({"txn_id": txn_id, "state": state}),
    )
}

fn write_journal(paths: &Paths, txn_id: &str, journal: &Value) -> Result<()> {
    write_journal_file(paths, txn_id, journal).map_err(|error| {
        std::io::Error::other(format!(
            "写事务日志失败 文件=updates/{txn_id}/journal.json 系统错误={error}"
        ))
    })?;
    let state = journal["state"].as_str().unwrap_or("");
    write_current_index(paths, txn_id, state).map_err(|error| {
        std::io::Error::other(format!(
            "写事务索引失败 文件=updates/current.json 系统错误={error}"
        ))
    })?;
    Ok(())
}

fn new_txn_id() -> String {
    format!(
        "{}-{}",
        chrono::Local::now().format("%Y%m%d%H%M%S"),
        std::process::id()
    )
}

fn request_exit_flag() -> bool {
    std::env::var("GF2XKL_SKIP_LAUNCH").ok().as_deref() == Some("1")
}

fn copy_current_worker(paths: &Paths) -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let dir = std::env::temp_dir().join(format!("gf2-native-update-{}", new_txn_id()));
    fs::create_dir_all(&dir)?;
    let worker = dir.join("worker.exe");
    fs::copy(&exe, &worker)?;
    let _ = paths;
    Ok(worker)
}

fn spawn_detached(program: &Path, args: &[String]) -> Result<()> {
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .spawn()?;
    Ok(())
}

pub fn start_update(install_root: &Path, _local_root: &Path, updater_log: &Path) -> Result<Value> {
    let paths = Paths::from_updater_log(updater_log, install_root);
    let current = crate::version::VERSION;
    let (latest, entry, revision) = match evaluate(&paths, current) {
        Ok(Eval::Update(latest, entry, revision)) => (latest, entry, revision),
        Ok(Eval::Paused(_)) => return Ok(json!({"status":"error","message":"更新已暂停"})),
        Ok(Eval::None(message)) => return Ok(json!({"status":"error","message":message})),
        Err(error) => return Ok(json!({"status":"error","message":error.to_string()})),
    };
    let txn_id = new_txn_id();
    let state = state_fields(
        "starting",
        current,
        &entry.version_text,
        entry.build,
        &txn_id,
        json!({
            "download_url": entry.download_url,
            "sha256": entry.sha256,
            "size": entry.size,
            "revision": revision,
            "update_info": latest["update_info"].as_str().unwrap_or(""),
        }),
    );
    write_state(&paths, &state);
    let worker = copy_current_worker(&paths)?;
    spawn_detached(
        &worker,
        &[
            "--native-update-worker".into(),
            "update".into(),
            paths.install_root.display().to_string(),
            paths.local_root.display().to_string(),
            txn_id,
        ],
    )?;
    Ok(json!({"status":"success","message":"更新器已启动"}))
}

fn replace_retry(source: &Path, target: &Path, timeout: f64) -> Result<()> {
    let deadline = std::time::Instant::now() + Duration::from_secs_f64(timeout);
    loop {
        match fs::rename(source, target) {
            Ok(()) => return Ok(()),
            Err(error) => {
                if matches!(error.kind(), std::io::ErrorKind::PermissionDenied)
                    || matches!(error.raw_os_error(), Some(5 | 32))
                {
                    if std::time::Instant::now() >= deadline {
                        return Err(error.into());
                    }
                    std::thread::sleep(Duration::from_millis(500));
                } else {
                    return Err(error.into());
                }
            }
        }
    }
}

fn install_file(staging: &Path, target: &Path) -> Result<()> {
    let data = fs::read(staging)?;
    let name = target.file_name().ok_or("目标文件名无效")?.to_string_lossy();
    let tmp = target.with_file_name(format!(
        ".{name}.new-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_micros()
    ));
    {
        let mut file = File::create(&tmp)?;
        file.write_all(&data)?;
        let _ = file.sync_all();
    }
    match replace_retry(&tmp, target, 30.0) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = fs::remove_file(&tmp);
            Err(error)
        }
    }
}

fn copy_backup(source: &Path, backup: &Path) -> Result<()> {
    fs::copy(source, backup)?;
    Ok(())
}

const LEGACY_MANIFEST_FILES: [&str; 2] = ["gf2gacha_XKL.exe", "WebView2Loader.dll"];
const LEGACY_COMPANIONS: [&str; 2] = ["WebView2Loader.dll", "package.json"];

fn valid_sha256_text(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// 与 Python backend.pc_update.legacy_native_files 使用同一组规则。
fn legacy_companions(install_root: &Path) -> std::result::Result<Vec<&'static str>, String> {
    let info_path = install_root.join("package.json");
    let meta = match fs::symlink_metadata(&info_path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("无法读取 package.json: {error}")),
    };
    if !meta.is_file() || (meta.file_attributes() & 0x400 != 0) {
        return Err("package.json 不是普通文件".into());
    }
    if meta.len() > MAX_METADATA {
        return Err("package.json 过大".into());
    }
    let raw = fs::read(&info_path).map_err(|e| format!("无法读取 package.json: {e}"))?;
    let info = parse_strict(&raw, MAX_METADATA as usize)
        .map_err(|e| format!("package.json 无法解析: {e}"))?;
    let Some(obj) = info.as_object() else {
        return Err("package.json 不是对象".into());
    };
    let package_format = obj.get("package_format").and_then(Value::as_u64);
    if package_format != Some(2) {
        return Err("package.json 不是格式 2 清单".into());
    }
    let version = obj
        .get("current_version")
        .and_then(Value::as_str)
        .ok_or_else(|| "旧清单版本字段无效".to_string())?;
    parse_version(version).map_err(|_| "旧清单版本字段无效".to_string())?;
    if !obj
        .get("channel")
        .and_then(Value::as_str)
        .is_some_and(|value| !value.trim().is_empty())
    {
        return Err("旧清单通道字段无效".into());
    }
    let build = obj.get("build").and_then(Value::as_u64);
    if !matches!(build, Some(value) if value > 0 && value < (1u64 << 53)) {
        return Err("旧清单 build 字段无效".into());
    }
    let files = obj
        .get("files")
        .and_then(Value::as_object)
        .ok_or_else(|| "旧清单文件集合不符合约定".to_string())?;
    if files.len() != LEGACY_MANIFEST_FILES.len()
        || !LEGACY_MANIFEST_FILES
            .iter()
            .all(|name| files.contains_key(*name))
    {
        return Err("旧清单文件集合不符合约定".into());
    }
    for name in LEGACY_MANIFEST_FILES {
        let digest = files.get(name).and_then(Value::as_str);
        if !digest.is_some_and(valid_sha256_text) {
            return Err(format!("旧清单摘要无效: {name}"));
        }
    }
    let dll_path = install_root.join("WebView2Loader.dll");
    let dll_meta = match fs::symlink_metadata(&dll_path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err("旧 DLL 缺失".into())
        }
        Err(error) => return Err(format!("无法读取旧 DLL 信息: {error}")),
    };
    if !dll_meta.is_file() || (dll_meta.file_attributes() & 0x400 != 0) {
        return Err("旧 DLL 不是普通文件".into());
    }
    if dll_meta.len() > MAX_BINARY {
        return Err("旧 DLL 过大".into());
    }
    let expected = files
        .get("WebView2Loader.dll")
        .and_then(Value::as_str)
        .unwrap_or("");
    let actual = sha256_file(&dll_path).map_err(|e| format!("无法读取旧 DLL: {e}"))?;
    if !actual.eq_ignore_ascii_case(expected) {
        return Err("旧 DLL 摘要与旧清单不一致".into());
    }
    Ok(LEGACY_COMPANIONS.to_vec())
}

fn backup_targets(paths: &Paths, txn_id: &str, legacy: &[&str]) -> Result<Vec<Value>> {
    let backup_dir = txn_dir(paths, txn_id).join("backup");
    fs::create_dir_all(&backup_dir)?;
    let mut records = Vec::new();
    let mut names: Vec<&str> = vec![SINGLE_BINARY];
    names.extend(legacy.iter().copied());
    for name in names {
        let target = paths.install_root.join(name);
        let mut record = json!({"name": name, "existed": false, "backup": null, "sha256": null});
        if target.exists() || fs::symlink_metadata(&target).is_ok() {
            let meta = fs::symlink_metadata(&target)?;
            check(meta.is_file(), format!("目标路径不是普通文件: {name}"))?;
            check(
                !(meta.file_attributes() & 0x400 != 0),
                format!("目标路径不能是重解析点: {name}"),
            )?;
            let backup = backup_dir.join(name);
            copy_backup(&target, &backup)?;
            let digest = sha256_file(&target)?;
            check(sha256_file(&backup)? == digest, format!("备份校验失败: {name}"))?;
            record["existed"] = json!(true);
            record["backup"] = json!(backup.display().to_string());
            record["sha256"] = json!(digest);
        }
        records.push(record);
    }
    Ok(records)
}

fn restore_targets(paths: &Paths, records: &[Value]) -> Vec<String> {
    let mut errors = Vec::new();
    for record in records {
        let Some(name) = record["name"].as_str() else {
            continue;
        };
        if !FILES.contains(&name) {
            errors.push(format!("拒绝恢复未知文件: {name}"));
            continue;
        }
        let target = paths.install_root.join(name);
        let existed = record["existed"].as_bool().unwrap_or(false);
        if existed {
            let backup = PathBuf::from(record["backup"].as_str().unwrap_or(""));
            let expected = record["sha256"].as_str().unwrap_or("");
            if target.exists() || fs::symlink_metadata(&target).is_ok() {
                match fs::symlink_metadata(&target) {
                    Ok(meta) if meta.is_file() && (meta.file_attributes() & 0x400 == 0) => {}
                    Ok(_) => {
                        errors.push(format!("{name}: 目标路径不是普通文件"));
                        continue;
                    }
                    Err(error) => {
                        errors.push(format!("{name}: 无法检查目标文件: {error}"));
                        continue;
                    }
                }
            }
            if target.is_file() && sha256_file(&target).ok().as_deref() == Some(expected) {
                continue;
            }
            if !backup.is_file() {
                errors.push(format!("{name}: 备份文件缺失"));
                continue;
            }
            let staged = paths.install_root.join(format!(
                ".{name}.restore-{}",
                chrono::Utc::now().timestamp_micros()
            ));
            match fs::copy(&backup, &staged) {
                Ok(_) => match replace_retry(&staged, &target, 30.0) {
                    Ok(()) => {
                        if sha256_file(&target).ok().as_deref() != Some(expected) {
                            errors.push(format!("{name}: 恢复后摘要不一致"));
                        }
                    }
                    Err(error) => {
                        let _ = fs::remove_file(&staged);
                        errors.push(format!("{name}: 恢复失败: {error}"));
                    }
                },
                Err(error) => errors.push(format!("{name}: 复制备份失败: {error}")),
            }
        } else if target.exists() {
            if let Err(error) = fs::remove_file(&target) {
                errors.push(format!("{name}: 删除新增文件失败: {error}"));
            }
        }
    }
    errors
}

fn cleanup_txn(paths: &Paths, txn_id: &str, keep_backup: bool) {
    let dir = txn_dir(paths, txn_id);
    let _ = fs::remove_dir_all(dir.join("staging"));
    let _ = fs::remove_file(dir.join("package.zip"));
    if !keep_backup {
        let _ = fs::remove_dir_all(dir.join("backup"));
        let _ = fs::remove_dir_all(dir.join("recovery"));
    }
}

fn cleanup_worker_temp() {
    let _ = std::fs::remove_dir_all(
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_default(),
    );
}

const INDEX_FILE_LABEL: &str = "updates/current.json";
const STATE_FILE_LABEL: &str = "logs/update_state.json";

#[derive(Debug, Clone)]
struct FinalizeFailure {
    stage: &'static str,
    file: String,
    detail: String,
}

fn fail_finalize(
    stage: &'static str,
    file: impl Into<String>,
    detail: impl Into<String>,
) -> FinalizeFailure {
    FinalizeFailure {
        stage,
        file: file.into(),
        detail: detail.into(),
    }
}

/// 实包测试用的终态写入故障注入：只在终态收尾阶段生效，模拟目标文件写入失败。
fn injected_terminal_write_failure(key: &str) -> Option<std::io::Error> {
    let raw = std::env::var("GF2XKL_TEST_FAIL_TERMINAL_WRITE").ok()?;
    if raw
        .split(|c| c == ',' || c == ';')
        .any(|item| item.trim().eq_ignore_ascii_case(key))
    {
        Some(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!("测试注入终态写入故障: {key}"),
        ))
    } else {
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TerminalMode {
    Worker,
    Recover,
}

fn main_backup_record(journal: &Value) -> Option<&Value> {
    journal["backups"]
        .as_array()?
        .iter()
        .find(|record| record["name"].as_str() == Some(SINGLE_BINARY))
}

/// 核对安装目录中的实际文件是否符合事务终态。
fn verify_terminal_install(paths: &Paths, journal: &Value, terminal: &str) -> Option<FinalizeFailure> {
    if terminal == "committed" {
        let file_label = format!("install/{SINGLE_BINARY}");
        let target = paths.install_root.join(SINGLE_BINARY);
        match fs::symlink_metadata(&target) {
            Ok(meta) if meta.is_file() && (meta.file_attributes() & 0x400 == 0) => {}
            Ok(_) => {
                return Some(fail_finalize(
                    "install_verify",
                    file_label,
                    "安装目标不是普通文件",
                ))
            }
            Err(error) => {
                return Some(fail_finalize(
                    "install_verify",
                    file_label,
                    format!("安装目标缺失或不可读: {error}"),
                ))
            }
        }
        let actual = match sha256_file(&target) {
            Ok(digest) => digest,
            Err(error) => {
                return Some(fail_finalize(
                    "install_verify",
                    file_label,
                    format!("读取安装目标失败: {error}"),
                ))
            }
        };
        let mut has_expected = false;
        for key in ["installed_sha256", "target_exe_sha256"] {
            if let Some(expected) = journal[key].as_str().filter(|text| valid_sha256_text(text)) {
                has_expected = true;
                if !actual.eq_ignore_ascii_case(expected) {
                    return Some(fail_finalize(
                        "install_verify",
                        file_label,
                        format!("安装文件摘要与目标不一致: {actual} != {expected}"),
                    ));
                }
            }
        }
        if !has_expected {
            if let Some(old) = main_backup_record(journal)
                .and_then(|record| record["sha256"].as_str())
                .filter(|text| valid_sha256_text(text))
            {
                if actual.eq_ignore_ascii_case(old) {
                    return Some(fail_finalize(
                        "install_verify",
                        file_label,
                        "安装文件仍是旧版备份内容，与 committed 终态冲突",
                    ));
                }
            }
        }
        return None;
    }
    // rolled_back：按事务备份记录核对旧文件是否全部还原、新增文件是否清除。
    for record in journal["backups"].as_array().into_iter().flatten() {
        let Some(name) = record["name"].as_str() else {
            return Some(fail_finalize(
                "install_verify",
                "install",
                "备份记录缺少文件名",
            ));
        };
        if !FILES.contains(&name) {
            return Some(fail_finalize(
                "install_verify",
                "install",
                format!("备份记录包含未知文件: {name}"),
            ));
        }
        let file_label = format!("install/{name}");
        let path = paths.install_root.join(name);
        let existed = record["existed"].as_bool().unwrap_or(false);
        if existed {
            let expected = record["sha256"].as_str().unwrap_or("");
            match fs::symlink_metadata(&path) {
                Ok(meta) if meta.is_file() && (meta.file_attributes() & 0x400 == 0) => {}
                Ok(_) => {
                    return Some(fail_finalize(
                        "install_verify",
                        file_label,
                        "恢复终态下目标不是普通文件",
                    ))
                }
                Err(error) => {
                    return Some(fail_finalize(
                        "install_verify",
                        file_label,
                        format!("恢复终态下目标缺失: {error}"),
                    ))
                }
            }
            match sha256_file(&path) {
                Ok(actual) if actual.eq_ignore_ascii_case(expected) => {}
                Ok(actual) => {
                    return Some(fail_finalize(
                        "install_verify",
                        file_label,
                        format!("恢复后摘要不一致: {actual} != {expected}"),
                    ))
                }
                Err(error) => {
                    return Some(fail_finalize(
                        "install_verify",
                        file_label,
                        format!("恢复后无法读取: {error}"),
                    ))
                }
            }
        } else if fs::symlink_metadata(&path).is_ok() {
            return Some(fail_finalize(
                "install_verify",
                file_label,
                "恢复终态下应删除的新增文件仍存在",
            ));
        }
    }
    None
}

fn state_owned_by_other(state: &Value, txn_id: &str) -> bool {
    matches!(
        state.get("txn_id").and_then(Value::as_str),
        Some(owner) if !owner.is_empty() && owner != txn_id
    )
}

fn terminal_state_consistent(state: &Value, journal: &Value, txn_id: &str, terminal: &str) -> bool {
    let expected_phase = if terminal == "committed" { "ok" } else { "rolled_back" };
    if state["phase"].as_str() != Some(expected_phase) {
        return false;
    }
    if state["txn_id"].as_str() != Some(txn_id) {
        return false;
    }
    if state["finalized"] != Value::Bool(true) {
        return false;
    }
    if state["from"].as_str() != journal["from"].as_str() {
        return false;
    }
    if state["to"].as_str() != journal["target_version"].as_str() {
        return false;
    }
    if state["target_build"].as_u64() != journal["target_build"].as_u64() {
        return false;
    }
    if terminal == "committed" && state["error"].as_str().unwrap_or("") != "" {
        return false;
    }
    true
}

fn terminal_canonical_state(journal: &Value, txn_id: &str, terminal: &str) -> Value {
    let from = journal["from"].as_str().unwrap_or("");
    let to = journal["target_version"].as_str().unwrap_or("");
    let build = journal["target_build"].as_u64().unwrap_or(0);
    let (phase, error) = if terminal == "committed" {
        ("ok", "")
    } else {
        (
            "rolled_back",
            journal["error"]
                .as_str()
                .filter(|text| !text.is_empty())
                .unwrap_or("启动恢复：上次更新中断，已恢复上一版本"),
        )
    };
    state_fields(
        phase,
        from,
        to,
        build,
        txn_id,
        json!({"error": error, "finalized": true, "finalized_at": now_string()}),
    )
}

/// 终态索引同步：只处理属于本事务（或缺失）的 current.json，其他事务的索引保持不动。
fn sync_terminal_index(
    paths: &Paths,
    txn_id: &str,
    terminal: &str,
) -> std::result::Result<(), FinalizeFailure> {
    if let Some(error) = injected_terminal_write_failure("current") {
        return Err(fail_finalize("index_write", INDEX_FILE_LABEL, error.to_string()));
    }
    let path = paths.updates.join("current.json");
    let meta = match fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if terminal == "committed" {
                return Ok(());
            }
            return write_current_index(paths, txn_id, terminal).map_err(|error| {
                fail_finalize(
                    "index_write",
                    INDEX_FILE_LABEL,
                    format!("写入事务索引失败: {error}"),
                )
            });
        }
        Err(error) => {
            return Err(fail_finalize(
                "index_write",
                INDEX_FILE_LABEL,
                format!("读取当前事务索引失败: {error}"),
            ))
        }
    };
    if !meta.is_file() || (meta.file_attributes() & 0x400 != 0) {
        return Err(fail_finalize(
            "index_write",
            INDEX_FILE_LABEL,
            "当前事务索引不是普通文件，无法确认归属",
        ));
    }
    let raw = fs::read(&path).map_err(|error| {
        fail_finalize(
            "index_write",
            INDEX_FILE_LABEL,
            format!("读取当前事务索引失败: {error}"),
        )
    })?;
    let value = parse_strict(&raw, 65536).map_err(|error| {
        fail_finalize(
            "index_write",
            INDEX_FILE_LABEL,
            format!("当前事务索引无法解析，未改动: {error}"),
        )
    })?;
    let owner = value
        .get("txn_id")
        .and_then(Value::as_str)
        .filter(|owner| !owner.is_empty());
    match owner {
        Some(other) if other != txn_id => return Ok(()),
        None => {
            return Err(fail_finalize(
                "index_write",
                INDEX_FILE_LABEL,
                "当前事务索引缺少 txn_id，无法确认归属，未改动",
            ))
        }
        Some(_) => {}
    }
    if terminal == "committed" {
        fs::remove_file(&path).map_err(|error| {
            fail_finalize(
                "index_write",
                INDEX_FILE_LABEL,
                format!("清理已完成事务索引失败: {error}"),
            )
        })?;
        if fs::symlink_metadata(&path).is_ok() {
            return Err(fail_finalize(
                "index_write",
                INDEX_FILE_LABEL,
                "清理后当前事务索引仍存在",
            ));
        }
        Ok(())
    } else {
        write_current_index(paths, txn_id, terminal).map_err(|error| {
            fail_finalize(
                "index_write",
                INDEX_FILE_LABEL,
                format!("写入事务索引失败: {error}"),
            )
        })
    }
}

/// worker 终态收尾失败：记录事务 ID、失败文件、阶段与系统错误，保留备份/恢复副本/重试登记。
fn record_worker_finalize_failure(
    paths: &Paths,
    txn_id: &str,
    terminal: &str,
    failure: &FinalizeFailure,
) {
    log_line(
        &paths.log,
        &format!(
            "终态收尾失败 txn={txn_id} 终态={terminal} 阶段={} 文件={} 系统错误={}",
            failure.stage, failure.file, failure.detail
        ),
    );
    let txn_root = txn_dir(paths, txn_id);
    let diagnostic = json!({
        "txn_id": txn_id,
        "terminal": terminal,
        "stage": failure.stage,
        "file": failure.file,
        "error": failure.detail,
        "at": now_string(),
        "retryable": true,
        "backup_kept": txn_root.join("backup").is_dir(),
        "recovery_exe_present": txn_root.join("recovery").join("recover.exe").is_file(),
    });
    if let Err(error) = write_json(&txn_root.join("finalize_failure.json"), &diagnostic) {
        log_line(&paths.log, &format!("写入终态失败诊断失败 txn={txn_id}: {error}"));
    }
}

/// worker 与启动恢复共用的终态完成流程：
/// 安装文件符合终态 → 写入事务终态 → 同步当前事务索引 → 同步对外状态 → 才允许清理。
fn finalize_terminal(
    paths: &Paths,
    txn_id: &str,
    journal: &Value,
    terminal: &str,
    mode: TerminalMode,
) -> std::result::Result<(), FinalizeFailure> {
    if terminal != "committed" && terminal != "rolled_back" {
        return Err(fail_finalize(
            "terminal_state",
            format!("updates/{txn_id}/journal.json"),
            format!("未知事务终态: {terminal}"),
        ));
    }
    if let Some(failure) = verify_terminal_install(paths, journal, terminal) {
        return Err(failure);
    }
    let journal_label = format!("updates/{txn_id}/journal.json");
    let disk_journal_state = read_json(&journal_path(paths, txn_id))
        .and_then(|value| value["state"].as_str().map(str::to_string))
        .unwrap_or_default();
    if disk_journal_state != terminal {
        if let Some(error) = injected_terminal_write_failure("journal") {
            return Err(fail_finalize("journal_write", journal_label, error.to_string()));
        }
        write_journal_file(paths, txn_id, journal).map_err(|error| {
            fail_finalize(
                "journal_write",
                journal_label,
                format!("写入事务终态失败: {error}"),
            )
        })?;
    }
    sync_terminal_index(paths, txn_id, terminal)?;
    let canonical = terminal_canonical_state(journal, txn_id, terminal);
    let existing_state = read_json(&paths.state);
    let write_required = match mode {
        TerminalMode::Worker => true,
        TerminalMode::Recover => match &existing_state {
            Some(state) if state_owned_by_other(state, txn_id) => false,
            Some(state) if terminal_state_consistent(state, journal, txn_id, terminal) => false,
            _ => true,
        },
    };
    if write_required {
        if let Some(error) = injected_terminal_write_failure("state") {
            return Err(fail_finalize("state_write", STATE_FILE_LABEL, error.to_string()));
        }
        write_state_checked(paths, &canonical).map_err(|error| {
            fail_finalize(
                "state_write",
                STATE_FILE_LABEL,
                format!("写入对外更新状态失败: {error}"),
            )
        })?;
    }
    // 以上全部成功后才允许清理备份与恢复副本；RunOnce 仅清理属于本事务的登记。
    cleanup_txn(paths, txn_id, false);
    let _ = clear_runonce(paths, txn_id);
    log_line(
        &paths.log,
        &format!(
            "事务终态收尾完成 txn={txn_id} 终态={terminal} 模式={}",
            if mode == TerminalMode::Worker { "worker" } else { "recover" }
        ),
    );
    Ok(())
}

/// 启动恢复中终态同步失败：记录诊断、尽量写出失败状态、保留重试路径；不清理备份/恢复副本。
fn finish_terminal_sync_failure(
    paths: &Paths,
    txn_id: &str,
    journal: &Value,
    terminal: &str,
    failure: &FinalizeFailure,
) -> bool {
    log_line(
        &paths.log,
        &format!(
            "终态收尾失败 txn={txn_id} 终态={terminal} 阶段={} 文件={} 系统错误={}",
            failure.stage, failure.file, failure.detail
        ),
    );
    let txn_root = txn_dir(paths, txn_id);
    let diagnostic = json!({
        "txn_id": txn_id,
        "terminal": terminal,
        "stage": failure.stage,
        "file": failure.file,
        "reason": failure.detail,
        "at": now_string(),
        "retryable": true,
        "journal_present": journal_path(paths, txn_id).is_file(),
        "backup_kept": txn_root.join("backup").is_dir(),
        "recovery_exe_present": txn_root.join("recovery").join("recover.exe").is_file(),
    });
    if let Err(error) = write_json(&txn_root.join("finalize_failure.json"), &diagnostic) {
        log_line(&paths.log, &format!("写入终态失败诊断失败 txn={txn_id}: {error}"));
    }
    let existing = read_json(&paths.state);
    let preserve_commit_receipt = terminal == "committed"
        && existing.as_ref().is_some_and(|state| {
            state["phase"].as_str() == Some("ok")
                && state["txn_id"].as_str() == Some(txn_id)
        });
    let owned_by_other = existing
        .as_ref()
        .is_some_and(|state| state_owned_by_other(state, txn_id));
    if !owned_by_other && !preserve_commit_receipt {
        let failed_state = state_fields(
            "failed",
            journal["from"].as_str().unwrap_or(""),
            journal["target_version"].as_str().unwrap_or(""),
            journal["target_build"].as_u64().unwrap_or(0),
            txn_id,
            json!({
                "error": format!("终态同步失败[{}]: {} ({})", failure.stage, failure.detail, failure.file),
                "failure_stage": "terminal_finalize",
                "retryable": true,
            }),
        );
        if let Err(error) = write_state_checked(paths, &failed_state) {
            log_line(
                &paths.log,
                &format!("写入终态同步失败状态失败 txn={txn_id}: {error}"),
            );
        }
    }
    if let Err(error) = ensure_runonce_registration(paths, txn_id) {
        log_line(
            &paths.log,
            &format!("终态同步失败后保留 RunOnce 重试入口失败: {error}"),
        );
    }
    false
}

/// 启动恢复发现非终态日志，但对外状态已是本事务的成功回执：说明程序已确认提交，只是终态未落盘。
fn receipt_confirms_commit(paths: &Paths, txn_id: &str, journal: &Value) -> bool {
    if !matches!(
        journal["state"].as_str(),
        Some("switched") | Some("health_check")
    ) {
        return false;
    }
    let Some(state) = read_json(&paths.state) else {
        return false;
    };
    let Some(target_build) = journal["target_build"].as_u64() else {
        return false;
    };
    state["phase"].as_str() == Some("ok")
        && state["txn_id"].as_str() == Some(txn_id)
        && state["target_build"].as_u64() == Some(target_build)
        && state["to"].as_str() == journal["target_version"].as_str()
}

fn finish_pending_commit(paths: &Paths, txn_id: &str, journal: &Value) -> bool {
    log_line(
        &paths.log,
        &format!("发现本事务成功回执但事务终态未落盘，补齐提交终态 txn={txn_id}"),
    );
    let mut updated = journal.clone();
    if let Some(object) = updated.as_object_mut() {
        object.insert("state".into(), json!("committed"));
        object.insert("error".into(), json!(""));
        if let Some(steps) = object.get_mut("steps").and_then(Value::as_array_mut) {
            steps.push(json!({"step":"commit_finalized_by_recover","at":now_string()}));
        }
    }
    match finalize_terminal(paths, txn_id, &updated, "committed", TerminalMode::Recover) {
        Ok(()) => {
            log_line(&paths.log, &format!("提交终态补齐成功 txn={txn_id}"));
            true
        }
        Err(failure) => {
            if failure.stage == "install_verify" {
                let reason = format!("{} ({})", failure.detail, failure.file);
                return finish_recovery_failure(
                    paths,
                    txn_id,
                    "install_verify",
                    &reason,
                    Some(&updated),
                    false,
                );
            }
            finish_terminal_sync_failure(paths, txn_id, &updated, "committed", &failure)
        }
    }
}

fn validate_and_extract(zip_path: &Path, latest: &Value, staging: &Path) -> Result<()> {
    check(latest["package_format"].as_u64() == Some(3), "目标包格式不受支持")?;
    let size = latest["size"].as_u64().ok_or("清单 size 无效")?;
    let sha = latest["sha256"].as_str().ok_or("清单摘要无效")?.to_ascii_lowercase();
    let meta = fs::metadata(zip_path)?;
    check(meta.len() == size, "更新包大小与清单不一致")?;
    check(sha256_file(zip_path)? == sha, "更新包摘要与清单不一致")?;
    let file = File::open(zip_path)?;
    let mut archive = ZipArchive::new(file).map_err(|e| format!("更新包损坏: {e}"))?;
    check(archive.len() == 1, "原生单文件包条目数量不符合约定")?;
    let mut entry = archive
        .by_index(0)
        .map_err(|e| format!("读取原生包失败: {e}"))?;
    let name = entry.name().to_string();
    check(name == "gf2gacha_XKL/gf2gacha_XKL.exe", "原生包包含意外文件")?;
    check(
        entry.is_file() && !entry.is_dir() && !entry.encrypted(),
        "原生包条目属性异常",
    )?;
    if let Some(mode) = entry.unix_mode() {
        check(
            matches!(mode & 0o170000, 0 | 0o100000),
            "原生包条目属性异常",
        )?;
    }
    check(entry.size() > 0 && entry.size() <= MAX_BINARY, "原生包条目大小异常")?;
    let mut data = Vec::new();
    entry
        .read_to_end(&mut data)
        .map_err(|e| format!("读取包内文件失败: {e}"))?;
    check(data.len() as u64 == entry.size(), "原生包条目长度异常")?;
    drop(entry);
    check(data.len() > 0, "原生包文件为空")?;
    fs::create_dir_all(staging)?;
    write_json_atomic_bytes(&staging.join(SINGLE_BINARY), &data)?;
    Ok(())
}

fn write_json_atomic_bytes(path: &Path, data: &[u8]) -> Result<()> {
    exchange::atomic(path, data)?;
    Ok(())
}

fn download_package(entry: &Entry, dest: &Path) -> Result<()> {
    let mut last_error = String::new();
    for _ in 0..2 {
        match fetch_url(&entry.download_url, MAX_PACKAGE as usize, 120000) {
            Ok(bytes) => {
                if bytes.len() as u64 != entry.size {
                    last_error = "下载大小与清单不一致".into();
                    continue;
                }
                if sha256_hex(&bytes) != entry.sha256 {
                    last_error = "下载摘要与清单不一致".into();
                    continue;
                }
                if let Some(parent) = dest.parent() {
                    fs::create_dir_all(parent)?;
                }
                write_json_atomic_bytes(dest, &bytes)?;
                return Ok(());
            }
            Err(error) => {
                last_error = error.to_string();
            }
        }
    }
    fail(format!("下载或摘要校验失败: {last_error}"))
}

fn target_key(entry: &Entry) -> (String, u64, String, u64, String) {
    (
        entry.version_text.clone(),
        entry.build,
        entry.sha256.clone(),
        entry.size,
        entry.download_url.clone(),
    )
}

fn recheck_manifest(paths: &Paths, current: &str, expected: &Entry) -> Result<()> {
    match evaluate(paths, current)? {
        Eval::Update(latest, entry, _) => {
            check(latest["package_format"].as_u64() == Some(3), "目标包格式已变更")?;
            check(target_key(&entry) == target_key(expected), "切换前确认：目标包已变更")?;
            Ok(())
        }
        Eval::Paused(_) => fail("切换前确认：更新已暂停"),
        Eval::None(_) => fail("切换前确认：没有可用更新"),
    }
}

fn wait_receipt(
    paths: &Paths,
    child: &mut Child,
    txn_id: &str,
    version: &str,
    build: u64,
    deadline: f64,
    timeout: f64,
) -> std::result::Result<(), String> {
    loop {
        let now = epoch_f64();
        let state = read_state(paths);
        if state["phase"].as_str() == Some("ok")
            && state["to"].as_str() == Some(version)
            && state["txn_id"].as_str() == Some(txn_id)
            && state["target_build"].as_u64() == Some(build)
        {
            if let Some(expires) = state["receipt_deadline"].as_f64() {
                if now > expires {
                    return Err("收到已过期的成功回执".into());
                }
            }
            if now > deadline {
                return Err("成功回执超过等待时限".into());
            }
            return Ok(());
        }
        if let Ok(Some(status)) = child.try_wait() {
            let state = read_state(paths);
            if state["phase"].as_str() == Some("ok")
                && state["to"].as_str() == Some(version)
                && state["txn_id"].as_str() == Some(txn_id)
                && state["target_build"].as_u64() == Some(build)
                && epoch_f64() <= deadline
            {
                return Ok(());
            }
            return Err(format!("新版本进程提前退出（退出码 {:?}）", status.code()));
        }
        if now >= deadline {
            return Err(format!("新版本 {} 秒内未返回成功回执", timeout as i64));
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn kill_child(child: &mut Child) {
    if child.try_wait().map(|s| s.is_none()).unwrap_or(false) {
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[derive(Debug, Clone, PartialEq)]
enum RunOnceClear {
    Cleared,
    AlreadyAbsent,
    NotOwned(String),
    Skipped,
}

fn runonce_belongs_to(command: &str, txn_id: &str) -> bool {
    !txn_id.is_empty()
        && command.contains("--native-recover")
        && command.trim_end().ends_with(&format!("\"{txn_id}\""))
}

fn runonce_skip() -> bool {
    std::env::var("GF2XKL_SKIP_RUNONCE").ok().as_deref() == Some("1")
}

fn runonce_test_readonly() -> bool {
    std::env::var("GF2XKL_TEST_RUNONCE_READONLY").ok().as_deref() == Some("1")
}

#[cfg(target_os = "windows")]
fn read_runonce_entry() -> std::result::Result<Option<String>, String> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_QUERY_VALUE};
    use winreg::RegKey;
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let key = match hkcu.open_subkey_with_flags(RUNONCE_KEY_PATH, KEY_QUERY_VALUE) {
        Ok(key) => key,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("打开 RunOnce 键失败: {error}")),
    };
    match key.get_value::<String, _>(RUNONCE_VALUE_NAME) {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("读取 RunOnce 登记失败: {error}")),
    }
}

#[cfg(target_os = "windows")]
fn delete_owned_runonce_value(
    key: &winreg::RegKey,
    value_name: &str,
    txn_id: &str,
) -> std::result::Result<RunOnceClear, String> {
    let existing = match key.get_value::<String, _>(value_name) {
        Ok(value) => value,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(RunOnceClear::AlreadyAbsent)
        }
        Err(error) => return Err(format!("读取 RunOnce 登记失败: {error}")),
    };
    if !runonce_belongs_to(&existing, txn_id) {
        return Ok(RunOnceClear::NotOwned(existing));
    }
    if let Err(error) = key.delete_value(value_name) {
        let readback = match key.get_value::<String, _>(value_name) {
            Ok(value) => format!("删除失败后回读仍存在: {value}"),
            Err(read_error) if read_error.kind() == std::io::ErrorKind::NotFound => {
                "删除失败后回读已不存在".to_string()
            }
            Err(read_error) => format!("删除失败后回读失败: {read_error}"),
        };
        return Err(format!("删除 RunOnce 登记失败: {error}；{readback}"));
    }
    match key.get_value::<String, _>(value_name) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(RunOnceClear::Cleared),
        Ok(value) => Err(format!("删除 RunOnce 登记后仍存在: {value}")),
        Err(error) => Err(format!("删除 RunOnce 登记后回读失败: {error}")),
    }
}

#[cfg(target_os = "windows")]
fn clear_runonce_outcome(txn_id: &str) -> std::result::Result<RunOnceClear, String> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE};
    use winreg::RegKey;
    if runonce_skip() {
        return Ok(RunOnceClear::Skipped);
    }
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let flags = if runonce_test_readonly() {
        KEY_QUERY_VALUE
    } else {
        KEY_QUERY_VALUE | KEY_SET_VALUE
    };
    let key = match hkcu.open_subkey_with_flags(RUNONCE_KEY_PATH, flags) {
        Ok(key) => key,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(RunOnceClear::AlreadyAbsent)
        }
        Err(error) => return Err(format!("打开 RunOnce 键失败: {error}")),
    };
    delete_owned_runonce_value(&key, RUNONCE_VALUE_NAME, txn_id)
}

fn clear_runonce(paths: &Paths, txn_id: &str) -> bool {
    match clear_runonce_outcome(txn_id) {
        Ok(RunOnceClear::Cleared) => {
            log_line(&paths.log, "RunOnce 登记已清理");
            true
        }
        Ok(RunOnceClear::AlreadyAbsent) => {
            log_line(&paths.log, "RunOnce 登记已不存在（幂等）");
            true
        }
        Ok(RunOnceClear::Skipped) => true,
        Ok(RunOnceClear::NotOwned(value)) => {
            log_line(
                &paths.log,
                &format!("RunOnce 登记属于其他事务或程序，未清理: {value}"),
            );
            false
        }
        Err(error) => {
            log_line(&paths.log, &format!("清理 RunOnce 登记失败: {error}"));
            false
        }
    }
}

#[cfg(target_os = "windows")]
fn set_runonce_command(command: &str, txn_id: &str) -> std::result::Result<(), String> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    if runonce_skip() {
        return Ok(());
    }
    match read_runonce_entry()? {
        Some(existing) if existing == command => return Ok(()),
        Some(existing) if runonce_belongs_to(&existing, txn_id) => {}
        Some(_) => return Err("RunOnce 登记已被其他事务或程序占用，拒绝覆盖".into()),
        None => {}
    }
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu
        .create_subkey(RUNONCE_KEY_PATH)
        .map_err(|error| format!("打开或创建 RunOnce 键失败: {error}"))?;
    key.set_value(RUNONCE_VALUE_NAME, &command)
        .map_err(|error| format!("写入 RunOnce 登记失败: {error}"))?;
    match read_runonce_entry()? {
        Some(readback) if readback == command => Ok(()),
        other => Err(format!("写入 RunOnce 后回读不一致: {other:?}")),
    }
}

fn native_recovery_command(exe: &Path, paths: &Paths, txn_id: &str) -> String {
    format!(
        "\"{}\" --native-recover \"{}\" \"{}\" \"{}\"",
        exe.display(),
        paths.install_root.display(),
        paths.local_root.display(),
        txn_id
    )
}

fn ensure_runonce_registration(paths: &Paths, txn_id: &str) -> std::result::Result<(), String> {
    if runonce_skip() {
        return Ok(());
    }
    let exe = txn_dir(paths, txn_id).join("recovery").join("recover.exe");
    if !exe.is_file() {
        return Err("恢复副本不存在，无法保留重启重试入口".into());
    }
    let command = native_recovery_command(&exe, paths, txn_id);
    match read_runonce_entry()? {
        Some(existing) if existing == command => Ok(()),
        Some(existing) if runonce_belongs_to(&existing, txn_id) => {
            set_runonce_command(&command, txn_id)
        }
        Some(_) => Err("RunOnce 登记已被其他事务或程序占用，未覆盖".into()),
        None => set_runonce_command(&command, txn_id),
    }
}

fn prepare_recovery(paths: &Paths, txn_id: &str) -> Result<PathBuf> {
    let dir = txn_dir(paths, txn_id).join("recovery");
    fs::create_dir_all(&dir)?;
    let exe = dir.join("recover.exe");
    fs::copy(std::env::current_exe()?, &exe)?;
    let command = native_recovery_command(&exe, paths, txn_id);
    set_runonce_command(&command, txn_id)
        .map_err(|error| std::io::Error::other(error))?;
    Ok(exe)
}

fn launch_app(paths: &Paths) -> Option<Child> {
    if request_exit_flag() {
        return None;
    }
    Command::new(paths.install_root.join("gf2gacha_XKL.exe"))
        .current_dir(&paths.install_root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

fn worker_update(paths: &Paths, txn_id: &str) -> Result<()> {
    let current = crate::version::VERSION;
    let mut journal = json!({
        "txn_id": txn_id,
        "state": "downloading",
        "from": current,
        "target_version": "",
        "target_build": 0,
        "backups": [],
        "installed": [],
        "removed": [],
        "steps": [],
        "created_at": now_string(),
    });
    write_journal(paths, txn_id, &journal)?;
    write_state(
        paths,
        &state_fields("downloading", current, "", 0, txn_id, json!({})),
    );
    let (latest, entry, revision) = match evaluate(paths, current) {
        Ok(Eval::Update(latest, entry, revision)) => (latest, entry, revision),
        Ok(Eval::Paused(_)) => {
            write_state(paths, &state_fields("failed", current, "", 0, txn_id, json!({"error":"更新已暂停"})));
            cleanup_txn(paths, txn_id, false);
            launch_app(paths);
            return Ok(());
        }
        Ok(Eval::None(message)) => {
            write_state(paths, &state_fields("failed", current, "", 0, txn_id, json!({"error":message})));
            cleanup_txn(paths, txn_id, false);
            launch_app(paths);
            return Ok(());
        }
        Err(error) => {
            log_line(&paths.log, &format!("清单校验失败: {error}"));
            write_state(paths, &state_fields("failed", current, "", 0, txn_id, json!({"error":format!("更新清单校验失败: {error}")})));
            cleanup_txn(paths, txn_id, false);
            launch_app(paths);
            return Ok(());
        }
    };
    journal["target_version"] = json!(entry.version_text);
    journal["target_build"] = json!(entry.build);
    journal["revision"] = json!(revision);
    journal["sha256"] = json!(entry.sha256);
    journal["size"] = json!(entry.size);
    write_journal(paths, txn_id, &journal)?;
    write_state(
        paths,
        &state_fields(
            "downloading", current, &entry.version_text, entry.build, txn_id,
            json!({"download_url": entry.download_url, "sha256": entry.sha256, "size": entry.size, "revision": revision}),
        ),
    );

    let dir = txn_dir(paths, txn_id);
    let package = dir.join("package.zip");
    let staging = dir.join("staging");
    if let Err(error) = download_package(&entry, &package) {
        log_line(&paths.log, &format!("下载失败: {error}"));
        write_state(paths, &state_fields("failed", current, &entry.version_text, entry.build, txn_id, json!({"error": error.to_string()})));
        journal["state"] = json!("failed");
        journal["error"] = json!(error.to_string());
        write_journal(paths, txn_id, &journal)?;
        cleanup_txn(paths, txn_id, false);
        launch_app(paths);
        return Ok(());
    }
    write_state(
        paths,
        &state_fields("verified", current, &entry.version_text, entry.build, txn_id, json!({"error":""})),
    );
    journal["state"] = json!("verified");
    journal["steps"].as_array_mut().unwrap().push(json!({"step":"downloaded","at":now_string()}));
    write_journal(paths, txn_id, &journal)?;
    if let Err(error) = validate_and_extract(&package, &latest, &staging) {
        log_line(&paths.log, &format!("更新包校验失败: {error}"));
        write_state(paths, &state_fields("failed", current, &entry.version_text, entry.build, txn_id, json!({"error":format!("更新包校验失败: {error}")})));
        journal["state"] = json!("failed");
        journal["error"] = json!(error.to_string());
        write_journal(paths, txn_id, &journal)?;
        cleanup_txn(paths, txn_id, false);
        launch_app(paths);
        return Ok(());
    }
    match sha256_file(&staging.join(SINGLE_BINARY)) {
        Ok(digest) => journal["target_exe_sha256"] = json!(digest),
        Err(error) => {
            log_line(&paths.log, &format!("读取解压后的程序失败: {error}"));
            write_state(paths, &state_fields("failed", current, &entry.version_text, entry.build, txn_id, json!({"error":format!("读取解压后的程序失败: {error}")})));
            journal["state"] = json!("failed");
            journal["error"] = json!(error.to_string());
            write_journal(paths, txn_id, &journal)?;
            cleanup_txn(paths, txn_id, false);
            launch_app(paths);
            return Ok(());
        }
    }
    if let Err(error) = recheck_manifest(paths, current, &entry) {
        log_line(&paths.log, &format!("切换前复核失败: {error}"));
        write_state(paths, &state_fields("failed", current, &entry.version_text, entry.build, txn_id, json!({"error":error.to_string()})));
        journal["state"] = json!("failed");
        journal["error"] = json!(error.to_string());
        write_journal(paths, txn_id, &journal)?;
        cleanup_txn(paths, txn_id, false);
        launch_app(paths);
        return Ok(());
    }
    let legacy_check = legacy_companions(&paths.install_root);
    let legacy_names = match legacy_check {
        Ok(names) => {
            if !names.is_empty() {
                log_line(
                    &paths.log,
                    "检测到可清理的旧三文件版伴随文件: WebView2Loader.dll, package.json",
                );
            }
            names
        }
        Err(reason) => {
            log_line(
                &paths.log,
                &format!("保留同名文件，不按旧版伴随文件清理: {reason}"),
            );
            Vec::new()
        }
    };
    let records = match backup_targets(paths, txn_id, &legacy_names) {
        Ok(records) => records,
        Err(error) => {
            log_line(&paths.log, &format!("备份目标文件失败: {error}"));
            write_state(paths, &state_fields("failed", current, &entry.version_text, entry.build, txn_id, json!({"error":format!("备份目标文件失败: {error}")})));
            journal["state"] = json!("failed");
            journal["error"] = json!(error.to_string());
            write_journal(paths, txn_id, &journal)?;
            cleanup_txn(paths, txn_id, false);
            launch_app(paths);
            return Ok(());
        }
    };
    let confirmed_legacy: Vec<&str> = legacy_names
        .iter()
        .copied()
        .filter(|name| {
            records.iter().any(|record| {
                record["name"].as_str() == Some(*name)
                    && record["existed"].as_bool() == Some(true)
            })
        })
        .collect();
    journal["legacy_companions"] = json!(confirmed_legacy);
    journal["backups"] = json!(records);
    journal["state"] = json!("backed_up");
    journal["steps"].as_array_mut().unwrap().push(json!({"step":"backed_up","at":now_string()}));
    write_journal(paths, txn_id, &journal)?;
    write_state(paths, &state_fields("backed_up", current, &entry.version_text, entry.build, txn_id, json!({"error":""})));

    let timeout = native_health_seconds();
    let deadline = epoch_f64() + timeout;
    let mut child: Option<Child> = None;
    match (|| -> Result<()> {
        journal["state"] = json!("installing");
        write_journal(paths, txn_id, &journal).map_err(|e| format!("写事务日志(installing): {e}"))?;
        write_state(paths, &state_fields("installing", current, &entry.version_text, entry.build, txn_id, json!({"error":""})));
        prepare_recovery(paths, txn_id).map_err(|e| format!("准备恢复程序失败: {e}"))?;
        write_state(
            paths,
            &state_fields(
                "switched", current, &entry.version_text, entry.build, txn_id,
                json!({"receipt_deadline": deadline, "download_url": entry.download_url}),
            ),
        );
        journal["state"] = json!("switched");
        journal["receipt_deadline"] = json!(deadline);
        journal["steps"].as_array_mut().unwrap().push(json!({"step":"switched_files","at":now_string()}));
        write_journal(paths, txn_id, &journal).map_err(|e| format!("写事务日志(switched): {e}"))?;
        install_file(&staging.join(SINGLE_BINARY), &paths.install_root.join(SINGLE_BINARY))
            .map_err(|e| format!("安装 {SINGLE_BINARY} 失败: {e}"))?;
        if let Some(installed) = journal["installed"].as_array_mut() {
            installed.push(json!(SINGLE_BINARY));
        }
        let confirmed_legacy: Vec<String> = journal["legacy_companions"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|name| LEGACY_COMPANIONS.contains(name))
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        for companion in confirmed_legacy {
            let path = paths.install_root.join(&companion);
            if path.exists() {
                fs::remove_file(&path).map_err(|e| format!("清理旧版文件 {companion} 失败: {e}"))?;
                if let Some(removed) = journal["removed"].as_array_mut() {
                    removed.push(json!(companion));
                }
            }
        }
        journal["state"] = json!("health_check");
        journal["steps"].as_array_mut().unwrap().push(json!({"step":"exe_installed","at":now_string()}));
        write_journal(paths, txn_id, &journal).map_err(|e| format!("写事务日志(health_check): {e}"))?;
        let spawned = Command::new(paths.install_root.join("gf2gacha_XKL.exe"))
            .current_dir(&paths.install_root)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("启动新版本失败: {e}"))?;
        child = Some(spawned);
        let result = wait_receipt(
            paths,
            child.as_mut().unwrap(),
            txn_id,
            &entry.version_text,
            entry.build,
            deadline,
            timeout,
        );
        match result {
            Ok(()) => Ok(()),
            Err(reason) => fail(reason),
        }
    })() {
        Ok(()) => {
            journal["state"] = json!("committed");
            journal["steps"].as_array_mut().unwrap().push(json!({"step":"committed","at":now_string()}));
            if let Ok(actual) = sha256_file(&paths.install_root.join(SINGLE_BINARY)) {
                journal["installed_sha256"] = json!(actual);
            }
            let result = finalize_terminal(paths, txn_id, &journal, "committed", TerminalMode::Worker);
            cleanup_worker_temp();
            return match result {
                Ok(()) => Ok(()),
                Err(failure) => {
                    record_worker_finalize_failure(paths, txn_id, "committed", &failure);
                    // 已确认启动成功的新版不得因终态写入或清理失败回退：保留成功回执、备份与 RunOnce 重试登记。
                    if let Err(error) = ensure_runonce_registration(paths, txn_id) {
                        log_line(&paths.log, &format!("终态同步失败后保留重试登记失败: {error}"));
                    }
                    Err(std::io::Error::other(format!(
                        "终态收尾失败 txn={txn_id} 终态=committed 阶段={} 文件={} 系统错误={}",
                        failure.stage, failure.file, failure.detail
                    ))
                    .into())
                }
            };
        }
        Err(error) => {
            log_line(&paths.log, &format!("健康检查或切换失败: {error}"));
            if let Some(mut child) = child.take() {
                kill_child(&mut child);
            }
            let reason = error.to_string();
            let backups = journal["backups"].as_array().cloned().unwrap_or_default();
            let mut rollback_errors = restore_targets(paths, &backups);
            if rollback_errors.is_empty() {
                rollback_errors = verify_restored_targets(paths, &backups);
            }
            let mut failed_finalize: Option<FinalizeFailure> = None;
            if rollback_errors.is_empty() {
                journal["state"] = json!("rolled_back");
                journal["error"] = json!(reason);
                journal["steps"].as_array_mut().unwrap().push(json!({"step":"rolled_back","at":now_string()}));
                journal["recovered_at"] = json!(now_string());
                journal["recovery_verified"] = json!(true);
                match finalize_terminal(paths, txn_id, &journal, "rolled_back", TerminalMode::Worker) {
                    Ok(()) => {}
                    Err(failure) => {
                        record_worker_finalize_failure(paths, txn_id, "rolled_back", &failure);
                        let failed_state = state_fields(
                            "failed",
                            current,
                            &entry.version_text,
                            entry.build,
                            txn_id,
                            json!({
                                "error": format!(
                                    "已自动恢复旧版本，但终态收尾失败[{}]: {} ({})",
                                    failure.stage, failure.detail, failure.file
                                ),
                                "failure_stage": "terminal_finalize",
                                "retryable": true,
                            }),
                        );
                        if let Err(error) = write_state_checked(paths, &failed_state) {
                            log_line(&paths.log, &format!("写入终态同步失败状态失败 txn={txn_id}: {error}"));
                        }
                        if let Err(error) = ensure_runonce_registration(paths, txn_id) {
                            log_line(&paths.log, &format!("终态同步失败后保留重试登记失败: {error}"));
                        }
                        failed_finalize = Some(failure);
                    }
                }
            } else {
                let detail = format!("{reason}；回滚恢复失败: {}", rollback_errors.join("；"));
                log_line(&paths.log, &format!("回滚恢复失败（保留备份重试）: {}", rollback_errors.join("；")));
                journal["state"] = json!("failed");
                journal["error"] = json!(detail);
                journal["rollback_errors"] = json!(rollback_errors);
                journal["steps"].as_array_mut().unwrap().push(json!({"step":"rollback_failed","at":now_string()}));
                let _ = write_journal(paths, txn_id, &journal);
                cleanup_txn(paths, txn_id, true);
                write_state(
                    paths,
                    &state_fields("failed", current, &entry.version_text, entry.build, txn_id, json!({"error": detail})),
                );
                if let Err(error) = ensure_runonce_registration(paths, txn_id) {
                    log_line(&paths.log, &format!("回滚失败后保留重试登记失败: {error}"));
                }
            }
            cleanup_worker_temp();
            launch_app(paths);
            if let Some(failure) = failed_finalize {
                return Err(std::io::Error::other(format!(
                    "终态收尾失败 txn={txn_id} 终态=rolled_back 阶段={} 文件={} 系统错误={}",
                    failure.stage, failure.file, failure.detail
                ))
                .into());
            }
            return Ok(());
        }
    }
}

pub fn run_worker(args: &[String]) -> bool {
    let result: Result<()> = (|| {
        let mode = args.get(2).map(String::as_str).unwrap_or("");
        let install_root = PathBuf::from(args.get(3).ok_or("missing install root")?);
        let local_root = PathBuf::from(args.get(4).ok_or("missing local root")?);
        let txn = args.get(5).ok_or("missing transaction")?.clone();
        let paths = Paths::new(&install_root, &local_root);
        log_line(&paths.log, &format!("原生更新 worker 启动 mode={mode} txn={txn}"));
        match mode {
            "update" => match worker_update(&paths, &txn) {
                Ok(()) => Ok(()),
                Err(error) => {
                    log_line(&paths.log, &format!("原生更新 worker 结束于失败 txn={txn}: {error}"));
                    Err(error)
                }
            },
            _ => fail("未知的原生更新 worker 模式"),
        }
    })();
    result.is_ok()
}

fn valid_txn_id(txn_id: &str) -> bool {
    !txn_id.is_empty()
        && txn_id.len() <= 128
        && txn_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

fn load_recovery_journal(
    paths: &Paths,
    txn_id: &str,
) -> std::result::Result<Value, (&'static str, String)> {
    let expected = journal_path(paths, txn_id);
    let raw = match fs::read(&expected) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(("journal_missing", "事务日志 journal.json 缺失".into()))
        }
        Err(error) => return Err(("journal_read", format!("事务日志读取失败: {error}"))),
    };
    let value = parse_strict(&raw, 1024 * 1024)
        .map_err(|error| ("journal_invalid", format!("事务日志损坏: {error}")))?;
    if !value.is_object() {
        return Err(("journal_invalid", "事务日志顶层不是对象".into()));
    }
    if value["txn_id"].as_str() != Some(txn_id) {
        return Err((
            "txn_mismatch",
            format!("事务日志 txn_id 不匹配（期望 {txn_id}）"),
        ));
    }
    match value["state"].as_str() {
        Some(state) if !state.is_empty() => Ok(value),
        _ => Err(("state_invalid", "事务日志缺少有效状态".into())),
    }
}

fn validate_recovery_backups(
    paths: &Paths,
    txn_id: &str,
    journal: &Value,
) -> std::result::Result<Vec<Value>, String> {
    let backups = journal
        .get("backups")
        .and_then(Value::as_array)
        .ok_or_else(|| "事务日志缺少备份记录数组".to_string())?;
    if backups.is_empty() {
        return Err("事务日志备份记录为空".into());
    }
    let backup_dir = txn_dir(paths, txn_id).join("backup");
    let backup_dir_canon =
        fs::canonicalize(&backup_dir).map_err(|error| format!("备份目录不可用: {error}"))?;
    let mut seen = BTreeSet::new();
    let mut has_main = false;
    for record in backups {
        let object = record
            .as_object()
            .ok_or_else(|| "备份记录不是对象".to_string())?;
        let name = object
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| "备份记录缺少文件名".to_string())?;
        if !FILES.contains(&name) {
            return Err(format!("备份记录包含未知文件: {name}"));
        }
        if !seen.insert(name.to_owned()) {
            return Err(format!("备份记录重复: {name}"));
        }
        let existed = object
            .get("existed")
            .and_then(Value::as_bool)
            .ok_or_else(|| format!("备份记录 {name} 缺少 existed 字段"))?;
        if existed {
            let backup_text = object
                .get("backup")
                .and_then(Value::as_str)
                .filter(|text| !text.trim().is_empty())
                .ok_or_else(|| format!("备份记录 {name} 缺少备份路径"))?;
            let expected = object
                .get("sha256")
                .and_then(Value::as_str)
                .filter(|digest| valid_sha256_text(digest))
                .ok_or_else(|| format!("备份记录 {name} 摘要格式无效"))?;
            let backup = PathBuf::from(backup_text);
            let meta = fs::symlink_metadata(&backup)
                .map_err(|error| format!("备份文件缺失 {name}: {error}"))?;
            if !meta.is_file() || (meta.file_attributes() & 0x400 != 0) {
                return Err(format!("备份文件不是普通文件: {name}"));
            }
            let canon = fs::canonicalize(&backup)
                .map_err(|error| format!("无法确认备份路径 {name}: {error}"))?;
            if !canon.starts_with(&backup_dir_canon) {
                return Err(format!("备份路径不在事务备份目录内: {name}"));
            }
            let actual = sha256_file(&backup)
                .map_err(|error| format!("无法读取备份文件 {name}: {error}"))?;
            if !actual.eq_ignore_ascii_case(expected) {
                return Err(format!("备份摘要不符: {name}"));
            }
            if name == SINGLE_BINARY {
                has_main = true;
            }
        } else {
            let backup_present = object
                .get("backup")
                .and_then(Value::as_str)
                .is_some_and(|text| !text.is_empty());
            let sha_present = object
                .get("sha256")
                .and_then(Value::as_str)
                .is_some_and(|text| !text.is_empty());
            if backup_present || sha_present {
                return Err(format!("备份记录 {name} 字段与 existed 不一致"));
            }
        }
    }
    if !has_main {
        return Err("缺少有效的主程序（gf2gacha_XKL.exe）备份记录".into());
    }
    Ok(backups.clone())
}

fn verify_restored_targets(paths: &Paths, records: &[Value]) -> Vec<String> {
    let mut errors = Vec::new();
    for record in records {
        let Some(name) = record["name"].as_str() else {
            errors.push("恢复校验遇到缺少名称的记录".into());
            continue;
        };
        if !FILES.contains(&name) {
            errors.push(format!("恢复校验遇到未知文件: {name}"));
            continue;
        }
        let target = paths.install_root.join(name);
        let existed = record["existed"].as_bool().unwrap_or(false);
        if existed {
            let expected = record["sha256"].as_str().unwrap_or("");
            match fs::symlink_metadata(&target) {
                Ok(meta) if meta.is_file() && (meta.file_attributes() & 0x400 == 0) => {
                    match sha256_file(&target) {
                        Ok(actual) if actual.eq_ignore_ascii_case(expected) => {}
                        Ok(actual) => errors.push(format!(
                            "恢复后摘要不一致 {name}: {actual} != {expected}"
                        )),
                        Err(error) => errors.push(format!("恢复后无法读取 {name}: {error}")),
                    }
                }
                Ok(_) => errors.push(format!("恢复后目标不是普通文件: {name}")),
                Err(error) => errors.push(format!("恢复后目标缺失 {name}: {error}")),
            }
        } else if fs::symlink_metadata(&target).is_ok() {
            errors.push(format!("恢复后应删除的新增文件仍存在: {name}"));
        }
    }
    errors
}

fn finish_recovery_failure(
    paths: &Paths,
    txn_id: &str,
    stage: &str,
    reason: &str,
    journal: Option<&Value>,
    retryable: bool,
) -> bool {
    let message = format!("启动恢复失败[{stage}]: {reason}");
    log_line(
        &paths.log,
        &format!("原生恢复失败 txn={txn_id} 阶段={stage} retryable={retryable}: {reason}"),
    );
    let (from, to, build) = match journal.and_then(Value::as_object) {
        Some(object) => (
            object
                .get("from")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            object
                .get("target_version")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            object
                .get("target_build")
                .and_then(Value::as_u64)
                .unwrap_or(0),
        ),
        None => (String::new(), String::new(), 0),
    };
    let state = state_fields(
        "failed",
        &from,
        &to,
        build,
        txn_id,
        json!({
            "error": message,
            "failure_stage": stage,
            "recovery_failed": true,
            "retryable": retryable,
        }),
    );
    let existing = read_json(&paths.state);
    let owned_by_other = existing
        .as_ref()
        .is_some_and(|value| state_owned_by_other(value, txn_id));
    if owned_by_other {
        log_line(
            &paths.log,
            &format!("更新状态属于其他事务，保留不覆盖 txn={txn_id}"),
        );
    } else if let Err(error) = write_state_checked(paths, &state) {
        log_line(&paths.log, &format!("写入恢复失败状态失败: {error}"));
    }
    let txn_root = txn_dir(paths, txn_id);
    let diagnostic = json!({
        "txn_id": txn_id,
        "failure_stage": stage,
        "reason": reason,
        "retryable": retryable,
        "at": now_string(),
        "journal_preserved": true,
        "journal_present": journal_path(paths, txn_id).is_file(),
        "backup_kept": txn_root.join("backup").is_dir(),
        "recovery_exe_present": txn_root.join("recovery").join("recover.exe").is_file(),
    });
    if let Err(error) = write_json(&txn_root.join("recovery_failure.json"), &diagnostic) {
        log_line(&paths.log, &format!("写入恢复失败诊断失败: {error}"));
    }
    if retryable {
        match ensure_runonce_registration(paths, txn_id) {
            Ok(()) => log_line(&paths.log, "恢复失败后 RunOnce 登记已指向当前恢复副本与事务"),
            Err(error) => {
                log_line(&paths.log, &format!("恢复失败后保留 RunOnce 重试入口失败: {error}"))
            }
        }
    } else {
        let cleared = clear_runonce(paths, txn_id);
        log_line(
            &paths.log,
            &format!("不可恢复故障，本事务 RunOnce 登记清理: {cleared}"),
        );
    }
    false
}

pub fn run_recover(args: &[String]) -> bool {
    let Some(install_root) = args.get(2).map(PathBuf::from) else {
        return false;
    };
    let Some(local_root) = args.get(3).map(PathBuf::from) else {
        return false;
    };
    let raw_txn = args.get(4).cloned().unwrap_or_default();
    let paths = Paths::new(&install_root, &local_root);
    log_line(&paths.log, &format!("原生启动恢复开始 txn={raw_txn}"));
    if !valid_txn_id(&raw_txn) {
        return finish_recovery_failure(&paths, "invalid-txn", "txn_invalid", "事务 ID 无效", None, false);
    }
    let txn_id = raw_txn;
    let journal = match load_recovery_journal(&paths, &txn_id) {
        Ok(journal) => journal,
        Err((stage, reason)) => {
            return finish_recovery_failure(&paths, &txn_id, stage, &reason, None, false)
        }
    };
    let state = journal["state"].as_str().unwrap_or("");
    if state == "committed" || state == "rolled_back" {
        let terminal = state.to_string();
        match finalize_terminal(&paths, &txn_id, &journal, &terminal, TerminalMode::Recover) {
            Ok(()) => {
                log_line(
                    &paths.log,
                    &format!("事务终态复核完成并清理 txn={txn_id} 终态={terminal}"),
                );
                return true;
            }
            Err(failure) => {
                if failure.stage == "install_verify" {
                    let reason = format!("{} ({})", failure.detail, failure.file);
                    return finish_recovery_failure(
                        &paths,
                        &txn_id,
                        "install_verify",
                        &reason,
                        Some(&journal),
                        false,
                    );
                }
                return finish_terminal_sync_failure(&paths, &txn_id, &journal, &terminal, &failure);
            }
        }
    }
    if !RECOVERABLE_STATES.contains(&state) {
        return finish_recovery_failure(
            &paths,
            &txn_id,
            "state_invalid",
            &format!("事务状态不允许恢复: {state}"),
            Some(&journal),
            false,
        );
    }
    if receipt_confirms_commit(&paths, &txn_id, &journal) {
        return finish_pending_commit(&paths, &txn_id, &journal);
    }
    let backups = match validate_recovery_backups(&paths, &txn_id, &journal) {
        Ok(backups) => backups,
        Err(reason) => {
            return finish_recovery_failure(
                &paths,
                &txn_id,
                "backup_invalid",
                &reason,
                Some(&journal),
                false,
            )
        }
    };
    let mut errors = restore_targets(&paths, &backups);
    if errors.is_empty() {
        errors.extend(verify_restored_targets(&paths, &backups));
    }
    if !errors.is_empty() {
        let reason = errors.join("；");
        return finish_recovery_failure(
            &paths,
            &txn_id,
            "restore_verify",
            &reason,
            Some(&journal),
            true,
        );
    }
    let mut updated = journal.clone();
    if let Some(object) = updated.as_object_mut() {
        object.insert("state".into(), json!("rolled_back"));
        object.insert("error".into(), json!("启动恢复：上次更新中断，已恢复上一版本"));
        object.insert("recovered_at".into(), json!(now_string()));
        object.insert("recovery_verified".into(), json!(true));
        object.remove("rollback_errors");
    }
    match finalize_terminal(&paths, &txn_id, &updated, "rolled_back", TerminalMode::Recover) {
        Ok(()) => {
            log_line(&paths.log, &format!("启动恢复成功 txn={txn_id}"));
            true
        }
        Err(failure) => {
            if failure.stage == "install_verify" {
                let reason = format!("{} ({})", failure.detail, failure.file);
                return finish_recovery_failure(
                    &paths,
                    &txn_id,
                    "restore_verify",
                    &reason,
                    Some(&journal),
                    true,
                );
            }
            finish_terminal_sync_failure(&paths, &txn_id, &updated, "rolled_back", &failure)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_manifest(revision: u64, enabled: bool, target_version: &str, target_build: u64) -> Vec<u8> {
        let origin = loopback_override("GF2XKL_BRIDGE_TEST_ORIGIN");
        let pkg = |channel: &str, version: &str, build: u64| match &origin {
            Some(o) => format!("{o}/releases/pc/{channel}/{version}-{build}.zip"),
            None => format!("https://r2.gf2gacha-xkl.uk/releases/pc/{channel}/{version}-{build}.zip"),
        };
        json!({
            "current_version": "1.1.18",
            "channel": "bridge",
            "build": 10118,
            "download_url": pkg("bridge", "1.1.18", 10118),
            "sha256": "a".repeat(64),
            "size": 100,
            "update_info": "过渡版本",
            "latest": {
                "enabled": enabled,
                "current_version": target_version,
                "channel": "stable",
                "build": target_build,
                "min_bridge_build": 10118,
                "package_format": 3,
                "download_url": pkg("stable", target_version, target_build),
                "sha256": "b".repeat(64),
                "size": 200,
                "update_info": "Rust 后端",
            },
            "revision": revision,
            "key_id": "pc-1",
        })
        .to_string()
        .into_bytes()
    }

    #[test]
    fn duplicate_key_rejected() {
        assert!(parse_strict(br#"{"a":1,"a":2}"#, 100).is_err());
    }

    #[test]
    fn canonical_matches_python() {
        let value: Value = parse_strict(
            br#"{"b":"\u4e2d\u6587\\\"\n","a":[1,2,{"z":"x"}]}"#,
            1024,
        )
        .unwrap();
        let bytes = serde_json::to_vec(&value).unwrap();
        assert_eq!(
            String::from_utf8(bytes).unwrap(),
            r#"{"a":[1,2,{"z":"x"}],"b":"中文\\\"\n"}"#
        );
    }

    #[test]
    fn rejects_bad_signature_and_stale_revision() {
        let raw = sample_manifest(1, true, "2.0.1", 20001);
        assert!(verify_manifest(&raw, 0).is_err());
        let bytes = b"{\"x\":1}";
        assert!(verify_manifest(bytes, 0).is_err());
    }

    #[test]
    fn package_constants_are_consistent() {
        assert_eq!(PUBLIC_KEY.len(), 32);
        assert_eq!(FILES.len(), 3);
        assert_eq!(parse_version("2.0.0").unwrap(), (2, 0, 0));
        assert!(parse_version("2.0").is_err());
    }

    fn temp_paths(tag: &str, accepted: u64) -> (Paths, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "xkl-native-upd-{}-{}-{}",
            tag,
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let install = root.join("install");
        let local = root.join("local");
        fs::create_dir_all(&install).unwrap();
        fs::create_dir_all(local.join("logs").join("updates")).unwrap();
        // 测试环境不依赖旧桥接日志
        let paths = Paths::new(&install, &local);
        if accepted > 0 {
            write_json(&paths.contract, &json!({"revision": accepted})).unwrap();
        }
        (paths, root)
    }

    #[test]
    fn valid_signed_manifest_selects_update() {
        let (paths, root) = temp_paths("valid", 0);
        let raw = include_bytes!("../testdata/manifest-valid.json");
        let eval = evaluate_raw(&paths, raw, "2.0.0").unwrap();
        match eval {
            Eval::Update(latest, entry, revision) => {
                assert_eq!(revision, 50);
                assert_eq!(entry.version_text, "2.0.1");
                assert_eq!(entry.build, 20001);
                assert!(latest["enabled"].as_bool().unwrap());
            }
            _ => panic!("expected update"),
        }
        let saved = read_json(&paths.contract).unwrap();
        assert_eq!(saved["revision"], 50);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn signed_paused_manifest_persists_revision() {
        let (paths, root) = temp_paths("paused", 0);
        let raw = include_bytes!("../testdata/manifest-paused.json");
        assert!(matches!(evaluate_raw(&paths, raw, "2.0.0").unwrap(), Eval::Paused(_)));
        assert_eq!(read_json(&paths.contract).unwrap()["revision"], 51);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rejects_tampered_and_stale_manifest() {
        let (paths, root) = temp_paths("reject", 0);
        let raw = include_bytes!("../testdata/manifest-valid.json");
        let text = String::from_utf8(raw.to_vec()).unwrap();
        let tampered = text.replace("\"revision\": 50", "\"revision\": 49");
        assert!(evaluate_raw(&paths, tampered.as_bytes(), "2.0.0").is_err());
        let (paths2, root2) = temp_paths("stale", 100);
        assert!(evaluate_raw(&paths2, raw, "2.0.0").is_err());
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(root2);
    }

    #[test]
    fn validates_built_native_package_if_present() {
        let zip_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../release/gf2gacha_XKL_2.0.0_win-x64.zip");
        if !zip_path.is_file() {
            return;
        }
        let mut probe = match ZipArchive::new(File::open(&zip_path).unwrap()) {
            Ok(archive) => archive,
            Err(_) => return,
        };
        if probe.len() != 1 {
            return;
        }
        drop(probe);
        let latest = json!({
            "package_format": 3,
            "size": fs::metadata(&zip_path).unwrap().len(),
            "sha256": sha256_file(&zip_path).unwrap(),
        });
        let (paths, root) = temp_paths("pkg", 0);
        let staging = root.join("staging");
        validate_and_extract(&zip_path, &latest, &staging).unwrap();
        assert!(staging.join(SINGLE_BINARY).is_file());
        assert_eq!(paths.logs.file_name().unwrap(), "logs");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn legacy_companion_fixture_matches_python_rules() {
        let fixture_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tools/legacy_companion_cases.json");
        let fixture: Value =
            serde_json::from_slice(&fs::read(&fixture_path).unwrap()).unwrap();
        let dll = fixture["dll_bytes_utf8"].as_str().unwrap().as_bytes();
        for case in fixture["cases"].as_array().unwrap() {
            let base = std::env::temp_dir().join(format!(
                "xkl-legacy-{}-{}",
                std::process::id(),
                chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
            ));
            fs::create_dir_all(&base).unwrap();
            if let Some(raw) = case.get("manifest_raw").and_then(Value::as_str) {
                fs::write(base.join("package.json"), raw).unwrap();
            } else if !case["manifest"].is_null() {
                fs::write(
                    base.join("package.json"),
                    serde_json::to_vec(&case["manifest"]).unwrap(),
                )
                .unwrap();
            }
            if case["dll"].as_bool().unwrap() {
                fs::write(base.join("WebView2Loader.dll"), dll).unwrap();
            }
            let result = legacy_companions(&base);
            let clean = matches!(&result, Ok(files) if !files.is_empty());
            assert_eq!(clean, case["clean"].as_bool().unwrap(), "case={}", case["name"]);
            if clean {
                assert_eq!(
                    result.unwrap(),
                    vec!["WebView2Loader.dll", "package.json"],
                    "case={}",
                    case["name"]
                );
            } else if case["name"] != "missing_package_json" {
                let reason = result.expect_err("应返回保留原因");
                assert!(!reason.is_empty(), "case={}", case["name"]);
            }
            let _ = fs::remove_dir_all(&base);
        }
    }

    #[test]
    fn backup_skips_unconfirmed_companions_and_restore_reports_errors() {
        let (paths, root) = temp_paths("legacy-skip", 0);
        fs::write(paths.install_root.join("gf2gacha_XKL.exe"), b"MZ").unwrap();
        fs::write(
            paths.install_root.join("package.json"),
            r#"{"name":"user-app"}"#,
        )
        .unwrap();
        fs::write(paths.install_root.join("WebView2Loader.dll"), b"user-dll").unwrap();
        let legacy = match legacy_companions(&paths.install_root) {
            Ok(files) => files,
            Err(reason) => {
                assert!(!reason.is_empty());
                Vec::new()
            }
        };
        assert!(legacy.is_empty());
        let records = backup_targets(&paths, "txn", &legacy).unwrap();
        assert_eq!(records.len(), 1);
        assert!(paths.install_root.join("package.json").is_file());
        assert!(paths.install_root.join("WebView2Loader.dll").is_file());

        // 备份缺失时恢复必须报告错误，供上层保留备份与诊断信息。
        let missing = json!([{
            "name":"gf2gacha_XKL.exe","existed":true,
            "backup": paths.install_root.join("missing-backup.exe").display().to_string(),
            "sha256":"0".repeat(64)
        }]);
        fs::write(paths.install_root.join("gf2gacha_XKL.exe"), b"new").unwrap();
        let errors = restore_targets(&paths, missing.as_array().unwrap());
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("备份文件缺失"), "{errors:?}");
        let _ = fs::remove_dir_all(root);
    }

    fn recovery_fixture(tag: &str) -> (Paths, std::path::PathBuf, String, Vec<u8>, Vec<u8>, Value) {
        let root = std::env::temp_dir().join(format!(
            "xkl-rec-{}-{}-{}",
            tag,
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let install = root.join("install");
        let local = root.join("local");
        fs::create_dir_all(&install).unwrap();
        fs::create_dir_all(&local).unwrap();
        let paths = Paths::new(&install, &local);
        let txn = format!("20260102000000-{tag}");
        let old = b"OLD-EXE-CONTENT".to_vec();
        let new = b"NEW-EXE-CONTENT".to_vec();
        fs::write(install.join(SINGLE_BINARY), &new).unwrap();
        let dir = txn_dir(&paths, &txn);
        fs::create_dir_all(dir.join("backup")).unwrap();
        fs::create_dir_all(dir.join("recovery")).unwrap();
        let backup = dir.join("backup").join(SINGLE_BINARY);
        fs::write(&backup, &old).unwrap();
        fs::write(dir.join("recovery").join("recover.exe"), b"recover").unwrap();
        let backups = json!([{
            "name": SINGLE_BINARY,
            "existed": true,
            "backup": backup.display().to_string(),
            "sha256": sha256_hex(&old),
        }]);
        (paths, root, txn, old, new, backups)
    }

    #[test]
    fn recovery_rejects_missing_broken_or_empty_journal() {
        for case in ["missing", "truncated", "empty"] {
            let (paths, root, txn, old, new, _backups) = recovery_fixture(case);
            let journal_path_value = journal_path(&paths, &txn);
            match case {
                "truncated" => fs::write(&journal_path_value, b"{").unwrap(),
                "empty" => {
                    let journal = json!({"txn_id": txn, "state": "switched", "backups": []});
                    write_json(&journal_path_value, &journal).unwrap();
                }
                _ => {}
            }
            let args = vec![
                "gf2gacha_XKL.exe".to_string(),
                "--native-recover".to_string(),
                paths.install_root.display().to_string(),
                paths.local_root.display().to_string(),
                txn.clone(),
            ];
            assert!(!run_recover(&args), "case={case}");
            assert_eq!(
                fs::read(paths.install_root.join(SINGLE_BINARY)).unwrap(),
                new,
                "case={case} 安装文件不得被修改"
            );
            assert_eq!(
                fs::read(txn_dir(&paths, &txn).join("backup").join(SINGLE_BINARY)).unwrap(),
                old,
                "case={case} 必须保留备份"
            );
            assert!(
                txn_dir(&paths, &txn).join("recovery").join("recover.exe").is_file(),
                "case={case} 必须保留恢复副本"
            );
            if case == "missing" {
                assert!(!journal_path_value.exists());
            } else if case == "truncated" {
                assert_eq!(fs::read_to_string(&journal_path_value).unwrap(), "{");
            }
            let state = read_json(&paths.state).unwrap();
            assert_eq!(state["phase"], "failed", "case={case}");
            assert_ne!(state["phase"], "rolled_back", "case={case}");
            let diagnostic = read_json(&txn_dir(&paths, &txn).join("recovery_failure.json")).unwrap();
            assert_eq!(diagnostic["txn_id"], txn.as_str());
            assert!(diagnostic["failure_stage"].as_str().is_some());
            let _ = fs::remove_dir_all(root);
        }
    }

    #[test]
    fn recovery_rejects_incomplete_backup_records() {
        let (paths, root, txn, _old, _new, backups) = recovery_fixture("backup-cases");
        let backup_file = txn_dir(&paths, &txn).join("backup").join(SINGLE_BINARY);
        let journal_path_value = journal_path(&paths, &txn);

        let mut journal = json!({"txn_id": txn, "state": "switched", "backups": backups});
        write_json(&journal_path_value, &journal).unwrap();

        // 主程序记录缺失（只有非主程序记录）
        let mut missing_main = journal.clone();
        missing_main["backups"] = json!([{
            "name": "WebView2Loader.dll", "existed": false, "backup": null, "sha256": null
        }]);
        let err = validate_recovery_backups(&paths, &txn, &missing_main).unwrap_err();
        assert!(err.contains("主程序"), "{err}");

        // 备份文件缺失
        fs::remove_file(&backup_file).unwrap();
        let err = validate_recovery_backups(&paths, &txn, &journal).unwrap_err();
        assert!(err.contains("备份文件缺失"), "{err}");
        fs::write(&backup_file, b"OLD-EXE-CONTENT").unwrap();

        // 备份摘要不符
        let mut bad_digest = journal.clone();
        bad_digest["backups"][0]["sha256"] = json!("0".repeat(64));
        let err = validate_recovery_backups(&paths, &txn, &bad_digest).unwrap_err();
        assert!(err.contains("摘要不符"), "{err}");

        // 事务 ID 不符
        let mut wrong_txn = journal.clone();
        wrong_txn["txn_id"] = json!("other-transaction");
        write_json(&journal_path_value, &wrong_txn).unwrap();
        let (stage, reason) = load_recovery_journal(&paths, &txn).unwrap_err();
        assert_eq!(stage, "txn_mismatch");
        assert!(reason.contains("不匹配"), "{reason}");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn recovery_restores_old_and_repeats_terminal_states_idempotently() {
        let (paths, root, txn, old, _new, backups) = recovery_fixture("success");
        let user_file = paths.install_root.join("我的说明.txt");
        fs::write(&user_file, b"keep-me").unwrap();
        let journal = json!({
            "txn_id": txn, "state": "switched", "from": "1.1.18",
            "target_version": "2.0.0", "target_build": 20000, "backups": backups,
        });
        write_json(&journal_path(&paths, &txn), &journal).unwrap();
        let args = vec![
            "gf2gacha_XKL.exe".to_string(),
            "--native-recover".to_string(),
            paths.install_root.display().to_string(),
            paths.local_root.display().to_string(),
            txn.clone(),
        ];
        assert!(run_recover(&args));
        assert_eq!(fs::read(paths.install_root.join(SINGLE_BINARY)).unwrap(), old);
        assert_eq!(fs::read(&user_file).unwrap(), b"keep-me");
        assert_eq!(read_json(&journal_path(&paths, &txn)).unwrap()["state"], "rolled_back");
        assert_eq!(read_json(&paths.state).unwrap()["phase"], "rolled_back");
        assert!(!txn_dir(&paths, &txn).join("backup").exists());
        assert!(!txn_dir(&paths, &txn).join("recovery").exists());

        // 已恢复终态重复执行：仍保持旧版，不重复替换，不误删用户文件
        assert!(run_recover(&args));
        assert_eq!(fs::read(paths.install_root.join(SINGLE_BINARY)).unwrap(), old);
        assert_eq!(fs::read(&user_file).unwrap(), b"keep-me");
        assert_eq!(read_json(&journal_path(&paths, &txn)).unwrap()["state"], "rolled_back");
        let _ = fs::remove_dir_all(root);

        // 已提交终态重复执行：保持新版，不触发回退
        let (paths, root, txn, _old, new, backups) = recovery_fixture("committed");
        let journal = json!({"txn_id": txn, "state": "committed", "backups": backups});
        write_json(&journal_path(&paths, &txn), &journal).unwrap();
        let args = vec![
            "gf2gacha_XKL.exe".to_string(),
            "--native-recover".to_string(),
            paths.install_root.display().to_string(),
            paths.local_root.display().to_string(),
            txn.clone(),
        ];
        assert!(run_recover(&args));
        assert_eq!(fs::read(paths.install_root.join(SINGLE_BINARY)).unwrap(), new);
        assert_eq!(read_json(&journal_path(&paths, &txn)).unwrap()["state"], "committed");
        assert!(run_recover(&args));
        assert_eq!(fs::read(paths.install_root.join(SINGLE_BINARY)).unwrap(), new);
        assert!(!txn_dir(&paths, &txn).join("backup").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn runonce_clear_requires_write_access_and_keeps_other_owner() {
        use winreg::enums::{HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE};
        use winreg::RegKey;
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let unique = format!(
            "Software\\gf2gacha_XKL_tests\\runonce-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        );
        let (key, _) = hkcu.create_subkey(&unique).unwrap();
        let ours = r#""C://x//recover.exe" --native-recover "C://i" "C://l" "txn-a""#;
        key.set_value(RUNONCE_VALUE_NAME, &ours).unwrap();

        let readonly = hkcu
            .open_subkey_with_flags(&unique, KEY_QUERY_VALUE)
            .unwrap();
        let err = delete_owned_runonce_value(&readonly, RUNONCE_VALUE_NAME, "txn-a").unwrap_err();
        assert!(err.contains("删除 RunOnce 登记失败"), "{err}");
        assert_eq!(key.get_value::<String, _>(RUNONCE_VALUE_NAME).unwrap(), ours);

        let other = delete_owned_runonce_value(&readonly, RUNONCE_VALUE_NAME, "txn-b").unwrap();
        assert!(matches!(other, RunOnceClear::NotOwned(_)));
        assert_eq!(key.get_value::<String, _>(RUNONCE_VALUE_NAME).unwrap(), ours);

        let writable = hkcu
            .open_subkey_with_flags(&unique, KEY_QUERY_VALUE | KEY_SET_VALUE)
            .unwrap();
        assert_eq!(
            delete_owned_runonce_value(&writable, RUNONCE_VALUE_NAME, "txn-a").unwrap(),
            RunOnceClear::Cleared
        );
        assert_eq!(
            delete_owned_runonce_value(&writable, RUNONCE_VALUE_NAME, "txn-a").unwrap(),
            RunOnceClear::AlreadyAbsent
        );
        drop(writable);
        drop(readonly);
        drop(key);
        let _ = hkcu.delete_subkey_all(&unique);
        let _ = hkcu.delete_subkey("Software\\gf2gacha_XKL_tests");
    }

    #[test]
    fn terminal_finalize_repairs_stale_state_and_cleans() {
        let (paths, root, txn, old, _new, backups) = recovery_fixture("finalize-rolled");
        fs::write(paths.install_root.join(SINGLE_BINARY), &old).unwrap();
        let journal = json!({
            "txn_id": txn, "state": "rolled_back", "from": "1.1.18",
            "target_version": "2.0.0", "target_build": 20000, "backups": backups,
            "error": "启动恢复：上次更新中断，已恢复上一版本",
        });
        write_json(&journal_path(&paths, &txn), &journal).unwrap();
        write_json(
            &paths.updates.join("current.json"),
            &json!({"txn_id": txn, "state": "failed"}),
        )
        .unwrap();
        write_json(
            &paths.state,
            &json!({"phase": "failed", "txn_id": txn, "error": "stale failure"}),
        )
        .unwrap();
        finalize_terminal(&paths, &txn, &journal, "rolled_back", TerminalMode::Recover).unwrap();
        let state = read_json(&paths.state).unwrap();
        assert_eq!(state["phase"], "rolled_back");
        assert_eq!(state["finalized"], json!(true));
        assert_eq!(state["txn_id"], txn.as_str());
        assert!(!state["error"].as_str().unwrap().contains("stale"));
        assert_eq!(
            read_json(&paths.updates.join("current.json")).unwrap(),
            json!({"txn_id": txn, "state": "rolled_back"})
        );
        assert!(!txn_dir(&paths, &txn).join("backup").exists());
        assert!(!txn_dir(&paths, &txn).join("recovery").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn terminal_finalize_keeps_foreign_state_index_and_rejects_conflict() {
        let (paths, root, txn, old, new, backups) = recovery_fixture("finalize-foreign");
        let journal = json!({
            "txn_id": txn, "state": "committed", "from": "1.9.0",
            "target_version": "2.0.0", "target_build": 20000, "backups": backups,
        });
        write_json(&journal_path(&paths, &txn), &journal).unwrap();
        let foreign_state = json!({"phase": "failed", "txn_id": "other-txn", "error": "other"});
        write_json(&paths.state, &foreign_state).unwrap();
        let foreign_index = json!({"txn_id": "other-txn", "state": "staged"});
        write_json(&paths.updates.join("current.json"), &foreign_index).unwrap();
        // 安装文件仍是旧版备份内容：与 committed 终态冲突，拒绝清理并保留备份。
        fs::write(paths.install_root.join(SINGLE_BINARY), &old).unwrap();
        let failure =
            finalize_terminal(&paths, &txn, &journal, "committed", TerminalMode::Recover).unwrap_err();
        assert_eq!(failure.stage, "install_verify");
        assert!(txn_dir(&paths, &txn).join("backup").exists());
        assert_eq!(read_json(&paths.state).unwrap(), foreign_state);
        // 新版文件到位后完成收尾：其他事务状态与索引原样保留，本事务备份被清理。
        fs::write(paths.install_root.join(SINGLE_BINARY), &new).unwrap();
        finalize_terminal(&paths, &txn, &journal, "committed", TerminalMode::Recover).unwrap();
        assert_eq!(read_json(&paths.state).unwrap(), foreign_state);
        assert_eq!(
            read_json(&paths.updates.join("current.json")).unwrap(),
            foreign_index
        );
        assert!(!txn_dir(&paths, &txn).join("backup").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn terminal_finalize_records_write_failure_and_retains_backup() {
        let (paths, root, txn, old, _new, backups) = recovery_fixture("finalize-fail");
        let journal = json!({
            "txn_id": txn, "state": "rolled_back", "from": "1.9.0",
            "target_version": "2.0.0", "target_build": 20000, "backups": backups,
            "error": "启动恢复：上次更新中断，已恢复上一版本",
        });
        fs::write(paths.install_root.join(SINGLE_BINARY), &old).unwrap();
        write_json(&journal_path(&paths, &txn), &journal).unwrap();
        // 用同名目录占位 current.json，模拟真实写入失败。
        fs::create_dir_all(paths.updates.join("current.json")).unwrap();
        let failure =
            finalize_terminal(&paths, &txn, &journal, "rolled_back", TerminalMode::Recover).unwrap_err();
        assert_eq!(failure.stage, "index_write");
        assert_eq!(failure.file, INDEX_FILE_LABEL);
        assert!(txn_dir(&paths, &txn).join("backup").exists());
        // 解除占位后重试完成同步与清理。
        fs::remove_dir_all(paths.updates.join("current.json")).unwrap();
        finalize_terminal(&paths, &txn, &journal, "rolled_back", TerminalMode::Recover).unwrap();
        let state = read_json(&paths.state).unwrap();
        assert_eq!(state["phase"], "rolled_back");
        assert_eq!(state["finalized"], json!(true));
        assert_eq!(
            read_json(&paths.updates.join("current.json")).unwrap(),
            json!({"txn_id": txn, "state": "rolled_back"})
        );
        assert!(!txn_dir(&paths, &txn).join("backup").exists());
        assert!(!txn_dir(&paths, &txn).join("recovery").exists());
        let _ = fs::remove_dir_all(root);
    }

}
