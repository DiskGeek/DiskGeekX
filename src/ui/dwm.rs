//! Windows **原生标题栏**（非客户区）跟随应用主题。
//!
//! 本应用不自绘标题栏（保留系统边框、系统按钮与窗口行为，见 `ui/mod.rs`），
//! 所以标题栏颜色只能交给 DWM：
//!
//! - `DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE = 20, BOOL)` 切换深/浅标题栏
//!   （Windows 10 1809 / build 17763 起；1809 那批只认旧属性号 19，这里按 20 → 19 顺序回退）；
//! - 深色标题栏的文字、按钮与边框由 DWM 自己按主题取色，**不额外设**
//!   `DWMWA_CAPTION_COLOR(35)` / `DWMWA_TEXT_COLOR(36)` / `DWMWA_BORDER_COLOR(34)`
//!   （Win11 22H2+ 才有）：那些属性会钉死一个颜色，标题栏就失去系统「激活/非激活」
//!   的明暗过渡，反而破坏失焦/聚焦观感。想要"标题栏颜色和客户区完全同色"时才需要它；
//!   当前需求只要求"跟随深浅色"，用属性 20 即可且行为最原生。
//!
//! # 三个触发点（都在 `ui/mod.rs`）
//!
//! 1. **启动**：[`sync`] 在 [`crate::ui::SpaceLensApp::new`] 里调一次。此刻窗口已由 winit 创建，
//!    但 eframe 以 `with_visible(false)` 建窗、**等首帧画完**才 `window.set_visible(true)`
//!    （eframe 0.29 `native/epi_integration.rs::post_rendering`）。所以在 `new` / 首帧
//!    `update` 里设属性时窗口还不可见 → 没有"先白后黑/先黑后白"的启动闪烁。
//! 2. **运行时切换**：[`sync`] 每帧调一次。主题没变时只做一次原子读（`Relaxed`），
//!    变了才调 DWM，并把窗口"激活状态"通知重发一次，让 DWM 立刻重画标题栏
//!    （见 [`win::apply`] 里 `WM_NCACTIVATE` 的说明——Win10 19045 实测：
//!    `SWP_FRAMECHANGED`、`RedrawWindow(RDW_FRAME)`、改 z 序都**不能**触发重绘）。
//! 3. **重启恢复**：`main` 按 `settings.json` 的 `theme` 解析出主题 → 回到第 1 步。
//!
//! # 失败容忍
//!
//! 找不到本进程的窗口、或 DWM 调用失败（很老的 Windows），一律**只返回 `None`**：
//! 不改窗口样式、不改标题文字、不 panic，窗口保持正常系统边框
//! （拖动 / 最小化 / 最大化 / 关闭 / 系统菜单全部不受影响）。

use std::sync::atomic::{AtomicU8, Ordering};

use crate::ui::theme::Theme;

/// `APPLIED` 的"未成功应用过"标记（`u8` 不能被主题值命中）。
const UNKNOWN: u8 = 0xFF;

/// 最近一次**成功**应用的主题码。失败时保持上一次的值（或 [`UNKNOWN`]），下一帧再试。
static APPLIED: AtomicU8 = AtomicU8::new(UNKNOWN);

/// 一次成功应用的结果（供诊断文件与测试使用）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// 目标窗口句柄（十进制存进 `usize`，写日志时按十六进制打印）。
    pub hwnd: usize,
    /// 实际生效的 DWM 属性号（20，或回退的 19）。
    pub attr: u32,
    /// `DwmSetWindowAttribute` 的 HRESULT（0 = S_OK）。
    pub hr: i32,
    /// 本次设置的主题。
    pub theme: Theme,
}

/// 主题 → 存储码（`0` 浅色 / `1` 深色）。
fn theme_code(t: Theme) -> u8 {
    match t {
        Theme::Light => 0,
        Theme::Dark => 1,
    }
}

/// `DwmSetWindowAttribute` 的属性号尝试顺序：20（20H1+）→ 19（1809/1903 旧号）。
///
/// 不按版本号分支：老系统上 20 返回 `E_INVALIDARG`，回退 19 即可；
/// 这样也不必用 `GetVersionEx` 之类在无 manifest 时会"撒谎"的 API。
pub const ATTR_CANDIDATES: [u32; 2] = [20, 19];

/// 主题 → 期望的 DWM 属性值（`BOOL`：深色 = 1，浅色 = 0）。
fn dark_flag(theme: Theme) -> i32 {
    match theme {
        Theme::Dark => 1,
        Theme::Light => 0,
    }
}

/// 触发非客户区重绘用的 `WM_NCACTIVATE` 序列（先相反、后真实）。
///
/// 参数是窗口**真实**的前台状态：前台窗口最后收到 `TRUE(1)`、后台最后收到 `FALSE(0)`，
/// 这样刷完颜色后窗口的激活样式与实际一致（不会出现"后台窗口亮着激活标题栏"）。
fn nc_activate_sequence(is_foreground: bool) -> (usize, usize) {
    if is_foreground {
        (0, 1)
    } else {
        (1, 0)
    }
}

