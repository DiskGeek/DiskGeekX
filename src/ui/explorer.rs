//! 通过 Shell 项标识在资源管理器中选择文件或目录。

use std::{io, path::Path};

pub(super) type RevealResult = io::Result<String>;

pub(super) fn start(
    mut path: String,
    ctx: egui::Context,
) -> io::Result<crossbeam_channel::Receiver<RevealResult>> {
    // 扫描根可能以裸盘符保存，定位时按卷根处理。
    if matches!(path.as_bytes(), [letter, b':'] if letter.is_ascii_alphabetic()) {
        path.push('\\');
    }
    let (tx, rx) = crossbeam_channel::bounded(1);
    // Shell 解析可能等待网络路径，放在专用线程避免阻塞界面。
    std::thread::Builder::new()
        .name("explorer-reveal".into())
        .spawn(move || {
            let result = reveal(Path::new(&path)).map(|()| path);
            let _ = tx.send(result);
            ctx.request_repaint();
        })?;
    Ok(rx)
}

#[cfg(windows)]
fn reveal(path: &Path) -> io::Result<()> {
    use std::{os::windows::ffi::OsStrExt, ptr};
    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED,
    };
    use windows_sys::Win32::UI::Shell::{
        Common::ITEMIDLIST, SHOpenFolderAndSelectItems, SHParseDisplayName,
    };

    // 扫描之后已删除或移动的项应返回错误。路径限定为绝对文件系统路径。
    if !path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Expected an absolute path",
        ));
    }
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Path contains a NUL"));
    }
    wide.push(0);
    std::fs::symlink_metadata(path)?;

    struct ComApartment;
    impl Drop for ComApartment {
        fn drop(&mut self) {
            // SAFETY: 构造前同一线程成功初始化了 COM。
            unsafe { CoUninitialize() };
        }
    }
    struct ShellItem(*mut ITEMIDLIST);
    impl Drop for ShellItem {
        fn drop(&mut self) {
            // SAFETY: 指针由 SHParseDisplayName 分配，或仍为空。
            unsafe { CoTaskMemFree(self.0.cast()) };
        }
    }

    // SAFETY: 专用线程初始化 STA，COM 生命周期覆盖两个 Shell 调用。
    hresult(unsafe { CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32) })?;
    let _apartment = ComApartment;
    let mut item = ShellItem(ptr::null_mut());
    // SAFETY: wide 是有效的 NUL 结尾字符串，item.0 是可写的输出指针。
    hresult(unsafe {
        SHParseDisplayName(wide.as_ptr(), ptr::null_mut(), &mut item.0, 0, ptr::null_mut())
    })?;
    if item.0.is_null() {
        return Err(io::Error::other("Shell did not return an item identifier"));
    }
    // SAFETY: cidl=0 时第一个参数是待选择项的绝对 PIDL，apidl 必须为空。
    hresult(unsafe { SHOpenFolderAndSelectItems(item.0, 0, ptr::null(), 0) })
}

#[cfg(windows)]
fn hresult(hr: i32) -> io::Result<()> {
    if hr >= 0 {
        return Ok(());
    }
    // FACILITY_WIN32 的 HRESULT 包含原始 Win32 错误码。
    if (hr as u32) >> 16 == 0x8007 {
        return Err(io::Error::from_raw_os_error(hr & 0xffff));
    }
    Err(io::Error::other(format!("HRESULT 0x{:08X}", hr as u32)))
}

#[cfg(not(windows))]
fn reveal(_path: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "File Explorer requires Windows",
    ))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn worker_reports_an_invalid_path_instead_of_success() {
        let rx = start("relative-item.txt".into(), egui::Context::default()).unwrap();
        let error = rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }
}
