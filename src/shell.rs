//! Windows Shell 集成：回收站删除、原生右键菜单、确认对话框。
//!
//! # 边界
//! 本模块只由**界面层在用户显式操作后**调用（右键「删除到回收站」「更多 Windows 命令」）。
//! CLI / Agent 契约仍是纯只读，不经过这里。
//!
//! # 失败策略
//! 所有 Win32 调用失败都转成可读错误，绝不 panic；删除在专用线程执行，不阻塞界面。

use crossbeam_channel::Receiver;
use std::path::Path;

/// 删除操作的结果（`Err` 携带 Windows 错误码）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeleteOutcome {
    /// 已移入回收站。
    Deleted,
    /// 用户在 Shell 的二次警告里取消（例如目标太大、无法放入回收站）。
    Cancelled,
    /// 目标不存在或已经被移走。
    NotFound,
}

/// 删除结果通道：后台线程完成后发送一次。
pub type DeleteResult = Result<DeleteOutcome, u32>;

/// 校验待删除路径：必须是绝对路径，且不能是卷根（如 `C:\`）。
pub fn validate_delete_path(path: &Path) -> Result<(), &'static str> {
    if !path.is_absolute() {
        return Err("expected an absolute path");
    }
    let s = path.to_string_lossy();
    let trimmed = s.trim_end_matches(['\\', '/']);
    if trimmed.len() == 2 && trimmed.as_bytes().get(1) == Some(&b':') {
        return Err("volume root cannot be deleted");
    }
    Ok(())
}

/// 这些 Shell 谓词（canonical verb）会改动文件系统，执行后应重新扫描。
///
/// 属性 / 打开 / 打印 / 复制 / 剪切都不会修改源条目，因此不触发重扫。
pub fn verb_changes_filesystem(verb: &str) -> bool {
    const MUTATING: &[&str] = &[
        "delete", "rename", "move", "copyto", "moveto", "link", "new", "paste", "sendto", "cutto",
    ];
    MUTATING.iter().any(|v| verb.eq_ignore_ascii_case(v))
}

// ---------------------------------------------------------------------------
// 确认对话框
// ---------------------------------------------------------------------------

/// 弹出原生「是 / 否」确认框；只有用户明确点是才返回 `true`。
///
/// `owner` 传窗口句柄（`HWND as usize`），0 表示无属主。
pub fn confirm(owner: usize, title: &str, text: &str) -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_YESNO,
        };

        let text: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let title: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: 两个字符串都以 NUL 结尾，且在调用期间有效；owner 为 0 时是合法无属主对话框。
        let answer = unsafe {
            MessageBoxW(
                owner as *mut std::ffi::c_void,
                text.as_ptr(),
                title.as_ptr(),
                MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
            )
        };
        answer == IDYES
    }
    #[cfg(not(windows))]
    {
        let _ = (owner, title, text);
        false
    }
}

// ---------------------------------------------------------------------------
// 回收站删除
// ---------------------------------------------------------------------------

/// 在后台线程把 `path` 移入回收站；返回结果通道（界面每帧轮询）。
///
/// 删除前先校验路径；目标不存在会直接得到 [`DeleteOutcome::NotFound`]。
pub fn start_delete(path: String, ctx: egui::Context) -> std::io::Result<Receiver<DeleteResult>> {
    if validate_delete_path(Path::new(&path)).is_err() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "path cannot be deleted",
        ));
    }
    let (tx, rx) = crossbeam_channel::bounded(1);
    std::thread::Builder::new()
        .name("recycle-delete".into())
        .spawn(move || {
            let result = delete_to_recycle_bin(Path::new(&path));
            let _ = tx.send(result);
            ctx.request_repaint();
        })?;
    Ok(rx)
}

/// 删除实现：`SHFileOperationW(FO_DELETE | FOF_ALLOWUNDO)`，带「无法进回收站时警告」。
///
/// 不使用 `FOF_NOCONFIRMATION`：若目标太大无法放入回收站，Shell 仍会警告用户，
/// 避免「以为可还原、实际被永久删除」。
#[cfg(windows)]
fn delete_to_recycle_bin(path: &Path) -> DeleteResult {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{
        SHFileOperationW, FOF_ALLOWUNDO, FOF_SILENT, FOF_WANTNUKEWARNING, FO_DELETE,
        SHFILEOPSTRUCTW,
    };

    if validate_delete_path(path).is_err() {
        return Err(2); // ERROR_FILE_NOT_FOUND：调用方已做校验，这里只是兜底
    }
    match std::fs::symlink_metadata(path) {
        Ok(_) => {}
        Err(e) => {
            return match e.kind() {
                std::io::ErrorKind::NotFound => Ok(DeleteOutcome::NotFound),
                _ => Err(e.raw_os_error().unwrap_or(5) as u32),
            }
        }
    }

    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err(2);
    }
    // pFrom 必须是双 NUL 结尾的路径列表。
    wide.push(0);
    wide.push(0);

    let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    op.wFunc = FO_DELETE;
    op.pFrom = wide.as_ptr();
    op.fFlags = (FOF_ALLOWUNDO | FOF_SILENT | FOF_WANTNUKEWARNING) as u16;

    // SAFETY: `op` 字段齐全，pFrom 指向的双 NUL 缓冲在调用期间有效。
    let rc = unsafe { SHFileOperationW(&mut op) };
    if rc == 0 {
        if op.fAnyOperationsAborted != 0 {
            return Ok(DeleteOutcome::Cancelled);
        }
        return Ok(DeleteOutcome::Deleted);
    }
    match rc {
        2 | 3 => Ok(DeleteOutcome::NotFound),
        1223 => Ok(DeleteOutcome::Cancelled),
        other => Err(other as u32),
    }
}

