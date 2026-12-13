//! 卷探测：文件系统类型、NTFS 卷参数、MFT 数据区间。
//!
//! 实现依据 Microsoft 公开文档：卷挂载点解析、`FSCTL_GET_NTFS_VOLUME_DATA`、
//! `FSCTL_GET_RETRIEVAL_POINTERS`（MFT 数据区间）与 Win32 卷信息 API。
//!
//! 流程：
//! 1. `probe`：`GetVolumePathNameW` 找卷根 → `GetDriveTypeW` 判本地/网络 →
//!    `GetVolumeInformationW` 判文件系统与就绪状态。
//! 2. `resolve_mode`：只有"本地 + NTFS + 整卷 + 能以 GENERIC_READ 打开卷并
//!    读到卷参数与 MFT 区间"时才选 MFT，否则回退目录枚举并给出中文原因。
//! 3. `open_volume`：`CreateFileW("\\\\.\\C:", GENERIC_READ, 共享读写,
//!    OPEN_EXISTING, FILE_FLAG_NO_BUFFERING)`。
//! 4. `query_ntfs_volume`：`DeviceIoControl(0x90064)` = FSCTL_GET_NTFS_VOLUME_DATA。
//! 5. `mft_extents`：打开 `C:\$MFT`（FILE_READ_ATTRIBUTES），
//!    `DeviceIoControl(0x90073)` = FSCTL_GET_RETRIEVAL_POINTERS，
//!    64 KiB 输出缓冲，`ERROR_MORE_DATA` 循环。
//!
//! 平台：本项目只交付 Windows x64（`x86_64-pc-windows-gnu`），本模块直接使用
//! Win32 API；非 Windows 平台不参与构建。

use std::path::Path;

