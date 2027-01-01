use crate::{merge, records, Result};
use calamine::{Reader, Xlsx};
use chrono::{Local, NaiveDateTime, TimeZone};
use rust_xlsxwriter::Workbook;
use serde_json::{json, Value};
use std::io::Write;
use std::{collections::BTreeMap, fs, path::Path};

const TYPES: [(&str, &str, &str); 5] = [
    ("1", "permanent_pool", "常规采购"),
    ("3", "character_pool", "定向采购"),
    ("4", "weapon_pool", "军备提升"),
    ("6", "custom_character_pool", "自选人形"),
    ("7", "custom_weapon_pool", "自选武器"),
];
const POOL_NAMES: [(&str, &str); 5] = [
    ("1", "常驻池"),
    ("3", "角色池"),
    ("4", "武器池"),
    ("6", "自选角色池"),
    ("7", "自选武器池"),
];
const MCC_SHEETS: [(i64, &str); 7] = [
    (1, "常规采购"),
    (3, "定向采购"),
    (4, "军备提升"),
    (5, "初始采购"),
    (6, "自选人形"),
    (7, "自选武器"),
    (8, "神秘箱"),
];
const ERE_SHEETS: [(i64, &str); 4] = [
    (1, "常规采购"),
    (3, "定向采购"),
    (4, "军备提升"),
    (5, "初始采购"),
];
const DATE: &str = "%Y年%m月%d日 %H:%M:%S";
type Pools = BTreeMap<String, Vec<Value>>;

pub fn label(kind: &str) -> Option<&'static str> {
    match kind {
        "raw_json" => Some("RawJson"),
        "mcc_excel" => Some("MccExcel"),
        "ere_json" => Some("EreJson"),
        "ere_excel" => Some("EreExcel"),
        _ => None,
    }
}

pub struct Preview {
    pub pools: Pools,
    pub uid: String,
    pub kind: String,
    pub order_bad: Vec<i64>,
}

fn number(v: &Value) -> Result<i64> {
    if let Some(n) = v.as_i64() {
        return Ok(n);
    }
    if let Some(n) = v.as_f64() {
        if n.fract() == 0.0 && n >= i64::MIN as f64 && n <= i64::MAX as f64 {
            return Ok(n as i64);
        }
    }
    if let Some(s) = v.as_str() {
        return Ok(s.trim().parse()?);
    }
    Err("记录缺少数字字段".into())
}

fn row(pool: i64, item: i64, time: i64, qty: i64) -> Value {
    json!({"pool_id":pool,"item":item,"time":time,"item_num":qty})
}

fn timestamp(s: &str) -> Result<i64> {
    for fmt in [DATE, "%Y-%m-%d %H:%M:%S", "%Y/%m/%d %H:%M:%S"] {
        if let Ok(dt) = NaiveDateTime::parse_from_str(s, fmt) {
            return Ok(Local
                .from_local_datetime(&dt)
                .earliest()
                .ok_or("无效本地时间")?
                .timestamp());
        }
    }
    Err(format!("无法识别日期 {s}").into())
}

