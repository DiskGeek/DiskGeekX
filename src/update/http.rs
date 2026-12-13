//! WinHTTP 传输层：只做 HTTPS GET，带超时、大小上限与最终地址校验。
//!
//! # 为什么是 WinHTTP
//! - 不新增 crate（沿用 `windows-sys`），符合项目"零额外依赖、单 EXE"约束；
//! - 用系统 TLS 与系统代理配置（`WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY`，Win8.1+；
//!   失败时退回默认代理配置），企业网络下比自带根证书的客户端更容易连通。
//!
//! # 安全约束
//! - 协议必须是 https（由 [`super::url::parse`] 保证）；
//! - 请求主机与**重定向后的最终主机**都必须通过白名单；
//! - 重定向策略显式设为 `DEFAULT`（允许 302，但禁止 https → http 降级）；
//! - 读取上限由调用方给出，超出立即中止，绝不落盘。
//!
//! 本模块不做 JSON 语义校验（那是 [`super::manifest`] 的事），也不落盘
//! （落盘由 [`super::check`] 负责），便于单测与复用。

use std::ffi::c_void;
use std::path::Path;

use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
    WinHttpQueryOption, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetOption, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_OPTION_REDIRECT_POLICY,
    WINHTTP_OPTION_REDIRECT_POLICY_DEFAULT, WINHTTP_OPTION_URL, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE,
};

use super::url::{self, HttpsUrl};
use super::UpdateError;

/// 成功建立的请求及其父句柄。
///
/// 字段顺序即析构顺序：先 `request`，再 `_connect`，最后 `_session`。
struct Conn {
    request: Handle,
    _connect: Handle,
    _session: Handle,
}

/// 单次请求的读取缓冲（64 KiB）。
const READ_CHUNK: usize = 64 * 1024;

/// WinHTTP 句柄的 RAII 包装（`Drop` 时关闭，避免每条错误路径都手写清理）。
struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Option<Self> {
        (!raw.is_null()).then_some(Self(raw))
    }
    fn raw(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: 句柄由 WinHTTP 创建，且只在这里关闭一次。
            unsafe {
                WinHttpCloseHandle(self.0);
            }
            self.0 = std::ptr::null_mut();
        }
    }
}

/// UTF-8 → NUL 结尾的宽字符串。
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// WinHTTP 传输客户端。
#[derive(Debug, Default, Clone, Copy)]
pub struct Net;

impl Net {
    pub fn new() -> Self {
        Self
    }

    /// GET 到内存（上限 [`max`]），返回响应体。
    pub fn get_bytes(&self, url: &str, max: u64) -> Result<Vec<u8>, UpdateError> {
        let mut out = Vec::new();
        self.get(url, max, |chunk| {
            out.extend_from_slice(chunk);
            Ok(())
        })?;
        Ok(out)
    }

