#![windows_subsystem = "windows"]
#![allow(non_snake_case)]
mod capture;
mod cert;
mod community;
mod diagnostics;
mod exchange;
mod gacha;
mod http;
mod key_export;
mod merge;
mod proxy;
mod public;
mod records;
mod update_state;
mod sysproxy;
mod updater;
mod version;
#[cfg(target_env = "gnu")]
mod wv2_shim;
use std::{
    fs, os::windows::fs::MetadataExt, path::{Path, PathBuf}, sync::mpsc, sync::Arc, time::Duration,
};
use tao::platform::windows::IconExtWindows;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod record_tests;
use include_dir::{include_dir, Dir};
use serde_json::{json, Value};
use tao::{
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    window::WindowBuilder,
};
use wry::{http::Response, WebContext, WebViewBuilder, WebViewBuilderExtWindows};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
static UI: Dir = include_dir!("$CARGO_MANIFEST_DIR/../../.runtime/native-ui");

fn directory() -> Result<PathBuf> {
    if let Some(v) = std::env::var_os("GF2XKL_DATA_DIR") {
        if !v.is_empty() {
            let root = PathBuf::from(v);
            let target = root.join("records");
            for p in [&root, &target] {
                if !p.exists() {
                    fs::create_dir_all(p)?
                }
                if fs::symlink_metadata(p)?.file_attributes() & 0x400 != 0 {
                    return Err("记录目录不能为链接".into());
                }
            }
            return Ok(target);
        }
    }
    #[link(name = "shell32")]
    extern "system" {
        fn SHGetFolderPathW(w: isize, id: i32, t: isize, flags: u32, out: *mut u16) -> i32;
    }
    let mut path = [0u16; 260];
    if unsafe { SHGetFolderPathW(0, 5, 0, 0, path.as_mut_ptr()) } != 0 {
        return Err("无法定位文档目录".into());
    }
    let docs = PathBuf::from(String::from_utf16(
        &path[..path.iter().position(|c| *c == 0).unwrap_or(260)],
    )?);
    let expected =
        PathBuf::from(std::env::var_os("USERPROFILE").ok_or("用户目录不可用")?).join("Documents");
    if docs != expected || !docs.starts_with("C:\\") {
        return rfd::FileDialog::new()
            .set_title("文档目录已重定向，请选择本地记录目录")
            .pick_folder()
            .ok_or("已取消".into());
    }
    let target = docs.join("gf2gacha_XKL").join("records");
    for p in [&docs, target.parent().unwrap(), &target] {
        if !p.exists() {
            fs::create_dir(p)?
        }
        if fs::symlink_metadata(p)?.file_attributes() & 0x400 != 0 {
            return Err("记录目录不能为链接".into());
        }
    }
    Ok(target)
}

use catalog::catalog;
mod catalog;

fn pick_import_file(kind: &str) -> Option<PathBuf> {
    let label = exchange::label(kind)?;
    let ext = if kind.ends_with("_excel") { "xlsx" } else { "json" };
    rfd::FileDialog::new()
        .set_title(format!("选择 {label} 文件"))
        .add_filter(format!("{label} (*.{ext})"), &[ext])
        .add_filter("所有文件 (*.*)", &["*"])
        .pick_file()
}

fn no_supported_error(label: &str, pools: &std::collections::BTreeMap<String, Vec<Value>>) -> Value {
    let skipped = exchange::skipped_text(pools);
    let detail = if skipped.is_empty() {
        String::new()
    } else {
        format!("（只有 {skipped}）")
    };
    json!({"status":"error","message":format!("{label} 里没有可导入的记录{detail}")})
}

fn embedded_image(url: &str) -> Option<String> {
    let relative = url.strip_prefix("https://static.gf2gacha-xkl.uk/images/")?;
    let mut parts = relative.split('/');
    let kind = parts.next()?;
    let file = parts.next()?;
    if parts.next().is_some() || !matches!(kind, "character" | "weapon") {
        return None;
    }
    let stem = file.strip_suffix(".png")?;
    if stem.is_empty() || !stem.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let full = format!("images/{relative}");
    UI.get_file(&full)?;
    Some(format!("/{full}"))
}