fn excel(path: &Path, ere: bool, cat: &Value) -> Result<Pools> {
    let mut book: Xlsx<_> = calamine::open_workbook(path)?;
    let mut pools = Pools::new();
    let sheets: &[(i64, &str)] = if ere { &ERE_SHEETS } else { &MCC_SHEETS };
    let names = book.sheet_names().to_vec();
    let mut unresolved: Vec<String> = Vec::new();
    for (pool_id, title) in sheets {
        if !names.iter().any(|s| s.trim() == *title) {
            continue;
        }
        let sheet = book.worksheet_range(title)?;
        let mut rows = sheet.rows();
        let Some(header) = rows.next() else {
            let required = if ere {
                ["时间", "备注", "类别", "名称"].as_slice()
            } else {
                ["卡池Id", "抽卡时间", "道具Id"].as_slice()
            };
            return Err(format!("「{title}」缺少列：{}", required.join("、")).into());
        };
        let header_text: Vec<String> = header
            .iter()
            .map(|c| c.to_string().trim().to_string())
            .collect();
        let required: &[&str] = if ere {
            &["时间", "备注", "类别", "名称"]
        } else {
            &["卡池Id", "抽卡时间", "道具Id"]
        };
        for name in required {
            if !header_text.iter().any(|h| h == name) {
                return Err(format!("「{title}」缺少列：{}", required.join("、")).into());
            }
        }
        let entries = pools.entry(pool_id.to_string()).or_default();
        for (offset, cells) in rows.enumerate() {
            if cells.iter().all(|c| c.to_string().trim().is_empty()) {
                continue;
            }
            let row_number = offset + 2;
            let col = |name: &str| -> Result<String> {
                let i = header_text
                    .iter()
                    .position(|h| h == name)
                    .ok_or_else(|| format!("缺少列 {name}"))?;
                let cell = cells.get(i).ok_or("缺少单元格")?;
                if let calamine::Data::DateTime(t) = cell {
                    let (y, m, d, h, min, s, _) = t.to_ymd_hms_milli();
                    return Ok(format!("{y:04}-{m:02}-{d:02} {h:02}:{min:02}:{s:02}"));
                }
                Ok(cell.to_string().trim().to_string())
            };
            let (pool, item, t) = if ere {
                let name = col("名称")?;
                let kind = col("类别")?;
                let suffix = match kind.as_str() {
                    "角色" => "character",
                    "武器" => "weapon",
                    _ => {
                        return Err(format!(
                            "「{title}」第 {row_number} 行类别无法识别：{kind}（只支持 角色/武器）"
                        )
                        .into())
                    }
                };
                let keys: &[&str] = if suffix == "character" {
                    &["SSR_character", "SR_character"]
                } else {
                    &["SSR_weapon", "SR_weapon", "R_weapon"]
                };
                let found = keys.iter().find_map(|key| {
                    cat[*key].as_object()?.iter().find_map(|(k, v)| {
                        (v.as_str().map(str::trim) == Some(name.as_str()))
                            .then(|| k.parse::<i64>().ok())
                            .flatten()
                    })
                });
                let Some(item) = found else {
                    unresolved.push(format!("{title} 第 {row_number} 行「{kind}/{name}」"));
                    continue;
                };
                (col("备注")?.parse()?, item, col("时间")?)
            } else {
                (
                    col("卡池Id")?.parse()?,
                    col("道具Id")?.parse()?,
                    col("抽卡时间")?,
                )
            };
            entries.push(row(pool, item, timestamp(&t)?, 1))
        }
    }
    if !unresolved.is_empty() {
        let preview = unresolved
            .iter()
            .take(5)
            .cloned()
            .collect::<Vec<_>>()
            .join("、");
        let more = if unresolved.len() > 5 {
            format!(" 等 {} 条", unresolved.len())
        } else {
            String::new()
        };
        return Err(format!(
            "有道具名无法反查成 Id（本地表里没有，可能是新版本道具）：{preview}{more}"
        )
        .into());
    }
    Ok(pools)
}

pub fn skipped_text(pools: &Pools) -> String {
    let mut parts = Vec::new();
    let mut skipped: Vec<(i64, usize)> = pools
        .iter()
        .filter_map(|(k, v)| {
            let id = k.parse::<i64>().ok()?;
            (!TYPES.iter().any(|t| t.0 == k)).then_some((id, v.len()))
        })
        .collect();
    skipped.sort();
    for (pool, count) in skipped {
        let name = MCC_SHEETS
            .iter()
            .find(|(id, _)| *id == pool)
            .map(|(_, name)| *name)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("池 {pool}"));
        parts.push(format!("{name} {count} 条"));
    }
    parts.join("、")
}

