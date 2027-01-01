use std::ffi::c_void;
use std::io;

type H = *mut c_void;

#[link(name = "winhttp")]
extern "system" {
    fn WinHttpOpen(
        agent: *const u16,
        access: u32,
        proxy: *const u16,
        bypass: *const u16,
        flags: u32,
    ) -> H;
    fn WinHttpSetTimeouts(h: H, resolve: i32, connect: i32, send: i32, read: i32) -> i32;
    fn WinHttpConnect(h: H, name: *const u16, port: u16, reserved: u32) -> H;
    fn WinHttpOpenRequest(
        h: H,
        verb: *const u16,
        path: *const u16,
        version: *const u16,
        referrer: *const u16,
        accept_types: *const *const u16,
        flags: u32,
    ) -> H;
    fn WinHttpSendRequest(
        h: H,
        headers: *const u16,
        headers_len: u32,
        data: *mut c_void,
        data_len: u32,
        total_len: u32,
        context: usize,
    ) -> i32;
    fn WinHttpReceiveResponse(h: H, reserved: *mut c_void) -> i32;
    fn WinHttpReadData(h: H, data: *mut c_void, len: u32, read: *mut u32) -> i32;
    fn WinHttpQueryHeaders(
        h: H,
        info_level: u32,
        name: *const u16,
        buffer: *mut c_void,
        length: *mut u32,
        index: *mut u32,
    ) -> i32;
    fn WinHttpCloseHandle(h: H) -> i32;
}

struct Handle(H);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}

fn handle(h: H) -> Result<Handle, String> {
    if h.is_null() {
        Err(format!("WinHTTP 初始化失败: {}", io::Error::last_os_error()))
    } else {
        Ok(Handle(h))
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub struct Response {
    pub status: u32,
    pub body: Vec<u8>,
    pub content_type: String,
}

pub fn request(
    method: &str,
    host: &str,
    port: u16,
    secure: bool,
    path: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
    timeout_ms: i32,
) -> Result<Response, String> {
    unsafe {
        let session = handle(WinHttpOpen(
            wide("XKL/2").as_ptr(),
            1, // WINHTTP_ACCESS_TYPE_NO_PROXY
            std::ptr::null(),
            std::ptr::null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, timeout_ms, timeout_ms, timeout_ms, timeout_ms.max(5000));
        let connect = handle(WinHttpConnect(
            session.0,
            wide(host).as_ptr(),
            port,
            0,
        ))?;
        let verb = wide(method);
        let path_w = wide(path);
        let flags = if secure { 0x0080_0000 } else { 0 };
        let request = handle(WinHttpOpenRequest(
            connect.0,
            verb.as_ptr(),
            path_w.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            flags,
        ))?;
        let mut header_text = String::new();
        for (k, v) in headers {
            let lower = k.to_ascii_lowercase();
            if matches!(
                lower.as_str(),
                "host" | "content-length" | "connection" | "transfer-encoding" | "accept-encoding"
            ) {
                continue;
            }
            if !v.is_empty() {
                header_text.push_str(k);
                header_text.push_str(": ");
                header_text.push_str(v);
                header_text.push_str("\r\n");
            }
        }
        if let Some(data) = body {
            header_text.push_str(&format!("Content-Length: {}\r\n", data.len()));
        }
        let headers_w = wide(&header_text);
        let (data_ptr, data_len) = match body {
            Some(data) if !data.is_empty() => {
                (data.as_ptr() as *mut c_void, data.len() as u32)
            }
            _ => (std::ptr::null_mut(), 0),
        };
        let ok = WinHttpSendRequest(
            request.0,
            if header_text.is_empty() {
                std::ptr::null()
            } else {
                headers_w.as_ptr()
            },
            if header_text.is_empty() {
                0
            } else {
                u32::MAX
            },
            data_ptr,
            data_len,
            data_len,
            0,
        );
        if ok == 0 {
            return Err(format!("网络请求失败: {}", io::Error::last_os_error()));
        }
        if WinHttpReceiveResponse(request.0, std::ptr::null_mut()) == 0 {
            return Err(format!("网络请求失败: {}", io::Error::last_os_error()));
        }
        let mut status: u32 = 0;
        let mut len = 4u32;
        // WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER returns a DWORD.
        WinHttpQueryHeaders(
            request.0,
            19 | 0x2000_0000,
            std::ptr::null(),
            &mut status as *mut u32 as *mut c_void,
            &mut len,
            std::ptr::null_mut(),
        );
        let mut content_type = String::new();
        let mut ct_len = 0u32;
        WinHttpQueryHeaders(
            request.0,
            1, // WINHTTP_QUERY_CONTENT_TYPE
            std::ptr::null(),
            std::ptr::null_mut(),
            &mut ct_len,
            std::ptr::null_mut(),
        );
        if ct_len > 0 {
            let mut buf = vec![0u16; (ct_len as usize).div_ceil(2) + 1];
            let mut actual = ct_len;
            if WinHttpQueryHeaders(
                request.0,
                1,
                std::ptr::null(),
                buf.as_mut_ptr() as *mut c_void,
                &mut actual,
                std::ptr::null_mut(),
            ) != 0
            {
                let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
                content_type = String::from_utf16_lossy(&buf[..end]);
            }
        }
        let mut body_bytes = Vec::new();
        loop {
            let mut buf = [0u8; 16384];
            let mut read = 0u32;
            if WinHttpReadData(
                request.0,
                buf.as_mut_ptr() as *mut c_void,
                buf.len() as u32,
                &mut read,
            ) == 0
            {
                return Err(format!("读取响应失败: {}", io::Error::last_os_error()));
            }
            if read == 0 {
                break;
            }
            body_bytes.extend_from_slice(&buf[..read as usize]);
            if body_bytes.len() > 128 * 1024 * 1024 {
                return Err("响应超过 128 MiB".into());
            }
        }
        Ok(Response {
            status,
            body: body_bytes,
            content_type,
        })
    }
}
