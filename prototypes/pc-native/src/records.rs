use crate::{exchange, merge};
use serde_json::{json, Value};
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

const LIMIT: u64 = 16 * 1024 * 1024;
const REPARSE: u32 = 0x400;
const POOLS: [&str; 5] = [
    "character_pool",
    "weapon_pool",
    "permanent_pool",
    "custom_character_pool",
    "custom_weapon_pool",
];
type Result<T> = std::result::Result<T, &'static str>;

pub fn valid(id: &str) -> bool {
    if !(1..=64).contains(&id.len())
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    {
        return false;
    }
    let name = id.to_ascii_uppercase();
    !matches!(name.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !(name.len() == 4
            && matches!(&name[..3], "COM" | "LPT")
            && name.as_bytes()[3].is_ascii_digit())
}

fn list(dir: &Path) -> Result<Value> {
    let mut ids = Vec::new();
    for file in fs::read_dir(dir).map_err(|_| "无法打开记录目录")? {
        let file = file.map_err(|_| "读取目录失败")?;
        let path = file.path();
        let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if !valid(id)
            || !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        {
            continue;
        }
        let meta = file.metadata().map_err(|_| "无法检查记录文件")?;
        if meta.is_file() && meta.file_attributes() & REPARSE == 0 {
            ids.push(id.to_owned());
        }
    }
    ids.sort();
    Ok(json!(ids))
}

pub fn load(dir: &Path, id: &str) -> Result<Value> {
    if !valid(id) {
        return Err("账号文件名无效");
    }
    parse(&read_bytes(&dir.join(format!("{id}.json")))?)
}

fn read_bytes(path: &Path) -> Result<Vec<u8>> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(0x00200000) // OPEN_REPARSE_POINT
        .open(path)
        .map_err(|_| "记录不存在或无法打开")?;
    let meta = file.metadata().map_err(|_| "无法检查记录文件")?;
    if !meta.is_file() || meta.file_attributes() & REPARSE != 0 {
        return Err("不支持链接文件");
    }
    if meta.len() > LIMIT {
        return Err("记录超过 16 MiB 上限");
    }
    let mut buf = Vec::new();
    file.take(LIMIT + 1)
        .read_to_end(&mut buf)
        .map_err(|_| "读取失败")?;
    if buf.len() as u64 > LIMIT {
        return Err("记录超过 16 MiB 上限");
    }
    Ok(buf)
}

pub fn lock(dir: &Path) -> std::io::Result<fs::File> {
    if fs::symlink_metadata(dir)?.file_attributes() & REPARSE != 0 {
        return Err(std::io::Error::other("记录目录不能为链接"));
    }
    // Windows releases the exclusive handle even after an abnormal exit.
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .custom_flags(0x00200000)
        .share_mode(0)
        .open(dir.join(".records.lock"))
        .map_err(|e| {
            if e.raw_os_error() == Some(32) {
                std::io::Error::other("其他窗口正在修改记录，请稍后重试")
            } else {
                e
            }
        })?;
    if file.metadata()?.file_attributes() & REPARSE != 0 {
        return Err(std::io::Error::other("记录锁不能为链接"));
    }
    Ok(file)
}

// Caller holds the directory lock across read, merge, backup and replacement.
pub fn persist(path: &Path, data: &Value) -> crate::Result<()> {
    let bytes = serde_json::to_vec(data)?;
    if bytes.len() as u64 > LIMIT {
        return Err("合并后超出 16 MiB，未写入".into());
    }
    validate(data)?;
    if path.try_exists()? {
        let old = read_bytes(path)?;
        parse(&old)?;
        let bak = path.with_extension("json.bak");
        let second = path.with_extension("json.bak.2");
        let third = path.with_extension("json.bak.3");
        if bak.try_exists()? {
            let previous = read_bytes(&bak)?;
            if previous != old && parse(&previous).is_ok() {
                if second.try_exists()? {
                    let older = read_bytes(&second)?;
                    if parse(&older).is_ok() && older != previous {
                        exchange::atomic(&third, &older)?;
                    }
                }
                exchange::atomic(&second, &previous)?;
            }
        }
        exchange::atomic(&bak, &old)?;
    }
    exchange::atomic(path, &bytes)
}

fn parse(buf: &[u8]) -> Result<Value> {
    let mut record: Value =
        serde_json::from_slice(buf.strip_prefix(b"\xef\xbb\xbf").unwrap_or(buf))
            .map_err(|_| "记录 JSON 损坏")?;
    validate(&record)?;
    for key in POOLS {
        if record.get(key).is_none() {
            record[key] = json!([]);
        }
    }
    Ok(record)
}

