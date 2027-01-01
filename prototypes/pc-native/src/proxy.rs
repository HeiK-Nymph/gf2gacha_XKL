use crate::{capture, cert, http, sysproxy};
use rustls::server::{ServerConfig, ServerConnection};
use rustls::StreamOwned;
use serde_json::{json, Map, Value};
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

pub struct ProxyStatus {
    pub port: Option<u16>,
    pub ready: bool,
    pub system_proxy: bool,
    pub error: Option<String>,
    pub last_seen: Value,
}

pub struct ProxyHandle {
    pub status: Mutex<ProxyStatus>,
    pub stop: AtomicBool,
    pub lease: Mutex<Option<sysproxy::Lease>>,
    pub port: AtomicU16,
    pub cert_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub runtime_dir: PathBuf,
    pub thread: Mutex<Option<thread::JoinHandle<()>>>,
}

fn update_status(handle: &ProxyHandle, f: impl FnOnce(&mut ProxyStatus)) {
    if let Ok(mut st) = handle.status.lock() {
        f(&mut st);
    }
}

pub fn status_json(handle: &ProxyHandle) -> Value {
    let st = handle.status.lock().unwrap();
    json!({
        "port": st.port,
        "ready": st.ready,
        "system_proxy": st.system_proxy,
        "mode": if st.ready { "targeted_tunnel" } else { "none" },
        "targets": [capture::TARGET_DOMAIN],
        "error": st.error,
    })
}

pub fn last_seen(handle: &ProxyHandle) -> Value {
    handle
        .status
        .lock()
        .map(|s| s.last_seen.clone())
        .unwrap_or(Value::Null)
}

pub fn start(cert_dir: PathBuf, cache_dir: PathBuf, runtime_dir: PathBuf) -> Arc<ProxyHandle> {
    let handle = Arc::new(ProxyHandle {
        status: Mutex::new(ProxyStatus {
            port: None,
            ready: false,
            system_proxy: false,
            error: None,
            last_seen: Value::Null,
        }),
        stop: AtomicBool::new(false),
        lease: Mutex::new(None),
        port: AtomicU16::new(0),
        cert_dir,
        cache_dir,
        runtime_dir,
        thread: Mutex::new(None),
    });
    let worker = handle.clone();
    let join = thread::spawn(move || run_proxy(worker));
    *handle.thread.lock().unwrap() = Some(join);
    handle
}

pub fn disabled(cert_dir: PathBuf, cache_dir: PathBuf, runtime_dir: PathBuf) -> Arc<ProxyHandle> {
    Arc::new(ProxyHandle {
        status: Mutex::new(ProxyStatus {
            port: None,
            ready: false,
            system_proxy: false,
            error: None,
            last_seen: Value::Null,
        }),
        stop: AtomicBool::new(true),
        lease: Mutex::new(None),
        port: AtomicU16::new(0),
        cert_dir,
        cache_dir,
        runtime_dir,
        thread: Mutex::new(None),
    })
}

pub fn disable_system_proxy(handle: &Arc<ProxyHandle>) {
    if let Some(mut lease) = handle.lease.lock().ok().and_then(|mut l| l.take()) {
        lease.close();
    }
    update_status(handle, |st| {
        st.system_proxy = false;
    });
}

pub fn stop(handle: &Arc<ProxyHandle>) {
    handle.stop.store(true, Ordering::SeqCst);
    if let Some(join) = handle.thread.lock().ok().and_then(|mut t| t.take()) {
        let _ = join.join();
    }
    if let Some(mut lease) = handle.lease.lock().ok().and_then(|mut l| l.take()) {
        lease.close();
    }
    update_status(handle, |st| {
        st.ready = false;
        st.system_proxy = false;
    });
}

