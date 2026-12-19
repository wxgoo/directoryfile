//! A very small HTTPS GET client for the automatic updater.
//!
//! Windows ships WinHTTP in every supported version, so the updater does not
//! need a third-party HTTP stack. It honours the system proxy settings, uses
//! the Windows certificate store and follows redirects (GitHub's release
//! downloads redirect from github.com to a CDN host). Only two operations are
//! needed: fetch a small JSON document, and stream a file to disk.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// A URL broken into the pieces WinHTTP wants.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Url {
    secure: bool,
    host: String,
    port: u16,
    path: String,
}

fn parse_url(url: &str) -> Result<Url, String> {
    let (secure, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(format!("不支持的地址：{url}"));
    };
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], rest[i..].to_string()),
        None => (rest, "/".to_string()),
    };
    if hostport.is_empty() {
        return Err(format!("地址缺少主机名：{url}"));
    }
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => {
            let port = p
                .parse::<u16>()
                .map_err(|_| format!("端口无效：{url}"))?;
            (h.to_string(), port)
        }
        _ => (hostport.to_string(), if secure { 443 } else { 80 }),
    };
    if host.is_empty() {
        return Err(format!("地址缺少主机名：{url}"));
    }
    Ok(Url {
        secure,
        host,
        port,
        path,
    })
}

/// What a single request returned.
pub struct Stream {
    #[cfg(windows)]
    inner: imp::Open,
    status: u32,
    total: Option<u64>,
}

impl Stream {
    pub fn status(&self) -> u32 {
        self.status
    }

    /// Feed the whole body to `sink`. Stops early (returning `Ok(false)`) when
    /// `cancel` flips; the caller then reports cancellation.
    fn pump<F: FnMut(&[u8]) -> Result<(), String>>(
        &mut self,
        mut sink: F,
        cancel: &AtomicBool,
    ) -> Result<bool, String> {
        #[cfg(windows)]
        {
            self.inner.pump(&mut sink, cancel)
        }
        #[cfg(not(windows))]
        {
            let _ = (&mut sink, cancel);
            Err("自动更新只支持 Windows".into())
        }
    }
}

/// Fetch a small document (the release metadata) into memory.
pub fn get(url: &str, headers: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    let mut stream = open(url, headers)?;
    if stream.status() != 200 {
        return Err(match stream.status() {
            404 => "服务器返回 404（发布页不存在）".to_string(),
            403 => "服务器返回 403（访问被拒绝或次数受限）".to_string(),
            301 | 302 | 303 | 307 | 308 => "服务器仍在重定向，无法完成请求".to_string(),
            s => format!("服务器返回 HTTP {s}"),
        });
    }
    let mut body = Vec::new();
    let never = AtomicBool::new(false);
    let pump = stream.pump(
        |chunk| {
            if body.len() + chunk.len() > max_bytes {
                return Err("服务器返回的内容过大".into());
            }
            body.extend_from_slice(chunk);
            Ok(())
        },
        &never,
    );
    match pump {
        Ok(_) => Ok(body),
        Err(e) => Err(e),
    }
}