fn cached_images(args: &Value) -> Value {
    let urls: Vec<&str> = args
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|u| u.starts_with("http"))
        .collect();
    let unique: std::collections::BTreeSet<&str> = urls.iter().copied().collect();
    let mut images = serde_json::Map::new();
    for url in urls {
        if images.contains_key(url) {
            continue;
        }
        if let Some(path) = embedded_image(url) {
            images.insert(url.to_owned(), json!(path));
        }
    }
    let count = images.len();
    json!({
        "status":"success",
        "images":Value::Object(images),
        "count":count,
        "missing":unique.len().saturating_sub(count),
    })
}

use records::delete_record;

fn export_record_file(
    dir: &std::path::Path,
    cat: &Value,
    id: &str,
    excel: bool,
) -> Result<Value> {
    let label = if excel { "MccExcel" } else { "RawJson" };
    if !records::valid(id) {
        return Ok(json!({"status":"error","message":"请先选择一条抽卡记录再导出"}));
    }
    if !dir.join(format!("{id}.json")).is_file() {
        return Ok(json!({"status":"error","message":"本地还没有这条记录，请先点「更新记录」"}));
    }
    let data = records::load(dir, id).map_err(|e| format!("读取本地记录失败：{e}"))?;
    let Some(folder) = rfd::FileDialog::new().set_title("选择导出目录").pick_folder() else {
        return Ok(json!({"status":"cancelled","message":"已取消导出"}));
    };
    let exported = exchange::export(&data, cat, excel)
        .map_err(|e| format!("{label} 导出失败：{e}"))?;
    let stamp = chrono::Local::now().format("%Y%m%d%H%M%S");
    let filename = if excel {
        format!("gf2gacha-excel-{id}_{stamp}.xlsx")
    } else {
        format!("gf2gacha-raw-{id}_{stamp}.json")
    };
    let target = folder.join(&filename);
    if target.parent().and_then(|p| p.canonicalize().ok()) == dir.canonicalize().ok() {
        return Err("请导出到记录目录以外的位置".into());
    }
    exchange::atomic(&target, &exported.bytes)?;
    Ok(json!({
        "status":"success",
        "message":format!("{label} 已导出 {} 条：{filename}", exported.count),
        "path":target.display().to_string(),
    }))
}

fn check_cert(dir: &std::path::Path) -> Value {
    if !dir.join("mitmproxy-ca-cert.cer").exists()
        && !dir.join("mitmproxy-ca-cert.pem").exists()
    {
        return json!({"status":"not_generated","msg":"证书尚未生成","installed":false});
    }
    match cert::certificate_info(dir) {
        Ok(info) => {
            let installed = cert::is_installed(&info.cn);
            json!({
                "status":"success",
                "msg":"证书状态查询成功",
                "installed":installed,
                "cert_name":info.cn,
                "valid_from":info.valid_from,
                "valid_to":info.valid_to,
            })
        }
        Err(_) => json!({"status":"error","msg":"无法读取证书信息","installed":false}),
    }
}

fn install_cert(
    dir: &std::path::Path,
    legacy: &[PathBuf],
    proxy: &Arc<proxy::ProxyHandle>,
) -> Value {
    let authority = match cert::ensure_certificate(dir, legacy) {
        Ok(a) => a,
        Err(e) => return json!({"status":"error","msg":format!("证书安装失败: {e}")}),
    };
    let cer = dir.join("mitmproxy-ca-cert.cer");
    if !cer.is_file() {
        if let Err(e) = exchange::atomic(&cer, &authority.cert_der) {
            return json!({"status":"error","msg":format!("证书安装失败: {e}")});
        }
    }
    let cn = authority.cn;
    if cert::is_installed(&cn) {
        let _ = proxy::try_enable_system_proxy(proxy);
        return json!({
            "status":"success",
            "msg":"证书已安装，正在启用仅针对游戏抽卡域名的定向代理",
            "cert_name":cn,
        });
    }
    if cert::install_certificate(&cer) {
        let _ = proxy::try_enable_system_proxy(proxy);
        return json!({
            "status":"success",
            "msg":"证书安装成功！正在启用仅针对游戏抽卡域名的定向代理",
            "cert_name":cn,
        });
    }
    json!({"status":"error","msg":"证书自动安装失败，请手动安装"})
}

