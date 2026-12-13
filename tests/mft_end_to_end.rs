//! MFT 全链路端到端测试（字节级合成记录 → 解析 → 建树 → 后序汇总）。
//!
//! 存在意义：`scan::mft` 的单测逐字段验证解析，`scan::tree` 的单测用手工构造的
//! `ParsedRecord` 验证建树。**两者之间从未被串起来测过**——如果解析侧与建树侧对
//! 「父引用 / 记录号的键」理解不一致（例如一边用完整文件引用、另一边用低 48 位），
//! 单测会全绿而真机建不出树。本文件补上这段。
//!
//! 记录布局依据 NTFS 规范（record 1024 B / sector 512 B）：
//! ```text
//! 0x00 "FILE"   0x04 USA off=0x30   0x06 USA cnt=3
//! 0x08 LSN(8)   0x10 seq(2)  0x12 link(2)  0x14 attr_off(2)  0x16 flags(2)
//! 0x18 used(4)  0x1C alloc(4)  0x20 base_ref(8)  0x28 next_id(2)  0x2C record_no(4)
//! 0x30 USA: [USN][fixup0][fixup1]
//! 0x38 属性区...
//! ```
//! 本测试**不涉及任何磁盘 I/O**，因此非管理员会话也能跑，可在无管理员环境证明
//! 「MFT 记录字节 → 目录树」这一段是正确的。真机卷读取仍需管理员，属另一层。

use spacelens::model::Tree;
use spacelens::scan::mft::{parse_record, ParsedRecord};
use spacelens::scan::tree::TreeBuilder;

const RECORD_SIZE: usize = 1024;
const USA_OFF: usize = 0x30;
const USA_CNT: u16 = 3; // USN + 2 个扇区
const ATTR_OFF: usize = 0x38;
const USN: [u8; 2] = [0x5A, 0xA5];

const FA_DIRECTORY: u32 = 0x0010;

// ---------- 构造辅助 ----------

fn put_u16(b: &mut [u8], off: usize, v: u16) {
    b[off..off + 2].copy_from_slice(&v.to_le_bytes());
}
fn put_u32(b: &mut [u8], off: usize, v: u32) {
    b[off..off + 4].copy_from_slice(&v.to_le_bytes());
}
fn put_u64(b: &mut [u8], off: usize, v: u64) {
    b[off..off + 8].copy_from_slice(&v.to_le_bytes());
}
fn put_u16s(b: &mut [u8], off: usize, s: &[u16]) {
    for (i, ch) in s.iter().enumerate() {
        put_u16(b, off + i * 2, *ch);
    }
}

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// 驻留属性头（0x18 字节），返回属性总长（8 字节对齐）。
fn resident_attr(buf: &mut [u8], off: usize, typ: u32, value: &[u8], attr_id: u16) -> usize {
    let value_off = 0x18usize;
    let raw = value_off + value.len();
    let len = (raw + 7) & !7; // 8 字节对齐
    put_u32(buf, off, typ);
    put_u32(buf, off + 4, len as u32);
    buf[off + 8] = 0; // 非驻留 = 0
    buf[off + 9] = 0; // 名称长度
    put_u16(buf, off + 0x0A, 0); // 名称偏移
    put_u16(buf, off + 0x0C, 0); // 标志
    put_u16(buf, off + 0x0E, attr_id);
    put_u32(buf, off + 0x10, value.len() as u32);
    put_u16(buf, off + 0x14, value_off as u16);
    buf[off + 0x16] = 0; // indexed
    buf[off + 0x17] = 0;
    buf[off + value_off..off + value_off + value.len()].copy_from_slice(value);
    len
}