use windows_sys::Win32::Foundation::{
    GetLastError, ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_HANDLE_EOF, ERROR_MORE_DATA,
    ERROR_NOT_READY, ERROR_PATH_NOT_FOUND,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, GetDiskFreeSpaceW, GetDriveTypeW, GetVolumeInformationW, GetVolumePathNameW,
    FILE_ATTRIBUTE_NORMAL, FILE_FLAGS_AND_ATTRIBUTES, FILE_READ_ATTRIBUTES, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

use super::win;
use super::{ScanError, ScanErrorKind, ScanMode, ScanResult};

/// `FSCTL_GET_NTFS_VOLUME_DATA`
pub const FSCTL_GET_NTFS_VOLUME_DATA: u32 = 0x0009_0064;
/// `FSCTL_GET_NTFS_FILE_RECORD`（单记录回退读取）
pub const FSCTL_GET_NTFS_FILE_RECORD: u32 = 0x0009_0068;
/// `FSCTL_GET_RETRIEVAL_POINTERS`
pub const FSCTL_GET_RETRIEVAL_POINTERS: u32 = 0x0009_0073;

const GENERIC_READ: u32 = 0x8000_0000;
const FILE_FLAG_NO_BUFFERING: FILE_FLAGS_AND_ATTRIBUTES = 0x2000_0000;

const DRIVE_UNKNOWN: u32 = 0;
const DRIVE_NO_ROOT_DIR: u32 = 1;
const DRIVE_REMOTE: u32 = 4;

/// 卷参数输出缓冲：`NTFS_VOLUME_DATA_BUFFER` 固定 0x60 = 96 字节。
const NTFS_VOLUME_DATA_SIZE: usize = 0x60;
/// `FSCTL_GET_RETRIEVAL_POINTERS` 输出缓冲（样本实测 64 KiB）。
const RETRIEVAL_BUFFER_SIZE: usize = 0x1_0000;

/// NTFS 卷参数（`FSCTL_GET_NTFS_VOLUME_DATA`，控制码 0x90064）。
///
/// 对应 `NTFS_VOLUME_DATA_BUFFER`（96 字节）中的字段，均按语义取值，
/// 不保留原始结构体布局。
#[derive(Clone, Debug, Default)]
pub struct NtfsVolume {
    pub bytes_per_sector: u32,
    pub bytes_per_cluster: u32,
    /// 单条 MFT 记录段大小（常见 1024）。
    pub bytes_per_file_record_segment: u32,
    /// MFT 有效数据长度（字节），用于计算记录总数。
    pub mft_valid_data_length: u64,
    pub mft_start_lcn: u64,
    pub total_clusters: u64,
}

/// MFT 在磁盘上的连续区间（`FSCTL_GET_RETRIEVAL_POINTERS`，控制码 0x90073）。
/// 三元组语义：`vcn` 起始虚拟簇号，`lcn` 起始逻辑簇号，`clusters` 长度。
#[derive(Clone, Copy, Debug)]
pub struct Extent {
    pub vcn: u64,
    pub lcn: u64,
    pub clusters: u64,
}

impl Extent {
    /// 稀疏/未分配的区间用 `lcn == u64::MAX` 表示（NTFS 用 -1 表示）。
    pub fn is_sparse(&self) -> bool {
        self.lcn == u64::MAX
    }
}

/// 目标路径的卷根（如 `C:\`）与是否为本地 NTFS。
#[derive(Clone, Debug)]
pub struct TargetVolume {
    pub root: String,
    pub is_ntfs: bool,
    pub is_remote: bool,
    pub is_ready: bool,
}

/// 探测目标路径所属卷。
pub fn probe(path: &Path) -> ScanResult<TargetVolume> {
    let raw = path.to_string_lossy().into_owned();
    let root = volume_path_name(&raw).unwrap_or_else(|| fallback_root(&raw));

    let wroot = win::wide(&root);
    let drive_type = unsafe { GetDriveTypeW(wroot.as_ptr()) };
    let is_remote = drive_type == DRIVE_REMOTE || raw.starts_with("\\\\");

    let mut fs_buf = [0u16; 32];
    let ok = unsafe {
        GetVolumeInformationW(
            wroot.as_ptr(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            fs_buf.as_mut_ptr(),
            fs_buf.len() as u32,
        )
    };
    let fs_name = if ok != 0 {
        win::from_wide(&fs_buf)
    } else {
        String::new()
    };
    let is_ntfs = fs_name.eq_ignore_ascii_case("NTFS");
    let is_ready = ok != 0 && drive_type != DRIVE_UNKNOWN && drive_type != DRIVE_NO_ROOT_DIR;

    Ok(TargetVolume {
        root,
        is_ntfs,
        is_remote,
        is_ready,
    })
}

/// Auto 模式解析：本地 NTFS + 管理员(卷可打开) → MFT；否则目录枚举。
///
/// 返回 `(实际模式, 回退原因)`；`reason` 仅在实际选目录枚举时非空。
pub fn resolve_mode(path: &Path) -> (ScanMode, Option<String>) {
    let vol = match probe(path) {
        Ok(v) => v,
        Err(e) => return (ScanMode::Directory, Some(format!("卷探测失败：{}", e.1))),
    };
    if !vol.is_ready {
        return (
            ScanMode::Directory,
            Some("目标卷未就绪或不存在，改用目录枚举".to_string()),
        );
    }
    if vol.is_remote {
        return (
            ScanMode::Directory,
            Some("网络盘不支持 MFT 直读，改用目录枚举".to_string()),
        );
    }
    if !vol.is_ntfs {
        return (
            ScanMode::Directory,
            Some("目标不是本地 NTFS 卷（如 exFAT/FAT32），改用目录枚举".to_string()),
        );
    }
    if !is_volume_root(path, &vol.root) {
        return (
            ScanMode::Directory,
            Some("MFT 快扫按整卷读取，当前目标是子目录，改用目录枚举".to_string()),
        );
    }

    // 真正打开一次卷 + 读卷参数 + 定位 MFT 区间，任一步失败就回退（不静默提权）。
    match open_volume(&vol.root) {
        Ok(raw) => {
            let handle = match win::Handle::new(raw) {
                Some(h) => h,
                None => {
                    return (
                        ScanMode::Directory,
                        Some("无法打开卷句柄，改用目录枚举".to_string()),
                    )
                }
            };
            if let Err(e) = query_ntfs_volume(handle.raw()) {
                let why = match e.0 {
                    ScanErrorKind::PermissionDenied => "需要管理员权限才能直读 MFT".to_string(),
                    _ => format!("无法读取 NTFS 卷参数：{}", e.1),
                };
                return (ScanMode::Directory, Some(format!("{why}，改用目录枚举")));
            }
            match mft_extents(&vol.root) {
                Ok(v) if !v.is_empty() => (ScanMode::Mft, None),
                Ok(_) => (
                    ScanMode::Directory,
                    Some("无法定位 MFT 数据区间，改用目录枚举".to_string()),
                ),
                Err(e) => (
                    ScanMode::Directory,
                    Some(format!("无法定位 MFT 数据区间（{}），改用目录枚举", e.1)),
                ),
            }
        }
        Err(e) => {
            let why = match e.0 {
                ScanErrorKind::PermissionDenied => "需要管理员权限才能直读 MFT".to_string(),
                _ => format!("无法打开卷：{}", e.1),
            };
            (ScanMode::Directory, Some(format!("{why}，改用目录枚举")))
        }
    }
}

/// 打开卷句柄（`\\.\C:`），需要 `GENERIC_READ` 权限。
///
/// 使用 `FILE_FLAG_NO_BUFFERING`（与样本一致），因此读写必须扇区对齐：
/// 见 [`super::win::AlignedBuf`] 与 `mftscan` 中的对齐计算。
pub fn open_volume(root: &str) -> ScanResult<std::os::windows::io::RawHandle> {
    open_volume_flags(root, true)
}

/// 打开卷句柄但不使用 `FILE_FLAG_NO_BUFFERING`（对齐相关的兼容回退）。
pub fn open_volume_plain(root: &str) -> ScanResult<std::os::windows::io::RawHandle> {
    open_volume_flags(root, false)
}

fn open_volume_flags(
    root: &str,
    no_buffering: bool,
) -> ScanResult<std::os::windows::io::RawHandle> {
    let device = device_path(root).ok_or_else(|| {
        ScanError::new(ScanErrorKind::VolumeNotFound, format!("无法识别卷：{root}"))
    })?;
    let wide = win::wide(&device);
    let flags = if no_buffering {
        FILE_FLAG_NO_BUFFERING
    } else {
        FILE_ATTRIBUTE_NORMAL
    };
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            flags,
            std::ptr::null_mut(),
        )
    };
    if !win::handle_is_valid(handle) {
        let code = unsafe { GetLastError() };
        let kind = match code {
            ERROR_ACCESS_DENIED => ScanErrorKind::PermissionDenied,
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND | ERROR_NOT_READY => {
                ScanErrorKind::VolumeNotFound
            }
            _ => ScanErrorKind::IoError,
        };
        return Err(ScanError::new(
            kind,
            format!("打开卷 {device} 失败：{}", win::error_text(code)),
        ));
    }
    Ok(handle)
}