pub fn try_enable_system_proxy(handle: &Arc<ProxyHandle>) -> bool {
    let (ready, port) = match handle.status.lock() {
        Ok(st) => (st.ready, st.port),
        Err(_) => return false,
    };
    if !ready {
        return false;
    }
    let Some(port) = port else {
        return false;
    };
    let server = format!("127.0.0.1:{port}");
    {
        let mut guard = handle.lease.lock().unwrap();
        if let Some(existing) = guard.as_ref() {
            if existing.server == server {
                drop(guard);
                update_status(handle, |st| {
                    st.system_proxy = true;
                    st.error = None;
                });
                return true;
            }
            if let Some(mut old) = guard.take() {
                old.close();
            }
        }
    }
    let cn = match cert::certificate_info(&handle.cert_dir) {
        Ok(info) => info.cn,
        Err(e) => {
            update_status(handle, |st| {
                st.system_proxy = false;
                st.error = Some(e);
            });
            return false;
        }
    };
    if !cert::is_installed(&cn) {
        update_status(handle, |st| {
            st.system_proxy = false;
            st.error = Some("mitmproxy 证书未安装或不可信".into());
        });
        return false;
    }
    match sysproxy::start_lease(&server, &handle.runtime_dir) {
        Ok(lease) => {
            *handle.lease.lock().unwrap() = Some(lease);
            update_status(handle, |st| {
                st.system_proxy = true;
                st.error = None;
            });
            true
        }
        Err(e) => {
            update_status(handle, |st| {
                st.system_proxy = false;
                st.error = Some(e);
            });
            false
        }
    }
}

fn bind_listener() -> Result<(TcpListener, u16), String> {
    let mut last = String::new();
    for port in 8080..8180u16 {
        match TcpListener::bind(("127.0.0.1", port)) {
            Ok(listener) => return Ok((listener, port)),
            Err(e) => last = e.to_string(),
        }
    }
    Err(format!("无法在 8080-8179 范围内找到可用端口: {last}"))
}

fn run_proxy(handle: Arc<ProxyHandle>) {
    let authority = match cert::ensure_certificate(&handle.cert_dir, &[]) {
        Ok(a) => a,
        Err(e) => {
            update_status(&handle, |st| {
                st.ready = false;
                st.error = Some(e);
            });
            return;
        }
    };
    let (chain, key) = match authority.leaf(capture::TARGET_DOMAIN) {
        Ok(v) => v,
        Err(e) => {
            update_status(&handle, |st| {
                st.ready = false;
                st.error = Some(e);
            });
            return;
        }
    };
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .and_then(|b| b.with_no_client_auth().with_single_cert(chain, key))
        .map(|mut cfg| {
            cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
            Arc::new(cfg)
        });
    let config = match config {
        Ok(cfg) => cfg,
        Err(e) => {
            update_status(&handle, |st| {
                st.ready = false;
                st.error = Some(format!("TLS 初始化失败: {e}"));
            });
            return;
        }
    };
    let (listener, port) = match bind_listener() {
        Ok(v) => v,
        Err(e) => {
            update_status(&handle, |st| {
                st.ready = false;
                st.error = Some(e);
            });
            return;
        }
    };
    if listener.set_nonblocking(true).is_err() {
        update_status(&handle, |st| {
            st.ready = false;
            st.error = Some("代理监听初始化失败".into());
        });
        return;
    }
    handle.port.store(port, Ordering::SeqCst);
    update_status(&handle, |st| {
        st.port = Some(port);
        st.ready = true;
        st.error = None;
    });
    let _ = try_enable_system_proxy(&handle);
    while !handle.stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                let config = config.clone();
                let handle = handle.clone();
                thread::spawn(move || {
                    let _ = handle_client(stream, config, &handle);
                });
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(25));
            }
            Err(_) => thread::sleep(Duration::from_millis(25)),
        }
    }
    if let Some(mut lease) = handle.lease.lock().ok().and_then(|mut l| l.take()) {
        lease.close();
    }
    update_status(&handle, |st| {
        st.ready = false;
        st.system_proxy = false;
    });
}

fn read_head(stream: &mut impl Read, limit: usize) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        let n = stream.read(&mut byte)?;
        if n == 0 {
            break;
        }
        out.push(byte[0]);
        if out.ends_with(b"\r\n\r\n") {
            break;
        }
        if out.len() > limit {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "header too large"));
        }
    }
    Ok(out)
}