/// Download `url` into `dest`, reporting progress as `(done, total)`.
///
/// Returns `Ok(true)` when the file was fully written, `Ok(false)` when the
/// transfer was cancelled.
pub fn download(
    url: &str,
    headers: &str,
    dest: &Path,
    progress: &mut dyn FnMut(u64, Option<u64>),
    cancel: &AtomicBool,
) -> Result<bool, String> {
    use std::io::Write;
    let mut stream = open(url, headers)?;
    if stream.status() != 200 {
        return Err(match stream.status() {
            404 => "下载地址返回 404（附件不存在）".to_string(),
            403 => "下载地址返回 403（访问被拒绝）".to_string(),
            s => format!("下载失败：服务器返回 HTTP {s}"),
        });
    }
    let total = stream.total;
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("无法创建临时文件夹：{e}"))?;
    }
    let mut file = std::fs::File::create(dest).map_err(|e| format!("无法写入临时文件：{e}"))?;
    let mut done = 0u64;
    let mut last_report = 0u64;
    let mut cancelled = false;
    {
        let result = stream.pump(
            |chunk| {
                file.write_all(chunk)
                    .map_err(|e| format!("写入临时文件失败：{e}"))?;
                done += chunk.len() as u64;
                // Throttle UI notifications to about once per 64 KiB.
                if done - last_report >= 64 * 1024 {
                    last_report = done;
                    progress(done, total);
                }
                Ok(())
            },
            cancel,
        );
        match result {
            Ok(true) => {}
            Ok(false) => cancelled = true,
            Err(e) => {
                drop(file);
                let _ = std::fs::remove_file(dest);
                return Err(e);
            }
        }
    }
    if cancelled {
        drop(file);
        let _ = std::fs::remove_file(dest);
        return Ok(false);
    }
    let _ = file.flush();
    // Make sure the file is complete before it is verified and copied over
    // the running program.
    if let Some(expected) = total {
        if done != expected {
            let _ = std::fs::remove_file(dest);
            return Err(format!(
                "下载不完整：只收到 {done} 字节，应为 {expected} 字节"
            ));
        }
    }
    progress(done, total);
    Ok(true)
}