pub fn order_bad(pools: &Pools) -> Vec<i64> {
    let mut bad = Vec::new();
    for (k, rows) in pools {
        let times: Vec<i64> = rows
            .iter()
            .map(|r| r["time"].as_i64().unwrap_or(0))
            .collect();
        if times.windows(2).any(|w| w[0] > w[1]) {
            if let Ok(pool) = k.parse::<i64>() {
                bad.push(pool);
            }
        }
    }
    bad.sort();
    bad
}

pub fn order_hint(bad: &[i64]) -> String {
    if bad.is_empty() {
        return String::new();
    }
    let names = bad
        .iter()
        .map(|pool| {
            POOL_NAMES
                .iter()
                .find(|(id, _)| id.parse::<i64>().ok() == Some(*pool))
                .map(|(_, name)| (*name).to_owned())
                .unwrap_or_else(|| format!("池 {pool}"))
        })
        .collect::<Vec<_>>()
        .join("、");
    format!("（注意：{names} 的时间顺序看起来是倒序，若统计不对请改用「导入RawJson(时间倒序)」）")
}

pub fn supported_counts(pools: &Pools) -> Vec<(&'static str, &'static str, usize)> {
    TYPES
        .iter()
        .map(|(id, _key, _)| {
            let name = POOL_NAMES
                .iter()
                .find(|(pid, _)| pid == id)
                .map(|(_, n)| *n)
                .unwrap_or("");
            (*id, name, pools.get(*id).map_or(0, Vec::len))
        })
        .collect()
}

pub fn preview(path: &Path, kind: &str, reverse: bool, cat: &Value) -> Result<Preview> {
    if kind == "" || label(kind).is_none() {
        return Err(format!("未知的导入类型：{kind}").into());
    }
    if path.metadata()?.len() > 32 * 1024 * 1024 {
        return Err("文件超过 32 MiB".into());
    }
    let mut pools = Pools::new();
    let mut uid = String::new();
    if matches!(kind, "ere_excel" | "mcc_excel") {
        pools = excel(path, kind == "ere_excel", cat)?;
    } else {
        let data = fs::read(path)?;
        let v: Value =
            serde_json::from_slice(data.strip_prefix(&[239, 187, 191]).unwrap_or(&data))?;
        if kind == "ere_json" {
            let account = match &v["account"] {
                Value::String(s) => s.trim().to_owned(),
                Value::Number(n) => n.to_string(),
                _ => String::new(),
            };
            if (4..=32).contains(&account.len()) && account.bytes().all(|b| b.is_ascii_digit()) {
                uid = account
            }
            for g in v["result"].as_array().ok_or("EreJson 缺少 result 数组")? {
                if !g.is_array() || g.as_array().map_or(0, Vec::len) < 2 {
                    return Err("EreJson 的 result 结构异常".into());
                }
                let entries = pools.entry(number(&g[0])?.to_string()).or_default();
                for (index, e) in g[1]
                    .as_array()
                    .ok_or("EreJson 的记录不是数组")?
                    .iter()
                    .enumerate()
                {
                    if !e.is_array() || e.as_array().map_or(0, Vec::len) < 6 {
                        return Err(format!(
                            "EreJson 池 {} 第 {} 条字段不足（至少 6 个）",
                            number(&g[0])?,
                            index + 1
                        )
                        .into());
                    }
                    entries.push(row(number(&e[4])?, number(&e[0])?, number(&e[5])?, 1))
                }
            }
        } else if kind == "raw_json" {
            for (id, items) in v
                .as_object()
                .ok_or("RawJson 顶层必须是以池子类型为键的对象")?
            {
                let pool: i64 = id
                    .trim()
                    .parse()
                    .map_err(|_| format!("RawJson 里出现无法识别的池子键：{id:?}"))?;
                let entries = pools.entry(pool.to_string()).or_default();
                for e in items
                    .as_array()
                    .ok_or_else(|| format!("池子 {pool} 的值必须是数组"))?
                {
                    if !e.is_object() {
                        return Err(format!("池子 {pool} 的记录不是对象").into());
                    }
                    let qty = if e["item_num"].is_null() {
                        1
                    } else {
                        number(&e["item_num"])?
                    };
                    entries.push(row(
                        number(&e["pool_id"])?,
                        number(&e["item"])?,
                        number(&e["time"])?,
                        qty,
                    ))
                }
            }
        } else {
            return Err("未知格式".into());
        }
    }
    if kind == "raw_json" && reverse {
        for rows in pools.values_mut() {
            rows.reverse()
        }
    }
    let bad = order_bad(&pools);
    Ok(Preview {
        pools,
        uid,
        kind: kind.into(),
        order_bad: bad,
    })
}

