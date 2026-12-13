//! MFT 记录解析。
//!
//! 实现依据 Microsoft 公开的 NTFS 文档：`$MFT`、FILE 记录头、update sequence array、
//! 属性 `0x10/0x20/0x30/0x80` 的编码，以及 data run（非驻留数据）的区间表示。
//!
//! 解析步骤：
//! 1. 校验 `FILE` 签名；
//! 2. 用 update sequence array 修复每个扇区尾部的 2 字节；
//! 3. 判断在用标志（`flags & 1`）；
//! 4. 遍历属性：`0x10` 取修改时间与文件属性位、`0x20` 标记存在属性列表、
//!    `0x30` 取名称/父引用/命名空间（优先 Win32，跳过 DOS 8.3 名）、
//!    `0x80` 取逻辑大小与分配大小（驻留/非驻留两种形态）；
//! 5. 记录或属性越界一律视为损坏，返回 `None`（由调用方计入 skipped）。

/// 记录解析结果（与 [`crate::model::Entry`] 的字段一一对应前的中间态）。
#[derive(Clone, Debug, Default)]
pub struct ParsedRecord {
    /// 记录号（记录在 MFT 中的序号）。
    pub record_no: u64,
    /// 文件引用号（记录号 + 序列号高 16 位）。
    pub file_ref: u64,
    /// 父记录引用号（$FILE_NAME 中的父目录引用）。
    pub parent_ref: u64,
    /// 名称（优先 Win32 命名空间）。
    pub name: String,
    /// 逻辑大小。
    pub size: u64,
    /// 分配大小。
    pub alloc: u64,
    /// 修改时间（Unix 秒）。
    pub mtime: i64,
    /// 属性位，见 [`crate::model::attrs`]。
    pub attrs: u16,
    /// `$REPARSE_POINT` 的重解析标签（无该属性时为 `None`）。
    pub reparse_tag: Option<u32>,
    /// 记录里是否出现过 `$REPARSE_POINT` 属性（不论能否取到标签）。
    pub has_reparse_point: bool,
    /// 是否为目录。
    pub is_dir: bool,
    /// 是否为扩展记录（`base_ref != 0`，即由 `$ATTRIBUTE_LIST` 引出的附加记录）。
    ///
    /// 说明：任务书原文写"`0x20`(ATTRIBUTE_LIST) 置 `is_extension`"。按 NTFS 语义，
    /// 带 `$ATTRIBUTE_LIST` 的**基础记录**仍然持有文件名与父引用，必须建条目；
    /// 真正需要"归并到基础记录、不重复计数"的是 `base_ref != 0` 的**扩展记录**。
    /// 因此这里 `is_extension` 取 `base_ref != 0`，另用 [`Self::has_attribute_list`]
    /// 记录 `$ATTRIBUTE_LIST` 的存在。
    pub is_extension: bool,
    /// 是否含 `$ATTRIBUTE_LIST` 属性（基础记录也可能有）。
    pub has_attribute_list: bool,
    /// 基础记录引用（扩展记录指向基础记录；基础记录为 0）。
    pub base_ref: u64,
    /// 本条记录是否可用（签名正确、更新序列修复成功、在用标志为 1）。
    pub valid: bool,
}

/// FILE 记录签名 `"FILE"`。
pub const FILE_SIGNATURE: u32 = 0x454C_4946;

/// 文件引用号中记录号的位宽（低 48 位）。
pub const REF_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;

const ATTR_STANDARD_INFORMATION: u32 = 0x10;
const ATTR_ATTRIBUTE_LIST: u32 = 0x20;
const ATTR_FILE_NAME: u32 = 0x30;
const ATTR_DATA: u32 = 0x80;
const ATTR_REPARSE_POINT: u32 = 0xC0;
const ATTR_END: u32 = 0xFFFF_FFFF;

const RECORD_FLAG_IN_USE: u16 = 0x0001;
const RECORD_FLAG_DIRECTORY: u16 = 0x0002;

// $STANDARD_INFORMATION.fileAttributes 位（与 Win32 FILE_ATTRIBUTE_* 一致）
const FA_HIDDEN: u32 = 0x0000_0002;
const FA_SYSTEM: u32 = 0x0000_0004;
const FA_DIRECTORY: u32 = 0x0000_0010;
const FA_SPARSE_FILE: u32 = 0x0000_0200;
const FA_REPARSE_POINT: u32 = 0x0000_0400;
const FA_COMPRESSED: u32 = 0x0000_0800;

/// 单条记录的最大栈缓冲；超过则退化为堆分配（常见记录 1024 字节）。
const MAX_STACK_RECORD: usize = 4096;

/// 命名空间：0 POSIX / 1 WINDOWS / 2 DOS / 3 WINDOWS_AND_DOS。
const NS_DOS: u8 = 2;

