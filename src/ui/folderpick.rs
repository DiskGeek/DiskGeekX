//! 原生「选择文件夹」对话框（`IFileDialog` + `FOS_PICKFOLDERS`）。
//!
//! 用户要求（2026-11-10）：在扫描下拉里补「选文件夹扫描」。
//!
//! 用 Vista+ 的 `IFileDialog` 而不是老的 `SHBrowseForFolder`：外观与资源管理器一致、
//! 支持地址栏/侧边栏记忆、可用 `SetFolder` 指定起始目录。
//!
//! 取舍：项目依赖的 `windows-sys` 未完整导出这些 COM 符号，因此这里按下标直接调
//! vtable，不引入 `windows` crate。
//! 任何失败（COM 初始化失败、用户取消、取路径失败）都返回 `None`，不 panic。

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetWindowThreadProcessId,
};

type Hr = i32;

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
    d1: u32,
    d2: u16,
    d3: u16,
    d4: [u8; 8],
}

/// `CLSID_FileOpenDialog` {DC1C5A9C-E88A-4DDE-A5A1-60F82A20AEF7}
const CLSID_FILE_OPEN_DIALOG: Guid = Guid {
    d1: 0xDC1C_5A9C,
    d2: 0xE88A,
    d3: 0x4DDE,
    d4: [0xA5, 0xA1, 0x60, 0xF8, 0x2A, 0x20, 0xAE, 0xF7],
};
/// `CLSID_FileSaveDialog` {C0B4E2F3-BA21-4773-8DBA-335EC946EB8B}
const CLSID_FILE_SAVE_DIALOG: Guid = Guid {
    d1: 0xC0B4_E2F3,
    d2: 0xBA21,
    d3: 0x4773,
    d4: [0x8D, 0xBA, 0x33, 0x5E, 0xC9, 0x46, 0xEB, 0x8B],
};
/// `IID_IFileDialog` {42F85136-DB7E-439C-85F1-E4075D135FC8}
const IID_IFILE_DIALOG: Guid = Guid {
    d1: 0x42F8_5136,
    d2: 0xDB7E,
    d3: 0x439C,
    d4: [0x85, 0xF1, 0xE4, 0x07, 0x5D, 0x13, 0x5F, 0xC8],
};
/// `IID_IShellItem` {43826D1E-E718-42EE-BC55-A1E261C37BFE}
const IID_ISHELL_ITEM: Guid = Guid {
    d1: 0x4382_6D1E,
    d2: 0xE718,
    d3: 0x42EE,
    d4: [0xBC, 0x55, 0xA1, 0xE2, 0x61, 0xC3, 0x7B, 0xFE],
};

const COINIT_APARTMENTTHREADED: u32 = 0x2;
const CLSCTX_INPROC_SERVER: u32 = 0x1;

const FOS_PICKFOLDERS: u32 = 0x0000_0020;
const FOS_FORCEFILESYSTEM: u32 = 0x0000_0040;
const FOS_PATHMUSTEXIST: u32 = 0x0000_0800;
/// 保存对话框：目标已存在时弹覆盖确认。
const FOS_OVERWRITEPROMPT: u32 = 0x0000_0002;
/// `SIGDN_FILESYSPATH`
const SIGDN_FILESYSPATH: u32 = 0x8005_8000;

/// vtable 下标（IUnknown 前 3 项所有接口一致）。
const VT_RELEASE: usize = 2;
/// `IModalWindow::Show`
const VT_SHOW: usize = 3;
/// `IFileDialog::SetOptions`
const VT_SET_OPTIONS: usize = 9;
/// `IFileDialog::GetOptions`
const VT_GET_OPTIONS: usize = 10;
/// `IFileDialog::SetFileTypes`
const VT_SET_FILE_TYPES: usize = 4;
/// `IFileDialog::SetFileName`
const VT_SET_FILE_NAME: usize = 15;
/// `IFileDialog::SetDefaultExtension`
const VT_SET_DEFAULT_EXTENSION: usize = 22;
/// `IFileDialog::SetFolder`
const VT_SET_FOLDER: usize = 12;
/// `IFileDialog::SetTitle`
const VT_SET_TITLE: usize = 17;
/// `IFileDialog::GetResult`
const VT_GET_RESULT: usize = 20;
/// `IShellItem::GetDisplayName`
const VT_GET_DISPLAY_NAME: usize = 5;

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(pv: *const core::ffi::c_void, coinit: u32) -> Hr;
    fn CoCreateInstance(
        rclsid: *const Guid,
        punk_outer: *const core::ffi::c_void,
        cls_context: u32,
        riid: *const Guid,
        ppv: *mut *mut core::ffi::c_void,
    ) -> Hr;
    fn CoTaskMemFree(p: *const core::ffi::c_void);
}

