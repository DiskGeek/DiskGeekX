//! 构建脚本：把 Windows VERSIONINFO 版本资源嵌进 EXE（v0.2.1 起）。
//!
//! 为什么需要它：Windows「属性 → 详细信息」读的是 PE 的 `.rsrc` 段里的
//! `VS_VERSION_INFO` 资源。`cargo` 不会自动生成它，所以此前 `spacelens.exe`
//! 的 `FileVersion`/`ProductVersion` 等字段全是空的。
//!
//! 实现方式（**不引入任何第三方 crate**，无网络依赖）：
//!   1. 从 cargo 注入的环境变量读取版本与包元数据（**不硬编码版本号**）；
//!   2. 在 `OUT_DIR` 生成 UTF-8 的 `version.rc`；
//!   3. 调用便携 MinGW 的 `windres`（`scripts/env.ps1` 已把 `.toolchain/mingw/mingw64/bin`
//!      放进 PATH）编译成 `version.o`（COFF）；
//!   4. 用 `cargo:rustc-link-arg` 把 `version.o` 交给链接器。
//!
//! 可复现性：`windres` 产出的 COFF 头里带**当前时间戳**，会让同一份源码两次构建
//! 得到不同字节。这里在编译完成后把 COFF 文件头的时间戳字段清零（偏移 4..8），
//! 配合 `.cargo/config.toml` 的 `-Wl,--no-insert-timestamp`，保证同机可复现。
//!
//! 降级：找不到 `windres` 时只打印 `cargo:warning=` 并跳过，**不让构建失败**——
//! 没有 MinGW 的环境仍然可以 `cargo check` / 构建非 Windows 目标。

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// windres 的候选命令名：优先 PATH 里的 `windres`，其次带目标前缀的版本。
const WINDRES_CANDIDATES: [&str; 2] = ["windres", "x86_64-w64-mingw32-windres"];

/// 语言/代码页：英语(美国) + Unicode(1200)。StringFileInfo 的键为 `040904b0`，
/// VarFileInfo 的 Translation 为 `0x0409, 0x04B0`，两者必须一一对应。
const LANG_ID: u16 = 0x0409;
const CODEPAGE: u16 = 0x04B0;
const STRING_BLOCK: &str = "040904b0";