pub fn atomic(path: &Path, data: &[u8]) -> Result<()> {
    write_staged(path, data, true)
}

pub fn create_verified(path: &Path, data: &[u8]) -> Result<()> {
    write_staged(path, data, false)
}

fn write_staged(path: &Path, data: &[u8], replace: bool) -> Result<()> {
    let name = path.file_name().ok_or("无效输出路径")?.to_string_lossy();
    use std::sync::atomic::{AtomicU64, Ordering};
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let tmp = path.with_file_name(format!(
        ".{name}.{}.{}.{}.tmp",
        std::process::id(),
        chrono::Utc::now().timestamp_micros(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    ));
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)?;
    let result = (|| -> Result<()> {
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);
        if replace {
            fs::rename(&tmp, path)?;
        } else {
            // MoveFileW, unlike rename on Windows, never replaces a concurrent winner.
            use std::os::windows::ffi::OsStrExt;
            #[link(name = "kernel32")]
            extern "system" {
                fn MoveFileW(src: *const u16, dst: *const u16) -> i32;
            }
            if fs::read(&tmp)? != data {
                return Err("迁移校验失败".into());
            }
            let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
            let (src, dst) = (wide(&tmp), wide(path));
            if unsafe { MoveFileW(src.as_ptr(), dst.as_ptr()) } == 0 {
                return Err(std::io::Error::last_os_error().into());
            }
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

pub fn commit(dir: &Path, uid: &str, mut input: Preview) -> Result<Value> {
    if !records::valid(uid) || (!input.uid.is_empty() && uid != input.uid) {
        return Err("无效账号".into());
    }
    let pool_label = label(&input.kind).unwrap_or("记录");
    let supported: Vec<(&str, &str, &str)> = TYPES.to_vec();
    let has_any = supported
        .iter()
        .any(|(id, _, _)| input.pools.get(*id).is_some_and(|v| !v.is_empty()));
    if !has_any {
        let skipped = skipped_text(&input.pools);
        let detail = if skipped.is_empty() {
            String::new()
        } else {
            format!("（只有 {skipped}）")
        };
        return Ok(json!({
            "status":"error",
            "message":format!("{pool_label} 里没有可导入的记录{detail}")
        }));
    }
    let path = dir.join(format!("{uid}.json"));
    let _guard = records::lock(dir)?;
    let existing = path.try_exists()?;
    let mut data = if existing {
        records::load(dir, uid)?
    } else {
        json!({})
    };
    let mut added = serde_json::Map::new();
    let mut added_total: i64 = 0;
    let mut details: Vec<String> = Vec::new();
    for (id, key, _) in TYPES {
        let old = merge::flatten_pages(&data[key]);
        let before = old.len();
        // Imported rows are chronological (old -> new); XKL pages are newest first.
        let new: Vec<Value> = input
            .pools
            .remove(id)
            .unwrap_or_default()
            .into_iter()
            .rev()
            .collect();
        let merged_rows = merge::merge_rows(&new, &old);
        let after = merged_rows.len();
        let delta = after as i64 - before as i64;
        if delta > 0 {
            added_total += delta;
            let name = POOL_NAMES
                .iter()
                .find(|(pid, _)| *pid == id)
                .map(|(_, n)| *n)
                .unwrap_or("");
            details.push(format!("{name} +{delta}"));
        }
        added.insert(id.to_owned(), json!(delta));
        data[key] = merge::pages(&merged_rows);
    }
    records::persist(&path, &data)?;
    let mut message = format!("{pool_label} 已导入到 UID {uid}：新增 {added_total} 条");
    if !details.is_empty() {
        message += &format!("（{}）", details.join("、"));
    }
    let skipped = skipped_text(&input.pools);
    if !skipped.is_empty() {
        message += &format!("；已跳过 {skipped}");
    }
    let backup = dir.join(format!("{uid}.json.bak"));
    if backup.is_file() {
        message += &format!("；原记录已备份为 {uid}.json.bak");
    }
    Ok(json!({
        "status":"success",
        "uid":uid,
        "message":message,
        "added":Value::Object(added),
    }))
}

pub struct Exported {
    pub bytes: Vec<u8>,
    pub count: usize,
}

pub fn export(data: &Value, cat: &Value, excel: bool) -> Result<Exported> {
    let mut raw: Vec<(&str, Vec<(i64, i64, i64)>)> = Vec::new();
    let mut book = Workbook::new();
    let mut count = 0;
    for (id, key, title) in TYPES {
        let mut rows = merge::flatten_pages(&data[key]);
        if rows.is_empty() {
            continue;
        }
        count += rows.len();
        rows.reverse();
        if !excel {
            let items = rows
                .iter()
                .map(|r| {
                    Ok((
                        number(&r["pool_id"])?,
                        number(&r["item"])?,
                        number(&r["time"])?,
                    ))
                })
                .collect::<Result<Vec<_>>>()?;
            raw.push((id, items));
            continue;
        }
        let sheet = book.add_worksheet();
        sheet
            .set_name(title)?
            .set_column_width(1, 24)?
            .set_column_width(3, 26)?;
        for (c, name) in ["卡池Id", "抽卡时间", "道具Id", "道具名称"]
            .into_iter()
            .enumerate()
        {
            sheet.write_string(0, c as u16, name)?;
        }
        for (i, r) in rows.iter().enumerate() {
            let n = i as u32 + 1;
            let item = number(&r["item"])?;
            let t = Local
                .timestamp_opt(number(&r["time"])?, 0)
                .single()
                .ok_or("时间异常")?;
            let name = [
                "SSR_character",
                "SSR_weapon",
                "SR_character",
                "SR_weapon",
                "R_weapon",
            ]
            .iter()
            .find_map(|k| cat[*k][item.to_string()].as_str())
            .unwrap_or("");
            sheet
                .write_number(n, 0, number(&r["pool_id"])? as f64)?
                .write_string(n, 1, t.format(DATE).to_string())?
                .write_number(n, 2, item as f64)?
                .write_string(n, 3, name)?;
        }
    }
    if count == 0 {
        return Err("没有可导出的记录".into());
    }
    let bytes = if excel {
        book.save_to_buffer()?
    } else {
        let mut out = String::from("{\n");
        for (i, (id, rows)) in raw.iter().enumerate() {
            if i > 0 {
                out.push_str(",\n");
            }
            out.push_str(&format!("\t\"{id}\": [\n"));
            for (j, (pool_id, item, time)) in rows.iter().enumerate() {
                if j > 0 {
                    out.push_str(",\n");
                }
                out.push_str(&format!(
                    "\t\t{{\n\t\t\t\"pool_id\": {pool_id},\n\t\t\t\"item\": {item},\n\t\t\t\"time\": {time}\n\t\t}}"
                ));
            }
            out.push_str("\n\t]");
        }
        out.push_str("\n}");
        out.into_bytes()
    };
    Ok(Exported { bytes, count })
}