fn read_crlf_line(stream: &mut impl Read) -> io::Result<String> {
    let mut out = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        let n = stream.read(&mut byte)?;
        if n == 0 {
            break;
        }
        out.push(byte[0]);
        if out.ends_with(b"\r\n") {
            break;
        }
        if out.len() > 16384 {
            break;
        }
    }
    Ok(String::from_utf8_lossy(&out).to_string())
}

fn header_value(headers: &[(String, String)], name: &str) -> String {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.clone())
        .unwrap_or_default()
}

fn read_request_body(
    stream: &mut impl Read,
    headers: &[(String, String)],
) -> io::Result<Vec<u8>> {
    if header_value(headers, "Transfer-Encoding")
        .to_ascii_lowercase()
        .contains("chunked")
    {
        let mut body = Vec::new();
        loop {
            let line = read_crlf_line(stream)?;
            let size_text = line.trim().split(';').next().unwrap_or("").trim();
            let size = usize::from_str_radix(size_text, 16).unwrap_or(0);
            if size == 0 {
                let _ = read_crlf_line(stream)?;
                break;
            }
            let mut chunk = vec![0u8; size];
            stream.read_exact(&mut chunk)?;
            body.extend_from_slice(&chunk);
            let _ = read_crlf_line(stream)?;
            if body.len() > 16 * 1024 * 1024 {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "body too large"));
            }
        }
        return Ok(body);
    }
    let len: usize = header_value(headers, "Content-Length")
        .trim()
        .parse()
        .unwrap_or(0);
    if len > 16 * 1024 * 1024 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "body too large"));
    }
    let mut body = vec![0u8; len];
    if len > 0 {
        stream.read_exact(&mut body)?;
    }
    Ok(body)
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(a), Some(b)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((a << 4) | b);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char)
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn parse_pairs(text: &str) -> Map<String, Value> {
    let mut map = Map::new();
    for part in text.split('&') {
        if part.is_empty() {
            continue;
        }
        let (k, v) = part.split_once('=').unwrap_or((part, ""));
        map.insert(
            percent_decode(k),
            Value::String(percent_decode(v)),
        );
    }
    map
}

fn parse_multipart(body: &[u8], boundary: &str) -> Map<String, Value> {
    let mut map = Map::new();
    let text = String::from_utf8_lossy(body);
    for part in text.split(&format!("--{boundary}")) {
        let part = part.trim_start_matches("\r\n");
        let Some((head, value)) = part.split_once("\r\n\r\n") else {
            continue;
        };
        let Some(name_line) = head
            .lines()
            .find(|l| l.to_ascii_lowercase().starts_with("content-disposition:"))
        else {
            continue;
        };
        let Some(pos) = name_line.find("name=\"") else {
            continue;
        };
        let rest = &name_line[pos + 6..];
        let Some(end) = rest.find('"') else {
            continue;
        };
        let name = rest[..end].to_string();
        let value = value.trim_end_matches("\r\n").trim_end_matches("--");
        map.insert(name, Value::String(value.to_string()));
    }
    map
}

fn parse_headers(head: &[u8]) -> Vec<(String, String)> {
    let text = String::from_utf8_lossy(head);
    let mut out = Vec::new();
    for line in text.split("\r\n").skip(1) {
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            out.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    out
}

fn parse_request(head: &[u8]) -> Option<(String, String, Vec<(String, String)>)> {
    let text = String::from_utf8_lossy(head);
    let mut lines = text.split("\r\n");
    let first = lines.next()?;
    let mut parts = first.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    if parts.next().is_none() {
        return None;
    }
    Some((method, target, parse_headers(head)))
}

fn split_host_port(target: &str, default_port: u16) -> (String, u16) {
    if target.starts_with('[') {
        if let Some(end) = target.find(']') {
            let host = target[1..end].to_string();
            let port = target[end + 1..]
                .strip_prefix(':')
                .and_then(|p| p.parse::<u16>().ok())
                .unwrap_or(default_port);
            return (host, port);
        }
    }
    match target.rsplit_once(':') {
        Some((h, p)) if p.parse::<u16>().is_ok() => (h.to_string(), p.parse().unwrap()),
        _ => (target.to_string(), default_port),
    }
}

fn status_reason(status: u32) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        301 => "Moved Permanently",
        302 => "Found",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        _ => "OK",
    }
}