#[link(name = "shell32")]
extern "system" {
    fn SHCreateItemFromParsingName(
        path: *const u16,
        pbc: *const core::ffi::c_void,
        riid: *const Guid,
        ppv: *mut *mut core::ffi::c_void,
    ) -> Hr;
}

unsafe fn vtable_slot(obj: *mut core::ffi::c_void, n: usize) -> *const usize {
    let vtbl = *(obj as *mut *const usize);
    vtbl.add(n)
}

unsafe fn com_release(obj: *mut core::ffi::c_void) {
    if obj.is_null() {
        return;
    }
    let f: unsafe extern "system" fn(*mut core::ffi::c_void) -> u32 =
        std::mem::transmute(*vtable_slot(obj, VT_RELEASE));
    f(obj);
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn our_hwnd() -> HWND {
    let title = wide(&crate::brand::app_title());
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

/// 弹出「选择文件夹」对话框并返回绝对路径；取消或失败返回 `None`。
///
/// `initial` 为起始目录（例如当前扫描根），不存在时忽略。
pub fn pick_folder(title: &str, initial: Option<&str>) -> Option<String> {
    unsafe {
        // 已初始化过会返回 S_FALSE 或 RPC_E_CHANGED_MODE，均可继续。
        let _ = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED);

        let mut pdlg: *mut core::ffi::c_void = std::ptr::null_mut();
        let hr = CoCreateInstance(
            &CLSID_FILE_OPEN_DIALOG,
            std::ptr::null(),
            CLSCTX_INPROC_SERVER,
            &IID_IFILE_DIALOG,
            &mut pdlg,
        );
        if hr < 0 || pdlg.is_null() {
            return None;
        }

        // 选项：只允许选文件夹、必须是文件系统路径且存在。
        let get_options: unsafe extern "system" fn(*mut core::ffi::c_void, *mut u32) -> Hr =
            std::mem::transmute(*vtable_slot(pdlg, VT_GET_OPTIONS));
        let set_options: unsafe extern "system" fn(*mut core::ffi::c_void, u32) -> Hr =
            std::mem::transmute(*vtable_slot(pdlg, VT_SET_OPTIONS));
        let mut opts = 0u32;
        if get_options(pdlg, &mut opts) >= 0 {
            let _ = set_options(
                pdlg,
                opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST,
            );
        }

        let title_w = wide(title);
        let set_title: unsafe extern "system" fn(*mut core::ffi::c_void, *const u16) -> Hr =
            std::mem::transmute(*vtable_slot(pdlg, VT_SET_TITLE));
        let _ = set_title(pdlg, title_w.as_ptr());

        // 起始目录（失败则用对话框默认位置）。
        if let Some(init) = initial.filter(|s| !s.is_empty()) {
            let init_w = wide(init);
            let mut psi: *mut core::ffi::c_void = std::ptr::null_mut();
            let hr = SHCreateItemFromParsingName(
                init_w.as_ptr(),
                std::ptr::null(),
                &IID_ISHELL_ITEM,
                &mut psi,
            );
            if hr >= 0 && !psi.is_null() {
                let set_folder: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut core::ffi::c_void,
                ) -> Hr = std::mem::transmute(*vtable_slot(pdlg, VT_SET_FOLDER));
                let _ = set_folder(pdlg, psi);
                com_release(psi);
            }
        }

        let show: unsafe extern "system" fn(*mut core::ffi::c_void, HWND) -> Hr =
            std::mem::transmute(*vtable_slot(pdlg, VT_SHOW));
        let hr = show(pdlg, our_hwnd());
        // S_OK = 0；S_FALSE = 1 表示用户取消。
        if hr != 0 {
            com_release(pdlg);
            return None;
        }

        let mut psi: *mut core::ffi::c_void = std::ptr::null_mut();
        let get_result: unsafe extern "system" fn(
            *mut core::ffi::c_void,
            *mut *mut core::ffi::c_void,
        ) -> Hr = std::mem::transmute(*vtable_slot(pdlg, VT_GET_RESULT));
        let hr = get_result(pdlg, &mut psi);
        if hr < 0 || psi.is_null() {
            com_release(pdlg);
            return None;
        }

        let mut pw: *mut u16 = std::ptr::null_mut();
        let get_name: unsafe extern "system" fn(
            *mut core::ffi::c_void,
            u32,
            *mut *mut u16,
        ) -> Hr = std::mem::transmute(*vtable_slot(psi, VT_GET_DISPLAY_NAME));
        let hr = get_name(psi, SIGDN_FILESYSPATH, &mut pw);
        let mut out = None;
        if hr >= 0 && !pw.is_null() {
            let mut len = 0usize;
            while *pw.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(pw, len);
            out = Some(String::from_utf16_lossy(slice));
            CoTaskMemFree(pw as *const core::ffi::c_void);
        }
        com_release(psi);
        com_release(pdlg);
        out
    }
}

