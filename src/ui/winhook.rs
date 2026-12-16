//! 标题栏图标 → 返回首页。
//!
//! 用户要求（2026-11-09 第二轮方案）：「点击标题栏的图标返回 Home」。
//!
//! 本项目**不自绘标题栏**（保留 Windows 系统边框，见 `ui/mod.rs`），
//! 所以"标题栏图标"就是系统绘制在左上角的那个应用图标。点击它原本会弹出窗口系统菜单
//! （还原/移动/大小/最小化/最大化/关闭），这里通过**子类化窗口过程**把它改成"返回首页"：
//!
//! - `WM_NCLBUTTONDOWN` + `wParam == HTSYSMENU`：吞掉该消息并置位请求标志；
//! - 其余消息一律转发给原窗口过程，不改变任何默认行为。
//!
//! 失败容忍：找不到窗口、子类化失败都只返回 `false`，按钮行为退回系统默认，绝不 panic。

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, FindWindowW, GetWindowThreadProcessId, SetWindowLongPtrW, GWLP_WNDPROC,
};

/// 命中标题栏图标时置位，由 UI 帧循环取走。
static HOME_REQUESTED: AtomicBool = AtomicBool::new(false);
/// 是否已安装钩子（只装一次）。
static INSTALLED: AtomicBool = AtomicBool::new(false);
/// 本进程主窗口句柄（安装钩子时缓存；窗口标题运行期可能变化，不能每次按标题重找）。
static OUR_HWND: AtomicUsize = AtomicUsize::new(0);

type WndProc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

const WM_NCLBUTTONDOWN: u32 = 0x00A1;
const HTSYSMENU: usize = 3;

/// 原窗口过程地址（子类化时保存）。用 `usize` 存放以避免 static 里的裸指针类型问题。
static mut OLD_PROC: usize = 0;

unsafe extern "system" fn hook(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_NCLBUTTONDOWN && wparam == HTSYSMENU {
        // 点击左上角图标：不弹系统菜单，改为请求回首页。
        HOME_REQUESTED.store(true, Ordering::SeqCst);
        return 0;
    }
    let old = OLD_PROC;
    if old != 0 {
        let f: WndProc = std::mem::transmute(old);
        f(hwnd, msg, wparam, lparam)
    } else {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

/// 安装钩子（幂等）。返回是否安装成功。
pub fn install() -> bool {
    if INSTALLED.load(Ordering::SeqCst) {
        return true;
    }
    let hwnd = our_hwnd();
    if hwnd.is_null() {
        return false;
    }
    unsafe {
        let hook_addr: usize = hook as *const () as usize;
        let old = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, hook_addr as isize);
        if old == 0 {
            return false;
        }
        OLD_PROC = old as usize;
    }
    OUR_HWND.store(hwnd as usize, Ordering::SeqCst);
    INSTALLED.store(true, Ordering::SeqCst);
    true
}

/// 取走"点击了标题栏图标"的信号（取走即清零）。
pub fn take_home_requested() -> bool {
    HOME_REQUESTED.swap(false, Ordering::SeqCst)
}

/// 找本进程的主窗口（按标题 + 进程号双重校验，避免抓到别的窗口）。
///
/// 标题必须与 `main.rs` 实际设置的**完全一致**（`FindWindowW` 是精确匹配），
/// 因此统一从 [`crate::brand::app_title`] 取，禁止写死字面量。
pub(crate) fn our_hwnd() -> HWND {
    let cached = OUR_HWND.load(Ordering::SeqCst);
    if cached != 0 {
        return cached as HWND;
    }
    let title: Vec<u16> = crate::brand::app_title()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let hwnd = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
    if hwnd.is_null() {
        return std::ptr::null_mut();
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    if pid == std::process::id() {
        hwnd
    } else {
        std::ptr::null_mut()
    }
}

/// 仅供测试：确认未安装时不会误报请求。
pub fn peek_requested() -> bool {
    HOME_REQUESTED.load(Ordering::SeqCst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn take_clears_flag() {
        HOME_REQUESTED.store(true, Ordering::SeqCst);
        assert!(take_home_requested(), "首次应取到 true");
        assert!(!take_home_requested(), "取走后应变为 false");
    }

    #[test]
    fn default_state_has_no_request() {
        HOME_REQUESTED.store(false, Ordering::SeqCst);
        assert!(!peek_requested());
    }
}