fn handle_client(
    mut stream: TcpStream,
    config: Arc<ServerConfig>,
    handle: &Arc<ProxyHandle>,
) -> io::Result<()> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(20)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(20)));
    let head = read_head(&mut stream, 64 * 1024)?;
    if head.is_empty() {
        return Ok(());
    }
    let Some((method, target, headers)) = parse_request(&head) else {
        let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
        return Ok(());
    };
    if method.eq_ignore_ascii_case("CONNECT") {
        let (host, port) = split_host_port(&target, 443);
        if host.eq_ignore_ascii_case(capture::TARGET_DOMAIN) {
            stream.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")?;
            stream.flush()?;
            let conn = ServerConnection::new(config)
                .map_err(|e| io::Error::other(e.to_string()))?;
            let mut tls = StreamOwned::new(conn, stream);
            handle_target(&mut tls, &host, handle);
            return Ok(());
        }
        let _ = stream.set_read_timeout(None);
        tunnel(stream, &host, port)?;
        return Ok(());
    }
    if let Some(rest) = target.strip_prefix("http://") {
        let (host, port, path) = match rest.split_once('/') {
            Some((hostport, path)) => {
                let (host, port) = split_host_port(hostport, 80);
                (host, port, format!("/{path}"))
            }
            None => {
                let (host, port) = split_host_port(rest, 80);
                (host, port, "/".to_string())
            }
        };
        let body = read_request_body(&mut stream, &headers)?;
        let mut request = format!("{method} {path} HTTP/1.1\r\n");
        for (k, v) in &headers {
            if k.eq_ignore_ascii_case("proxy-connection") || k.eq_ignore_ascii_case("connection") {
                continue;
            }
            request.push_str(&format!("{k}: {v}\r\n"));
        }
        request.push_str("Connection: close\r\n\r\n");
        let mut upstream = match TcpStream::connect((host.as_str(), port)) {
            Ok(s) => s,
            Err(_) => {
                let _ = stream.write_all(
                    b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n",
                );
                return Ok(());
            }
        };
        upstream.write_all(request.as_bytes())?;
        upstream.write_all(&body)?;
        let _ = io::copy(&mut upstream, &mut stream);
        return Ok(());
    }
    let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
    Ok(())
}

fn tunnel(mut client: TcpStream, host: &str, port: u16) -> io::Result<()> {
    let mut upstream = match TcpStream::connect((host, port)) {
        Ok(s) => s,
        Err(_) => {
            let _ = client.write_all(
                b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n",
            );
            return Ok(());
        }
    };
    let _ = upstream.set_read_timeout(None);
    let _ = upstream.set_write_timeout(None);
    client.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")?;
    client.flush()?;
    let mut client_reader = client.try_clone()?;
    let mut upstream_writer = upstream.try_clone()?;
    let forward = thread::spawn(move || {
        let _ = io::copy(&mut client_reader, &mut upstream_writer);
        let _ = upstream_writer.shutdown(Shutdown::Write);
    });
    let _ = io::copy(&mut upstream, &mut client);
    let _ = client.shutdown(Shutdown::Both);
    let _ = forward.join();
    Ok(())
}