/// 把「选择文件夹」返回的路径规范成扫描目标。
///
/// - 去掉末尾多余分隔符（但保留根，如 `C:\`）；
/// - `C:` → `C:\`；
/// - 统一使用 `\`。
pub fn normalize_folder_target(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let unified = trimmed.replace('/', "\\");
    // 盘符根：`C:` 或 `C:\` 都规范为 `C:\`
    let bytes: Vec<char> = unified.chars().collect();
    if bytes.len() == 2 && bytes[1] == ':' && bytes[0].is_ascii_alphabetic() {
        return format!("{}:\\", bytes[0].to_ascii_uppercase());
    }
    let root_like = unified.len() == 3
        && bytes[1] == ':'
        && bytes[2] == '\\'
        && bytes[0].is_ascii_alphabetic();
    if root_like {
        return format!("{}:\\", bytes[0].to_ascii_uppercase());
    }
    let stripped = unified.trim_end_matches('\\');
    if stripped.is_empty() {
        unified
    } else {
        stripped.to_string()
    }
}

/// 保存对话框里文件类型筛选的描述（`COMDLG_FILTERSPEC`）。
#[repr(C)]
struct ComdlgFilterSpec {
    name: *const u16,
    spec: *const u16,
}

/// 弹出原生「另存为」对话框，返回用户选择的**完整文件路径**；取消或失败返回 `None`。
///
/// - `default_dir`：起始目录（不存在时忽略，退回系统默认位置）；
/// - `default_name`：预填文件名；
/// - `ext`：默认扩展名（如 `csv`），用户没写后缀时自动补。
///
/// 覆盖同名文件由系统对话框负责确认（`FOS_OVERWRITEPROMPT`）。
pub fn save_file(
    title: &str,
    default_dir: Option<&str>,
    default_name: &str,
    ext: &str,
) -> Option<String> {
    unsafe {
        let _ = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED);

        let mut pdlg: *mut core::ffi::c_void = std::ptr::null_mut();
        let hr = CoCreateInstance(
            &CLSID_FILE_SAVE_DIALOG,
            std::ptr::null(),
            CLSCTX_INPROC_SERVER,
            &IID_IFILE_DIALOG,
            &mut pdlg,
        );
        if hr < 0 || pdlg.is_null() {
            return None;
        }

        // 选项：必须是文件系统路径且父目录存在；覆盖同名时提示。
        let get_options: unsafe extern "system" fn(*mut core::ffi::c_void, *mut u32) -> Hr =
            std::mem::transmute(*vtable_slot(pdlg, VT_GET_OPTIONS));
        let set_options: unsafe extern "system" fn(*mut core::ffi::c_void, u32) -> Hr =
            std::mem::transmute(*vtable_slot(pdlg, VT_SET_OPTIONS));
        let mut opts = 0u32;
        if get_options(pdlg, &mut opts) >= 0 {
            let _ = set_options(
                pdlg,
                opts | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_OVERWRITEPROMPT,
            );
        }

        // 文件类型筛选（失败不影响主流程）。
        let ext = ext.trim_start_matches('.');
        if !ext.is_empty() {
            let type_name = wide(&crate::tf!(crate::i18n::Key::ExtFiles, ext = ext));
            let type_spec = wide(&format!("*.{ext}"));
            let specs = [ComdlgFilterSpec {
                name: type_name.as_ptr(),
                spec: type_spec.as_ptr(),
            }];
            let set_types: unsafe extern "system" fn(
                *mut core::ffi::c_void,
                u32,
                *const ComdlgFilterSpec,
            ) -> Hr = std::mem::transmute(*vtable_slot(pdlg, VT_SET_FILE_TYPES));
            let _ = set_types(pdlg, 1, specs.as_ptr());

            let ext_w = wide(ext);
            let set_ext: unsafe extern "system" fn(*mut core::ffi::c_void, *const u16) -> Hr =
                std::mem::transmute(*vtable_slot(pdlg, VT_SET_DEFAULT_EXTENSION));
            let _ = set_ext(pdlg, ext_w.as_ptr());
        }

        // 预填文件名。
        let name_w = wide(default_name);
        let set_name: unsafe extern "system" fn(*mut core::ffi::c_void, *const u16) -> Hr =
            std::mem::transmute(*vtable_slot(pdlg, VT_SET_FILE_NAME));
        let _ = set_name(pdlg, name_w.as_ptr());

        let title_w = wide(title);
        let set_title: unsafe extern "system" fn(*mut core::ffi::c_void, *const u16) -> Hr =
            std::mem::transmute(*vtable_slot(pdlg, VT_SET_TITLE));
        let _ = set_title(pdlg, title_w.as_ptr());

        // 起始目录。
        if let Some(init) = default_dir.filter(|s| !s.is_empty()) {
            let init_w = wide(init);
            let mut psi: *mut core::ffi::c_void = std::ptr::null_mut();
            let hr = SHCreateItemFromParsingName(
                init_w.as_ptr(),
                std::ptr::null(),
                &IID_ISHELL_ITEM,
                &mut psi,
            );
            if hr >= 0 && !psi.is_null() {
                let set_folder: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut core::ffi::c_void,
                ) -> Hr = std::mem::transmute(*vtable_slot(pdlg, VT_SET_FOLDER));
                let _ = set_folder(pdlg, psi);
                com_release(psi);
            }
        }

        let show: unsafe extern "system" fn(*mut core::ffi::c_void, HWND) -> Hr =
            std::mem::transmute(*vtable_slot(pdlg, VT_SHOW));
        let hr = show(pdlg, our_hwnd());
        if hr != 0 {
            com_release(pdlg);
            return None; // 取消（S_FALSE=1）或失败
        }

        let mut psi: *mut core::ffi::c_void = std::ptr::null_mut();
        let get_result: unsafe extern "system" fn(
            *mut core::ffi::c_void,
            *mut *mut core::ffi::c_void,
        ) -> Hr = std::mem::transmute(*vtable_slot(pdlg, VT_GET_RESULT));
        let hr = get_result(pdlg, &mut psi);
        if hr < 0 || psi.is_null() {
            com_release(pdlg);
            return None;
        }

        let mut pw: *mut u16 = std::ptr::null_mut();
        let get_name: unsafe extern "system" fn(
            *mut core::ffi::c_void,
            u32,
            *mut *mut u16,
        ) -> Hr = std::mem::transmute(*vtable_slot(psi, VT_GET_DISPLAY_NAME));
        let hr = get_name(psi, SIGDN_FILESYSPATH, &mut pw);
        let mut out = None;
        if hr >= 0 && !pw.is_null() {
            let mut len = 0usize;
            while *pw.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(pw, len);
            out = Some(ensure_extension(
                &String::from_utf16_lossy(slice),
                ext,
            ));
            CoTaskMemFree(pw as *const core::ffi::c_void);
        }
        com_release(psi);
        com_release(pdlg);
        out
    }
}

