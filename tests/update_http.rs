//! WinHTTP 传输层的真实本地回环测试。
//!
//! 本机会话的沙箱不允许访问 TLS 凭据（`https` 会报 Schannel 错误），因此这里用
//! **仅调试构建允许**的 `http://127.0.0.1` 通道验证传输层本身：
//! 状态码、重定向跟随、最终主机校验、大小上限、响应体读取。
//!
//! 不可验证的部分（记录在验收文档里）：
//! - 真实 TLS 握手与证书校验；
//! - GitHub 302 到 `release-assets.githubusercontent.com` 的真实链路。
//! 这两项需要非沙箱环境，见 `docs/RELEASE-ACCEPTANCE.md` 的更新项。

#![cfg(windows)]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use spacelens::update::http::Net;
use spacelens::update::UpdateError;

/// 极简 HTTP/1.1 响应。
struct Response {
    status: u16,
    reason: &'static str,
    extra_headers: Vec<String>,
    body: Vec<u8>,
}

impl Response {
    fn ok(body: &[u8]) -> Self {
        Self {
            status: 200,
            reason: "OK",
            extra_headers: Vec::new(),
            body: body.to_vec(),
        }
    }

    fn status(code: u16, reason: &'static str) -> Self {
        Self {
            status: code,
            reason,
            extra_headers: Vec::new(),
            body: Vec::new(),
        }
    }

    fn redirect(location: &str) -> Self {
        Self {
            status: 302,
            reason: "Found",
            extra_headers: vec![format!("Location: {location}")],
            body: Vec::new(),
        }
    }
}

/// 启动一个只服务本地回环的测试服务器，返回基地址（如 `http://127.0.0.1:51234`）。
fn start_server<F>(handler: F) -> String
where
    F: Fn(&str) -> Response + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").expect("绑定本地端口");
    let addr = listener.local_addr().expect("取本地地址");
    let stop = Arc::new(AtomicBool::new(false));
    let stop_for_thread = stop.clone();

    thread::spawn(move || {
        for incoming in listener.incoming() {
            if stop_for_thread.load(Ordering::Relaxed) {
                break;
            }
            let Ok(mut stream) = incoming else { continue };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let mut buf = Vec::new();
            let mut chunk = [0u8; 1024];
            loop {
                match stream.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => {
                        buf.extend_from_slice(&chunk[..n]);
                        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
            let text = String::from_utf8_lossy(&buf);
            let path = text
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("/")
                .to_string();
            let response = handler(&path);

            let mut head = format!(
                "HTTP/1.1 {} {}\r\nContent-Length: {}\r\nConnection: close\r\n",
                response.status,
                response.reason,
                response.body.len()
            );
            for header in &response.extra_headers {
                head.push_str(header);
                head.push_str("\r\n");
            }
            head.push_str("\r\n");
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&response.body);
            let _ = stream.flush();
        }
    });

    // 服务器线程随测试进程退出；这里只把地址交出去。
    format!("http://{addr}")
}

fn debug_only() -> bool {
    cfg!(debug_assertions)
}

#[test]
fn gets_body_over_local_loopback() {
    if !debug_only() {
        return;
    }
    let base = start_server(|_path| Response::ok(b"hello update"));
    let body = Net::new()
        .get_bytes(&format!("{base}/latest.json"), 1024)
        .expect("本地 GET 应成功");
    assert_eq!(body, b"hello update");
}

#[test]
fn follows_redirect_to_allowed_host() {
    if !debug_only() {
        return;
    }
    // 先绑定拿到端口，再构造 Location 指向同一端口。
    let base = start_server(|path| {
        if path == "/a" {
            // 端口在 handler 里拿不到；用相对路径由 WinHTTP 解析成同一主机。
            Response::redirect("/b")
        } else {
            Response::ok(b"redirected")
        }
    });
    let body = Net::new()
        .get_bytes(&format!("{base}/a"), 1024)
        .expect("302 应被跟随");
    assert_eq!(body, b"redirected");
}

#[test]
fn oversized_response_is_rejected() {
    if !debug_only() {
        return;
    }
    let big = vec![b'x'; 64 * 1024];
    let base = start_server(move |_path| Response::ok(&big));
    let err = Net::new()
        .get_bytes(&format!("{base}/big"), 1024)
        .expect_err("超过上限必须报错");
    assert!(matches!(err, UpdateError::TooLarge(1024)), "{err:?}");
}

#[test]
fn http_error_status_is_reported() {
    if !debug_only() {
        return;
    }
    let base = start_server(|_path| Response::status(404, "Not Found"));
    let err = Net::new()
        .get_bytes(&format!("{base}/missing"), 1024)
        .expect_err("404 必须报错");
    assert!(matches!(err, UpdateError::HttpStatus(404)), "{err:?}");
}

#[test]
fn missing_manifest_reports_network_error() {
    if !debug_only() {
        return;
    }
    // 未监听的回环端口：连接应失败，且不 panic。
    let err = Net::new()
        .get_bytes("http://127.0.0.1:1/x", 1024)
        .expect_err("连接被拒必须报错");
    assert!(matches!(err, UpdateError::Network(_)), "{err:?}");
}

#[test]
fn refuses_non_allowlisted_host_without_network() {
    let err = Net::new()
        .get_bytes("https://example.com/x", 1024)
        .expect_err("非白名单主机必须拒绝");
    assert!(matches!(err, UpdateError::InvalidManifest(_)), "{err:?}");
}