fn handle_target<T: Read + Write>(tls: &mut T, host: &str, handle: &Arc<ProxyHandle>) {
    let head = match read_head(tls, 64 * 1024) {
        Ok(h) => h,
        Err(e) => {
            let _ = &e;
            #[cfg(test)]
            eprintln!("handle_target read_head error: {e:?}");
            return;
        }
    };
    if head.is_empty() {
        #[cfg(test)]
        eprintln!("handle_target empty head");
        return;
    }
    let Some((method, path_query, headers)) = parse_request(&head) else {
        #[cfg(test)]
        eprintln!("handle_target parse_request failed: {:?}", String::from_utf8_lossy(&head));
        return;
    };
    let body = match read_request_body(tls, &headers) {
        Ok(b) => b,
        Err(e) => {
            let _ = &e;
            #[cfg(test)]
            eprintln!("handle_target body error: {e:?}");
            return;
        }
    };
    let (path, query) = match path_query.split_once('?') {
        Some((p, q)) => (p, q),
        None => (path_query.as_str(), ""),
    };
    let params = parse_pairs(query);
    let content_type = header_value(&headers, "Content-Type").to_ascii_lowercase();
    let mut parsed_body = Map::new();
    let mut raw_preview = String::new();
    if content_type.contains("json") {
        if let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(&body) {
            parsed_body = map;
        }
    }
    if parsed_body.is_empty() && (content_type.contains("urlencoded") || content_type.is_empty()) {
        let map = parse_pairs(&String::from_utf8_lossy(&body));
        if !map.is_empty() {
            parsed_body = map;
        }
    }
    if parsed_body.is_empty() && content_type.contains("multipart/form-data") {
        let boundary = content_type
            .split("boundary=")
            .nth(1)
            .map(|b| b.trim_matches('"').to_string())
            .unwrap_or_default();
        if !boundary.is_empty() {
            let map = parse_multipart(&body, &boundary);
            if !map.is_empty() {
                parsed_body = map;
            }
        }
    }
    if parsed_body.is_empty() && !body.is_empty() {
        raw_preview = String::from_utf8_lossy(&body).chars().take(2000).collect();
    }
    let url = if query.is_empty() {
        format!("https://{host}{path}")
    } else {
        format!("https://{host}{path}?{query}")
    };
    let mut header_map = Map::new();
    for (k, v) in &headers {
        header_map.insert(k.clone(), Value::String(v.clone()));
    }
    let mut data = json!({
        "url": url,
        "method": method,
        "headers": Value::Object(header_map),
        "body": Value::Object(parsed_body),
        "params": Value::Object(params),
    });
    if !raw_preview.is_empty() {
        data["raw_body_preview"] = Value::String(raw_preview);
    }
    if capture::save(&handle.cache_dir, &data).is_ok() {
        let at = chrono::Local::now().format("%H:%M:%S").to_string();
        update_status(handle, |st| {
            st.last_seen = json!({"at": at, "url": data["url"]});
        });
    }
    let forward_headers: Vec<(String, String)> = headers
        .iter()
        .filter(|(k, _)| !k.eq_ignore_ascii_case("connection"))
        .cloned()
        .collect();
    let response = http::request(
        &method,
        host,
        443,
        true,
        &path_query,
        &forward_headers,
        if body.is_empty() { None } else { Some(&body) },
        15000,
    );
    match response {
        Ok(res) => {
            let content_type = if res.content_type.is_empty() {
                "application/json".to_string()
            } else {
                res.content_type
            };
            let head = format!(
                "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                res.status,
                status_reason(res.status),
                content_type,
                res.body.len()
            );
            let _ = tls.write_all(head.as_bytes());
            let _ = tls.write_all(&res.body);
            let _ = tls.flush();
        }
        Err(_) => {
            let body = br#"{"code":-1,"message":"proxy upstream failed"}"#;
            let head = format!(
                "HTTP/1.1 502 Bad Gateway\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = tls.write_all(head.as_bytes());
            let _ = tls.write_all(body);
            let _ = tls.flush();
        }
    }
}

pub fn encode_query_params(params: &Value) -> String {
    let mut pairs = Vec::new();
    if let Some(map) = params.as_object() {
        for (k, v) in map {
            let text = match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            pairs.push(format!(
                "{}={}",
                percent_encode(k),
                percent_encode(&text)
            ));
        }
    }
    pairs.join("&")
}

pub fn form_encode(body: &Map<String, Value>) -> String {
    body.iter()
        .map(|(k, v)| {
            let text = match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            format!("{}={}", percent_encode(k), percent_encode(&text))
        })
        .collect::<Vec<_>>()
        .join("&")
}

#[test]
fn query_and_form_roundtrip() {
    let map = parse_pairs("a=1&b=hello+world&c=%E4%B8%AD");
    assert_eq!(map["a"], "1");
    assert_eq!(map["b"], "hello world");
    assert_eq!(map["c"], "中");
    let encoded = encode_query_params(&Value::Object(map.clone()));
    let again = parse_pairs(&encoded);
    assert_eq!(again["c"], "中");
    let form = form_encode(&map);
    assert!(form.contains("a=1"));
}

#[test]
fn mitm_and_tunnel_contract() {
    let root = std::env::temp_dir().join(format!(
        "xkl-proxy-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_millis()
    ));
    let cert_dir = root.join("certs");
    let cache_dir = root.join("cache");
    let runtime_dir = root.join("runtime");
    std::fs::create_dir_all(&cache_dir).unwrap();
    let handle = start(cert_dir.clone(), cache_dir.clone(), runtime_dir);
    let mut port = 0u16;
    for _ in 0..100 {
        if let Ok(st) = handle.status.lock() {
            if st.ready {
                port = st.port.unwrap_or(0);
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(port != 0, "proxy did not start");
    // Build a client trusting the generated CA.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut roots = rustls::RootCertStore::empty();
    let ca_der = std::fs::read(cert_dir.join("mitmproxy-ca-cert.cer")).unwrap();
    roots
        .add(rustls::pki_types::CertificateDer::from(ca_der))
        .unwrap();
    let client_config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let mut tcp = TcpStream::connect(("127.0.0.1", port)).unwrap();
    tcp.write_all(
        b"CONNECT gf2-gacha-record.sunborngame.com:443 HTTP/1.1\r\nHost: gf2-gacha-record.sunborngame.com:443\r\n\r\n",
    )
    .unwrap();
    let head = read_head(&mut tcp, 16384).unwrap();
    assert!(String::from_utf8_lossy(&head).contains("200"));
    let server_name =
        rustls::pki_types::ServerName::try_from(capture::TARGET_DOMAIN.to_string()).unwrap();
    let conn = rustls::ClientConnection::new(Arc::new(client_config), server_name).unwrap();
    let mut tls = StreamOwned::new(conn, tcp);
    let request = b"POST /list?game_channel_id=5 HTTP/1.1\r\nHost: gf2-gacha-record.sunborngame.com\r\nAuthorization: Bearer test-token\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 29\r\n\r\ntype_id=3&limit=20&next=abc12";
    tls.write_all(request).unwrap();
    tls.flush().unwrap();
    let mut captured = None;
    for _ in 0..80 {
        if let Some(data) = capture::load(&cache_dir) {
            captured = Some(data);
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let captured = captured.expect("request was not captured");
    assert_eq!(captured["method"], "POST");
    assert_eq!(captured["headers"]["Authorization"], "Bearer test-token");
    assert_eq!(captured["body"]["type_id"], "3");
    assert_eq!(captured["body"]["limit"], "20");
    assert_eq!(captured["params"]["game_channel_id"], "5");
    assert!(captured["url"]
        .as_str()
        .unwrap()
        .starts_with("https://gf2-gacha-record.sunborngame.com/list?"));
    drop(tls);
    // Non-target CONNECT must be tunneled bytes unchanged.
    let echo = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let echo_port = echo.local_addr().unwrap().port();
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = echo.accept() {
            let mut buf = [0u8; 4];
            if stream.read_exact(&mut buf).is_ok() {
                let _ = stream.write_all(&buf);
            }
        }
    });
    let mut tunnel = TcpStream::connect(("127.0.0.1", port)).unwrap();
    tunnel
        .write_all(format!("CONNECT 127.0.0.1:{echo_port} HTTP/1.1\r\n\r\n").as_bytes())
        .unwrap();
    let response = read_head(&mut tunnel, 16384).unwrap();
    assert!(String::from_utf8_lossy(&response).contains("200"));
    tunnel.write_all(b"ping").unwrap();
    let mut got = [0u8; 4];
    tunnel.read_exact(&mut got).unwrap();
    assert_eq!(&got, b"ping");
    stop(&handle);
    assert!(!handle.status.lock().unwrap().ready);
    let _ = std::fs::remove_dir_all(root);
}