/// 非驻留 $DATA 属性（0x40 字节头）。
fn nonresident_data_attr(buf: &mut [u8], off: usize, alloc: u64, size: u64, attr_id: u16) -> usize {
    let len = 0x48usize;
    put_u32(buf, off, 0x80);
    put_u32(buf, off + 4, len as u32);
    buf[off + 8] = 1; // 非驻留
    buf[off + 9] = 0; // 无名 → 主数据流
    put_u16(buf, off + 0x0E, attr_id);
    put_u64(buf, off + 0x10, 0); // 起始 VCN
    put_u64(buf, off + 0x18, 0); // 末 VCN
    put_u16(buf, off + 0x20, 0x40); // 数据run偏移（本测试不解析run）
    put_u16(buf, off + 0x22, 0);
    put_u64(buf, off + 0x28, alloc);
    put_u64(buf, off + 0x30, size);
    put_u64(buf, off + 0x38, size);
    len
}

/// 构造一条 MFT 记录。
fn build_record(
    record_no: u64,
    seq: u16,
    is_dir: bool,
    in_use: bool,
    parent_ref: u64,
    name: &str,
    mtime_filetime: u64,
    data: DataKind,
    base_ref: u64,
    has_attr_list: bool,
) -> Vec<u8> {
    let mut b = vec![0u8; RECORD_SIZE];
    b[0..4].copy_from_slice(b"FILE");
    put_u16(&mut b, 0x04, USA_OFF as u16);
    put_u16(&mut b, 0x06, USA_CNT);
    put_u64(&mut b, 0x08, 0); // LSN
    put_u16(&mut b, 0x10, seq);
    put_u16(&mut b, 0x12, 1);
    put_u16(&mut b, 0x14, ATTR_OFF as u16);
    let mut flags = 0u16;
    if in_use {
        flags |= 0x0001;
    }
    if is_dir {
        flags |= 0x0002;
    }
    put_u16(&mut b, 0x16, flags);
    put_u32(&mut b, 0x1C, RECORD_SIZE as u32);
    put_u64(&mut b, 0x20, base_ref);
    put_u32(&mut b, 0x2C, record_no as u32);

    let mut off = ATTR_OFF;
    let mut id = 0u16;

    // $STANDARD_INFORMATION：0x00 创建 / 0x08 修改 / 0x10 MFT改 / 0x18 访问 / 0x20 属性位
    if base_ref == 0 {
        let mut si = vec![0u8; 0x48];
        put_u64(&mut si, 0x00, mtime_filetime);
        put_u64(&mut si, 0x08, mtime_filetime);
        put_u64(&mut si, 0x10, mtime_filetime);
        put_u64(&mut si, 0x18, mtime_filetime);
        put_u32(&mut si, 0x20, if is_dir { FA_DIRECTORY } else { 0x80 }); // 0x80 = ARCHIVE
        id += 1;
        off += resident_attr(&mut b, off, 0x10, &si, id);
    }

    if has_attr_list {
        let al = vec![0u8; 0x20];
        id += 1;
        off += resident_attr(&mut b, off, 0x20, &al, id);
    }

    // $FILE_NAME：父引用(0) 创建(8) 修改(0x10) MFT改(0x18) 访问(0x20)
    //             分配(0x28) 逻辑(0x30) 属性(0x38) reparse(0x3C) 名长(0x40) 命名空间(0x41) 名(0x42)
    if !name.is_empty() {
        let u16name = utf16(name);
        let mut fnv = vec![0u8; 0x42 + u16name.len() * 2];
        put_u64(&mut fnv, 0x00, parent_ref);
        put_u64(&mut fnv, 0x08, mtime_filetime);
        put_u64(&mut fnv, 0x10, mtime_filetime);
        put_u64(&mut fnv, 0x18, mtime_filetime);
        put_u64(&mut fnv, 0x20, mtime_filetime);
        let (alloc, real) = match data {
            DataKind::None => (0u64, 0u64),
            DataKind::Resident(n) => (n as u64, n as u64),
            DataKind::NonResident { alloc, size } => (alloc, size),
        };
        put_u64(&mut fnv, 0x28, alloc);
        put_u64(&mut fnv, 0x30, real);
        put_u32(&mut fnv, 0x38, if is_dir { FA_DIRECTORY } else { 0x80 });
        fnv[0x40] = u16name.len() as u8;
        fnv[0x41] = 1; // Win32 命名空间（3 = Win32&DOS）
        put_u16s(&mut fnv, 0x42, &u16name);
        id += 1;
        off += resident_attr(&mut b, off, 0x30, &fnv, id);
    }

    match data {
        DataKind::None => {}
        DataKind::Resident(n) => {
            let payload = vec![0xABu8; n];
            id += 1;
            off += resident_attr(&mut b, off, 0x80, &payload, id);
        }
        DataKind::NonResident { alloc, size } => {
            id += 1;
            off += nonresident_data_attr(&mut b, off, alloc, size, id);
        }
    }

    // 属性结束标记
    put_u32(&mut b, off, 0xFFFF_FFFF);
    off += 8;
    put_u32(&mut b, 0x18, off as u32); // used size

    // 更新序列：把两个扇区尾部替换为 USN，原值存入 USA
    b[USA_OFF..USA_OFF + 2].copy_from_slice(&USN);
    let sector_end_0 = 512;
    let sector_end_1 = 1024;
    b[USA_OFF + 2] = b[sector_end_0 - 2];
    b[USA_OFF + 3] = b[sector_end_0 - 1];
    b[USA_OFF + 4] = b[sector_end_1 - 2];
    b[USA_OFF + 5] = b[sector_end_1 - 1];
    b[sector_end_0 - 2..sector_end_0].copy_from_slice(&USN);
    b[sector_end_1 - 2..sector_end_1].copy_from_slice(&USN);

    b
}