/// 诊断行（GUI 子系统没有 stdout，写到 `%TEMP%\spacelens-titlebar-diag.txt` 供取证核对）。
fn diag_line(o: &Outcome) -> String {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!(
        "ts_ms={} theme={:?} hwnd=0x{:X} attr={} hr=0x{:08X} dark={}\n",
        ts,
        o.theme,
        o.hwnd,
        o.attr,
        o.hr,
        dark_flag(o.theme)
    )
}

/// 样式应用：把 `theme` 写到当前窗口标题栏。成功返回 [`Outcome`]。
///
/// 供测试直接调用（无窗口时返回 `None`）；生产路径请用 [`sync`]（带幂等与日志）。
pub fn apply(theme: Theme) -> Option<Outcome> {
    #[cfg(windows)]
    {
        win::apply(theme)
    }
    #[cfg(not(windows))]
    {
        let _ = theme;
        None
    }
}

/// 幂等同步：主题与上次成功应用的一致就立即返回（每帧调用只有一次原子读）。
///
/// 返回 `Some` 表示这一帧**真的**改了标题栏（启动一次、每次切换一次）。
pub fn sync(theme: Theme) -> Option<Outcome> {
    if APPLIED.load(Ordering::Relaxed) == theme_code(theme) {
        return None;
    }
    let out = apply(theme)?;
    APPLIED.store(theme_code(theme), Ordering::Relaxed);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(diag_path())
    {
        use std::io::Write as _;
        let _ = f.write_all(diag_line(&out).as_bytes());
    }
    Some(out)
}

/// 诊断文件路径（`%TEMP%\spacelens-titlebar-diag.txt`）。
fn diag_path() -> std::path::PathBuf {
    std::env::temp_dir().join("spacelens-titlebar-diag.txt")
}