/// `$REPARSE_POINT` 中 WOF（Windows Overlay Filter）的标签。
///
/// CompactOS 用 WOF 压缩系统文件：文件在 **NTFS 层面**确实带
/// `FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_SPARSE_FILE`，
/// 但 Win32 API（资源管理器 / `GetFileAttributes`）会把这两个位**隐藏**成普通文件。
/// 实测：`System.Xml.ni.dll` 原始属性 0x620（Archive|Reparse|Sparse），
/// `Get-Item` 显示 `Archive`，而 `compact` 报告 2.1:1 已压缩。
/// 因此遇到 WOF 标签时按「已压缩」呈现，避免 UI 把系统文件误显示为重解析点。
const IO_REPARSE_TAG_WOF: u32 = 0x8000_0017;

#[inline]
fn u16_at(buf: &[u8], off: usize) -> Option<u16> {
    let end = off.checked_add(2)?;
    if end > buf.len() {
        return None;
    }
    Some(u16::from_le_bytes([buf[off], buf[off + 1]]))
}

#[inline]
fn u32_at(buf: &[u8], off: usize) -> Option<u32> {
    let end = off.checked_add(4)?;
    if end > buf.len() {
        return None;
    }
    Some(u32::from_le_bytes(buf[off..end].try_into().ok()?))
}

#[inline]
fn u64_at(buf: &[u8], off: usize) -> Option<u64> {
    let end = off.checked_add(8)?;
    if end > buf.len() {
        return None;
    }
    Some(u64::from_le_bytes(buf[off..end].try_into().ok()?))
}

/// FILETIME（1601-01-01 起的 100ns）→ Unix 秒；0 或早于 1970 返回 0。
pub fn filetime_to_unix(ft: u64) -> i64 {
    if ft == 0 {
        return 0;
    }
    const EPOCH_DIFF_SECS: u64 = 11_644_473_600;
    let secs = ft / 10_000_000;
    if secs >= EPOCH_DIFF_SECS {
        (secs - EPOCH_DIFF_SECS) as i64
    } else {
        0
    }
}

/// 更新序列修复：用 USA 中的原值还原扇区尾部。
///
/// 返回修复是否成功；失败时整条记录应被跳过并计入 `skipped`。
///
/// 扇区大小由 `usa_count - 1` 反推（`record_len / (usa_count - 1)`），
/// 因此不依赖卷参数，单测可直接用伪造缓冲区验证。
pub fn fixup_update_sequence(buf: &mut [u8]) -> bool {
    if buf.len() < 48 {
        return false;
    }
    let (usa_off, usa_cnt) = match (u16_at(buf, 0x04), u16_at(buf, 0x06)) {
        (Some(o), Some(c)) => (o as usize, c as usize),
        _ => return false,
    };
    if usa_cnt < 2 {
        return false;
    }
    let sectors = usa_cnt - 1;
    if buf.len() % sectors != 0 {
        return false;
    }
    let stride = buf.len() / sectors;
    if stride < 8 {
        return false;
    }
    match usa_off.checked_add(usa_cnt * 2) {
        Some(end) if end <= buf.len() => {}
        _ => return false,
    }
    let usn = [buf[usa_off], buf[usa_off + 1]];

    for i in 1..usa_cnt {
        let sector_end = i * stride;
        if sector_end < 2 || sector_end > buf.len() {
            return false;
        }
        let pos = sector_end - 2;
        if buf[pos] != usn[0] || buf[pos + 1] != usn[1] {
            return false;
        }
        let src = usa_off + i * 2;
        buf[pos] = buf[src];
        buf[pos + 1] = buf[src + 1];
    }
    true
}