fn main() {
    // 这些声明必须**无条件**打印，否则 cargo 的增量判断会漏掉环境变化。
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");
    println!("cargo:rerun-if-env-changed=CARGO_PKG_NAME");
    println!("cargo:rerun-if-env-changed=CARGO_PKG_DESCRIPTION");
    println!("cargo:rerun-if-env-changed=CARGO_PKG_LICENSE");
    println!("cargo:rerun-if-env-changed=CARGO_PKG_AUTHORS");

    // 只在 Windows 目标上嵌入资源；其它平台静默返回。
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let version = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".to_string());
    let pkg_name = env::var("CARGO_PKG_NAME").unwrap_or_else(|_| "spacelens".to_string());
    let license = env::var("CARGO_PKG_LICENSE").unwrap_or_default();

    let out_dir = match env::var("OUT_DIR") {
        Ok(d) => PathBuf::from(d),
        Err(_) => {
            println!("cargo:warning=缺少 OUT_DIR，跳过 VERSIONINFO 资源");
            return;
        }
    };

    let nums = parse_version_quad(&version);
    // Windows 资源里的 `FileVersion` 字符串用完整 cargo 版本（如 0.2.1）；
    // VERSIONINFO 的二进制四元组用 `0,2,1,0`（第四段无信息时补 0）。
    let quad = format!("{},{},{},{}", nums[0], nums[1], nums[2], nums[3]);

    // FileDescription 是给用户看的「属性 → 详细信息」文案。
    // 产品面向国际用户：**英文为默认**，中文说明放在次要的 `Comments` 字段，
    // 这样在任何系统语言下「说明」都先显示英文，中文仍可见但不抢占主字段。
    //
    // 产品名（v0.3.2 起）：`Disk Geek X`。此处是 build 脚本，**无法** `use spacelens::brand`
    // （build script 与被编译的 crate 是两次独立编译），所以这里是第二处字面量。
    // 为防止两处漂移，`src/brand.rs` 里有一条单测用 `include_str!("../build.rs")`
    // 断言本文件含相同的产品名与 EXE 名——改名时若漏改这里，测试会直接失败。
    let file_description = "Disk Geek X - NTFS disk usage analyzer".to_string();
    let product_name = "Disk Geek X".to_string();
    // OriginalFilename 用产物真名（与 Cargo.toml 的 [[bin]] name 一致）。
    let original_filename = "DiskGeekX.exe".to_string();
    let internal_name = pkg_name.clone();
    let legal_copyright = if license.is_empty() {
        "MIT License".to_string()
    } else {
        format!("{license} License")
    };
    // 次要说明（中文）：不覆盖英文主字段，只在 Comments 里保留中文定位。
    let comments = "Disk Geek X — NTFS 磁盘空间分析器".to_string();

    // EXE 图标：`assets/DiskGeekX.ico`（含 16~256px 共 7 档，32bpp）。
    // 缺失时跳过 ICON 资源并告警，不让构建失败——保持"可构建性优先"的既有降级策略。
    let icon_file = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_default())
        .join("assets")
        .join("DiskGeekX.ico");
    println!("cargo:rerun-if-changed={}", icon_file.display());
    let icon_path = if icon_file.is_file() {
        Some(icon_file.to_string_lossy().into_owned())
    } else {
        println!(
            "cargo:warning=未找到图标 {}，EXE 将没有自定义图标",
            icon_file.display()
        );
        None
    };

    let rc_path = out_dir.join("version.rc");
    let obj_path = out_dir.join("version.o");

    if fs::write(&rc_path, render_rc(&RcData {
        quad: &quad,
        file_version: &version,
        product_version: &version,
        file_description: &file_description,
        product_name: &product_name,
        original_filename: &original_filename,
        internal_name: &internal_name,
        legal_copyright: &legal_copyright,
        comments: &comments,
        icon_path: icon_path.as_deref(),
    }))
    .is_err()
    {
        println!("cargo:warning=写入 version.rc 失败，跳过 VERSIONINFO 资源");
        return;
    }

    match compile_rc(&out_dir, &rc_path, &obj_path) {
        Ok(()) => {
            // 清零 COFF 时间戳，保证同一源码两次构建的 version.o 逐字节一致。
            if let Err(e) = zero_coff_timestamp(&obj_path) {
                println!("cargo:warning=清零 version.o 的 COFF 时间戳失败（不影响功能）：{e}");
            }
            println!("cargo:rustc-link-arg={}", obj_path.display());
        }
        Err(e) => {
            println!("cargo:warning=未能生成 VERSIONINFO 版本资源（{e}）；EXE 的版本字段将为空，但不影响功能");
        }
    }
}

/// 解析 `CARGO_PKG_VERSION` 为 Windows 需要的四段数字。
///
/// `0.2.1` → `[0, 2, 1, 0]`；带预发布后缀（`1.2.3-beta.4`）或过多的段数会被截断/补齐，
/// 保证生成合法的 `FILEVERSION`。
fn parse_version_quad(version: &str) -> [u32; 4] {
    let core = version.split(['-', '+']).next().unwrap_or(version);
    let mut nums = [0u32; 4];
    for (i, part) in core.split('.').take(4).enumerate() {
        nums[i] = part.trim().parse::<u32>().unwrap_or(0);
    }
    nums
}

struct RcData<'a> {
    quad: &'a str,
    file_version: &'a str,
    product_version: &'a str,
    file_description: &'a str,
    product_name: &'a str,
    original_filename: &'a str,
    internal_name: &'a str,
    legal_copyright: &'a str,
    comments: &'a str,
    /// EXE 图标文件路径（绝对路径，正斜杠）。`None` 时跳过 ICON 资源。
    icon_path: Option<&'a str>,
}