#[derive(Clone, Copy)]
enum DataKind {
    None,
    Resident(usize),
    NonResident { alloc: u64, size: u64 },
}

/// 固定的 FILETIME（2024-01-01T00:00:00Z）。
const T: u64 = 133_485_984_000_000_000;

/// 构造一棵与真实卷同构的小树：
///   C:\ (5)
///   ├─ Windows (100)          dir
///   │   └─ System32 (101)     dir
///   │       └─ kernel32.dll (102)  1_234_567 字节（非驻留）
///   ├─ notepad.exe (103)      驻留 100 字节
///   └─ evilext (104)          扩展记录（base_ref=102）→ 必须被合并、不建条目
fn synthetic_mft() -> Vec<Vec<u8>> {
    vec![
        build_record(5, 1, true, true, 5, "C:\\", T, DataKind::None, 0, false),
        build_record(100, 1, true, true, 5, "Windows", T, DataKind::None, 0, false),
        build_record(101, 1, true, true, 100, "System32", T, DataKind::None, 0, false),
        build_record(
            102,
            1,
            false,
            true,
            101,
            "kernel32.dll",
            T,
            DataKind::NonResident {
                alloc: 1_236_992,
                size: 1_234_567,
            },
            0,
            false,
        ),
        build_record(
            103,
            1,
            false,
            true,
            5,
            "notepad.exe",
            T,
            DataKind::Resident(100),
            0,
            false,
        ),
        // 扩展记录：有 base_ref，无名称 → 应被归并
        build_record(104, 1, false, true, 0, "", T, DataKind::None, 102, false),
    ]
}

/// 合成记录使用的真实记录号，必须与 `$FILE_NAME` 中编码的父引用一致。
const RECORD_NOS: [u64; 6] = [5, 100, 101, 102, 103, 104];

fn parse_all(records: &[Vec<u8>]) -> Vec<ParsedRecord> {
    records
        .iter()
        .enumerate()
        .map(|(i, bytes)| {
            parse_record(bytes, RECORD_NOS[i])
                .unwrap_or_else(|| panic!("第 {i} 条记录解析失败"))
        })
        .collect()
}