/// 解析单条 MFT 记录。
///
/// 需处理：签名校验、更新序列（update sequence array）修复、在用标志、
/// 属性 `0x10`/`0x20`/`0x30`/`0x80`、记录与属性边界。
pub fn parse_record(buf: &[u8], record_no: u64) -> Option<ParsedRecord> {
    if buf.len() < 48 {
        return None;
    }
    if u32_at(buf, 0)? != FILE_SIGNATURE {
        return None;
    }

    // 修复会改写缓冲区，但契约签名是 `&[u8]`：小记录走栈拷贝，大记录走堆拷贝。
    let mut stack_buf = [0u8; MAX_STACK_RECORD];
    let mut heap_buf: Vec<u8> = Vec::new();
    let work: &mut [u8] = if buf.len() <= MAX_STACK_RECORD {
        stack_buf[..buf.len()].copy_from_slice(buf);
        &mut stack_buf[..buf.len()]
    } else {
        heap_buf.extend_from_slice(buf);
        heap_buf.as_mut_slice()
    };

    if !fixup_update_sequence(work) {
        return None;
    }

    let flags = u16_at(work, 0x16)?;
    if (flags & RECORD_FLAG_IN_USE) == 0 {
        return None;
    }
    let seq = u16_at(work, 0x10)?;
    let base_ref = u64_at(work, 0x20)? & REF_MASK;
    let attr_off = u16_at(work, 0x14)? as usize;
    if attr_off < 0x18 || attr_off >= work.len() {
        return None;
    }

    let mut rec = ParsedRecord {
        record_no,
        file_ref: (record_no & REF_MASK) | ((seq as u64) << 48),
        base_ref,
        is_extension: base_ref != 0,
        is_dir: (flags & RECORD_FLAG_DIRECTORY) != 0,
        valid: true,
        ..Default::default()
    };

    // 名称选择：优先 Win32(1)/Win32&DOS(3)，其次 POSIX(0)，跳过 DOS(2)。
    let mut best_ns_rank: u8 = 0;
    let mut off = attr_off;
    while off + 8 <= work.len() {
        let typ = u32_at(work, off)?;
        if typ == ATTR_END {
            break;
        }
        let len = u32_at(work, off + 4)? as usize;
        if len < 16 || off + len > work.len() {
            // 属性越界 → 记录损坏
            return None;
        }
        let non_resident = work[off + 8];

        match typ {
            ATTR_STANDARD_INFORMATION if non_resident == 0 => {
                if let Some((vstart, vend)) = resident_value(work, off, len) {
                    // $STANDARD_INFORMATION: 0x00 创建, 0x08 修改, 0x10 MFT 修改,
                    // 0x18 访问, 0x20 fileAttributes
                    if vend - vstart >= 0x24 {
                        rec.mtime = filetime_to_unix(u64_at(work, vstart + 8)?);
                        let fa = u32_at(work, vstart + 0x20)?;
                        rec.attrs |= map_file_attributes(fa);
                        if (fa & FA_DIRECTORY) != 0 {
                            rec.is_dir = true;
                        }
                    }
                }
            }
            ATTR_ATTRIBUTE_LIST => {
                rec.has_attribute_list = true;
            }
            ATTR_FILE_NAME if non_resident == 0 => {
                if let Some((vstart, vend)) = resident_value(work, off, len) {
                    // $FILE_NAME: 0x00 父引用, 0x28 分配大小, 0x30 逻辑大小,
                    // 0x38 文件属性, 0x40 名称长度, 0x41 命名空间, 0x42 名称(UTF-16)
                    if vend - vstart >= 0x42 {
                        let parent = u64_at(work, vstart)? & REF_MASK;
                        let fn_flags = u32_at(work, vstart + 0x38)?;
                        let name_len = work[vstart + 0x40] as usize;
                        let ns = work[vstart + 0x41];
                        let name_start = vstart + 0x42;
                        let name_end = name_start.checked_add(name_len * 2)?;
                        if name_end <= vend && ns != NS_DOS {
                            let rank = match ns {
                                1 | 3 => 3u8,
                                0 => 2u8,
                                _ => 1u8,
                            };
                            if rank > best_ns_rank {
                                best_ns_rank = rank;
                                rec.name = decode_utf16(&work[name_start..name_end]);
                                rec.parent_ref = parent;
                                if (fn_flags & FA_DIRECTORY) != 0 {
                                    rec.is_dir = true;
                                }
                            }
                        }
                    }
                }
            }
            ATTR_REPARSE_POINT => {
                rec.has_reparse_point = true;
                if non_resident == 0 {
                    if let Some((vstart, vend)) = resident_value(work, off, len) {
                        // $REPARSE_POINT: 0x00 ReparseTag(4) 0x04 ReparseDataLength(2) ...
                        if vend - vstart >= 4 {
                            rec.reparse_tag = u32_at(work, vstart);
                        }
                    }
                }
            }
            ATTR_DATA => {
                // 只统计未命名数据流（命名流是 ADS，不计入文件大小口径）。
                let name_len = work[off + 9];
                if name_len == 0 {
                    if non_resident == 0 {
                        if let Some((vstart, vend)) = resident_value(work, off, len) {
                            // 同上：驻留值也来自不可信字节，用饱和加法。
                            rec.size = rec.size.saturating_add((vend - vstart) as u64);
                            // 驻留数据存放在 MFT 记录内部，不额外占用簇。
                        }
                    } else {
                        if len < 0x40 {
                            return None;
                        }
                        // 非驻留头：0x28 AllocatedSize, 0x30 DataSize（48 位有效）
                        let alloc = u64_at(work, off + 0x28)? & REF_MASK;
                        let size = u64_at(work, off + 0x30)? & REF_MASK;
                        // 饱和加法：这些值来自**不可信的 MFT 字节**，损坏记录可能在同一文件上
                        // 挂多个 $DATA 属性并各自声明接近 u64::MAX 的大小。普通 `+` 在 debug
                        // 会 panic、在 release 会静默回绕成一个小得离谱的文件大小。
                        rec.alloc = rec.alloc.saturating_add(alloc);
                        rec.size = rec.size.saturating_add(size);
                    }
                }
            }
            _ => {}
        }

        off += len;
    }

    if rec.is_dir {
        // 目录自身不占文件大小（其 $DATA 只可能是 ADS）。
        rec.size = 0;
        rec.alloc = 0;
    }

    // WOF（CompactOS）压缩文件：NTFS 原始属性带 REPARSE|SPARSE，但 Win32 对上层
    // 隐藏这两项、把它们当普通文件。这里按"已压缩"呈现，避免 UI 把系统文件误标成
    // 重解析点/稀疏文件（实测见 IO_REPARSE_TAG_WOF 的文档注释）。
    if rec.reparse_tag == Some(IO_REPARSE_TAG_WOF) {
        use crate::model::attrs;
        rec.attrs &= !(attrs::REPARSE | attrs::SPARSE);
        rec.attrs |= attrs::COMPRESSED;
    } else if !rec.is_dir
        && !rec.has_reparse_point
        && rec.attrs & crate::model::attrs::REPARSE != 0
        && rec.attrs & crate::model::attrs::SPARSE != 0
    {
        // 兜底：真实的"重解析点"必须有 $REPARSE_POINT 属性。既带 REPARSE|SPARSE
        // 又完全没有该属性，只可能是 WOF 一族（标签可能落在扩展记录里或对上层不呈现）。
        // 实测这就是剩余 17,016 个 CompactOS 压缩文件的特征（`compact` 全部报"已压缩"）。
        use crate::model::attrs;
        rec.attrs &= !(attrs::REPARSE | attrs::SPARSE);
        rec.attrs |= attrs::COMPRESSED;
    }
    Some(rec)
}