/// 查询 NTFS 卷参数。
pub fn query_ntfs_volume(handle: std::os::windows::io::RawHandle) -> ScanResult<NtfsVolume> {
    let mut buf = [0u8; NTFS_VOLUME_DATA_SIZE];
    let mut returned: u32 = 0;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            FSCTL_GET_NTFS_VOLUME_DATA,
            std::ptr::null(),
            0,
            buf.as_mut_ptr() as *mut _,
            buf.len() as u32,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        let code = unsafe { GetLastError() };
        let kind = match code {
            ERROR_ACCESS_DENIED => ScanErrorKind::PermissionDenied,
            _ => ScanErrorKind::IoError,
        };
        return Err(ScanError::new(
            kind,
            format!(
                "FSCTL_GET_NTFS_VOLUME_DATA 失败：{}",
                win::error_text(code)
            ),
        ));
    }
    if (returned as usize) < NTFS_VOLUME_DATA_SIZE {
        return Err(ScanError::new(
            ScanErrorKind::MftParseFailed,
            format!("卷参数长度异常：{returned} 字节"),
        ));
    }

    // NTFS_VOLUME_DATA_BUFFER 字段偏移（x64，自然对齐）：
    // 0x00 VolumeSerialNumber, 0x08 NumberSectors, 0x10 TotalClusters,
    // 0x18 FreeClusters, 0x20 TotalReserved, 0x28 BytesPerSector,
    // 0x2C BytesPerCluster, 0x30 BytesPerFileRecordSegment,
    // 0x34 ClustersPerFileRecordSegment, 0x38 MftValidDataLength,
    // 0x40 MftStartLcn, 0x48 Mft2StartLcn, 0x50 MftZoneStart, 0x58 MftZoneEnd
    let u32_at = |off: usize| u32::from_le_bytes(buf[off..off + 4].try_into().unwrap());
    let u64_at = |off: usize| u64::from_le_bytes(buf[off..off + 8].try_into().unwrap());

    let vol = NtfsVolume {
        bytes_per_sector: u32_at(0x28),
        bytes_per_cluster: u32_at(0x2C),
        bytes_per_file_record_segment: u32_at(0x30),
        mft_valid_data_length: u64_at(0x38),
        mft_start_lcn: u64_at(0x40),
        total_clusters: u64_at(0x10),
    };
    validate_volume(&vol)?;
    Ok(vol)
}