/// 逐条解析全部通过，且关键字段与构造值一致。
#[test]
fn parses_every_synthetic_record() {
    let raws = synthetic_mft();
    let parsed = parse_all(&raws);
    assert_eq!(parsed.len(), 6);
    for r in &parsed {
        assert!(r.valid, "记录 {} 应有效", r.record_no);
    }
    // 目录与其名称
    assert!(parsed[1].is_dir);
    assert_eq!(parsed[1].name, "Windows");
    // 父引用 = 记录 5（低 48 位）
    assert_eq!(parsed[1].parent_ref, 5);
    // 非驻留数据大小
    assert_eq!(parsed[3].size, 1_234_567);
    assert_eq!(parsed[3].alloc, 1_236_992);
    // 驻留数据大小 = 值长度
    assert_eq!(parsed[4].size, 100);
    // 扩展记录
    assert!(parsed[5].is_extension, "base_ref != 0 必须标记为扩展记录");
    // 修改时间已转换
    assert!(parsed[3].mtime > 0, "mtime 应被解析为 Unix 秒");
}

/// **核心**：解析结果直接喂给 TreeBuilder，验证目录树与汇总正确。
#[test]
fn builds_correct_tree_from_synthetic_mft() {
    let raws = synthetic_mft();
    let parsed = parse_all(&raws);

    let mut builder = TreeBuilder::new("C:\\");
    builder.push_batch(&parsed);
    let tree: Tree = builder.finish();

    // 根 + Windows + System32 + kernel32.dll + notepad.exe = 5
    // （扩展记录被归并，不建条目）
    assert_eq!(tree.entries.len(), 5, "扩展记录不应产生条目");

    let root = &tree.entries[0];
    assert_eq!(root.name, "C:\\");
    assert!(root.is_dir());
    assert_eq!(root.files, 2, "递归文件数应为 kernel32.dll + notepad.exe");
    assert_eq!(
        root.size,
        1_234_567 + 100,
        "根目录逻辑大小应为两个文件之和"
    );
    assert_eq!(root.alloc, 1_236_992, "驻留数据不额外计分配大小");

    // 层级：Windows 是 System32 的父，System32 是 kernel32.dll 的父
    let find = |name: &str| {
        tree.entries
            .iter()
            .position(|e| e.name == name)
            .unwrap_or_else(|| panic!("找不到节点 {name}"))
    };
    let windows = find("Windows");
    let system32 = find("System32");
    let kernel = find("kernel32.dll");

    assert_eq!(
        tree.entries[system32].parent,
        Some(windows as u32),
        "System32 的父应为 Windows"
    );
    assert_eq!(
        tree.entries[kernel].parent,
        Some(system32 as u32),
        "kernel32.dll 的父应为 System32"
    );
    assert_eq!(tree.entries[windows].files, 1, "Windows 下只有 kernel32.dll");
    assert_eq!(tree.entries[windows].size, 1_234_567);

    // children 索引与 parent 互为逆
    for (i, _e) in tree.entries.iter().enumerate() {
        for &c in &tree.children[i] {
            assert_eq!(
                tree.entries[c as usize].parent,
                Some(i as u32),
                "children 与 parent 必须互为逆"
            );
        }
    }
}

/// 父记录比子记录后到达时，必须先建占位再补全——这是 MFT 记录乱序的常态。
#[test]
fn child_before_parent_is_reattached() {
    let raws = synthetic_mft();
    let parsed = parse_all(&raws);

    // 故意打乱：先插子项，最后才插父目录
    let mut shuffled: Vec<ParsedRecord> = parsed.clone();
    shuffled.reverse();

    let mut builder = TreeBuilder::new("C:\\");
    builder.push_batch(&shuffled);
    let tree = builder.finish();

    assert_eq!(tree.entries.len(), 5);
    let get = |name: &str| {
        tree.entries
            .iter()
            .position(|e| e.name == name)
            .unwrap_or_else(|| panic!("乱序插入后找不到 {name}"))
    };
    let windows = get("Windows");
    let system32 = get("System32");
    let kernel = get("kernel32.dll");
    assert_eq!(tree.entries[system32].parent, Some(windows as u32));
    assert_eq!(tree.entries[kernel].parent, Some(system32 as u32));
    assert_eq!(tree.entries[0].files, 2, "乱序不应影响汇总");
    assert_eq!(tree.entries[0].size, 1_234_667);
}