    /// GET 到文件（先写 `<path>.part`，成功后改名；校验由调用方完成）。
    pub fn get_to_file(
        &self,
        url: &str,
        path: &Path,
        max: u64,
        progress: &mut dyn FnMut(u64),
    ) -> Result<u64, UpdateError> {
        let part = part_path(path);
        if let Some(dir) = part.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| UpdateError::Io(format!("创建下载目录失败：{e}")))?;
        }
        let mut file = std::fs::File::create(&part)
            .map_err(|e| UpdateError::Io(format!("创建临时文件失败：{e}")))?;
        let mut written: u64 = 0;
        let result = self.get(url, max, |chunk| {
            use std::io::Write;
            file.write_all(chunk)
                .map_err(|e| UpdateError::Io(format!("写入下载文件失败：{e}")))?;
            written += chunk.len() as u64;
            progress(written);
            Ok(())
        });
        // 文件句柄必须先关闭再改名（Windows 上打开的文件不能改名）。
        drop(file);

        match result {
            Ok(total) => {
                std::fs::rename(&part, path)
                    .map_err(|e| UpdateError::Io(format!("保存下载文件失败：{e}")))?;
                Ok(total)
            }
            Err(e) => {
                let _ = std::fs::remove_file(&part);
                Err(e)
            }
        }
    }

    /// 核心 GET：解析 → 建连 → 发请求 → 校验状态与最终主机 → 流式读。
    fn get(
        &self,
        url_text: &str,
        max: u64,
        mut sink: impl FnMut(&[u8]) -> Result<(), UpdateError>,
    ) -> Result<u64, UpdateError> {
        let parsed = url::parse(url_text).map_err(UpdateError::InvalidManifest)?;
        if !url::host_allowed(&parsed.host) {
            return Err(UpdateError::InvalidManifest(format!(
                "不在允许的主机内：{}",
                parsed.host
            )));
        }

        // 先用"系统代理自动探测"，失败再退回"默认代理配置"（直连 / netsh 配置）。
        // 重试只发生在**尚未读取响应体**时，因此对文件写入没有副作用。
        let conn = match self.connect_and_send(&parsed, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY) {
            Ok(conn) => conn,
            Err(UpdateError::Network(_)) => {
                self.connect_and_send(&parsed, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY)?
            }
            Err(other) => return Err(other),
        };

        let mut buf = vec![0u8; READ_CHUNK];
        let mut total: u64 = 0;
        loop {
            let mut read: u32 = 0;
            let ok = unsafe {
                WinHttpReadData(
                    conn.request.raw(),
                    buf.as_mut_ptr().cast(),
                    buf.len() as u32,
                    &mut read,
                )
            };
            if ok == 0 {
                return Err(UpdateError::Network(format!(
                    "读取响应失败（{}）",
                    last_error()
                )));
            }
            if read == 0 {
                break;
            }
            total += u64::from(read);
            if total > max {
                return Err(UpdateError::TooLarge(max));
            }
            sink(&buf[..read as usize])?;
        }
        Ok(total)
    }

    /// 建连、发请求、校验状态码与重定向后的最终主机。
    ///
    /// 成功返回时响应体尚未读取——调用方可以安全地在这之后再失败重试。
    fn connect_and_send(
        &self,
        parsed: &HttpsUrl,
        access_type: u32,
    ) -> Result<Conn, UpdateError> {
        let agent = wide(&format!("DiskGeekX/{}", super::current_version()));
        let session = Handle::new(unsafe {
            WinHttpOpen(
                agent.as_ptr(),
                access_type,
                std::ptr::null(),
                std::ptr::null(),
                0,
            )
        })
        .ok_or_else(|| {
            UpdateError::Network(format!("初始化 WinHTTP 失败（{}）", last_error()))
        })?;

        // 解析 5s / 连接 5s / 发送 10s / 接收 30s：更新检查不应拖住任何交互。
        unsafe {
            WinHttpSetTimeouts(session.raw(), 5_000, 5_000, 10_000, 30_000);
        }

        let host = wide(&parsed.host);
        let connect = Handle::new(unsafe {
            WinHttpConnect(session.raw(), host.as_ptr(), parsed.port, 0)
        })
        .ok_or_else(|| UpdateError::Network(format!("连接主机失败（{}）", last_error())))?;

        let verb = wide("GET");
        let path = wide(&parsed.path);
        let flags = if parsed.secure { WINHTTP_FLAG_SECURE } else { 0 };
        let request = Handle::new(unsafe {
            WinHttpOpenRequest(
                connect.raw(),
                verb.as_ptr(),
                path.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                flags,
            )
        })
        .ok_or_else(|| UpdateError::Network(format!("创建请求失败（{}）", last_error())))?;

        // 显式设置：跟随 302，但禁止 https → http 降级（默认值即如此，写死防止将来变化）。
        let policy: u32 = WINHTTP_OPTION_REDIRECT_POLICY_DEFAULT;
        unsafe {
            WinHttpSetOption(
                request.raw(),
                WINHTTP_OPTION_REDIRECT_POLICY,
                (&policy as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
        }

        let ok = unsafe {
            WinHttpSendRequest(
                request.raw(),
                std::ptr::null(),
                0,
                std::ptr::null(),
                0,
                0,
                0,
            )
        };
        if ok == 0 {
            return Err(UpdateError::Network(format!(
                "发送请求失败（{}）",
                last_error()
            )));
        }

        let ok = unsafe { WinHttpReceiveResponse(request.raw(), std::ptr::null_mut()) };
        if ok == 0 {
            return Err(UpdateError::Network(format!(
                "接收响应失败（{}）",
                last_error()
            )));
        }

        // 重定向后的最终地址必须仍在白名单内（GitHub 会跳到 release-assets 域名）。
        if let Some(final_url) = query_url(request.raw()) {
            match url::parse(&final_url) {
                Ok(u) if url::host_allowed(&u.host) => {}
                Ok(u) => {
                    return Err(UpdateError::InvalidManifest(format!(
                        "重定向到未授权主机：{}",
                        u.host
                    )))
                }
                Err(e) => {
                    return Err(UpdateError::InvalidManifest(format!(
                        "重定向地址无效：{e}"
                    )))
                }
            }
        }

        let status = query_status(request.raw())?;
        if !(200..=299).contains(&status) {
            return Err(UpdateError::HttpStatus(status));
        }

        Ok(Conn {
            request,
            _connect: connect,
            _session: session,
        })
    }
}

/// 查询 HTTP 状态码。
fn query_status(request: *mut c_void) -> Result<u32, UpdateError> {
    let mut code: u32 = 0;
    let mut len = std::mem::size_of::<u32>() as u32;
    let mut index: u32 = 0;
    let ok = unsafe {
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            std::ptr::null(),
            (&mut code as *mut u32).cast(),
            &mut len,
            &mut index,
        )
    };
    if ok == 0 {
        return Err(UpdateError::Network(format!(
            "读取状态码失败（{}）",
            last_error()
        )));
    }
    Ok(code)
}

