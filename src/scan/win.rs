//! Win32 调用辅助：宽字符串、句柄 RAII、对齐缓冲区。
//!
//! 仅供 [`super::volume`] / [`super::mftscan`] 内部使用。
//!
//! 说明：本项目只交付 Windows x64；非 Windows 平台下 `scan::volume` /
//! `scan::mftscan` 会直接返回 `ScanErrorKind::Unsupported`，本模块不参与编译。

#![cfg(windows)]

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Memory::{VirtualAlloc, VirtualFree, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE};

/// 转成以 NUL 结尾的 UTF-16 宽字符串，用于所有 `*W` API。
pub fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// 把定长 UTF-16 缓冲区（NUL 结尾）转成 `String`。
pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// 句柄是否有效。
pub fn handle_is_valid(h: HANDLE) -> bool {
    !h.is_null() && h != INVALID_HANDLE_VALUE
}

/// `CreateFileW` / `DeviceIoControl` 失败时最近一次错误的可读描述（用于事件文案）。
pub fn error_text(code: u32) -> String {
    match code {
        2 => "文件不存在 (2)".to_string(),
        3 => "路径不存在 (3)".to_string(),
        5 => "拒绝访问 (5)".to_string(),
        21 => "设备未就绪 (21)".to_string(),
        32 => "共享冲突 (32)".to_string(),
        87 => "参数错误 (87)".to_string(),
        1167 => "设备未连接 (1167)".to_string(),
        other => format!("Win32 错误码 {other}"),
    }
}

/// 拥有所有权的内核句柄：离开作用域自动 `CloseHandle`。
pub struct Handle(HANDLE);

impl Handle {
    /// 包装裸句柄；句柄无效时返回 `None`（不会重复关闭同一句柄）。
    pub fn new(raw: HANDLE) -> Option<Self> {
        if handle_is_valid(raw) {
            Some(Handle(raw))
        } else {
            None
        }
    }

    pub fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// 页对齐的缓冲区。
///
/// `FILE_FLAG_NO_BUFFERING` 要求读缓冲区的地址、长度、文件偏移都按扇区对齐；
/// `Vec<u8>` 的地址不对齐（只有 1 字节对齐保证），因此用 `VirtualAlloc` 分配
/// （页对齐 = 4096 字节，覆盖 512 / 4096 字节扇区）。
pub struct AlignedBuf {
    ptr: *mut u8,
    len: usize,
}

// 缓冲区本身只是一块内存，跨线程传递裸指针由调用方保证"用完再回收"。
unsafe impl Send for AlignedBuf {}
unsafe impl Sync for AlignedBuf {}

impl AlignedBuf {
    /// 分配至少 `len` 字节的页对齐内存（不足一页按一页算，值全部清零）。
    pub fn new(len: usize) -> Option<Self> {
        let len = len.max(4096);
        let ptr = unsafe {
            VirtualAlloc(
                std::ptr::null(),
                len,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            ) as *mut u8
        };
        if ptr.is_null() {
            None
        } else {
            Some(AlignedBuf { ptr, len })
        }
    }

    pub fn as_ptr(&self) -> *mut u8 {
        self.ptr
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn as_slice(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}

impl Drop for AlignedBuf {
    fn drop(&mut self) {
        unsafe {
            VirtualFree(self.ptr as *mut _, 0, MEM_RELEASE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aligned_buffer_is_page_aligned() {
        let b = AlignedBuf::new(1024 * 1024);
        let b = b.expect("VirtualAlloc 失败");
        assert_eq!(b.as_ptr() as usize % 4096, 0);
        assert_eq!(b.as_slice().len(), b.len());
        assert!(b.as_slice().iter().all(|&x| x == 0));
    }

    #[test]
    fn wide_roundtrip() {
        let w = wide("C:\\");
        assert_eq!(w.last(), Some(&0));
        assert_eq!(from_wide(&w), "C:\\");
    }
}