fn validate_volume(v: &NtfsVolume) -> ScanResult<()> {
    let bad = |msg: String| ScanError::new(ScanErrorKind::MftParseFailed, msg);
    if v.bytes_per_sector == 0 || !v.bytes_per_sector.is_power_of_two() {
        return Err(bad(format!("BytesPerSector 异常：{}", v.bytes_per_sector)));
    }
    if v.bytes_per_cluster == 0
        || !v.bytes_per_cluster.is_power_of_two()
        || v.bytes_per_cluster < v.bytes_per_sector
    {
        return Err(bad(format!(
            "BytesPerCluster 异常：{}",
            v.bytes_per_cluster
        )));
    }
    let rec = v.bytes_per_file_record_segment;
    if rec < 512 || !rec.is_power_of_two() || rec > 64 * 1024 {
        return Err(bad(format!("BytesPerFileRecordSegment 异常：{rec}")));
    }
    if v.mft_valid_data_length == 0 {
        return Err(bad("MFT 有效数据长度为 0".to_string()));
    }
    Ok(())
}

/// 取得 MFT 的物理区间列表。
pub fn mft_extents(root: &str) -> ScanResult<Vec<Extent>> {
    let drive = drive_letter(root).ok_or_else(|| {
        ScanError::new(ScanErrorKind::VolumeNotFound, format!("无法识别卷：{root}"))
    })?;
    let mft_path = format!("{drive}:\\$MFT");
    let wide = win::wide(&mft_path);
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        )
    };
    if !win::handle_is_valid(handle) {
        let code = unsafe { GetLastError() };
        let kind = match code {
            ERROR_ACCESS_DENIED => ScanErrorKind::PermissionDenied,
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => ScanErrorKind::MftParseFailed,
            _ => ScanErrorKind::IoError,
        };
        return Err(ScanError::new(
            kind,
            format!("打开 {mft_path} 失败：{}", win::error_text(code)),
        ));
    }
    let handle = match win::Handle::new(handle) {
        Some(h) => h,
        None => {
            return Err(ScanError::new(
                ScanErrorKind::IoError,
                format!("打开 {mft_path} 失败：句柄无效"),
            ))
        }
    };

    let mut buf = vec![0u8; RETRIEVAL_BUFFER_SIZE];
    let mut extents: Vec<Extent> = Vec::new();
    let mut start_vcn: u64 = 0;

    // 最多循环 4096 次；每次必须推进起点 VCN，否则视为异常退出，避免死循环。
    for _ in 0..4096 {
        let mut returned: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                handle.raw(),
                FSCTL_GET_RETRIEVAL_POINTERS,
                &start_vcn as *const u64 as *const _,
                std::mem::size_of::<u64>() as u32,
                buf.as_mut_ptr() as *mut _,
                buf.len() as u32,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        let code = unsafe { GetLastError() };

        // 成功：后续不会再有更多区间；ERROR_MORE_DATA：本批已填满，需继续；
        // ERROR_HANDLE_EOF：枚举结束（样本同样按结束处理）。
        let more = ok == 0 && code == ERROR_MORE_DATA;
        if ok == 0 && code == ERROR_HANDLE_EOF {
            break;
        }
        if ok == 0 && !more {
            return Err(ScanError::new(
                ScanErrorKind::IoError,
                format!(
                    "FSCTL_GET_RETRIEVAL_POINTERS 失败：{}",
                    win::error_text(code)
                ),
            ));
        }

        let avail = (returned as usize).min(buf.len());
        let (parsed, next_vcn) = parse_retrieval_pointers(&buf[..avail], start_vcn);
        extents.extend(parsed);
        if !more {
            break;
        }
        match next_vcn {
            Some(v) if v > start_vcn => start_vcn = v,
            _ => break, // 没有进展 → 退出，避免死循环
        }
    }

    Ok(extents)
}