fn uninstall_cert(dir: &std::path::Path, proxy: &Arc<proxy::ProxyHandle>) -> Value {
    if !dir.join("mitmproxy-ca-cert.cer").exists() {
        return json!({"status":"error","msg":"证书文件不存在"});
    }
    let info = match cert::certificate_info(dir) {
        Ok(info) => info,
        Err(_) => return json!({"status":"error","msg":"无法读取证书信息"}),
    };
    let cn = info.cn;
    if !cert::is_installed(&cn) {
        return json!({"status":"success","msg":"证书未安装，无需卸载"});
    }
    let was_active = proxy
        .status
        .lock()
        .map(|s| s.system_proxy)
        .unwrap_or(false);
    if was_active {
        proxy::disable_system_proxy(proxy);
    }
    if cert::uninstall_certificate(&cn) {
        json!({"status":"success","msg":"证书卸载成功！"})
    } else {
        if was_active {
            let _ = proxy::try_enable_system_proxy(proxy);
        }
        json!({"status":"error","msg":"证书卸载失败"})
    }
}

fn open_log_file(path: &std::path::Path) -> Result<Value> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    if !path.exists() {
        fs::OpenOptions::new().create(true).append(true).open(path)?;
    }
    std::process::Command::new("explorer.exe").arg(path).spawn()?;
    Ok(json!({
        "status":"success",
        "msg":"已打开日志文件",
        "path":path.display().to_string(),
    }))
}