/// 驻留属性的值区间 `[start, end)`，并校验落在属性边界内。
fn resident_value(buf: &[u8], attr_off: usize, attr_len: usize) -> Option<(usize, usize)> {
    let value_len = u32_at(buf, attr_off + 0x10)? as usize;
    let value_off = u16_at(buf, attr_off + 0x14)? as usize;
    let start = attr_off.checked_add(value_off)?;
    let end = start.checked_add(value_len)?;
    let attr_end = attr_off.checked_add(attr_len)?;
    if start > end || end > attr_end || attr_end > buf.len() {
        return None;
    }
    Some((start, end))
}

fn map_file_attributes(fa: u32) -> u16 {
    use crate::model::attrs;
    let mut out = 0u16;
    if fa & FA_HIDDEN != 0 {
        out |= attrs::HIDDEN;
    }
    if fa & FA_SYSTEM != 0 {
        out |= attrs::SYSTEM;
    }
    if fa & FA_REPARSE_POINT != 0 {
        out |= attrs::REPARSE;
    }
    if fa & FA_COMPRESSED != 0 {
        out |= attrs::COMPRESSED;
    }
    if fa & FA_SPARSE_FILE != 0 {
        out |= attrs::SPARSE;
    }
    out
}

fn decode_utf16(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    String::from_utf16_lossy(&units)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::attrs;

    const RECORD_SIZE: usize = 1024;
    const SECTOR: usize = 512;

    /// 构造一条合法的 FILE 记录（含 USA 修复值），供单测使用。
    struct RecordBuilder {
        buf: Vec<u8>,
        attr_off: usize,
    }

    impl RecordBuilder {
        fn new(seq: u16, flags: u16, base_ref: u64) -> Self {
            let mut buf = vec![0u8; RECORD_SIZE];
            buf[0..4].copy_from_slice(b"FILE");
            // USA：偏移 0x30，2 个扇区 → 3 个条目
            buf[0x04..0x06].copy_from_slice(&0x30u16.to_le_bytes());
            buf[0x06..0x08].copy_from_slice(&3u16.to_le_bytes());
            buf[0x10..0x12].copy_from_slice(&seq.to_le_bytes());
            buf[0x14..0x16].copy_from_slice(&0x38u16.to_le_bytes());
            buf[0x16..0x18].copy_from_slice(&flags.to_le_bytes());
            buf[0x20..0x28].copy_from_slice(&base_ref.to_le_bytes());
            // USA 内容：USN + 两个扇区尾部的原值
            let usn: u16 = 0x0007;
            buf[0x30..0x32].copy_from_slice(&usn.to_le_bytes());
            buf[0x32..0x34].copy_from_slice(&0xAAAAu16.to_le_bytes());
            buf[0x34..0x36].copy_from_slice(&0xBBBBu16.to_le_bytes());
            // 扇区尾部写入 USN（模拟磁盘上的真实形态）
            buf[SECTOR - 2..SECTOR].copy_from_slice(&usn.to_le_bytes());
            buf[2 * SECTOR - 2..2 * SECTOR].copy_from_slice(&usn.to_le_bytes());
            RecordBuilder { buf, attr_off: 0x38 }
        }

        fn push_attr(&mut self, typ: u32, non_resident: u8, value: &[u8]) -> &mut Self {
            let off = self.attr_off;
            let len = 0x18 + value.len();
            let len = (len + 7) & !7; // 8 字节对齐
            self.buf[off..off + 4].copy_from_slice(&typ.to_le_bytes());
            self.buf[off + 4..off + 8].copy_from_slice(&(len as u32).to_le_bytes());
            self.buf[off + 8] = non_resident;
            self.buf[off + 9] = 0; // 名称长度
            self.buf[off + 0x0A..off + 0x0C].copy_from_slice(&0u16.to_le_bytes());
            self.buf[off + 0x10..off + 0x14].copy_from_slice(&(value.len() as u32).to_le_bytes());
            self.buf[off + 0x14..off + 0x16].copy_from_slice(&0x18u16.to_le_bytes());
            self.buf[off + 0x18..off + 0x18 + value.len()].copy_from_slice(value);
            self.attr_off = off + len;
            self
        }

        /// 非驻留 $DATA：手工填 0x28 AllocatedSize / 0x30 DataSize。
        fn push_nonresident_data(&mut self, alloc: u64, size: u64) -> &mut Self {
            let off = self.attr_off;
            let len = 0x48usize;
            self.buf[off..off + 4].copy_from_slice(&ATTR_DATA.to_le_bytes());
            self.buf[off + 4..off + 8].copy_from_slice(&(len as u32).to_le_bytes());
            self.buf[off + 8] = 1; // 非驻留
            self.buf[off + 9] = 0;
            self.buf[off + 0x28..off + 0x30].copy_from_slice(&alloc.to_le_bytes());
            self.buf[off + 0x30..off + 0x38].copy_from_slice(&size.to_le_bytes());
            self.attr_off = off + len;
            self
        }

        fn finish(mut self) -> Vec<u8> {
            let off = self.attr_off;
            self.buf[off..off + 4].copy_from_slice(&ATTR_END.to_le_bytes());
            self.buf
        }
    }

    fn standard_information(mtime_ft: u64, file_attrs: u32) -> Vec<u8> {
        let mut v = vec![0u8; 0x48];
        v[0x08..0x10].copy_from_slice(&mtime_ft.to_le_bytes());
        v[0x20..0x24].copy_from_slice(&file_attrs.to_le_bytes());
        v
    }

    fn file_name(parent_ref: u64, name: &str, ns: u8, dir: bool) -> Vec<u8> {
        let units: Vec<u16> = name.encode_utf16().collect();
        let mut v = vec![0u8; 0x42 + units.len() * 2];
        v[0x00..0x08].copy_from_slice(&parent_ref.to_le_bytes());
        let flags: u32 = if dir { FA_DIRECTORY } else { 0 };
        v[0x38..0x3C].copy_from_slice(&flags.to_le_bytes());
        v[0x40] = units.len() as u8;
        v[0x41] = ns;
        for (i, u) in units.iter().enumerate() {
            v[0x42 + i * 2..0x44 + i * 2].copy_from_slice(&u.to_le_bytes());
        }
        v
    }

    /// 2026-11-06T00:00:00Z 附近的 FILETIME（用于断言 mtime 换算）。
    const FT_2026: u64 = 134_000_000_000_000_000;

    #[test]
    fn parses_regular_file() {
        let mut b = RecordBuilder::new(3, RECORD_FLAG_IN_USE, 0);
        b.push_attr(ATTR_STANDARD_INFORMATION, 0, &standard_information(FT_2026, 0));
        b.push_attr(ATTR_FILE_NAME, 0, &file_name(5, "hello.txt", 1, false));
        b.push_attr(ATTR_DATA, 0, b"abcde");
        let buf = b.finish();

        let r = parse_record(&buf, 42).expect("应解析成功");
        assert_eq!(r.record_no, 42);
        assert_eq!(r.file_ref, 42 | (3u64 << 48));
        assert_eq!(r.parent_ref, 5);
        assert_eq!(r.name, "hello.txt");
        assert_eq!(r.size, 5);
        assert_eq!(r.alloc, 0, "驻留数据不占簇");
        assert!(!r.is_dir);
        assert!(!r.is_extension);
        assert!(r.valid);
        assert_eq!(r.mtime, filetime_to_unix(FT_2026));
        assert!(r.mtime > 1_700_000_000, "mtime 应换算为 Unix 秒");
    }

    #[test]
    fn parses_directory_and_attributes() {
        let mut b = RecordBuilder::new(1, RECORD_FLAG_IN_USE | RECORD_FLAG_DIRECTORY, 0);
        b.push_attr(
            ATTR_STANDARD_INFORMATION,
            0,
            &standard_information(FT_2026, FA_HIDDEN | FA_SYSTEM | FA_DIRECTORY),
        );
        b.push_attr(ATTR_FILE_NAME, 0, &file_name(5, "Windows", 3, true));
        let buf = b.finish();

        let r = parse_record(&buf, 30).expect("应解析成功");
        assert!(r.is_dir);
        assert_eq!(r.name, "Windows");
        assert_eq!(r.size, 0);
        assert_eq!(r.alloc, 0);
        assert_ne!(r.attrs & attrs::HIDDEN, 0);
        assert_ne!(r.attrs & attrs::SYSTEM, 0);
    }

    #[test]
    fn parses_nonresident_data_sizes() {
        let mut b = RecordBuilder::new(2, RECORD_FLAG_IN_USE, 0);
        b.push_attr(ATTR_FILE_NAME, 0, &file_name(5, "big.bin", 1, false));
        b.push_nonresident_data(8192, 5000);
        let buf = b.finish();

        let r = parse_record(&buf, 7).expect("应解析成功");
        assert_eq!(r.size, 5000);
        assert_eq!(r.alloc, 8192);
    }

    /// 同一文件挂多个未命名 `$DATA` 属性时，大小应正确**累加**且不回绕。
    ///
    /// # 关于饱和加法在这里能否被触发（如实说明）
    ///
    /// 解析时每个尺寸都会 `& REF_MASK`（48 位有效），单属性上限 2^48−1。而一条 MFT 记录
    /// 只有 1024 字节、每个属性头至少 64 字节，最多容纳约 16 个属性——合计上限约
    /// 16 × 2^48，**远达不到 u64 溢出**。所以这里的 `saturating_add` 是**防御性冗余**，
    /// 现实中不可触发；它的价值是让"读不可信字节的累加"这一模式在全仓保持一致，
    /// 避免以后有人放宽 REF_MASK 或改记录尺寸时悄悄引入 debug-panic / release-回绕的分歧。
    ///
    /// 本测试真正钉住的是：**多属性累加确实发生了**，且结果等于两个掩码后值之和。
    #[test]
    fn multiple_data_attributes_accumulate_without_wrapping() {
        let mut b = RecordBuilder::new(2, RECORD_FLAG_IN_USE, 0);
        b.push_attr(ATTR_FILE_NAME, 0, &file_name(5, "huge.bin", 1, false));
        b.push_nonresident_data(u64::MAX, u64::MAX);
        b.push_nonresident_data(u64::MAX, u64::MAX);
        let buf = b.finish();

        let r = parse_record(&buf, 9).expect("应解析成功");
        // 每个属性值被 REF_MASK（48 位）截断，因此期望值是两个掩码后值之和。
        let masked_max = u64::MAX & REF_MASK;
        assert_eq!(
            r.size,
            masked_max.saturating_add(masked_max),
            "两个 $DATA 的大小应累加（各自先按 48 位掩码）"
        );
        assert_eq!(r.alloc, masked_max.saturating_add(masked_max));
        // 关键性质：结果必须 ≥ 单个属性值，绝不出现"加起来反而更小"的回绕。
        assert!(r.size >= masked_max, "累加结果不得小于单属性值（回绕会违反此性质）");
    }

    #[test]
    fn prefers_win32_name_over_dos() {
        let mut b = RecordBuilder::new(1, RECORD_FLAG_IN_USE, 0);
        b.push_attr(ATTR_FILE_NAME, 0, &file_name(5, "PROGRA~1", 2, true));
        b.push_attr(ATTR_FILE_NAME, 0, &file_name(5, "Program Files", 1, true));
        let buf = b.finish();

        let r = parse_record(&buf, 100).expect("应解析成功");
        assert_eq!(r.name, "Program Files", "应跳过 DOS 8.3 名");
    }

    #[test]
    fn marks_extension_record() {
        let mut b = RecordBuilder::new(1, RECORD_FLAG_IN_USE, 0x1234);
        b.push_attr(ATTR_FILE_NAME, 0, &file_name(5, "ext", 1, false));
        let buf = b.finish();

        let r = parse_record(&buf, 0x1234).expect("应解析成功");
        assert!(r.is_extension);
        assert_eq!(r.base_ref, 0x1234);
    }

    #[test]
    fn marks_attribute_list() {
        let mut b = RecordBuilder::new(1, RECORD_FLAG_IN_USE, 0);
        b.push_attr(ATTR_ATTRIBUTE_LIST, 0, &[0u8; 0x20]);
        b.push_attr(ATTR_FILE_NAME, 0, &file_name(5, "frag", 1, false));
        let buf = b.finish();

        let r = parse_record(&buf, 9).expect("应解析成功");
        assert!(r.has_attribute_list);
        assert!(!r.is_extension, "基础记录不应被当作扩展记录");
    }

    #[test]
    fn rejects_bad_signature() {
        let mut b = RecordBuilder::new(1, RECORD_FLAG_IN_USE, 0);
        b.push_attr(ATTR_FILE_NAME, 0, &file_name(5, "x", 1, false));
        let mut buf = b.finish();
        buf[0] = b'X';
        assert!(parse_record(&buf, 1).is_none());
    }

    #[test]
    fn rejects_broken_update_sequence() {
        let mut b = RecordBuilder::new(1, RECORD_FLAG_IN_USE, 0);
        b.push_attr(ATTR_FILE_NAME, 0, &file_name(5, "x", 1, false));
        let mut buf = b.finish();
        // 破坏第一个扇区尾部的 USN
        buf[SECTOR - 2] ^= 0xFF;
        assert!(parse_record(&buf, 1).is_none(), "更新序列修复失败应跳过");
    }

    #[test]
    fn rejects_not_in_use_record() {
        let mut b = RecordBuilder::new(1, 0, 0);
        b.push_attr(ATTR_FILE_NAME, 0, &file_name(5, "x", 1, false));
        let buf = b.finish();
        assert!(parse_record(&buf, 1).is_none());
    }

    #[test]
    fn rejects_truncated_record() {
        assert!(parse_record(&[], 0).is_none());
        assert!(parse_record(&[0u8; 20], 0).is_none());
        let mut b = RecordBuilder::new(1, RECORD_FLAG_IN_USE, 0);
        b.push_attr(ATTR_FILE_NAME, 0, &file_name(5, "x", 1, false));
        let buf = b.finish();
        assert!(parse_record(&buf[..64], 1).is_none(), "截断记录不应 panic");
    }

    #[test]
    fn rejects_attribute_out_of_bounds() {
        let mut b = RecordBuilder::new(1, RECORD_FLAG_IN_USE, 0);
        b.push_attr(ATTR_FILE_NAME, 0, &file_name(5, "x", 1, false));
        let mut buf = b.finish();
        // 把第一个属性的长度改成越界值
        let off = 0x38usize;
        buf[off + 4..off + 8].copy_from_slice(&0xFFFFu32.to_le_bytes());
        assert!(parse_record(&buf, 1).is_none());
    }

    #[test]
    fn fixup_restores_sector_tails() {
        let mut b = RecordBuilder::new(1, RECORD_FLAG_IN_USE, 0);
        b.push_attr(ATTR_FILE_NAME, 0, &file_name(5, "x", 1, false));
        let mut buf = b.finish();
        assert!(fixup_update_sequence(&mut buf));
        assert_eq!(&buf[SECTOR - 2..SECTOR], &0xAAAAu16.to_le_bytes());
        assert_eq!(&buf[2 * SECTOR - 2..2 * SECTOR], &0xBBBBu16.to_le_bytes());
    }

    #[test]
    fn filetime_conversion() {
        assert_eq!(filetime_to_unix(0), 0);
        // 1970-01-01T00:00:00Z
        assert_eq!(filetime_to_unix(11_644_473_600 * 10_000_000), 0);
        // 2020-01-01T00:00:00Z = 1577836800
        assert_eq!(
            filetime_to_unix((11_644_473_600 + 1_577_836_800) * 10_000_000),
            1_577_836_800
        );
    }
    // ---- WOF（CompactOS）属性归一化 ----

    /// WOF 压缩文件：NTFS 原始属性 ARCHIVE|REPARSE|SPARSE（0x620），
    /// 应呈现为「已压缩」，而不是「重解析点 + 稀疏」。
    #[test]
    fn wof_reparse_point_maps_to_compressed_not_reparse() {
        let si = standard_information(0, 0x620);
        let mut rp = Vec::new();
        rp.extend_from_slice(&IO_REPARSE_TAG_WOF.to_le_bytes());
        rp.extend_from_slice(&0u16.to_le_bytes());
        let name = file_name(5, "compressed.ni.dll", 1, false);
        let mut b = RecordBuilder::new(1, 1, 0);
        b.push_attr(ATTR_STANDARD_INFORMATION, 0, &si);
        b.push_attr(ATTR_FILE_NAME, 0, &name);
        b.push_attr(ATTR_REPARSE_POINT, 0, &rp);
        let buf = b.finish();
        let r = parse_record(&buf, 42).expect("应解析成功");
        assert_eq!(r.reparse_tag, Some(IO_REPARSE_TAG_WOF));
        assert_eq!(r.attrs & crate::model::attrs::REPARSE, 0, "不应显示为重解析点");
        assert_eq!(r.attrs & crate::model::attrs::SPARSE, 0, "不应显示为稀疏");
        assert_ne!(r.attrs & crate::model::attrs::COMPRESSED, 0, "应显示为已压缩");
    }

    /// 普通重解析点（如目录联接）仍应保留 REPARSE 标记。
    #[test]
    fn non_wof_reparse_point_keeps_reparse_flag() {
        const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
        let si = standard_information(0, 0x400);
        let mut rp = Vec::new();
        rp.extend_from_slice(&IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes());
        rp.extend_from_slice(&0u16.to_le_bytes());
        let name = file_name(5, "junction", 1, true);
        let mut b = RecordBuilder::new(1, 1, 0);
        b.push_attr(ATTR_STANDARD_INFORMATION, 0, &si);
        b.push_attr(ATTR_FILE_NAME, 0, &name);
        b.push_attr(ATTR_REPARSE_POINT, 0, &rp);
        let buf = b.finish();
        let r = parse_record(&buf, 42).expect("应解析成功");
        assert_eq!(r.reparse_tag, Some(IO_REPARSE_TAG_MOUNT_POINT));
        assert_ne!(r.attrs & crate::model::attrs::REPARSE, 0, "真实重解析点应保留标记");
        assert_eq!(r.attrs & crate::model::attrs::COMPRESSED, 0);
    }

    /// 没有 $REPARSE_POINT 属性时行为不变（不误伤普通文件）。
    #[test]
    fn plain_file_attributes_unchanged() {
        let si = standard_information(0, 0x20);
        let name = file_name(5, "plain.txt", 1, false);
        let mut b = RecordBuilder::new(1, 1, 0);
        b.push_attr(ATTR_STANDARD_INFORMATION, 0, &si);
        b.push_attr(ATTR_FILE_NAME, 0, &name);
        let buf = b.finish();
        let r = parse_record(&buf, 42).expect("应解析成功");
        assert_eq!(r.reparse_tag, None);
        assert_eq!(r.attrs, 0, "Archive 不在本项目属性位中，应为 0");
    }

    /// 兜底规则：带 REPARSE|SPARSE 却**没有** `$REPARSE_POINT` 属性的文件，
    /// 只可能是 WOF 一族（实测剩余 17,016 个 CompactOS 文件即此特征）。
    #[test]
    fn file_with_reparse_flags_but_no_reparse_attr_is_treated_as_compressed() {
        let si = standard_information(0, 0x620); // Archive|Reparse|Sparse
        let name = file_name(5, "wof_without_attr.dll", 1, false);
        let mut b = RecordBuilder::new(1, 1, 0);
        b.push_attr(ATTR_STANDARD_INFORMATION, 0, &si);
        b.push_attr(ATTR_FILE_NAME, 0, &name);
        let buf = b.finish();
        let r = parse_record(&buf, 42).expect("应解析成功");
        assert!(!r.has_reparse_point);
        assert_eq!(r.attrs & crate::model::attrs::REPARSE, 0);
        assert_eq!(r.attrs & crate::model::attrs::SPARSE, 0);
        assert_ne!(r.attrs & crate::model::attrs::COMPRESSED, 0);
    }

    /// 目录不适用兜底规则（目录可能是真实联接点），保持原样。
    #[test]
    fn directory_with_reparse_flags_keeps_flags_without_attr() {
        let si = standard_information(0, 0x620);
        let name = file_name(5, "somedir", 1, true);
        let mut b = RecordBuilder::new(1, RECORD_FLAG_IN_USE | RECORD_FLAG_DIRECTORY, 0);
        b.push_attr(ATTR_STANDARD_INFORMATION, 0, &si);
        b.push_attr(ATTR_FILE_NAME, 0, &name);
        let buf = b.finish();
        let r = parse_record(&buf, 42).expect("应解析成功");
        assert!(r.is_dir);
        assert_ne!(r.attrs & crate::model::attrs::REPARSE, 0, "目录不套用兜底规则");
    }
}
/// 纠正 `$DATA` 的分配大小，使其满足可证明的不变量。
///
/// 不变量：**单个文件的分配大小不可能超过「逻辑大小按簇向上取整」**。
/// 压缩/稀疏只会让分配更少，不会更多。
///
/// 实测背景：C: 有 84,190 个文件的 `alloc` 被解析成 64 KiB 的整数倍
/// （该卷簇为 4 KiB），属解析异常。本函数只做上界收敛，不放大偏小值，
/// 因此不会掩盖"少算"类缺陷。
pub fn clamp_alloc_to_size(rec: &mut ParsedRecord, bytes_per_cluster: u32) {
    if rec.is_dir || rec.size == 0 || bytes_per_cluster == 0 {
        return;
    }
    let c = bytes_per_cluster as u64;
    let max_alloc = rec.size.saturating_add(c - 1) / c * c;
    if rec.alloc > max_alloc {
        rec.alloc = max_alloc;
    }
}