/// 解析 `RETRIEVAL_POINTERS_BUFFER`：
/// ```text
/// DWORD ExtentCount;            // 0x00
/// (4 字节对齐填充)
/// LARGE_INTEGER StartingVcn;    // 0x08
/// struct { LARGE_INTEGER NextVcn; LARGE_INTEGER Lcn; } Extents[ExtentCount]; // 0x10 起，每个 16 字节
/// ```
/// 返回 (区间列表, 最后一个 NextVcn)。
fn parse_retrieval_pointers(buf: &[u8], start_vcn: u64) -> (Vec<Extent>, Option<u64>) {
    if buf.len() < 16 {
        return (Vec::new(), None);
    }
    let count = u32::from_le_bytes(buf[0..4].try_into().unwrap()) as usize;
    let max_by_len = (buf.len() - 16) / 16;
    let count = count.min(max_by_len);
    let mut out = Vec::with_capacity(count);
    let mut vcn = start_vcn;
    for i in 0..count {
        let off = 16 + i * 16;
        let next_vcn = u64::from_le_bytes(buf[off..off + 8].try_into().unwrap());
        let lcn = i64::from_le_bytes(buf[off + 8..off + 16].try_into().unwrap());
        if next_vcn <= vcn {
            break;
        }
        out.push(Extent {
            vcn,
            lcn: if lcn < 0 { u64::MAX } else { lcn as u64 },
            clusters: next_vcn - vcn,
        });
        vcn = next_vcn;
    }
    (out, if vcn > start_vcn { Some(vcn) } else { None })
}

/// `GetVolumePathNameW` → 卷挂载点（如 `C:\`）。
fn volume_path_name(path: &str) -> Option<String> {
    let wide = win::wide(path);
    let mut buf = [0u16; 260];
    let ok = unsafe { GetVolumePathNameW(wide.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) };
    if ok == 0 {
        return None;
    }
    Some(win::from_wide(&buf))
}

/// 无法调用 `GetVolumePathNameW` 时的兜底：取盘符根。
fn fallback_root(path: &str) -> String {
    match drive_letter(path) {
        Some(d) => format!("{d}:\\"),
        None => path.to_string(),
    }
}

/// 从路径中取出盘符（大写字母）。
pub fn drive_letter(root: &str) -> Option<char> {
    let mut it = root.chars();
    let c = it.next()?;
    if !c.is_ascii_alphabetic() {
        return None;
    }
    match it.next() {
        Some(':') => Some(c.to_ascii_uppercase()),
        _ => None,
    }
}

/// `C:\` → `\\.\C:`
fn device_path(root: &str) -> Option<String> {
    drive_letter(root).map(|d| format!("\\\\.\\{d}:"))
}

/// 目标是否就是卷根（`C:\`、`C:`、`C:/` 均视为根）。
pub fn is_volume_root(path: &Path, root: &str) -> bool {
    let strip = |s: &str| -> String {
        let s = s.strip_prefix(r"\\?\").unwrap_or(s);
        s.trim_end_matches(['\\', '/']).to_ascii_uppercase()
    };
    let target = std::fs::canonicalize(path)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| path.to_string_lossy().into_owned());
    strip(&target) == strip(root)
}

