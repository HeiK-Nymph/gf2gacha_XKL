use serde_json::{json, Value};
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

const LIMIT: u64 = 16 * 1024 * 1024;
const REPARSE: u32 = 0x400;
const POOLS: [&str; 5] = [
    "character_pool", "weapon_pool", "permanent_pool",
    "custom_character_pool", "custom_weapon_pool",
];
type Result<T> = std::result::Result<T, &'static str>;

fn valid(id: &str) -> bool {
    if !(1..=64).contains(&id.len()) ||
        !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_') {
        return false;
    }
    let name = id.to_ascii_uppercase();
    !matches!(name.as_str(), "CON" | "PRN" | "AUX" | "NUL") &&
        !(name.len() == 4 && matches!(&name[..3], "COM" | "LPT") && name.as_bytes()[3].is_ascii_digit())
}

fn list(dir: &Path) -> Result<Value> {
    let mut ids = Vec::new();
    for file in fs::read_dir(dir).map_err(|_| "无法打开记录目录")? {
        let file = file.map_err(|_| "读取目录失败")?;
        let path = file.path();
        let Some(id) = path.file_stem().and_then(|s| s.to_str()) else { continue };
        if !valid(id) || !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("json")) {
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

fn load(dir: &Path, id: &str) -> Result<Value> {
    if !valid(id) { return Err("账号文件名无效"); }
    let file = OpenOptions::new().read(true).custom_flags(0x00200000) // OPEN_REPARSE_POINT
        .open(dir.join(format!("{id}.json"))).map_err(|_| "记录不存在或无法打开")?;
    let meta = file.metadata().map_err(|_| "无法检查记录文件")?;
    if !meta.is_file() || meta.file_attributes() & REPARSE != 0 { return Err("不支持链接文件"); }
    if meta.len() > LIMIT { return Err("记录超过 16 MiB 原型上限"); }
    let mut buf = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut buf).map_err(|_| "读取失败")?;
    if buf.len() as u64 > LIMIT { return Err("记录超过 16 MiB 原型上限"); }
    parse(&buf)
}

fn parse(buf: &[u8]) -> Result<Value> {
    let mut record: Value = serde_json::from_slice(buf.strip_prefix(b"\xef\xbb\xbf").unwrap_or(buf))
        .map_err(|_| "记录 JSON 损坏")?;
    if !POOLS.iter().any(|key| record.get(*key).is_some()) { return Err("未找到卡池数据"); }
    for key in POOLS {
        if record.get(key).is_none() { record[key] = json!([]); }
        for page in record[key].as_array().ok_or("卡池格式错误")? {
            for draw in page["data"]["list"].as_array().ok_or("分页格式错误")? {
                if !(draw["item"].is_u64() || draw["item"].is_string()) ||
                    !(draw["time"].is_i64() || draw["time"].as_str().is_some_and(|s| s.parse::<i64>().is_ok())) {
                    return Err("抽卡条目格式错误");
                }
            }
        }
    }
    Ok(record)
}

// The native file picker owns both buffers for the duration of this call.
#[no_mangle]
pub unsafe extern "C" fn validate_record(id: *const std::ffi::c_char, data: *const u8, len: usize) -> i32 {
    std::panic::catch_unwind(|| {
        len > 0 && len <= LIMIT as usize &&
            std::ffi::CStr::from_ptr(id).to_str().is_ok_and(valid) &&
            parse(std::slice::from_raw_parts(data,len)).is_ok()
    }).unwrap_or(false) as i32
}

pub fn read(dir: &Path, id: Option<&str>) -> Value {
    let result = match fs::symlink_metadata(dir) {
        Ok(m) if m.is_dir() && m.file_attributes() & REPARSE == 0 =>
            match id { Some(uid) => load(dir, uid), None => list(dir) },
        _ => Err("记录目录不可用或为链接"),
    };
    match result {
        Ok(data) => {
            let mut response = json!({"status":"success"});
            response["data"] = data;
            response
        }
        Err(msg) => json!({"status":"error","msg":msg}),
    }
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
    fs::write(&name, include_bytes!("../sample.json")).unwrap();
    assert_eq!(list(&dir).unwrap(), json!(["bili_123"]));
    assert_eq!(load(&dir, "bili_123").unwrap()["character_pool"][0]["data"]["list"][0]["item"], 1013);
    for bad in ["{", "{}", r#"{"weapon_pool":[{}]}"#, r#"{"character_pool":[{"data":{"list":[null]}}]}"#] {
        fs::write(&name, bad).unwrap();
        assert!(load(&dir, "bili_123").is_err());
        assert_eq!(fs::read_to_string(&name).unwrap(), bad);
    }
    fs::File::create(&name).unwrap().set_len(LIMIT + 1).unwrap();
    assert!(load(&dir, "bili_123").is_err());
    fs::remove_file(name).unwrap();
    fs::remove_dir(dir).unwrap();
}