/// 渲染 VERSIONINFO 资源脚本（UTF-8 文本，配合 windres `--codepage=65001`）。
fn render_rc(d: &RcData) -> String {
    // RC 字符串转义：反斜杠与双引号。
    fn esc(s: &str) -> String {
        s.replace('\\', "\\\\").replace('"', "\\\"")
    }

    let mut s = String::new();
    s.push_str("// 由 build.rs 自动生成，请勿手改（内容随 Cargo.toml 的 package 元数据变化）\n");
    s.push_str("#pragma code_page(65001)\n");
    s.push_str("#include <winver.h>\n\n");

    // EXE 文件图标（资源管理器/任务栏/Alt-Tab 显示的那一个）。
    //
    // 必须放在 VERSIONINFO 之前也能工作，但习惯上先声明图标。`1` 是 Windows 约定
    // 的"主图标"资源 ID。路径用正斜杠：windres 对反斜杠转义更挑剔。
    if let Some(icon) = d.icon_path {
        s.push_str(&format!("1 ICON \"{}\"\n\n", icon.replace('\\', "/")));
    }

    s.push_str("VS_VERSION_INFO VERSIONINFO\n");
    s.push_str(&format!("  FILEVERSION {0}\n", d.quad));
    s.push_str(&format!("  PRODUCTVERSION {0}\n", d.quad));
    s.push_str("  FILEFLAGSMASK 0x3fL\n");
    s.push_str("  FILEFLAGS 0x0L\n");
    s.push_str("  FILEOS 0x40004L\n"); // VOS_NT_WINDOWS32
    s.push_str("  FILETYPE 0x1L\n"); // VFT_APP
    s.push_str("  FILESUBTYPE 0x0L\n");
    s.push_str("BEGIN\n");
    s.push_str("  BLOCK \"StringFileInfo\"\n");
    s.push_str("  BEGIN\n");
    s.push_str(&format!("    BLOCK \"{STRING_BLOCK}\"\n"));
    s.push_str("    BEGIN\n");
    s.push_str(&format!("      VALUE \"FileDescription\", \"{}\"\n", esc(d.file_description)));
    s.push_str(&format!("      VALUE \"FileVersion\", \"{}\"\n", esc(d.file_version)));
    s.push_str(&format!("      VALUE \"InternalName\", \"{}\"\n", esc(d.internal_name)));
    s.push_str(&format!("      VALUE \"LegalCopyright\", \"{}\"\n", esc(d.legal_copyright)));
    s.push_str(&format!("      VALUE \"OriginalFilename\", \"{}\"\n", esc(d.original_filename)));
    s.push_str(&format!("      VALUE \"ProductName\", \"{}\"\n", esc(d.product_name)));
    s.push_str(&format!("      VALUE \"ProductVersion\", \"{}\"\n", esc(d.product_version)));
    if !d.comments.is_empty() {
        s.push_str(&format!("      VALUE \"Comments\", \"{}\"\n", esc(d.comments)));
    }
    s.push_str("    END\n");
    s.push_str("  END\n");
    s.push_str("  BLOCK \"VarFileInfo\"\n");
    s.push_str("  BEGIN\n");
    s.push_str(&format!("    VALUE \"Translation\", 0x{LANG_ID:x}, {CODEPAGE}\n"));
    s.push_str("  END\n");
    s.push_str("END\n");
    s
}

/// 用 windres 把 `.rc` 编译成 `.o`。
fn compile_rc(out_dir: &Path, rc_path: &Path, obj_path: &Path) -> Result<(), String> {
    let target = windres_target();
    let mut last_err = String::new();

    for exe in WINDRES_CANDIDATES {
        let mut cmd = Command::new(exe);
        cmd.arg("--include-dir").arg(out_dir);
        cmd.arg("--input").arg(rc_path);
        cmd.arg("--output").arg(obj_path);
        cmd.arg("-O").arg("coff");
        cmd.arg("--codepage=65001");
        if let Some(t) = &target {
            cmd.arg(format!("--target={t}"));
        }
        match cmd.output() {
            Err(e) => {
                // PATH 里没有这个名字：换下一个候选。
                last_err = format!("{exe} 不可用：{e}");
                continue;
            }
            Ok(out) => {
                if out.status.success() {
                    return Ok(());
                }
                // 命令存在但失败：把 stderr 一并报出来，便于诊断。
                return Err(format!(
                    "{exe} 编译失败（exit {:?}）：{}",
                    out.status.code(),
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
        }
    }

    Err(format!("未找到 windres（试过 {}）：{last_err}", WINDRES_CANDIDATES.join(", ")))
}

/// windres 的 `--target` 参数（与 `CARGO_CFG_TARGET_ARCH` 对应）。
/// 已知架构映射不到时返回 `None`，让 windres 用自身默认值。
fn windres_target() -> Option<&'static str> {
    match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86_64") => Some("pe-x86-64"),
        Ok("x86") => Some("pe-i386"),
        Ok("aarch64") => Some("pe-aarch64"),
        _ => None,
    }
}

/// 把 COFF 文件头里的 `TimeDateStamp`（偏移 4..8，小端）清零。
///
/// `windres` 每次都写入当前时间，会让 `version.o` 不可复现；该字段不参与资源内容，
/// 清零后不影响 EXE 行为，也不会把时间带进最终 PE。
fn zero_coff_timestamp(obj_path: &Path) -> std::io::Result<()> {
    let mut bytes = fs::read(obj_path)?;
    if bytes.len() >= 8 {
        bytes[4..8].copy_from_slice(&0u32.to_le_bytes());
        fs::write(obj_path, &bytes)?;
    }
    Ok(())
}