struct State {
    root: PathBuf,
    local_root: PathBuf,
    install_root: PathBuf,
    exit_requested: bool,
    dir: PathBuf,
    cache: PathBuf,
    cert_dir: PathBuf,
    legacy_certs: Vec<PathBuf>,
    proxy: Arc<proxy::ProxyHandle>,
    log_path: PathBuf,
    updater_log: PathBuf,
    cat: Value,
    preview: Option<exchange::Preview>,
    serial: u64,
}
impl State {
    fn call(&mut self, method: &str, args: &Value) -> Result<Value> {
        let arg = args[0].as_str().unwrap_or("");
        let ok = json!({"status":"success"});
        let seen = self.cache.join("seen.txt");
        Ok(match method {
            "export_record" => records::save(&self.dir, arg.trim(), &args[1])?,
            "get_startup_ssr_data" | "get_ssr_data" | "load_ssr_data" => {
                json!({"status":"success","data":self.cat,"source":"local-proto"})
            }
            "exchange_preview" => self.exchange_preview(args)?,
            "exchange_import" => self.exchange_import(args)?,
            "import_raw_json" | "import_mcc_excel" | "import_ere_json" | "import_ere_excel" => {
                let kind = match method {
                    "import_raw_json" => "raw_json",
                    "import_mcc_excel" => "mcc_excel",
                    "import_ere_json" => "ere_json",
                    _ => "ere_excel",
                };
                let reverse = method == "import_raw_json"
                    && args.get(1).and_then(Value::as_bool).unwrap_or(false);
                self.import_legacy(kind, arg.trim(), reverse)?
            }
            "export_raw_json" | "export_mcc_excel" => {
                export_record_file(&self.dir, &self.cat, arg.trim(), method == "export_mcc_excel")?
            }
            "delete_record" => delete_record(&self.dir, arg.trim())?,
            "get_announcement" => {
                public::announcement(&fs::read_to_string(seen).unwrap_or_default())?
            }
            "mark_announcement_seen" => {
                exchange::atomic(&seen, arg.as_bytes())?;
                ok
            }
            "get_version_info" => updater::version_info(&self.updater_log, &self.install_root),
            "get_capture_status" => {
                let proxy_status = proxy::status_json(&self.proxy);
                let info = capture::describe(&self.cache);
                json!({
                    "status":"success",
                    "proxy":proxy_status,
                    "proxy_running":proxy_status["ready"],
                    "capture":info,
                    "last_seen":proxy::last_seen(&self.proxy),
                    "hint":capture::HINT_OPEN_GACHA_PAGE,
                    "log_path":self.log_path.display().to_string(),
                })
            }
            "get_gacha" => {
                let _ = proxy::try_enable_system_proxy(&self.proxy);
                let proxy_status = proxy::status_json(&self.proxy);
                gacha::get_gacha(&self.cache, proxy_status)
            }
            "check_cert_status" => check_cert(&self.cert_dir),
            "install_cert" => install_cert(&self.cert_dir, &self.legacy_certs, &self.proxy),
            "uninstall_cert" => uninstall_cert(&self.cert_dir, &self.proxy),
            "get_community_status" => community::status_api(&self.root, &self.cache),
            "bind_community" => community::bind_api(&self.root, &self.cache),
            "set_community_auto" => {
                json!(community::set_auto(&self.root, args[0].as_bool().unwrap_or(false)))
            }
            "community_progress" => community::current_progress(),
            "community_one_click" => {
                let manual = if args[0].is_object() { Some(&args[0]) } else { None };
                let cost = args.get(1).and_then(Value::as_i64).unwrap_or(0);
                let auto = args.get(2).and_then(Value::as_bool).unwrap_or(true);
                community::one_click_api(&self.root, &self.cache, manual, cost, auto)
            }
            "get_key_export_status" => key_export::status(&self.cache),
            "start_key_export" => key_export::start(
                &self.cache,
                args[0].as_str().filter(|s| !s.trim().is_empty()),
            ),
            "copy_key_to_clipboard" => key_export::copy(&self.cache),
            "open_log_file" => {
                let path = if arg == "updater" {
                    &self.updater_log
                } else {
                    &self.log_path
                };
                open_log_file(path)?
            }
            "get_cached_images" => cached_images(&args[0]),
            "prefetch_share_images" => {
                let urls: Vec<&str> = args[0]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .filter(|u| u.starts_with("http"))
                    .collect();
                let unique: std::collections::BTreeSet<&str> = urls.into_iter().collect();
                let available = unique
                    .iter()
                    .filter(|u| embedded_image(u).is_some())
                    .count();
                json!({
                    "status":"success",
                    "msg":format!("图标已随程序内置：{available}/{} 个可用", unique.len()),
                    "count":unique.len(),
                })
            }
            "get_update_status" | "mark_update_ok" | "dismiss_update_status" =>
                update_state::handle(&self.updater_log, method, version::VERSION, version::build())?,
            "start_update" => {
                let result = updater::start_update(
                    &self.install_root,
                    &self.local_root,
                    &self.updater_log,
                )?;
                if result["status"] == "success" {
                    self.exit_requested = true;
                }
                result
            }
            "open_github" => {
                std::process::Command::new("explorer.exe")
                    .arg("https://github.com/HeiK-Nymph/gf2gacha_XKL")
                    .spawn()?;
                ok
            }
            _ => return Err("此功能在 Rust 测试版中尚不可用".into()),
        })
    }