#[cfg(not(windows))]
fn delete_to_recycle_bin(_path: &Path) -> DeleteResult {
    Err(1)
}

// ---------------------------------------------------------------------------
// 原生 Shell 右键菜单
// ---------------------------------------------------------------------------

/// 在鼠标位置弹出该条目的**原生 Windows 右键菜单**，并执行用户选择的命令。
///
/// 返回值：
/// - `Ok(None)`：用户关闭了菜单，没有执行命令；
/// - `Ok(Some(verb))`：执行的命令名（canonical verb，可能是空字符串）；
/// - `Err(msg)`：Shell 调用失败。
///
/// 该调用是**阻塞**的（`TrackPopupMenuEx` 自带模态消息循环），与资源管理器一致。
/// 必须在 UI 线程调用。
pub fn show_shell_menu(owner: usize, path: &str) -> Result<Option<String>, String> {
    #[cfg(windows)]
    {
        show_shell_menu_windows(owner, path)
    }
    #[cfg(not(windows))]
    {
        let _ = (owner, path);
        Err("Windows Shell menu requires Windows".to_string())
    }
}

#[cfg(windows)]
fn show_shell_menu_windows(owner: usize, path: &str) -> Result<Option<String>, String> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;

    use windows_sys::core::GUID;
    use windows_sys::Win32::Foundation::{HWND, POINT};
    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED,
    };
    use windows_sys::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows_sys::Win32::UI::Shell::{
        SHBindToParent, SHParseDisplayName, CMF_NORMAL, CMINVOKECOMMANDINFO, GCS_VERBW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreatePopupMenu, DestroyMenu, GetCursorPos, PostMessageW, SetForegroundWindow,
        TrackPopupMenuEx, HMENU, SW_SHOWNORMAL, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_NULL,
    };

    if !Path::new(path).is_absolute() {
        return Err("expected an absolute path".to_string());
    }
    let mut wide: Vec<u16> = std::ffi::OsStr::new(path).encode_wide().collect();
    if wide.contains(&0) {
        return Err("path contains a NUL".to_string());
    }
    wide.push(0);

    // COM 可能已被 winit/eframe 初始化；RPC_E_CHANGED_MODE 时继续使用当前套间。
    struct ComApartment(bool);
    impl Drop for ComApartment {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: 只有本线程初始化成功时才配对反初始化。
                unsafe { CoUninitialize() };
            }
        }
    }
    // SAFETY: 在 UI 线程初始化 STA；返回值只用于决定是否反初始化。
    let hr = unsafe { CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32) };
    let _apartment = ComApartment(hr >= 0);

    // SAFETY: wide 是有效的 NUL 结尾绝对路径。
    let mut abs: *mut ITEMIDLIST = ptr::null_mut();
    let hr =
        unsafe { SHParseDisplayName(wide.as_ptr(), ptr::null_mut(), &mut abs, 0, ptr::null_mut()) };
    if hr < 0 || abs.is_null() {
        return Err(format!("SHParseDisplayName failed (0x{:08X})", hr as u32));
    }
    struct Pidl(*mut ITEMIDLIST);
    impl Drop for Pidl {
        fn drop(&mut self) {
            // SAFETY: 由 SHParseDisplayName 分配，只释放一次。
            unsafe { CoTaskMemFree(self.0.cast()) };
        }
    }
    let abs = Pidl(abs);

    // 手写 COM vtable：windows-sys 只提供函数/结构体，不生成 COM 接口方法。
    #[repr(C)]
    struct IShellFolder {
        vtbl: *const IShellFolderVtbl,
    }
    #[repr(C)]
    struct IShellFolderVtbl {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        parse_display_name: unsafe extern "system" fn() -> i32,
        enum_objects: unsafe extern "system" fn() -> i32,
        bind_to_object: unsafe extern "system" fn() -> i32,
        bind_to_storage: unsafe extern "system" fn() -> i32,
        compare_ids: unsafe extern "system" fn() -> i32,
        create_view_object: unsafe extern "system" fn() -> i32,
        get_attributes_of: unsafe extern "system" fn() -> i32,
        get_ui_object_of: unsafe extern "system" fn(
            *mut c_void,
            HWND,
            u32,
            *const *const ITEMIDLIST,
            *const GUID,
            *mut u32,
            *mut *mut c_void,
        ) -> i32,
        get_display_name_of: unsafe extern "system" fn() -> i32,
        set_name_of: unsafe extern "system" fn() -> i32,
    }

    #[repr(C)]
    struct IContextMenu {
        vtbl: *const IContextMenuVtbl,
    }
    #[repr(C)]
    struct IContextMenuVtbl {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        query_context_menu:
            unsafe extern "system" fn(*mut c_void, HMENU, u32, u32, u32, u32) -> i32,
        invoke_command: unsafe extern "system" fn(*mut c_void, *const CMINVOKECOMMANDINFO) -> i32,
        get_command_string: unsafe extern "system" fn(*mut c_void, usize, u32, *mut u8, u32) -> i32,
    }

    const IID_ISHELLFOLDER: GUID = GUID::from_u128(0x000214E6_0000_0000_C000_000000000046);
    const IID_ICONTEXTMENU: GUID = GUID::from_u128(0x000214E4_0000_0000_C000_000000000046);

    let hwnd = owner as HWND;
    if hwnd.is_null() {
        return Err("main window not found".to_string());
    }
    let mut psf: *mut c_void = ptr::null_mut();
    let mut child: *mut ITEMIDLIST = ptr::null_mut();
    // SAFETY: abs 是有效的绝对 PIDL；输出指针可写。
    let hr = unsafe { SHBindToParent(abs.0, &IID_ISHELLFOLDER, &mut psf, &mut child) };
    if hr < 0 || psf.is_null() || child.is_null() {
        return Err(format!("SHBindToParent failed (0x{:08X})", hr as u32));
    }
    struct ShellFolder(*mut c_void);
    impl Drop for ShellFolder {
        fn drop(&mut self) {
            // SAFETY: psf 是有效的 IShellFolder；Release 是 vtable 第 3 项。
            unsafe {
                let vtbl = (*(self.0 as *const IShellFolder)).vtbl;
                ((*vtbl).release)(self.0);
            }
        }
    }
    let folder = ShellFolder(psf);

    let mut pcm: *mut c_void = ptr::null_mut();
    let mut attrs: u32 = 0;
    let child_list = [child as *const ITEMIDLIST];
    // SAFETY: folder 有效，child_list 含 1 个 PIDL，riid 指向 IContextMenu 的 IID。
    let hr = unsafe {
        let vtbl = (*(folder.0 as *const IShellFolder)).vtbl;
        ((*vtbl).get_ui_object_of)(
            folder.0,
            hwnd,
            1,
            child_list.as_ptr(),
            &IID_ICONTEXTMENU,
            &mut attrs,
            &mut pcm,
        )
    };
    if hr < 0 || pcm.is_null() {
        return Err(format!("GetUIObjectOf failed (0x{:08X})", hr as u32));
    }
    struct ContextMenu(*mut c_void);
    impl Drop for ContextMenu {
        fn drop(&mut self) {
            // SAFETY: pcm 是有效的 IContextMenu；Release 是 vtable 第 3 项。
            unsafe {
                let vtbl = (*(self.0 as *const IContextMenu)).vtbl;
                ((*vtbl).release)(self.0);
            }
        }
    }
    let context_menu = ContextMenu(pcm);

    // SAFETY: CreatePopupMenu 返回新菜单；失败返回空指针。
    let menu = unsafe { CreatePopupMenu() };
    if menu.is_null() {
        return Err("CreatePopupMenu failed".to_string());
    }
    struct PopupMenu(HMENU);
    impl Drop for PopupMenu {
        fn drop(&mut self) {
            // SAFETY: 菜单由 CreatePopupMenu 创建，只销毁一次。
            unsafe {
                DestroyMenu(self.0);
            }
        }
    }
    let menu = PopupMenu(menu);

    const ID_FIRST: u32 = 1;
    // SAFETY: context_menu/menu 有效；idCmdLast 为 Shell 允许的上限。
    let hr = unsafe {
        let vtbl = (*(context_menu.0 as *const IContextMenu)).vtbl;
        ((*vtbl).query_context_menu)(context_menu.0, menu.0, 0, ID_FIRST, 0x7FFF, CMF_NORMAL)
    };
    if hr < 0 {
        return Err(format!("QueryContextMenu failed (0x{:08X})", hr as u32));
    }

    if !hwnd.is_null() {
        // SAFETY: hwnd 是本进程主窗口；置前保证点菜单外部能正常关闭。
        unsafe {
            SetForegroundWindow(hwnd);
        }
    }
    let mut pt = POINT { x: 0, y: 0 };
    // SAFETY: pt 可写；失败时退回 (0,0) 只影响菜单位置。
    unsafe {
        GetCursorPos(&mut pt);
    }
    // SAFETY: 菜单已填充；TPM_RETURNCMD 让返回值就是命令 id。
    let cmd = unsafe {
        TrackPopupMenuEx(
            menu.0,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            hwnd,
            ptr::null(),
        )
    } as i32;
    if !hwnd.is_null() {
        // SAFETY: 让菜单关闭后的点击能落到本窗口（资源管理器同样的收尾）。
        unsafe {
            PostMessageW(hwnd, WM_NULL, 0, 0);
        }
    }
    if cmd <= 0 {
        return Ok(None);
    }
    let offset = (cmd as u32).wrapping_sub(ID_FIRST);
    if offset >= 0x8000 {
        return Ok(None);
    }

    // 先查询 canonical verb（用于决定是否重扫），查询失败不影响执行命令。
    let mut verb_buf = [0u16; 260];
    // SAFETY: 缓冲区长度与传入的 cchMax 一致，类型按 GCS_VERBW 解释为 WCHAR。
    let hr = unsafe {
        let vtbl = (*(context_menu.0 as *const IContextMenu)).vtbl;
        ((*vtbl).get_command_string)(
            context_menu.0,
            offset as usize,
            GCS_VERBW,
            verb_buf.as_mut_ptr().cast(),
            verb_buf.len() as u32,
        )
    };
    let verb = if hr >= 0 {
        let len = verb_buf.iter().position(|c| *c == 0).unwrap_or(0);
        Some(String::from_utf16_lossy(&verb_buf[..len]))
    } else {
        Some(String::new())
    };

    let mut info: CMINVOKECOMMANDINFO = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32;
    info.hwnd = hwnd;
    // MAKEINTRESOURCEA(offset)：低 16 位是命令偏移，高位必须为 0。
    info.lpVerb = (offset & 0xFFFF) as usize as *const u8;
    info.nShow = SW_SHOWNORMAL;
    // SAFETY: info 字段合法；Shell 同步执行所选命令（部分命令内部异步，界面会再重扫）。
    let hr = unsafe {
        let vtbl = (*(context_menu.0 as *const IContextMenu)).vtbl;
        ((*vtbl).invoke_command)(context_menu.0, &info)
    };
    if hr < 0 {
        return Err(format!("InvokeCommand failed (0x{:08X})", hr as u32));
    }
    Ok(verb)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_delete_path_rejects_relative_and_volume_root() {
        assert!(validate_delete_path(Path::new(r"C:\Windows\Temp\x.tmp")).is_ok());
        assert!(validate_delete_path(Path::new(r"C:\")).is_err());
        assert!(validate_delete_path(Path::new("C:")).is_err());
        assert!(validate_delete_path(Path::new(r"relative\a.txt")).is_err());
    }

    #[test]
    fn filesystem_mutating_verbs_are_recognized() {
        assert!(verb_changes_filesystem("delete"));
        assert!(verb_changes_filesystem("RENAME"));
        assert!(verb_changes_filesystem("move"));
        assert!(!verb_changes_filesystem("properties"));
        assert!(!verb_changes_filesystem("open"));
        assert!(!verb_changes_filesystem(""));
    }

    #[test]
    fn delete_worker_reports_missing_target_without_touching_disk() {
        let dir = std::env::temp_dir().join(format!(
            "spacelens-delete-missing-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let result = delete_to_recycle_bin(&dir);
        assert_eq!(result, Ok(DeleteOutcome::NotFound));
    }

    #[test]
    fn delete_worker_rejects_volume_root() {
        assert!(delete_to_recycle_bin(Path::new(r"C:\")).is_err());
    }

    /// 真实调用一次 Shell：临时文件必须被移出原位置（进回收站，可还原）。
    #[cfg(windows)]
    #[test]
    fn delete_worker_moves_temp_file_to_recycle_bin() {
        let path = std::env::temp_dir().join(format!(
            "spacelens-recycle-{}-{}.txt",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::write(&path, b"spacelens recycle bin test").expect("写临时文件");
        let result = delete_to_recycle_bin(&path);
        if result != Ok(DeleteOutcome::Deleted) {
            let _ = std::fs::remove_file(&path);
        }
        assert_eq!(result, Ok(DeleteOutcome::Deleted), "应成功移入回收站");
        assert!(!path.exists(), "文件必须已从原位置移走");
    }
}
