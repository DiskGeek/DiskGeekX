//! `parse_record` 对**不可信输入**的健壮性测试。
//!
//! 存在意义：MFT 记录来自磁盘，而磁盘可能损坏、被第三方工具写坏、或在读取过程中
//! 变化。`parse_record` 是唯一直接消费这些原始字节的地方，一旦它对畸形输入 panic：
//! - Debug 构建：`scan::start` 的 `catch_unwind` 会兜住，转成 `Error` 事件；
//! - **Release 构建**：如果 `[profile.release]` 设了 `panic = "abort"`，`catch_unwind`
//!   完全失效，整个进程直接终止（用户看到程序闪退，正在进行的扫描全部丢失）。
//!
//! 因此本文件用三类畸形输入验证 `parse_record` **永不 panic**：
//! 1. 全零 / 全 0xFF / 各类截断长度；
//! 2. 签名正确但内部字段被随机化（最接近"真实损坏"的形态）；
//! 3. 伪随机字节流（确定性种子，可复现）。
//!
//! 不涉及磁盘 I/O，非管理员会话可跑。

use spacelens::scan::mft::{parse_record, FILE_SIGNATURE};

const RECORD_SIZE: usize = 1024;

/// 确定性伪随机（xorshift64*），避免引入 rand 依赖，且失败可复现。
fn xorshift(state: &mut u64) -> u64 {
    let mut x = *state;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    *state = x;
    x.wrapping_mul(0x2545_F491_4F6C_DD1D)
}

fn fill_random(buf: &mut [u8], state: &mut u64) {
    let mut i = 0;
    while i < buf.len() {
        let v = xorshift(state).to_le_bytes();
        let n = v.len().min(buf.len() - i);
        buf[i..i + n].copy_from_slice(&v[..n]);
        i += n;
    }
}

/// 所有零字节：签名不对，应安全返回 None。
#[test]
fn all_zero_record_returns_none_without_panic() {
    let buf = vec![0u8; RECORD_SIZE];
    assert!(parse_record(&buf, 0).is_none());
}

/// 所有 0xFF：签名、USA、属性边界全是垃圾，最容易触发越界。
#[test]
fn all_ff_record_returns_none_without_panic() {
    let buf = vec![0xFFu8; RECORD_SIZE];
    // 不能断言一定是 None（0xFFFFFFFF 的签名不等于 FILE，所以应为 None）
    assert!(parse_record(&buf, 0).is_none());
}

/// 各种截断长度都必须安全（不能因索引越界 panic）。
#[test]
fn truncated_buffers_are_safe() {
    let mut state = 0x1234_5678_9ABC_DEF0u64;
    for len in [0usize, 1, 2, 3, 4, 8, 16, 47, 48, 49, 64, 100, 511, 512, 1023] {
        let mut buf = vec![0u8; len];
        fill_random(&mut buf, &mut state);
        if len >= 4 {
            buf[0..4].copy_from_slice(&FILE_SIGNATURE.to_le_bytes());
        }
        let _ = parse_record(&buf, 0); // 只要不 panic 即通过
    }
}

/// 签名正确但其余字段随机：最接近"真实损坏记录"的形态。
#[test]
fn valid_signature_with_random_body_never_panics() {
    let mut state = 0xDEAD_BEEF_CAFE_1234u64;
    for _ in 0..2000 {
        let mut buf = vec![0u8; RECORD_SIZE];
        fill_random(&mut buf, &mut state);
        buf[0..4].copy_from_slice(&FILE_SIGNATURE.to_le_bytes());
        let _ = parse_record(&buf, state % 100_000);
    }
}

/// 纯伪随机字节流（含签名随机的分支）。
#[test]
fn fully_random_buffers_never_panic() {
    let mut state = 0x0F1E_2D3C_4B5A_6978u64;
    for _ in 0..2000 {
        let mut buf = vec![0u8; RECORD_SIZE];
        fill_random(&mut buf, &mut state);
        let _ = parse_record(&buf, state % 1_000_000);
    }
}

/// 定向构造：让 USA 计数/偏移指向合法范围之外（最容易越界的路径）。
#[test]
fn hostile_update_sequence_fields_never_panic() {
    let mut state = 0xAAAA_BBBB_CCCC_DDDDu64;
    let hostile_u16 = [0u16, 1, 2, 47, 48, 49, 510, 511, 512, 1023, 1024, u16::MAX];
    for &usa_off in &hostile_u16 {
        for &usa_cnt in &hostile_u16 {
            let mut buf = vec![0xCDu8; RECORD_SIZE];
            fill_random(&mut buf, &mut state);
            buf[0..4].copy_from_slice(&FILE_SIGNATURE.to_le_bytes());
            buf[4..6].copy_from_slice(&usa_off.to_le_bytes());
            buf[6..8].copy_from_slice(&usa_cnt.to_le_bytes());
            let _ = parse_record(&buf, 0);
        }
    }
}

/// 定向构造：属性链表被写坏（长度为 0、超大、或互相重叠），必须不 panic。
#[test]
fn hostile_attribute_chain_never_panics() {
    let mut state = 0x1111_2222_3333_4444u64;
    let hostile_offsets = [0u16, 0x18, 0x30, 0x38, 0x40, 1023, u16::MAX];
    let hostile_lens = [0u32, 1, 8, 16, 24, 0x40, 1024, u32::MAX];

    for &attr_off in &hostile_offsets {
        for &len in &hostile_lens {
            let mut buf = vec![0u8; RECORD_SIZE];
            fill_random(&mut buf, &mut state);
            buf[0..4].copy_from_slice(&FILE_SIGNATURE.to_le_bytes());
            buf[4..6].copy_from_slice(&0x30u16.to_le_bytes()); // USA 偏移
            buf[6..8].copy_from_slice(&3u16.to_le_bytes()); // USA 计数
            buf[0x14..0x16].copy_from_slice(&attr_off.to_le_bytes());
            buf[0x16..0x18].copy_from_slice(&1u16.to_le_bytes()); // 在用
            // 在 attr_off 处放一个类型 0x30、长度被指定的属性头
            let off = attr_off as usize;
            if off + 8 <= buf.len() {
                buf[off..off + 4].copy_from_slice(&0x30u32.to_le_bytes());
                buf[off + 4..off + 8].copy_from_slice(&len.to_le_bytes());
            }
            let _ = parse_record(&buf, 7);
        }
    }
}

/// `filetime_to_unix` 对极端值不应 panic（负值/溢出）。
#[test]
fn extreme_filetime_conversion_is_safe() {
    use spacelens::scan::mft::filetime_to_unix;
    for ft in [0u64, 1, u64::MAX, u64::MAX / 2, 116_444_736_000_000_000] {
        let _ = filetime_to_unix(ft);
    }
}