fn validate(record: &Value) -> Result<()> {
    if !POOLS.iter().any(|key| record.get(*key).is_some()) {
        return Err("未找到卡池数据");
    }
    for key in POOLS {
        if record.get(key).is_none() {
            continue;
        }
        for page in record[key].as_array().ok_or("卡池格式错误")? {
            for draw in page["data"]["list"].as_array().ok_or("分页格式错误")? {
                if !(draw["item"].is_u64() || draw["item"].is_string())
                    || !(draw["time"].is_i64()
                        || draw["time"]
                            .as_str()
                            .is_some_and(|s| s.parse::<i64>().is_ok()))
                {
                    return Err("抽卡条目格式错误");
                }
            }
        }
    }
    Ok(())
}

pub fn read(dir: &Path, id: Option<&str>) -> Value {
    let result = match fs::symlink_metadata(dir) {
        Ok(m) if m.is_dir() && m.file_attributes() & REPARSE == 0 => match id {
            Some(uid) => load(dir, uid),
            None => list(dir),
        },
        _ => Err("记录目录不可用或为链接"),
    };
    match (result, id) {
        (Ok(data), Some(_)) => {
            let mut response = json!({"status":"success","msg":"导入抽卡记录成功"});
            response["data"] = data;
            response
        }
        (Ok(data), None) => json!({"status":"success","msg":"获取记录列表成功","data":data}),
        (Err(msg), Some(uid)) => {
            let mut message = format!("导入抽卡记录失败: {msg}");
            if valid(uid)
                && fs::symlink_metadata(dir)
                    .is_ok_and(|m| m.is_dir() && m.file_attributes() & REPARSE == 0)
            {
                for suffix in ["bak", "bak.2", "bak.3"] {
                    let name = format!("{uid}.json.{suffix}");
                    if read_bytes(&dir.join(&name))
                        .and_then(|bytes| parse(&bytes))
                        .is_ok()
                    {
                        message.push_str(&format!("。已保留原文件，可用备份：{name}"));
                        break;
                    }
                }
            }
            json!({"status":"error","msg":message})
        }
        (Err(msg), None) => {
            json!({"status":"error","msg":format!("获取记录列表失败: {msg}"),"data":[]})
        }
    }
}