    fn exchange_preview(&mut self, args: &Value) -> Result<Value> {
        let kind = args[0].as_str().unwrap_or("").trim();
        let reverse = args.get(1).and_then(Value::as_bool).unwrap_or(false);
        let Some(label) = exchange::label(kind) else {
            return Ok(json!({"status":"error","message":format!("未知的导入类型：{kind}")}));
        };
        self.preview = None;
        let Some(path) = pick_import_file(kind) else {
            return Ok(json!({"status":"cancelled","message":"已取消导入"}));
        };
        let preview = match exchange::preview(&path, kind, reverse, &self.cat) {
            Ok(p) => p,
            Err(e) => {
                return Ok(
                    json!({"status":"error","message":format!("{label} 读取失败：{e}")}),
                )
            }
        };
        let counts = exchange::supported_counts(&preview.pools);
        let total: usize = counts.iter().map(|c| c.2).sum();
        if total == 0 {
            return Ok(no_supported_error(label, &preview.pools));
        }
        let mut count_map = serde_json::Map::new();
        for (_, name, count) in &counts {
            if *count > 0 {
                count_map.insert((*name).to_owned(), json!(count));
            }
        }
        let hint = if kind == "raw_json" && reverse {
            String::new()
        } else {
            exchange::order_hint(&preview.order_bad)
        };
        let skipped = exchange::skipped_text(&preview.pools);
        let uid = if preview.uid.is_empty() {
            Value::Null
        } else {
            json!(preview.uid)
        };
        self.serial += 1;
        let file = self.serial.to_string();
        self.preview = Some(preview);
        Ok(json!({
            "status":"success",
            "message":format!("{label} 读取成功，共 {total} 条"),
            "file":file,
            "kind":kind,
            "uid":uid,
            "total":total,
            "counts":Value::Object(count_map),
            "skipped":skipped,
            "hint":hint,
            "label":label,
        }))
    }

    fn exchange_import(&mut self, args: &Value) -> Result<Value> {
        let kind = args[0].as_str().unwrap_or("").trim();
        let file = args[1].as_str().unwrap_or("");
        let target = args[2].as_str().unwrap_or("").trim();
        if exchange::label(kind).is_none() {
            return Ok(json!({"status":"error","message":format!("未知的导入类型：{kind}")}));
        }
        if !records::valid(target) {
            return Ok(json!({"status":"error","message":"目标 UID 不合法（只允许数字/字母/下划线/冒号/中划线）"}));
        }
        let Some(preview) = self.preview.take() else {
            return Ok(json!({"status":"error","message":"导入文件不存在了，请重新选择"}));
        };
        if preview.kind != kind || file != self.serial.to_string() {
            return Ok(json!({"status":"error","message":"导入文件不存在了，请重新选择"}));
        }
        Ok(exchange::commit(&self.dir, target, preview)?)
    }