/// 若路径没有以 `.<ext>` 结尾则补上（大小写不敏感）。
pub fn ensure_extension(path: &str, ext: &str) -> String {
    let ext = ext.trim_start_matches('.');
    if ext.is_empty() {
        return path.to_string();
    }
    let lower = path.to_ascii_lowercase();
    let suffix = format!(".{}", ext.to_ascii_lowercase());
    if lower.ends_with(&suffix) {
        path.to_string()
    } else {
        format!("{path}.{ext}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_drive_root_forms() {
        assert_eq!(normalize_folder_target("c:"), "C:\\");
        assert_eq!(normalize_folder_target("D:\\"), "D:\\");
        assert_eq!(normalize_folder_target("E:/"), "E:\\");
    }

    #[test]
    fn strips_trailing_separators_but_keeps_path() {
        assert_eq!(normalize_folder_target("D:\\Work\\"), "D:\\Work");
        assert_eq!(normalize_folder_target("D:\\Work\\\\"), "D:\\Work");
        assert_eq!(normalize_folder_target("D:/Work/sub"), "D:\\Work\\sub");
    }

    #[test]
    fn ensure_extension_cases() {
        assert_eq!(ensure_extension("C:\\a\\x", "csv"), "C:\\a\\x.csv");
        assert_eq!(ensure_extension("C:\\a\\x.csv", "csv"), "C:\\a\\x.csv");
        assert_eq!(ensure_extension("C:\\a\\x.CSV", "csv"), "C:\\a\\x.CSV");
        assert_eq!(ensure_extension("C:\\a\\v1.2.out", "json"), "C:\\a\\v1.2.out.json");
        assert_eq!(ensure_extension("C:\\a\\y.json", "json"), "C:\\a\\y.json");
        assert_eq!(ensure_extension("C:\\a\\z", ".csv"), "C:\\a\\z.csv");
    }

    #[test]
    fn empty_input_yields_empty() {
        assert_eq!(normalize_folder_target("   "), "");
        assert_eq!(normalize_folder_target(""), "");
    }
}