/// 损坏记录（签名坏）应被计入 skipped，且不影响其余记录建树。
#[test]
fn corrupted_record_is_skipped_but_tree_still_builds() {
    let mut raws = synthetic_mft();
    // 破坏 System32 记录（索引 2）的签名
    raws[2][0..4].copy_from_slice(b"BAAD");

    let mut parsed = Vec::new();
    for (i, bytes) in raws.iter().enumerate() {
        let no = RECORD_NOS[i];
        match parse_record(bytes, no) {
            Some(r) => parsed.push(r),
            None => parsed.push(ParsedRecord {
                record_no: no,
                valid: false,
                ..Default::default()
            }),
        }
    }

    let mut builder = TreeBuilder::new("C:\\");
    builder.push_batch(&parsed);
    let skipped = builder.skipped();
    let tree = builder.finish();

    assert!(skipped >= 1, "坏记录必须计入 skipped");
    // 少了 System32 与其子项 → 根 + Windows + kernel32(占位) + notepad
    assert!(tree.entries.len() <= 5);
    // 关键：不 panic、仍能产出树
    assert!(tree.entries[0].is_dir());
}

/// 字节级端到端：`$DATA` 落在**扩展记录**里时，其尺寸必须并入基础记录。
///
/// 现实背景：NTFS 基础记录只有 1024 字节，放不下全部属性时会把 `$DATA` 挪到
/// `$ATTRIBUTE_LIST` 引出的扩展记录里——典型是高度碎片化的大文件。早期实现把扩展
/// 记录整条丢弃，导致这类文件的尺寸完全不进汇总（实测 C: 有 54,413 条扩展记录被丢，
/// 汇总比系统报告的已用空间少算 26.7%）。
///
/// 本测试从**真实字节**走完整链路（parse_record → TreeBuilder → finalize），
/// 而不只是构造 ParsedRecord 结构体，确保解析与建树两侧对 `base_ref` 的理解一致。
#[test]
fn extension_record_data_reaches_root_totals() {
    const GB20: u64 = 20 << 30;
    let recs = vec![
        // 根目录
        build_record(5, 1, true, true, 0, "C:\\", T, DataKind::None, 0, false),
        // 基础记录：有名字，但自身没有 $DATA（数据在扩展记录里）
        build_record(100, 1, false, true, 5, "big.bin", T, DataKind::None, 0, false),
        // 扩展记录：base_ref 指向记录号 100，携带 20 GB 的 $DATA
        build_record(
            200,
            1,
            false,
            true,
            0,
            "",
            T,
            DataKind::NonResident {
                alloc: GB20,
                size: GB20,
            },
            100,
            false,
        ),
    ];

    let parsed = parse_all(&recs);
    assert!(
        parsed.iter().any(|r| r.is_extension),
        "扩展记录应被识别为 is_extension"
    );

    let mut b = TreeBuilder::new("C:\\");
    b.push_batch(&parsed);
    let tree = b.finish();

    assert_eq!(tree.entries.len(), 2, "扩展记录不应新建条目");
    assert_eq!(
        tree.entries[0].size, GB20,
        "扩展记录里的 $DATA 必须并入根汇总（否则整卷大小会少算）"
    );
    assert_eq!(tree.entries[0].alloc, GB20);
    assert_eq!(tree.entries[0].files, 1, "只应计 1 个文件");
}