    fn import_legacy(&mut self, kind: &str, uid: &str, reverse: bool) -> Result<Value> {
        let Some(label) = exchange::label(kind) else {
            return Ok(json!({"status":"error","message":format!("未知的导入类型：{kind}")}));
        };
        let Some(path) = pick_import_file(kind) else {
            return Ok(json!({"status":"cancelled","message":"已取消导入"}));
        };
        let preview = match exchange::preview(&path, kind, reverse, &self.cat) {
            Ok(p) => p,
            Err(e) => {
                return Ok(json!({"status":"error","message":format!("{label} 读取失败：{e}")}))
            }
        };
        if !records::valid(uid) {
            return Ok(json!({"status":"error","message":"请先选择一条抽卡记录再导入"}));
        }
        let total: usize = exchange::supported_counts(&preview.pools)
            .iter()
            .map(|c| c.2)
            .sum();
        if total == 0 {
            return Ok(no_supported_error(label, &preview.pools));
        }
        let hint = if kind == "raw_json" && reverse {
            String::new()
        } else {
            exchange::order_hint(&preview.order_bad)
        };
        let mut result = exchange::commit(&self.dir, uid, preview)?;
        if result["status"] == "success" && !hint.is_empty() {
            let message = format!("{}{}", result["message"].as_str().unwrap_or(""), hint);
            result["message"] = json!(message);
        }
        Ok(result)
    }
}
enum Message {
    Request(Value),
    Reply(u64, Value),
    Timeout,
    ExitForUpdate,
}
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--native-update-worker") {
        let ok = updater::run_worker(&args);
        std::process::exit(if ok { 0 } else { 1 });
    }
    if args.get(1).map(String::as_str) == Some("--native-recover") {
        let ok = updater::run_recover(&args);
        std::process::exit(if ok { 0 } else { 1 });
    }
    if args.get(1).map(String::as_str) == Some("--proxy-watchdog") {
        sysproxy::run_watchdog(&args);
        return;
    }
    if let Err(e) = run() {
        diagnostics::event("application startup failed");
        if std::env::args().any(|s| s == "--smoke") {
            std::process::exit(3)
        }
        rfd::MessageDialog::new()
            .set_title("夏克里助手")
            .set_description(e.to_string())
            .show();
    }
}
fn run() -> Result<()> {
    let smoke = std::env::args().nth(1).as_deref() == Some("--smoke");
    let local_root = if smoke {
        PathBuf::from(std::env::args().nth(2).ok_or("missing test directory")?).join("test-profile")
    } else {
        PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("缺少应用目录")?)
            .join("gf2gacha_XKL")
    };
    let cache = if smoke {
        local_root.clone()
    } else {
        local_root.join("cache")
    };
    let logs_dir = local_root.join("logs");
    fs::create_dir_all(&logs_dir)?;
    let log_path = logs_dir.join("app.log");
    let updater_log = logs_dir.join("updater.log");
    diagnostics::init(&log_path)?;
    fs::create_dir_all(&cache)?;
    let dir = if smoke {
        local_root.parent().ok_or("missing test directory")?.to_owned()
    } else {
        let records_dir = directory()?;
        if let Ok(exe) = std::env::current_exe() {
            if let Some(root) = exe.parent() {
                match records::migrate_legacy(root, &records_dir) {
                    Ok(count) => diagnostics::event(&format!("records migrated={count}")),
                    Err(e) => diagnostics::event(&format!("record migration failed: {:?}", e.kind())),
                }
            }
        }
        records_dir
    };
    let root = if smoke {
        dir.clone()
    } else {
        dir.parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| dir.clone())
    };
    let cert_dir = root.join("certs");
    let mut legacy_certs = Vec::new();
    if !smoke {
        let mut legacy_localdata: Vec<PathBuf> = Vec::new();
        if let Ok(exe) = std::env::current_exe() {
            if let Some(parent) = exe.parent() {
                legacy_certs.push(parent.join("_internal").join("certs"));
                legacy_certs.push(parent.join("certs"));
                legacy_localdata.push(parent.to_path_buf());
                legacy_localdata.push(parent.join("_internal"));
            }
        }
        community::migrate_legacy(&root, &legacy_localdata);
        let _ = sysproxy::repair_stale_local_proxy();
    }
    let proxy_handle = if smoke {
        proxy::disabled(cert_dir.clone(), cache.clone(), local_root.clone())
    } else {
        let _ = cert::ensure_certificate(&cert_dir, &legacy_certs);
        proxy::start(cert_dir.clone(), cache.clone(), local_root.clone())
    };
    let shutdown_proxy = proxy_handle.clone();
    let shutdown_cache = cache.clone();
    let mut context = WebContext::new(Some(cache.join("webview")));
    let events = EventLoopBuilder::<Message>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_window_icon(tao::window::Icon::from_resource(1, None).ok())
        .with_title("夏克里助手")
        .with_inner_size(tao::dpi::LogicalSize::new(1200, 800))
        .with_decorations(false)
        .with_visible(!(smoke
            || std::env::var("GF2XKL_TEST_HIDE_WINDOW").ok().as_deref() == Some("1")))
        .build(&events)?;
    let incoming = events.create_proxy();
    let mut script = String::new();
    if smoke {
        let count = std::env::args()
            .nth(3)
            .unwrap_or_default()
            .parse::<usize>()?;
        script = format!("window.nativeSmoke={count};window.nativeVersion={};",json!(version::VERSION));
        let timeout = events.create_proxy();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(25));
            let _ = timeout.send_event(Message::Timeout);
        });
    }
    script.push_str(include_str!("bridge.js"));
    let web=WebViewBuilder::new_with_web_context(&mut context)
    .with_https_scheme(true)
    .with_custom_protocol("xkl".into(),|_,req|{
        let path=req.uri().path().trim_start_matches('/');
        let path=if path.is_empty(){"index.html"}else{path};
        let mime=match path.rsplit('.').next(){Some("html")=>"text/html; charset=utf-8",Some("js")=>"text/javascript",Some("css")=>"text/css",Some("ico")=>"image/x-icon",Some("png")=>"image/png",_=>"application/octet-stream"};
        let file=UI.get_file(path);
        Response::builder().status(if file.is_some(){200}else{404}).header("Content-Type",mime)
            .header("Content-Security-Policy","default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https://static.gf2gacha-xkl.uk https://r2.gf2gacha-xkl.uk; font-src 'self' data:; object-src 'none'")
            .body(file.map(|f|f.contents()).unwrap_or_default().into()).unwrap()
    })
    .with_navigation_handler(|s|matches!(s.as_str(),"https://xkl.localhost/"|"xkl://localhost/"|"xkl://localhost"))
    .with_new_window_req_handler(|_,_|wry::NewWindowResponse::Deny)
    .with_initialization_script(script)
    .with_ipc_handler(move|req|{
        if let Ok(v)=serde_json::from_str(req.body()){let _=incoming.send_event(Message::Request(v));}
    }).with_url("xkl://localhost/").build(&window)?;
    diagnostics::event("WebView ready");
    let proxy = events.create_proxy();
    let public_proxy = events.create_proxy();
    let public_cache = cache.clone();
    let (tx, rx) = mpsc::channel::<(u64, String, Value)>();
    // Keep account browsing responsive while the other worker owns a file dialog.
    let (read_tx, read_rx) = mpsc::sync_channel::<(u64, Option<String>)>(8);
    let read_dir = dir.clone();
    let read_proxy = events.create_proxy();
    std::thread::spawn(move || {
        while let Ok((id, uid)) = read_rx.recv() {
            let started = std::time::Instant::now();
            let result = records::read(&read_dir, uid.as_deref());
            let method = if uid.is_some() { "import_record" } else { "get_record_list" };
            diagnostics::result(method, result["status"] == "error", started.elapsed().as_millis());
            if read_proxy.send_event(Message::Reply(id, result)).is_err() { break; }
        }
    });
    let install_root = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let updater_log_public = updater_log.clone();
    let install_root_public = install_root.clone();
    let mut state = State {
        root: root.clone(),
        local_root: local_root.clone(),
        install_root: install_root.clone(),
        exit_requested: false,
        dir: dir.clone(),
        cache: cache.clone(),
        cert_dir,
        legacy_certs,
        proxy: proxy_handle,
        log_path,
        updater_log,
        cat: catalog(),
        preview: None,
        serial: 0,
    };
    let exit_proxy = events.create_proxy();
    std::thread::spawn(move || {
        while let Ok((id, method, args)) = rx.recv() {
            let started = std::time::Instant::now();
            let result=state.call(&method,&args).unwrap_or_else(|e|json!({"status":"error","ok":false,"msg":e.to_string(),"message":e.to_string()}));
            let failed = result["status"] == "error" || result["ok"] == false;
            diagnostics::result(&method, failed, started.elapsed().as_millis());
            if proxy.send_event(Message::Reply(id, result)).is_err() {
                break;
            }
            if state.exit_requested {
                let _ = exit_proxy.send_event(Message::ExitForUpdate);
            }
        }
    });
    events.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        let reply = |id: u64, v: Value| {
            if web.evaluate_script(&format!("window.nativeReply({id},{v})")).is_err() {
                diagnostics::event("IPC delivery failed");
            }
        };
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                diagnostics::event("window closing");
                proxy::stop(&shutdown_proxy);
                capture::clear(&shutdown_cache);
                *flow = ControlFlow::Exit
            }
            Event::UserEvent(Message::Timeout) => {
                let _ = fs::write(dir.join("result.txt"), "timeout");
                diagnostics::event("window closing");
                proxy::stop(&shutdown_proxy);
                capture::clear(&shutdown_cache);
                *flow = ControlFlow::ExitWithCode(2)
            }
            Event::UserEvent(Message::ExitForUpdate) => {
                diagnostics::event("update starting, closing window");
                proxy::stop(&shutdown_proxy);
                capture::clear(&shutdown_cache);
                *flow = ControlFlow::Exit
            }
            Event::UserEvent(Message::Reply(id, v)) => reply(id, v),
            Event::UserEvent(Message::Request(mut v)) => {
                let id = v["id"].as_u64().unwrap_or_default();
                let args = v["args"].take();
                let method = v["method"].as_str().unwrap_or("");
                match method {
                    "smoke_pass" | "smoke_fail" if smoke => {
                        let _ = fs::write(dir.join("result.txt"), format!("{method} {args}"));
                        proxy::stop(&shutdown_proxy);
                        capture::clear(&shutdown_cache);
                        *flow =
                            ControlFlow::ExitWithCode(if method == "smoke_pass" { 0 } else { 1 });
                    }
                    "share_result" => {
                        diagnostics::event(match args[0].as_str() {
                            Some("success") => "share copied",
                            Some("layout") => "share layout failed",
                            Some("render") => "share rendering failed",
                            Some("encode") => "share PNG encoding failed",
                            _ => "share clipboard failed",
                        });
                    }
                    "frontend_error" => diagnostics::event("frontend runtime error"),
                    "window_close" => {
                        diagnostics::event("window closing");
                        proxy::stop(&shutdown_proxy);
                        capture::clear(&shutdown_cache);
                        *flow = ControlFlow::Exit
                    }
                    "window_minimize" => window.set_minimized(true),
                    "window_toggle_maximize" => window.set_maximized(!window.is_maximized()),
                    "window_drag" => {
                        let _ = window.drag_window();
                    }
                    "import_record" | "get_record_list" => {
                        let uid = (method == "import_record").then(|| args[0].as_str().unwrap_or("").to_owned());
                        if read_tx.try_send((id,uid)).is_err() {
                            diagnostics::event("record reader busy or unavailable");
                            reply(id,json!({"status":"error","msg":"记录读取繁忙，请稍后重试"}));
                        }
                        return;
                    }
                    "get_announcement" if smoke => {
                        reply(id, json!({"status":"success"}));
                        return;
                    }
                    "get_announcement" | "get_version_info" => {
                        let send = public_proxy.clone();
                        let seen = public_cache.join("seen.txt");
                        let version = method == "get_version_info";
                        let updater_log_thread = updater_log_public.clone();
                        let install_root_thread = install_root_public.clone();
                        std::thread::spawn(move || {
                            let started = std::time::Instant::now();
                            let res = if version {
                                updater::version_info(&updater_log_thread, &install_root_thread)
                            } else {
                                public::announcement(&fs::read_to_string(seen).unwrap_or_default())
                                    .unwrap_or_else(|e| json!({"status":"error","message":e.to_string()}))
                            };
                            let failed = res["status"] == "error";
                            diagnostics::result(if version { "get_version_info" } else { "get_announcement" },
                                failed, started.elapsed().as_millis());
                            let _ = send.send_event(Message::Reply(id, res));
                        });
                        return;
                    }
                    _ => {
                        if tx.send((id, method.into(), args)).is_err() {
                            diagnostics::event("IPC worker unavailable");
                            reply(id,json!({"status":"error","message":"后台服务已退出，请重新启动应用","msg":"后台服务已退出，请重新启动应用"}));
                        }
                        return;
                    }
                }
                reply(
                    id,
                    json!({"status":"success","maximized":window.is_maximized()}),
                );
            }
            _ => {}
        }
    });
}
