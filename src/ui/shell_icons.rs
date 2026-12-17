//! Windows Shell 默认文件夹/文件图标（16×16），按扩展名缓存。
//!
//! 图标来源是 `SHGetFileInfoW(SHGFI_ICON | SHGFI_SMALLICON | SHGFI_USEFILEATTRIBUTES)`，
//! 与资源管理器使用同一套系统图标；不访问磁盘（`USEFILEATTRIBUTES`）。

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::path::Path;

use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::{
    BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows_sys::Win32::UI::Shell::{
    SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};

/// 图标缓存键：文件夹统一一个；文件按扩展名区分。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Drive,
    Folder,
    File(String),
}

impl Key {
    pub fn for_entry(name: &str, is_dir: bool) -> Self {
        if is_dir {
            return if is_drive_root(name) {
                Self::Drive
            } else {
                Self::Folder
            };
        }
        let ext = Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        Self::File(ext)
    }

    fn path_and_attr(&self) -> (Vec<u16>, u32) {
        match self {
            Self::Drive => (wide("C:\\"), FILE_ATTRIBUTE_DIRECTORY),
            // 普通目录不能用 `C:\`：带 USEFILEATTRIBUTES 时 Shell 会按盘符根返回磁盘图标。
            Self::Folder => (wide("C:\\__spacelens_folder__"), FILE_ATTRIBUTE_DIRECTORY),
            Self::File(ext) if !ext.is_empty() => {
                (wide(&format!("x.{ext}")), FILE_ATTRIBUTE_NORMAL)
            }
            Self::File(_) => (wide("x"), FILE_ATTRIBUTE_NORMAL),
        }
    }

    fn texture_name(&self) -> String {
        match self {
            Self::Drive => "spacelens-shell-icon-drive".to_string(),
            Self::Folder => "spacelens-shell-icon-folder".to_string(),
            Self::File(ext) => format!("spacelens-shell-icon-file-{ext}"),
        }
    }
}

fn is_drive_root(name: &str) -> bool {
    let trimmed = name.trim_end_matches('\\');
    trimmed.len() == 2
        && trimmed.as_bytes()[0].is_ascii_alphabetic()
        && trimmed.as_bytes()[1] == b':'
}

/// 每帧绘制时复用的图标纹理缓存（单线程 UI，`RefCell` 足够）。
#[derive(Default)]
pub struct Cache {
    inner: RefCell<Inner>,
}

#[derive(Default)]
struct Inner {
    icons: HashMap<Key, TextureHandle>,
    failed: HashSet<Key>,
}

impl Cache {
    /// 取系统图标纹理；首次调用时从 Shell + GDI 生成并上传。
    pub fn texture(&self, ctx: &Context, key: &Key) -> Option<TextureHandle> {
        if let Some(tex) = self.inner.borrow().icons.get(key) {
            return Some(tex.clone());
        }
        if self.inner.borrow().failed.contains(key) {
            return None;
        }
        let Some(image) = load_icon(key) else {
            self.inner.borrow_mut().failed.insert(key.clone());
            return None;
        };
        let color = ColorImage::from_rgba_unmultiplied([image.w, image.h], &image.rgba);
        let tex = ctx.load_texture(key.texture_name(), color, TextureOptions::LINEAR);
        self.inner.borrow_mut().icons.insert(key.clone(), tex.clone());
        Some(tex)
    }
}