fn open(url: &str, headers: &str) -> Result<Stream, String> {
    #[cfg(windows)]
    {
        let parsed = parse_url(url)?;
        let inner = imp::open(&parsed, headers)?;
        let status = inner.status();
        let total = inner.content_length();
        Ok(Stream {
            inner,
            status,
            total,
        })
    }
    #[cfg(not(windows))]
    {
        let _ = (url, headers);
        Err("自动更新只支持 Windows".into())
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::ffi::c_void;

    #[link(name = "winhttp")]
    extern "system" {
        fn WinHttpOpen(
            agent: *const u16,
            access_type: u32,
            proxy: *const u16,
            bypass: *const u16,
            flags: u32,
        ) -> *mut c_void;
        fn WinHttpConnect(
            session: *mut c_void,
            host: *const u16,
            port: u16,
            reserved: u32,
        ) -> *mut c_void;
        fn WinHttpOpenRequest(
            connect: *mut c_void,
            verb: *const u16,
            object: *const u16,
            version: *const u16,
            referrer: *const u16,
            accept: *const *const u16,
            flags: u32,
        ) -> *mut c_void;
        fn WinHttpSetOption(
            handle: *mut c_void,
            option: u32,
            buffer: *const c_void,
            len: u32,
        ) -> i32;
        fn WinHttpSetTimeouts(
            handle: *mut c_void,
            resolve: i32,
            connect: i32,
            send: i32,
            receive: i32,
        ) -> i32;
        fn WinHttpSendRequest(
            request: *mut c_void,
            headers: *const u16,
            headers_len: u32,
            optional: *const c_void,
            optional_len: u32,
            total_len: u32,
            context: usize,
        ) -> i32;
        fn WinHttpReceiveResponse(request: *mut c_void, reserved: *mut c_void) -> i32;
        fn WinHttpQueryHeaders(
            request: *mut c_void,
            info_level: u32,
            name: *const u16,
            buffer: *mut c_void,
            buffer_len: *mut u32,
            index: *mut u32,
        ) -> i32;
        fn WinHttpQueryDataAvailable(request: *mut c_void, available: *mut u32) -> i32;
        fn WinHttpReadData(
            request: *mut c_void,
            buffer: *mut c_void,
            to_read: u32,
            read: *mut u32,
        ) -> i32;
        fn WinHttpCloseHandle(handle: *mut c_void) -> i32;
    }

    const WINHTTP_ACCESS_TYPE_DEFAULT_PROXY: u32 = 0;
    const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
    const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
    const WINHTTP_OPTION_REDIRECT_POLICY: u32 = 88;
    const WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS: u32 = 2;
    const WINHTTP_QUERY_CONTENT_LENGTH: u32 = 5;
    const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
    const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn last_error(context: &str) -> String {
        let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        let hint = match code {
            12002 => "请求超时",
            12005 => "地址无效",
            12007 => "无法解析服务器地址（网络不可用或域名被拦截）",
            12029 | 12030 => "无法连接到服务器",
            12037 | 12038 | 12044 | 12045 | 12057 | 12175 => "HTTPS 安全连接失败",
            _ => "网络错误",
        };
        format!("{context}：{hint}（WinHTTP 错误 {code}）")
    }

    /// One HINTERNET handle, closed on drop.
    struct Handle(*mut c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: the handle was returned by a WinHTTP open call and
                // is closed exactly once here.
                unsafe {
                    WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    pub struct Open {
        // Field order matters: the request is closed first, then the connect
        // handle, then the session.
        request: Handle,
        _connect: Handle,
        _session: Handle,
    }

    fn query_u32(request: *mut c_void, level: u32) -> Option<u32> {
        let mut value: u32 = 0;
        let mut len: u32 = std::mem::size_of::<u32>() as u32;
        // SAFETY: `value` is a live u32 and `len` its size; the numeric flag
        // makes WinHTTP write a DWORD into the buffer.
        let ok = unsafe {
            WinHttpQueryHeaders(
                request,
                level | WINHTTP_QUERY_FLAG_NUMBER,
                std::ptr::null(),
                &mut value as *mut u32 as *mut c_void,
                &mut len,
                std::ptr::null_mut(),
            )
        };
        if ok != 0 {
            Some(value)
        } else {
            None
        }
    }

    pub fn open(url: &Url, headers: &str) -> Result<Open, String> {
        let agent = wide(&format!("DirectoryFile/{}", env!("CARGO_PKG_VERSION")));
        // SAFETY: every pointer is either null or a NUL-terminated wide
        // string that outlives the call.
        // DEFAULT_PROXY follows the Windows proxy settings (the same ones a
        // browser uses); AUTOMATIC_PROXY is only a fallback for systems that
        // configure it elsewhere.
        let mut session = unsafe {
            WinHttpOpen(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                std::ptr::null(),
                std::ptr::null(),
                0,
            )
        };
        if session.is_null() {
            session = unsafe {
                WinHttpOpen(
                    agent.as_ptr(),
                    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                    std::ptr::null(),
                    std::ptr::null(),
                    0,
                )
            };
        }
        if session.is_null() {
            return Err(last_error("无法初始化网络"));
        }
        let session = Handle(session);
        // Resolve / connect / send / receive timeouts. A dead network must
        // not keep the update dialog spinning for minutes.
        unsafe {
            WinHttpSetTimeouts(session.0, 8000, 8000, 15000, 20000);
        }

        let host_w = wide(&url.host);
        let connect = unsafe { WinHttpConnect(session.0, host_w.as_ptr(), url.port, 0) };
        if connect.is_null() {
            return Err(last_error("无法连接服务器"));
        }
        let connect = Handle(connect);

        let verb_w = wide("GET");
        let path_w = wide(&url.path);
        let flags = if url.secure { WINHTTP_FLAG_SECURE } else { 0 };
        let request = unsafe {
            WinHttpOpenRequest(
                connect.0,
                verb_w.as_ptr(),
                path_w.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                flags,
            )
        };
        if request.is_null() {
            return Err(last_error("无法创建请求"));
        }
        let request = Handle(request);

        // GitHub release downloads and the Gitee attachment URL answer with a
        // redirect; follow it even across hosts.
        let policy = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS;
        unsafe {
            WinHttpSetOption(
                request.0,
                WINHTTP_OPTION_REDIRECT_POLICY,
                &policy as *const u32 as *const c_void,
                std::mem::size_of::<u32>() as u32,
            );
        }

        let headers_w = if headers.is_empty() {
            None
        } else {
            Some(wide(headers))
        };
        let headers_ptr = headers_w.as_ref().map_or(std::ptr::null(), |v| v.as_ptr());
        // (DWORD)-1 means "NUL-terminated".
        let headers_len = if headers_w.is_some() { u32::MAX } else { 0 };
        let ok = unsafe {
            WinHttpSendRequest(
                request.0,
                headers_ptr,
                headers_len,
                std::ptr::null(),
                0,
                0,
                0,
            )
        };
        if ok == 0 {
            return Err(last_error("发送请求失败"));
        }
        let ok = unsafe { WinHttpReceiveResponse(request.0, std::ptr::null_mut()) };
        if ok == 0 {
            return Err(last_error("读取服务器响应失败"));
        }
        Ok(Open {
            request,
            _connect: connect,
            _session: session,
        })
    }

    impl Open {
        pub fn status(&self) -> u32 {
            query_u32(self.request.0, WINHTTP_QUERY_STATUS_CODE).unwrap_or(0)
        }

        pub fn content_length(&self) -> Option<u64> {
            query_u32(self.request.0, WINHTTP_QUERY_CONTENT_LENGTH).map(|v| v as u64)
        }

        pub fn pump<F: FnMut(&[u8]) -> Result<(), String>>(
            &mut self,
            sink: &mut F,
            cancel: &AtomicBool,
        ) -> Result<bool, String> {
            let req = self.request.0;
            let mut buf = [0u8; 64 * 1024];
            loop {
                if cancel.load(Ordering::Relaxed) {
                    return Ok(false);
                }
                let mut available: u32 = 0;
                // SAFETY: `available` is a live u32.
                let ok = unsafe { WinHttpQueryDataAvailable(req, &mut available) };
                if ok == 0 {
                    return Err(last_error("读取下载数据失败"));
                }
                if available == 0 {
                    return Ok(true);
                }
                let want = available.min(buf.len() as u32);
                let mut read: u32 = 0;
                // SAFETY: `buf` has `want` writable bytes and `read` receives
                // how many were filled.
                let ok = unsafe {
                    WinHttpReadData(req, buf.as_mut_ptr() as *mut c_void, want, &mut read)
                };
                if ok == 0 {
                    return Err(last_error("下载中断"));
                }
                if read == 0 {
                    return Ok(true);
                }
                sink(&buf[..read as usize])?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_split_into_host_port_and_path() {
        let u = parse_url("https://gitee.com/api/v5/repos/wxgoo/directoryfile/releases/latest").unwrap();
        assert!(u.secure);
        assert_eq!(u.host, "gitee.com");
        assert_eq!(u.port, 443);
        assert_eq!(u.path, "/api/v5/repos/wxgoo/directoryfile/releases/latest");

        let u = parse_url("http://127.0.0.1:8080/a/b?x=1").unwrap();
        assert!(!u.secure);
        assert_eq!(u.host, "127.0.0.1");
        assert_eq!(u.port, 8080);
        assert_eq!(u.path, "/a/b?x=1");

        let u = parse_url("https://example.com").unwrap();
        assert_eq!(u.path, "/");
        assert_eq!(u.port, 443);

        assert!(parse_url("ftp://example.com/x").is_err());
        assert!(parse_url("https:///nohost").is_err());
    }

    /// Download through the real WinHTTP stack from a loopback server: proves
    /// redirects are followed, the body is streamed to disk, and the
    /// Content-Length check passes.
    #[cfg(windows)]
    #[test]
    fn http_download_follows_a_local_redirect_and_writes_the_file() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            for _ in 0..3 {
                let (mut sock, _) = listener.accept().unwrap();
                let mut req = [0u8; 1024];
                let _ = sock.read(&mut req);
                let text = String::from_utf8_lossy(&req);
                if text.starts_with("GET /redirect ") {
                    let _ = sock.write_all(
                        format!(
                            "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{port}/file\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        )
                        .as_bytes(),
                    );
                } else {
                    let body = b"hello update payload";
                    let _ = sock.write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        )
                        .as_bytes(),
                    );
                    let _ = sock.write_all(body);
                }
                let _ = sock.flush();
            }
        });

        let dir = std::env::temp_dir().join(format!("df-http-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("payload.bin");
        let never = AtomicBool::new(false);
        let mut last = (0u64, None);
        let ok = download(
            &format!("http://127.0.0.1:{port}/redirect"),
            "",
            &dest,
            &mut |done, total| last = (done, total),
            &never,
        )
        .unwrap();
        assert!(ok);
        assert_eq!(std::fs::read(&dest).unwrap(), b"hello update payload");
        assert_eq!(last, (20, Some(20)));
        let json = get(&format!("http://127.0.0.1:{port}/data"), "", 1024).unwrap();
        assert_eq!(json, b"hello update payload");
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