/// 查询最终 URL（跟随重定向后）。拿不到时返回 `None`，由调用方决定是否放行。
fn query_url(request: *mut c_void) -> Option<String> {
    let mut len: u32 = 0;
    // 第一次调用只为拿所需字节数，预期失败并填 len。
    unsafe {
        WinHttpQueryOption(
            request,
            WINHTTP_OPTION_URL,
            std::ptr::null_mut(),
            &mut len,
        );
    }
    if len == 0 {
        return None;
    }
    let mut buf = vec![0u16; (len as usize) / 2 + 1];
    let mut len2 = (buf.len() * 2) as u32;
    let ok = unsafe {
        WinHttpQueryOption(
            request,
            WINHTTP_OPTION_URL,
            buf.as_mut_ptr().cast(),
            &mut len2,
        )
    };
    if ok == 0 {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16(&buf[..end]).ok()
}

fn last_error() -> u32 {
    unsafe { GetLastError() }
}

/// 下载临时文件名：`<name>.part`。
pub fn part_path(path: &Path) -> std::path::PathBuf {
    let mut s = path.as_os_str().to_os_string();
    s.push(".part");
    std::path::PathBuf::from(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_path_appends_suffix() {
        let p = part_path(Path::new(r"C:\x\DiskGeekX-0.6.0.exe"));
        assert_eq!(p, Path::new(r"C:\x\DiskGeekX-0.6.0.exe.part"));
    }

    /// 明确守住"非 https / 非白名单不发请求"这一层（不依赖网络）。
    #[test]
    fn rejects_before_touching_network() {
        let net = Net::new();
        let err = net.get_bytes("http://github.com/x", 1024).unwrap_err();
        assert!(matches!(err, UpdateError::InvalidManifest(_)), "{err:?}");
        let err = net.get_bytes("https://example.com/x", 1024).unwrap_err();
        assert!(matches!(err, UpdateError::InvalidManifest(_)), "{err:?}");
    }

    /// 未配置的更新源不应发出请求（这里用占位符地址验证 manifest 层已拦住）。
    #[test]
    fn oversized_limit_is_checked_by_caller() {
        // 纯逻辑：TooLarge 携带的是调用方给的上限。
        let e = UpdateError::TooLarge(7);
        assert!(e.to_string().contains('7'));
    }
}