struct IconImage {
    w: usize,
    h: usize,
    rgba: Vec<u8>,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn load_icon(key: &Key) -> Option<IconImage> {
    let (path, attr) = key.path_and_attr();
    let mut info: SHFILEINFOW = unsafe { zeroed() };
    let ok = unsafe {
        SHGetFileInfoW(
            path.as_ptr(),
            attr,
            &mut info,
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_SMALLICON | SHGFI_USEFILEATTRIBUTES,
        )
    };
    if ok == 0 || info.hIcon.is_null() {
        return None;
    }
    let hicon = info.hIcon;
    let result = unsafe { icon_to_rgba(hicon) };
    unsafe { DestroyIcon(hicon) };
    result
}

/// HICON → straight-alpha RGBA。颜色位图没有 alpha 时用 mask 还原透明区域。
unsafe fn icon_to_rgba(hicon: *mut c_void) -> Option<IconImage> {
    let mut ii: ICONINFO = unsafe { zeroed() };
    if unsafe { GetIconInfo(hicon, &mut ii) } == 0 {
        return None;
    }
    let cleanup = || unsafe {
        if !ii.hbmColor.is_null() {
            DeleteObject(ii.hbmColor);
        }
        if !ii.hbmMask.is_null() {
            DeleteObject(ii.hbmMask);
        }
    };
    if ii.hbmColor.is_null() {
        cleanup();
        return None;
    }

    let mut bmp: BITMAP = unsafe { zeroed() };
    let got = unsafe {
        GetObjectW(
            ii.hbmColor,
            size_of::<BITMAP>() as i32,
            &mut bmp as *mut BITMAP as *mut c_void,
        )
    };
    if got == 0 || bmp.bmWidth <= 0 || bmp.bmHeight <= 0 {
        cleanup();
        return None;
    }
    let w = bmp.bmWidth as usize;
    let h = bmp.bmHeight as usize;

    let screen = unsafe { GetDC(std::ptr::null_mut::<c_void>() as HWND) };
    if screen.is_null() {
        cleanup();
        return None;
    }
    let mem = unsafe { CreateCompatibleDC(screen) };
    if mem.is_null() {
        unsafe { ReleaseDC(std::ptr::null_mut::<c_void>() as HWND, screen) };
        cleanup();
        return None;
    }

    let mut bi: BITMAPINFO = unsafe { zeroed() };
    bi.bmiHeader = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w as i32,
        biHeight: -(h as i32),
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        ..unsafe { zeroed() }
    };
    let mut rgba = vec![0u8; w * h * 4];
    let lines = unsafe {
        GetDIBits(
            mem,
            ii.hbmColor,
            0,
            h as u32,
            rgba.as_mut_ptr().cast(),
            &mut bi,
            DIB_RGB_COLORS,
        )
    };
    if lines == 0 {
        unsafe {
            DeleteDC(mem);
            ReleaseDC(std::ptr::null_mut::<c_void>() as HWND, screen);
        }
        cleanup();
        return None;
    }
    // GetDIBits 返回 BGRA。
    for px in rgba.chunks_exact_mut(4) {
        px.swap(0, 2);
    }

    if rgba.chunks_exact(4).all(|px| px[3] == 0) && !ii.hbmMask.is_null() {
        let stride = (w.div_ceil(32)) * 4;
        let mut mask = vec![0u8; stride * h];
        let mut mi: BITMAPINFO = unsafe { zeroed() };
        mi.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 1,
            biCompression: BI_RGB,
            ..unsafe { zeroed() }
        };
        let mask_lines = unsafe {
            GetDIBits(
                mem,
                ii.hbmMask,
                0,
                h as u32,
                mask.as_mut_ptr().cast(),
                &mut mi,
                DIB_RGB_COLORS,
            )
        };
        if mask_lines != 0 {
            for y in 0..h {
                for x in 0..w {
                    let bit = (mask[y * stride + x / 8] >> (7 - (x % 8))) & 1;
                    rgba[(y * w + x) * 4 + 3] = if bit == 0 { 255 } else { 0 };
                }
            }
        }
    }

    unsafe {
        DeleteDC(mem);
        ReleaseDC(std::ptr::null_mut::<c_void>() as HWND, screen);
    }
    cleanup();
    Some(IconImage { w, h, rgba })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_icons_load_for_folder_and_txt() {
        for key in [Key::Drive, Key::Folder, Key::File("txt".into())] {
            let img = load_icon(&key).expect("Windows Shell 应返回图标");
            assert!(img.w >= 16 && img.h >= 16, "图标尺寸异常：{}×{}", img.w, img.h);
            assert_eq!(img.rgba.len(), img.w * img.h * 4);
            assert!(
                img.rgba.chunks_exact(4).any(|px| px[3] > 0),
                "图标应至少有一个不透明像素"
            );
        }
        // 不同扩展名必须拿到不同图标，而不是全部退回同一个通用图标。
        let txt = load_icon(&Key::File("txt".into())).unwrap();
        let exe = load_icon(&Key::File("exe".into())).unwrap();
        assert_ne!(txt.rgba, exe.rgba, ".txt 与 .exe 应使用不同的系统图标");
    }
}
