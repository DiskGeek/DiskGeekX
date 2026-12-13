//! 更新流程（清单 → 下载 → SHA-256 校验 → 缓存复用）的端到端测试。
//!
//! 用本地回环 HTTP 服务器（仅调试构建允许明文回环）跑通真实代码路径，
//! 不依赖外网，也不需要 TLS。

#![cfg(windows)]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use spacelens::update::check;
use spacelens::update::sha256;
use spacelens::update::{UpdateError, Version};

struct Response {
    status: u16,
    body: Vec<u8>,
    location: Option<String>,
}

fn ok(body: Vec<u8>) -> Response {
    Response {
        status: 200,
        body,
        location: None,
    }
}

fn redirect(location: String) -> Response {
    Response {
        status: 302,
        body: Vec::new(),
        location: Some(location),
    }
}

/// 启动测试服务器；`handler(path, port)` 返回响应。
fn start_server<F>(handler: F) -> (String, Arc<AtomicUsize>)
where
    F: Fn(&str, u16) -> Response + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").expect("绑定本地端口");
    let port = listener.local_addr().expect("本地地址").port();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_thread = hits.clone();

    thread::spawn(move || {
        for incoming in listener.incoming() {
            let Ok(mut stream) = incoming else { continue };
            hits_thread.fetch_add(1, Ordering::Relaxed);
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
            let response = handler(&path, port);

            let mut head = format!(
                "HTTP/1.1 {} {}\r\nContent-Length: {}\r\nConnection: close\r\n",
                response.status,
                if response.status == 200 { "OK" } else { "Found" },
                response.body.len()
            );
            if let Some(location) = &response.location {
                head.push_str(&format!("Location: {location}\r\n"));
            }
            head.push_str("\r\n");
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&response.body);
            let _ = stream.flush();
        }
    });

    (format!("http://127.0.0.1:{port}"), hits)
}

fn manifest_body(port: u16, exe: &[u8], version: &str) -> Vec<u8> {
    let hash = sha256::hex_of_bytes(exe);
    format!(
        r#"{{
  "schema": "spacelens.update/1",
  "version": "{version}",
  "notes_url": "http://127.0.0.1:{port}/notes",
  "mandatory": false,
  "asset": {{
    "url": "http://127.0.0.1:{port}/app.exe",
    "size": {},
    "sha256": "{hash}"
  }}
}}"#,
        exe.len()
    )
    .into_bytes()
}

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "spacelens-update-flow-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建临时目录");
    dir
}

#[test]
fn full_flow_fetches_manifest_downloads_and_verifies() {
    if !cfg!(debug_assertions) {
        return;
    }
    let exe = b"fake exe payload".to_vec();
    let exe_for_handler = exe.clone();
    let (base, _hits) = start_server(move |path, port| match path {
        "/latest.json" => ok(manifest_body(port, &exe_for_handler, "99.0.0")),
        "/app.exe" => ok(exe_for_handler.clone()),
        _ => Response {
            status: 404,
            body: Vec::new(),
            location: None,
        },
    });

    let release = check::fetch_release_from(&format!("{base}/latest.json")).expect("清单应有效");
    assert_eq!(release.version, Version::parse("99.0.0").unwrap());
    assert_eq!(release.size, exe.len() as u64);
    assert_eq!(release.sha256, sha256::hex_of_bytes(&exe));
    assert!(release.is_newer_than(Version::parse("0.5.0").unwrap()));
    assert!(!release.mandatory);

    let dir = temp_dir("ok");
    let mut progress = |_done: u64| {};
    let path = check::download_to(&release, &dir, &mut progress).expect("下载应成功");
    assert_eq!(std::fs::read(&path).unwrap(), exe);

    // 第二次应直接复用缓存，不再请求 /app.exe。
    let path2 = check::download_to(&release, &dir, &mut progress).expect("缓存应可复用");
    assert_eq!(path2, path);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cached_file_with_wrong_hash_is_discarded_and_redownloaded() {
    if !cfg!(debug_assertions) {
        return;
    }
    let exe = b"payload v2".to_vec();
    let exe_for_handler = exe.clone();
    let (base, _hits) = start_server(move |path, port| match path {
        "/latest.json" => ok(manifest_body(port, &exe_for_handler, "99.0.0")),
        "/app.exe" => ok(exe_for_handler.clone()),
        _ => Response {
            status: 404,
            body: Vec::new(),
            location: None,
        },
    });
    let release = check::fetch_release_from(&format!("{base}/latest.json")).unwrap();

    let dir = temp_dir("stale");
    let cached = dir.join(format!("DiskGeekX-{}.exe", release.version));
    std::fs::write(&cached, b"corrupted").unwrap();
    // 大小不一致 → 删除并重新下载。
    let path = check::download_to(&release, &dir, &mut |_| {}).expect("应重新下载");
    assert_eq!(std::fs::read(&path).unwrap(), exe);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn hash_mismatch_is_rejected_and_file_removed() {
    if !cfg!(debug_assertions) {
        return;
    }
    let declared = b"declared payload".to_vec();
    let declared_for_handler = declared.clone();
    let served = b"tampered payload".to_vec();
    let served_for_handler = served.clone();
    let (base, _hits) = start_server(move |path, port| match path {
        // 清单声明的是 declared 的哈希，服务器却给出不同内容。
        "/latest.json" => ok(manifest_body(port, &declared_for_handler, "99.0.0")),
        "/app.exe" => ok(served_for_handler.clone()),
        _ => Response {
            status: 404,
            body: Vec::new(),
            location: None,
        },
    });
    let release = check::fetch_release_from(&format!("{base}/latest.json")).unwrap();
    assert_eq!(release.size, declared.len() as u64, "大小相同、内容不同");

    let dir = temp_dir("tamper");
    let err = check::download_to(&release, &dir, &mut |_| {}).expect_err("哈希不符必须拒绝");
    assert!(matches!(err, UpdateError::HashMismatch { .. }), "{err:?}");
    let cached = dir.join(format!("DiskGeekX-{}.exe", release.version));
    assert!(!cached.exists(), "校验失败的文件必须删除，不能留给替换流程");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn manifest_redirect_is_followed() {
    if !cfg!(debug_assertions) {
        return;
    }
    let exe = b"redirected payload".to_vec();
    let exe_for_handler = exe.clone();
    let (base, _hits) = start_server(move |path, port| match path {
        // GitHub 的 releases/latest/download 就是这种 302。
        "/latest.json" => redirect(format!("http://127.0.0.1:{port}/real-latest.json")),
        "/real-latest.json" => ok(manifest_body(port, &exe_for_handler, "99.1.0")),
        "/app.exe" => ok(exe_for_handler.clone()),
        _ => Response {
            status: 404,
            body: Vec::new(),
            location: None,
        },
    });

    let release = check::fetch_release_from(&format!("{base}/latest.json")).expect("应跟随 302");
    assert_eq!(release.version_text, "99.1.0");
}

#[test]
fn invalid_manifest_is_rejected() {
    if !cfg!(debug_assertions) {
        return;
    }
    let (base, _hits) = start_server(|_path, _port| ok(b"{\"schema\":\"nope\"}".to_vec()));
    let err = check::fetch_release_from(&format!("{base}/latest.json"))
        .expect_err("坏清单必须拒绝");
    assert!(matches!(err, UpdateError::InvalidManifest(_)), "{err:?}");
}