/// 卷容量信息（调试/证据用）：返回 (扇区/簇, 字节/扇区, 空闲簇, 总簇)。
#[allow(dead_code)]
pub fn disk_geometry(root: &str) -> Option<(u32, u32, u32, u32)> {
    let wide = win::wide(root);
    let (mut spc, mut bps, mut free, mut total) = (0u32, 0u32, 0u32, 0u32);
    let ok = unsafe { GetDiskFreeSpaceW(wide.as_ptr(), &mut spc, &mut bps, &mut free, &mut total) };
    if ok == 0 {
        None
    } else {
        Some((spc, bps, free, total))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_retrieval_pointers_basic() {
        // ExtentCount = 2：VCN 0..16 在 LCN 100；VCN 16..32 在 LCN 400
        let mut buf = vec![0u8; 64];
        buf[0..4].copy_from_slice(&2u32.to_le_bytes());
        buf[8..16].copy_from_slice(&0u64.to_le_bytes());
        buf[16..24].copy_from_slice(&16u64.to_le_bytes());
        buf[24..32].copy_from_slice(&100i64.to_le_bytes());
        buf[32..40].copy_from_slice(&32u64.to_le_bytes());
        buf[40..48].copy_from_slice(&400i64.to_le_bytes());
        let (ext, next) = parse_retrieval_pointers(&buf, 0);
        assert_eq!(ext.len(), 2);
        assert_eq!(ext[0].vcn, 0);
        assert_eq!(ext[0].lcn, 100);
        assert_eq!(ext[0].clusters, 16);
        assert_eq!(ext[1].vcn, 16);
        assert_eq!(ext[1].lcn, 400);
        assert_eq!(ext[1].clusters, 16);
        assert_eq!(next, Some(32));
    }

    #[test]
    fn parse_retrieval_pointers_truncated_is_safe() {
        // 声明 100 个区间但缓冲只放得下 2 个 → 不能 panic
        let mut buf = vec![0u8; 48];
        buf[0..4].copy_from_slice(&100u32.to_le_bytes());
        buf[16..24].copy_from_slice(&8u64.to_le_bytes());
        buf[24..32].copy_from_slice(&7i64.to_le_bytes());
        buf[32..40].copy_from_slice(&16u64.to_le_bytes());
        buf[40..48].copy_from_slice(&9i64.to_le_bytes());
        let (ext, _) = parse_retrieval_pointers(&buf, 0);
        assert_eq!(ext.len(), 2);
    }

    #[test]
    fn sparse_extent_is_marked() {
        let mut buf = vec![0u8; 32];
        buf[0..4].copy_from_slice(&1u32.to_le_bytes());
        buf[16..24].copy_from_slice(&8u64.to_le_bytes());
        buf[24..32].copy_from_slice(&(-1i64).to_le_bytes());
        let (ext, _) = parse_retrieval_pointers(&buf, 0);
        assert_eq!(ext.len(), 1);
        assert!(ext[0].is_sparse());
    }

    #[test]
    fn drive_root_detection() {
        assert_eq!(drive_letter("C:\\"), Some('C'));
        assert_eq!(drive_letter("d:/work"), Some('D'));
        assert_eq!(drive_letter("\\\\server\\share"), None);
        assert!(is_volume_root(Path::new("C:\\"), "C:\\"));
        assert!(!is_volume_root(Path::new("C:\\Windows"), "C:\\"));
    }

    /// 真实卷探测：任何 Windows 机器上 C: 都应可探测（不要求管理员）。
    #[test]
    fn probe_system_volume() {
        let v = probe(Path::new("C:\\")).expect("探测 C:\\ 失败");
        assert_eq!(v.root.to_ascii_uppercase(), "C:\\");
        assert!(v.is_ready);
        assert!(!v.is_remote);
    }

    /// 子目录永远不走 MFT 快扫（快扫按整卷读取），且必须给出中文原因。
    #[test]
    fn resolve_mode_subdir_falls_back_with_reason() {
        let (mode, reason) = resolve_mode(Path::new("C:\\Windows"));
        assert_eq!(mode, ScanMode::Directory);
        let reason = reason.expect("回退时必须给出原因");
        assert!(!reason.is_empty());
        assert!(reason.contains("目录枚举"), "原因应可读：{reason}");
    }

    /// 卷根：非管理员应回退到目录枚举并给出原因；管理员才允许 MFT。
    /// 两种环境下断言都成立，因此测试不依赖当前会话是否提权。
    #[test]
    fn resolve_mode_volume_root_is_consistent() {
        let (mode, reason) = resolve_mode(Path::new("C:\\"));
        match mode {
            ScanMode::Mft => {
                // 管理员环境：必须真的能打开卷、读到卷参数与 MFT 区间。
                let raw = open_volume("C:\\").expect("选了 MFT 却打不开卷");
                let h = win::Handle::new(raw).expect("句柄无效");
                let nv = query_ntfs_volume(h.raw()).expect("选了 MFT 却读不到卷参数");
                assert!(nv.bytes_per_file_record_segment >= 512);
                assert!(!mft_extents("C:\\").expect("选了 MFT 却取不到区间").is_empty());
                assert!(reason.is_none(), "MFT 模式不应带回退原因");
            }
            ScanMode::Directory => {
                let reason = reason.expect("回退时必须给出原因");
                assert!(!reason.is_empty());
                // 非管理员（本机当前会话）应能读到这里；文案需说明为什么不能快扫。
                assert!(
                    reason.contains("管理员") || reason.contains("卷") || reason.contains("NTFS"),
                    "原因应可读：{reason}"
                );
            }
            ScanMode::Auto => panic!("resolve_mode 不应返回 Auto"),
        }
    }

    /// 非 NTFS / 网络盘的判定不能靠盘符猜：探测结果要与 GetVolumeInformationW 一致。
    #[test]
    fn probe_reports_ntfs_consistently() {
        let v = probe(Path::new("C:\\")).expect("探测 C:\\ 失败");
        // C: 绝大多数情况是 NTFS；若被格式化过则该断言会保护性失败并提示。
        assert!(v.is_ntfs, "系统卷 C: 应为 NTFS（否则请调整测试机预期）");
    }
}