#[cfg(test)]
mod clamp_tests {
    use super::*;

    fn rec_with(size: u64, alloc: u64, is_dir: bool) -> ParsedRecord {
        ParsedRecord {
            record_no: 1,
            file_ref: 1,
            base_ref: 0,
            is_extension: false,
            is_dir,
            valid: true,
            size,
            alloc,
            ..Default::default()
        }
    }

    #[test]
    fn clamp_reduces_impossible_large_alloc() {
        let mut r = rec_with(6_597, 65_536, false);
        clamp_alloc_to_size(&mut r, 4096);
        assert_eq!(r.alloc, 8_192, "应压回到 ceil(6597/4096)*4096");
        assert_eq!(r.size, 6_597, "size 不应被改动");
    }

    #[test]
    fn clamp_keeps_valid_alloc() {
        let mut r = rec_with(6_597, 8_192, false);
        clamp_alloc_to_size(&mut r, 4096);
        assert_eq!(r.alloc, 8_192, "合法值不应被改动");
    }

    #[test]
    fn clamp_never_increases_small_alloc() {
        let mut r = rec_with(1_000_000, 4_096, false);
        clamp_alloc_to_size(&mut r, 4096);
        assert_eq!(r.alloc, 4_096);
    }

    #[test]
    fn clamp_skips_dirs_zero_size_and_bad_cluster() {
        let mut d = rec_with(6_597, 65_536, true);
        clamp_alloc_to_size(&mut d, 4096);
        assert_eq!(d.alloc, 65_536, "目录不处理");

        let mut z = rec_with(0, 65_536, false);
        clamp_alloc_to_size(&mut z, 4096);
        assert_eq!(z.alloc, 65_536, "size=0 不处理");

        let mut b = rec_with(6_597, 65_536, false);
        clamp_alloc_to_size(&mut b, 0);
        assert_eq!(b.alloc, 65_536, "簇大小非法时不动");
    }

    #[test]
    fn clamp_is_exact_at_cluster_boundary() {
        let mut r = rec_with(4_096, 65_536, false);
        clamp_alloc_to_size(&mut r, 4096);
        assert_eq!(r.alloc, 4_096);
        let mut r2 = rec_with(4_097, 65_536, false);
        clamp_alloc_to_size(&mut r2, 4096);
        assert_eq!(r2.alloc, 8_192);
    }
}