pub fn save(dir: &Path, id: &str, gacha_data: &Value) -> std::result::Result<Value, String> {
    if !valid(id) {
        return Err("记录名不合法（只允许数字/字母/下划线/中划线）".into());
    }
    if !gacha_data.is_object() || gacha_data.as_object().is_some_and(|m| m.is_empty()) {
        return Err("抽卡记录为空".into());
    }
    validate(gacha_data)?;
    let _guard = lock(dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{id}.json"));
    let exists = path
        .try_exists()
        .map_err(|e| format!("保存抽卡记录失败: {e}"))?;
    let output;
    let data = if exists {
        let existing = load(dir, id).map_err(|e| format!("保存抽卡记录失败: {e}"))?;
        let mut merged = serde_json::Map::new();
        for key in POOLS {
            merged.insert(
                key.to_owned(),
                merge::merge_pages(&gacha_data[key], &existing[key]),
            );
        }
        output = Value::Object(merged);
        &output
    } else {
        gacha_data
    };
    persist(&path, data).map_err(|e| format!("保存抽卡记录失败: {e}"))?;
    Ok(json!({"status":"success","msg":"保存抽卡记录成功"}))
}

/// Copy missing legacy accounts from the same installation (`_internal/records`
/// or root `records`) into the document records directory. Existing targets win;
/// the marker stops deleted accounts from being resurrected.
pub fn migrate_legacy(app_root: &Path, dest: &Path) -> std::io::Result<usize> {
    let marker = dest.join(".migrated-1x");
    if marker.exists() {
        return Ok(0);
    }
    let mut source = None;
    for candidate in [
        app_root.join("_internal").join("records"),
        app_root.join("records"),
    ] {
        if candidate.is_dir() && candidate != dest {
            source = Some(candidate);
            break;
        }
    }
    let Some(source) = source else {
        return Ok(0);
    };
    for p in [&source, dest] {
        if let Ok(m) = fs::symlink_metadata(p) {
            if m.file_attributes() & REPARSE != 0 {
                return Ok(0);
            }
        }
    }
    let _guard = lock(dest)?;
    if marker.try_exists()? {
        return Ok(0);
    }
    let mut added = 0;
    let mut failures = 0;
    for entry in fs::read_dir(&source)? {
        let path = entry?.path();
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if !valid(stem)
            || !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        {
            continue;
        }
        let meta = fs::symlink_metadata(&path)?;
        if !meta.is_file() || meta.file_attributes() & REPARSE != 0 {
            continue;
        }
        let done = dest.join(format!(".migrated-{stem}.done"));
        if done.try_exists()? {
            continue;
        }
        let target = dest.join(format!("{stem}.json"));
        if !target.try_exists()? {
            let copied = (|| -> crate::Result<()> {
                let bytes = read_bytes(&path)?;
                parse(&bytes)?;
                exchange::create_verified(&target, &bytes)?;
                Ok(())
            })();
            if copied.is_err() {
                failures += 1;
                continue;
            }
            added += 1;
        }
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(done)?
            .sync_all()?;
    }
    if failures > 0 {
        return Err(std::io::Error::other(format!(
            "{failures} 个账号迁移未完成，将重试"
        )));
    }
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(marker)?
        .sync_all()?;
    Ok(added)
}

#[test]
fn migrate_legacy_contract() {
    let root = std::env::temp_dir().join(format!(
        "xkl-migrate-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_millis()
    ));
    let source = root.join("_internal").join("records");
    let dest = root.join("doc").join("records");
    fs::create_dir_all(&source).unwrap();
    fs::create_dir_all(&dest).unwrap();
    let sample = include_bytes!("../../pc-rust/sample.json");
    fs::write(source.join("111.json"), sample).unwrap();
    fs::write(root.join("_internal/records/222.json"), sample).unwrap();
    fs::write(source.join("333.json"), b"{broken").unwrap();
    fs::write(dest.join("222.json"), b"{\"kept\":true}").unwrap();
    assert!(migrate_legacy(&root, &dest).is_err());
    assert_eq!(fs::read(dest.join("111.json")).unwrap(), sample);
    assert_eq!(fs::read(dest.join("222.json")).unwrap(), b"{\"kept\":true}");
    assert!(!dest.join("333.json").exists());
    assert!(!dest.join(".migrated-1x").exists());
    fs::remove_file(dest.join("222.json")).unwrap();
    fs::remove_file(dest.join("111.json")).unwrap();
    fs::write(source.join("333.json"), sample).unwrap();
    assert_eq!(migrate_legacy(&root, &dest).unwrap(), 1);
    assert_eq!(fs::read(dest.join("333.json")).unwrap(), sample);
    assert!(dest.join(".migrated-1x").is_file());
    assert!(!dest.join("111.json").exists());
    assert_eq!(migrate_legacy(&root, &dest).unwrap(), 0);
    assert!(!dest.join("222.json").exists());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn disk_contract() {
    let dir = std::env::temp_dir().join(format!("gf2-test-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    assert_eq!(list(&dir).unwrap(), json!([]));
    for id in ["../foo", "C:foo", "NUL", "a:b", "COM1", "", "a/b"] {
        assert!(!valid(id));
    }
    let name = dir.join("bili_123.json");
    fs::write(&name, include_bytes!("../../pc-rust/sample.json")).unwrap();
    assert_eq!(list(&dir).unwrap(), json!(["bili_123"]));
    assert_eq!(
        load(&dir, "bili_123").unwrap()["character_pool"][0]["data"]["list"][0]["item"],
        1013
    );
    for bad in [
        "{",
        "{}",
        r#"{"weapon_pool":[{}]}"#,
        r#"{"character_pool":[{"data":{"list":[null]}}]}"#,
    ] {
        fs::write(&name, bad).unwrap();
        assert!(load(&dir, "bili_123").is_err());
        assert_eq!(fs::read_to_string(&name).unwrap(), bad);
    }
    fs::File::create(&name).unwrap().set_len(LIMIT + 1).unwrap();
    assert!(load(&dir, "bili_123").is_err());
    fs::remove_file(name).unwrap();
    fs::remove_dir(dir).unwrap();
}

pub fn delete_record(dir: &std::path::Path, id: &str) -> crate::Result<Value> {
    if !valid(id) {
        return Ok(json!({"status":"error","message":"记录名不合法，无法删除"}));
    }
    let _guard = lock(dir)?;
    let targets = [
        dir.join(format!("{id}.json.bak.3")),
        dir.join(format!("{id}.json.bak.2")),
        dir.join(format!("{id}.json.bak")),
        dir.join(format!("{id}.json.tmp")),
        dir.join(format!("{id}.json")),
    ];
    let mut removed = Vec::new();
    for path in targets {
        if !path.is_file() {
            continue;
        }
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        match fs::remove_file(&path) {
            Ok(()) => removed.push(name),
            Err(e) => {
                return Ok(json!({"status":"error","message":format!("删除 {name} 失败：{e}")}));
            }
        }
    }
    if removed.is_empty() {
        return Ok(json!({"status":"error","message":format!("本地没有 UID {id} 的记录")}));
    }
    Ok(json!({
        "status":"success",
        "message":format!("已删除 UID {id} 的记录（{} 个文件）", removed.len()),
        "uid":id,
        "removed":removed,
    }))
}