#[cfg(windows)]
mod win {
    use super::*;

    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetForegroundWindow, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
        GetWindowThreadProcessId, IsWindow, SendMessageW, SetWindowPos, SWP_FRAMECHANGED,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WM_NCACTIVATE,
    };

    /// 缓存的窗口句柄（`0` = 还没找到）。只在真正要应用样式时才校验/重找。
    static HWND_CACHE: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

    /// 枚举回调的临时状态（栈上，`EnumWindows` 同步返回，不跨线程）。
    struct Lookup {
        pid: u32,
        /// 标题与 [`crate::brand::app_title`] 完全一致的窗口（正常路径）。
        exact: HWND,
        /// 本进程"非空标题 + 面积最大"的顶层窗口（标题被改过时的兜底，例如演示取证模式）。
        best: HWND,
        best_area: i64,
    }

    /// 取本进程的主窗口。
    ///
    /// 为什么不用 `FindWindowW`：多开时同名窗口会撞车，演示模式还会把标题改成唯一值。
    /// 这里按「进程号 + 有标题 + 面积最大」挑，标题一致时提前结束枚举。
    ///
    /// 注意：**不能**过滤 `IsWindowVisible`——eframe 首帧前窗口是隐藏的，
    /// 那正是我们要赶在它显示之前设样式的时候。
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let st = &mut *(lparam as *mut Lookup);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != st.pid {
            return 1;
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return 1;
        }

        // 面积最大的候选（主窗口远大于 IME/辅助窗口）。
        let mut rc = windows_sys::Win32::Foundation::RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if GetWindowRect(hwnd, &mut rc) != 0 {
            let area = (rc.right - rc.left) as i64 * (rc.bottom - rc.top) as i64;
            if area > st.best_area {
                st.best_area = area;
                st.best = hwnd;
            }
        }

        // 标题精确匹配 → 立即停止枚举。
        let mut buf = [0u16; 512];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if n > 0 {
            let want = crate::brand::app_title();
            let got: String = String::from_utf16_lossy(&buf[..n as usize]);
            if got == want {
                st.exact = hwnd;
                return 0;
            }
        }
        1
    }

    fn find_window() -> HWND {
        let mut st = Lookup {
            pid: std::process::id(),
            exact: std::ptr::null_mut(),
            best: std::ptr::null_mut(),
            best_area: -1,
        };
        // SAFETY: 回调只在本次调用内同步执行，`st` 是栈上独占的可变引用；
        // 回调里只读进程号与窗口文本、写 `st`。
        unsafe {
            EnumWindows(Some(enum_proc), &mut st as *mut Lookup as LPARAM);
        }
        if !st.exact.is_null() {
            st.exact
        } else {
            st.best
        }
    }

    /// 取窗口句柄：先信缓存（`IsWindow` 校验），失效或为空就重找。
    fn current_hwnd() -> HWND {
        let cached = HWND_CACHE.load(Ordering::Relaxed) as HWND;
        if !cached.is_null() && unsafe { IsWindow(cached) } != 0 {
            return cached;
        }
        let found = find_window();
        HWND_CACHE.store(found as isize, Ordering::Relaxed);
        found
    }

    pub(super) fn apply(theme: Theme) -> Option<Outcome> {
        let hwnd = current_hwnd();
        if hwnd.is_null() {
            return None;
        }

        let flag: BOOL = dark_flag(theme);
        let mut used: Option<Outcome> = None;
        for attr in ATTR_CANDIDATES {
            // SAFETY: `hwnd` 由 `IsWindow` 校验过；`flag` 是栈上 BOOL，
            // `cbattribute` 就是 `BOOL` 的字节数（DWM 只读取这么多）。
            let hr = unsafe {
                DwmSetWindowAttribute(
                    hwnd,
                    attr,
                    &flag as *const BOOL as *const core::ffi::c_void,
                    std::mem::size_of::<BOOL>() as u32,
                )
            };
            if hr >= 0 {
                used = Some(Outcome {
                    hwnd: hwnd as usize,
                    attr,
                    hr,
                    theme,
                });
                break;
            }
        }
        let out = used?;

        // 让非客户区立刻重绘：Win10 上只改属性、不触发窗口重绘时，
        // 标题栏有时要等到失焦/拖动才变色（实测运行时来回切最明显）。
        // 窗口几何完全不动（NOMOVE|NOSIZE|NOZORDER|NOACTIVATE），
        // 启动时窗口还没显示，这次调用也不可见。
        unsafe {
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }

        // Win10 22H2（19045）实测：光设属性 + 上面那次 FRAMECHANGED **不足以**让 DWM 重画
        // 标题栏——`DwmGetWindowAttribute` 读回来已经是新值，画面却还是旧颜色，直到窗口发生
        // 一次真实的尺寸/激活变化（最大化后才变色）。逐项对照见
        // `artifacts/titlebar/refresh-probe.txt`：
        //   SWP_FRAMECHANGED / RedrawWindow(RDW_FRAME) / 只改 z 序 → 都不生效
        //   WM_NCACTIVATE 先发"相反状态"再发"真实状态"            → **立刻生效**（双向都灵）
        //
        // 按窗口**真实**的前台状态收尾：前台窗口最后发 TRUE、后台最后发 FALSE，
        // 所以不会把非激活窗口画成激活样式。两条消息同步发送、中间不绘制，
        // 合成器只输出最后一帧，用户看不到闪动。
        let is_foreground = unsafe { GetForegroundWindow() } == hwnd;
        let (first, last) = nc_activate_sequence(is_foreground);
        unsafe {
            SendMessageW(hwnd, WM_NCACTIVATE, first, 0);
            SendMessageW(hwnd, WM_NCACTIVATE, last, 0);
        }

        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_codes_are_stable() {
        assert_eq!(theme_code(Theme::Light), 0);
        assert_eq!(theme_code(Theme::Dark), 1);
        assert_ne!(theme_code(Theme::Light), UNKNOWN);
        assert_ne!(theme_code(Theme::Dark), UNKNOWN);
    }

    #[test]
    fn dark_flag_matches_theme() {
        assert_eq!(dark_flag(Theme::Dark), 1);
        assert_eq!(dark_flag(Theme::Light), 0);
    }

    #[test]
    fn attr_candidates_try_20_then_19() {
        // 20 = DWMWA_USE_IMMERSIVE_DARK_MODE（20H1+），19 = 1809/1903 的旧号。
        assert_eq!(ATTR_CANDIDATES, [20, 19]);
    }

    #[test]
    fn nc_activate_ends_with_real_state() {
        // 前台窗口：先 FALSE 后 TRUE（最终 TRUE，与真实状态一致）
        assert_eq!(nc_activate_sequence(true), (0, 1));
        // 后台窗口：先 TRUE 后 FALSE（最终 FALSE）
        assert_eq!(nc_activate_sequence(false), (1, 0));
        // 两条消息必须不同，否则不构成"状态翻转"，DWM 不会重画
        assert_ne!(nc_activate_sequence(true).0, nc_activate_sequence(true).1);
        assert_ne!(nc_activate_sequence(false).0, nc_activate_sequence(false).1);
    }

    #[test]
    fn diag_line_is_parseable() {
        let o = Outcome {
            hwnd: 0x1234,
            attr: 20,
            hr: 0,
            theme: Theme::Dark,
        };
        let line = diag_line(&o);
        assert!(line.contains("theme=Dark"), "{line}");
        assert!(line.contains("hwnd=0x1234"), "{line}");
        assert!(line.contains("attr=20"), "{line}");
        assert!(line.contains("hr=0x00000000"), "{line}");
        assert!(line.contains("dark=1"), "{line}");
        assert!(line.ends_with('\n'));
    }

    #[test]
    fn apply_without_window_does_not_panic() {
        // 测试进程没有本应用的窗口：只要求不 panic、不谎报成功。
        // （若同进程恰好存在带标题的顶层窗口，可能真返回 Some——也是合法结果，
        //  因此这里只断言"不 panic"，不断言返回值。）
        let _ = apply(Theme::Dark);
        let _ = apply(Theme::Light);
    }

    #[test]
    fn sync_repeated_call_is_cheap_noop_when_nothing_to_do() {
        // 无窗口时连续两次 sync 都不该 panic；有窗口时第二次应是 None（幂等）。
        let first = sync(Theme::Light);
        let second = sync(Theme::Light);
        if first.is_some() {
            assert!(second.is_none(), "同主题第二次 sync 必须直接返回 None");
        }
    }
}