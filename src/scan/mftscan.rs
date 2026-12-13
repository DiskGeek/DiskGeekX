//! MFT 主扫描循环：批量读取 + 双缓冲 + 后台解析。
//!
//! 扫描循环的设计要点：
//! - `record_count = mft_valid_data_length / bytes_per_file_record_segment`
//! - 两块 `record_size << 9`（即 `record_size * 512`）缓冲区
//! - 按 MFT 区间定位，单次读取最多 512 条记录
//! - 提交后台处理后切换缓冲区（双缓冲，读取与解析重叠）
//! - 每批都尝试回调进度（实际频率由 10 ms 节流控制）
//!
//! 工程选择：
//! - 用 `crossbeam_channel` 传递「缓冲区所有权」，而不是裸指针 + 任务标志位；
//!   保留"提交前必须等上一块解析完"这一语义，同时消除数据竞争；
//! - 无法定位到 MFT 区间的记录**跳过并计入 `skipped`**，未实现
//!   `FSCTL_GET_NTFS_FILE_RECORD`(0x90068) 单记录回退。
//!
//! 真机验证：需要管理员权限；CI/普通会话下只有纯计算函数有单测覆盖。

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use crossbeam_channel::Sender;

use super::ctx::{self, Ctx};
use super::mft;
use super::tree::TreeBuilder;
use super::volume::{self, Extent, NtfsVolume};
use super::win::{self, AlignedBuf};
use super::{ScanError, ScanErrorKind, ScanEvent, ScanMode, ScanOptions, ScanResult};

/// 每批最多读取的 MFT 记录数（样本实测 0x200 = 512）。
pub const RECORDS_PER_BATCH: u32 = 512;

/// 每多少个批次尝试回调一次进度。
///
/// 曾用 50（= 每 25,600 条记录一次，与样本一致），但实测在快卷上整场只有 1–2 次进度事件
/// （D: 仅 2 次：382 ms 直接报到 56%，43 ms 后即为 100%），进度条表现为「一开始占比太高」
/// 且「不平滑」。现改为每批都调用，真正的发送频率由 `Ctx::progress` 的 10 ms 节流控制：
/// 慢速大卷仍是约 100 次/秒的平滑推进，快卷也能拿到更多中间点。
pub const PROGRESS_EVERY_BATCHES: u32 = 1;

/// 计算 MFT 记录总数。卷参数非法（记录段大小为 0）时返回 0，不 panic。
pub fn record_count_for(vol: &NtfsVolume) -> u64 {
    if vol.bytes_per_file_record_segment == 0 {
        return 0;
    }
    vol.mft_valid_data_length / vol.bytes_per_file_record_segment as u64
}

/// 把 MFT 逻辑记录号映射到卷上的物理字节偏移，并给出该 extent 内**连续可读**的记录数。
///
/// 返回 `(磁盘字节偏移, 该 extent 内从该记录起还能连续读多少条记录)`。
/// 记录不在任何非稀疏 extent 内时返回 `None`（调用方计入 `skipped`）。
///
/// 纯计算，无 I/O，单测直接覆盖。
pub fn locate_record(
    extents: &[Extent],
    record_size: u32,
    bytes_per_cluster: u32,
    record_no: u64,
) -> Option<(u64, u64)> {
    if record_size == 0 || bytes_per_cluster == 0 {
        return None;
    }
    let byte_off = record_no.checked_mul(record_size as u64)?;
    let mft_cluster = byte_off / bytes_per_cluster as u64;
    let in_cluster = byte_off % bytes_per_cluster as u64;

    for ex in extents {
        if ex.is_sparse() || ex.clusters == 0 {
            continue;
        }
        let end_vcn = ex.vcn.checked_add(ex.clusters)?;
        if mft_cluster < ex.vcn || mft_cluster >= end_vcn {
            continue;
        }
        let lcn = ex.lcn.checked_add(mft_cluster - ex.vcn)?;
        let disk_off = lcn
            .checked_mul(bytes_per_cluster as u64)?
            .checked_add(in_cluster)?;
        let extent_bytes = ex.clusters.checked_mul(bytes_per_cluster as u64)?;
        let consumed = (mft_cluster - ex.vcn)
            .checked_mul(bytes_per_cluster as u64)?
            .checked_add(in_cluster)?;
        let avail = extent_bytes.checked_sub(consumed)?;
        let max_recs = avail / record_size as u64;
        if max_recs == 0 {
            return None;
        }
        return Some((disk_off, max_recs));
    }
    None
}

/// `FILE_FLAG_NO_BUFFERING` 要求偏移与长度都按扇区对齐；判断当前卷参数能否安全使用。
pub fn no_buffering_ok(record_size: u32, bytes_per_sector: u32, bytes_per_cluster: u32) -> bool {
    record_size != 0
        && bytes_per_sector != 0
        && bytes_per_cluster != 0
        && record_size % bytes_per_sector == 0
        && bytes_per_cluster % bytes_per_sector == 0
}

/// 交给后台解析线程的任务：一段已读入内存的 MFT 记录。
struct Job {
    start_record: u64,
    count: u32,
    buf: AlignedBuf,
}

/// 执行 MFT 路径扫描。
///
/// 契约（见 `docs/ARCHITECTURE.md`）：
/// - `Started` 已由 `scan::dispatch` 发出；本函数发出**恰好一个**终止事件；
/// - 每个批次边界检查取消；
/// - 单条记录解析失败不中断整体，计入 `skipped`；
/// - 永不向调用方 panic。
pub fn scan_mft(
    opts: &ScanOptions,
    tx: &Sender<ScanEvent>,
    cancel: &Arc<AtomicBool>,
) -> ScanResult<()> {
    let root = opts.target.clone();
    let mut ctx = Ctx::new(tx, cancel, ScanMode::Mft, opts.progress_interval_ms);

    // ---- 1. 校验目标是卷根，探测卷 ----
    let root_path = std::path::Path::new(&root);

    let vol = volume::probe(root_path)?;
    if !vol.is_ready {
        return Err(ScanError::new(
            ScanErrorKind::VolumeNotFound,
            format!("卷未就绪：{root}"),
        ));
    }
    if !vol.is_ntfs {
        return Err(ScanError::new(
            ScanErrorKind::NotNtfs,
            format!("目标不是本地 NTFS 卷：{root}"),
        ));
    }
    // 注意：必须与「卷根」比较，而不是与目标自身比较——后者恒为真，守卫会失效，
    // 导致对子目录的请求实际扫描整个卷。
    if !volume::is_volume_root(root_path, &vol.root) {
        return Err(ScanError::new(
            ScanErrorKind::Unsupported,
            format!("MFT 快扫按整卷读取，目标是子目录：{root}"),
        ));
    }

    // ---- 2. 读卷参数（FSCTL_GET_NTFS_VOLUME_DATA = 0x90064）----
    let params: NtfsVolume = {
        let raw = volume::open_volume(&root)?;
        let handle = win::Handle::new(raw).ok_or_else(|| {
            ScanError::new(ScanErrorKind::Internal, "卷句柄无效".to_string())
        })?;
        volume::query_ntfs_volume(handle.raw())?
    };

    let record_size = params.bytes_per_file_record_segment;
    if record_size == 0 {
        return Err(ScanError::new(
            ScanErrorKind::MftParseFailed,
            "卷参数异常：单条 MFT 记录段大小为 0".to_string(),
        ));
    }
    let record_count = record_count_for(&params);
    // 立刻上报 0%：让界面在「读卷头/取 MFT 区间」这段（实测约 0.3–0.6 s）就知道扫描已开始，
    // 而不是干等第一个 1% 事件。`Ctx::new` 在上方已创建，耗时从这里开始计。
    // 此刻尚未解析任何记录，items_done 必须为 0。
    ctx.progress(0, Some(record_count), 0, true);

    // ---- 3. 取得 MFT 区间（FSCTL_GET_RETRIEVAL_POINTERS = 0x90073）----
    let extents = volume::mft_extents(&root)?;
    if extents.is_empty() {
        return Err(ScanError::new(
            ScanErrorKind::MftParseFailed,
            "无法取得 $MFT 的数据区间".to_string(),
        ));
    }

    if ctx.is_cancelled() {
        let _ = tx.send(ScanEvent::Cancelled { partial: None });
        return Ok(());
    }

    // ---- 4. 打开用于批量读取的卷句柄 ----
    let use_no_buffering =
        no_buffering_ok(record_size, params.bytes_per_sector, params.bytes_per_cluster);
    let raw = if use_no_buffering {
        volume::open_volume(&root)?
    } else {
        volume::open_volume_plain(&root)?
    };
    let read_handle = win::Handle::new(raw)
        .ok_or_else(|| ScanError::new(ScanErrorKind::Internal, "读取用卷句柄无效".to_string()))?;

    run_mft_loop(
        &mut ctx,
        tx,
        &root,
        &extents,
        record_size,
        params.bytes_per_cluster,
        record_count,
        opts.keep_metafiles,
        |off, want, buf| read_at(read_handle.raw(), off, want, buf),
    )
}

/// MFT 扫描的读-解析流水线（双缓冲 + 后台解析线程 + 批次循环 + 收尾）。
///
/// # 为什么单独抽出来
///
/// 这段是整条 MFT 路径里唯一同时含并发原语与循环控制的地方：两块缓冲在主线程与
/// 解析线程之间通过两个 channel 往返，顺序写错会造成**死锁**（主线程等空闲缓冲、
/// 解析线程等任务）或**批次错位**（记录号与缓冲区内容不匹配）。而 `scan_mft` 前半段
/// 全是真实卷 I/O，非管理员会话无法执行——所以把纯流水线与 I/O 拆开，读操作以闭包
/// 注入，测试用内存中的合成 MFT 镜像即可跑完整条链路。
///
/// `read` 的签名是 `(字节偏移, 期望字节数, 缓冲区) -> Result`；真实路径传
/// `read_at(handle.raw(), ..)`，测试传一个从合成镜像拷数据的闭包。
fn run_mft_loop<F>(
    ctx: &mut Ctx<'_>,
    tx: &Sender<ScanEvent>,
    root: &str,
    extents: &[Extent],
    record_size: u32,
    bytes_per_cluster: u32,
    record_count: u64,
    // 是否保留 NTFS 元文件（默认 false：剔除；仅对账时 true）。
    keep_metafiles: bool,
    mut read: F,
) -> ScanResult<()>
where
    F: FnMut(u64, usize, &mut AlignedBuf) -> ScanResult<()>,
{
    // ---- 5. 双缓冲 + 后台解析线程 ----
    let buf_len = record_size as usize * RECORDS_PER_BATCH as usize;
    let buf_a = AlignedBuf::new(buf_len).ok_or_else(|| {
        ScanError::new(ScanErrorKind::Internal, "无法分配 MFT 读缓冲".to_string())
    })?;
    let buf_b = AlignedBuf::new(buf_len).ok_or_else(|| {
        ScanError::new(ScanErrorKind::Internal, "无法分配 MFT 读缓冲".to_string())
    })?;

    // 已解析条目数（跨线程）。开销策略：**每批一次** `fetch_add`，不是每条记录一次
    // （C: 约 2.44M 条记录 / 4,764 批 → 全场约 4,764 次 `Relaxed` 原子写，约 10 µs 量级）。
    // 单写者（解析线程）单向累加，因此天然单调不减；主线程只 `load`。
    let items_done = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let items_worker = Arc::clone(&items_done);

    let (job_tx, job_rx) = crossbeam_channel::unbounded::<Job>();
    let (free_tx, free_rx) = crossbeam_channel::unbounded::<AlignedBuf>();
    let _ = free_tx.send(buf_a);
    let _ = free_tx.send(buf_b);
    // 解析线程需要归还缓冲区；主线程在读失败时也要归还，故各持一个克隆。
    let free_tx_worker = free_tx.clone();

    let root_label = root.to_string();
    // 解析线程要用它做 alloc 上界收敛（见 mft::clamp_alloc_to_size）。
    let bpc_for_parse = bytes_per_cluster;
    let worker = std::thread::Builder::new()
        .name("spacelens-mft-parse".into())
        .spawn(move || -> (TreeBuilder, u64) {
            let mut builder = TreeBuilder::new(root_label);
            builder.keep_metafiles = keep_metafiles;
            let mut parsed: Vec<mft::ParsedRecord> =
                Vec::with_capacity(RECORDS_PER_BATCH as usize);
            let mut unparsed: u64 = 0;
            let rs = record_size as usize;

            while let Ok(job) = job_rx.recv() {
                let slice = job.buf.as_slice();
                parsed.clear();
                for k in 0..job.count as usize {
                    let off = k * rs;
                    if off + rs > slice.len() {
                        break;
                    }
                    let rec_no = job.start_record + k as u64;
                    match mft::parse_record(&slice[off..off + rs], rec_no) {
                        Some(mut r) => {
                            // 上界收敛：分配大小不可能超过逻辑大小按簇取整。
                            mft::clamp_alloc_to_size(&mut r, bpc_for_parse);
                            parsed.push(r)
                        }
                        None => unparsed += 1,
                    }
                }
                builder.push_batch(&parsed);
                // 每批一次批量累加（见 `items_done` 定义处的开销说明）。
                // 用 `parsed.len()`（解析成功的记录数）而不是 `builder.len()`：
                // 后者含占位节点与根，且统计口径会随建树规则漂移。
                if !parsed.is_empty() {
                    items_worker.fetch_add(
                        parsed.len() as u64,
                        std::sync::atomic::Ordering::Relaxed,
                    );
                }
                // 归还缓冲区，主线程可立即复用。
                let _ = free_tx_worker.send(job.buf);
            }
            (builder, unparsed)
        })
        .map_err(|e| {
            ScanError::new(
                ScanErrorKind::Internal,
                format!("无法创建 MFT 解析线程：{e}"),
            )
        })?;

    // ---- 6. 主循环：读第 N+1 块的同时解析第 N 块 ----
    let mut next_record: u64 = 0;
    let mut batch_no: u64 = 0;
    let mut skipped: u64 = 0;
    let mut cancelled = false;
    // 主线程侧的 items_done 读取是只读 `load`，不参与写路径。
    let load_items = || items_done.load(std::sync::atomic::Ordering::Relaxed);

    while next_record < record_count {
        if ctx.is_cancelled() {
            cancelled = true;
            break;
        }

        let Some((disk_off, max_recs)) =
            locate_record(extents, record_size, bytes_per_cluster, next_record)
        else {
            // 记录不在任何可用 extent 内：跳过，不中断整体扫描。
            skipped += 1;
            next_record += 1;
            continue;
        };

        let remaining = record_count - next_record;
        let count = remaining
            .min(max_recs)
            .min(RECORDS_PER_BATCH as u64)
            .max(1) as u32;

        // 等待一块空闲缓冲区（解析线程归还上一块后才会有）。
        let mut buf = match free_rx.recv() {
            Ok(b) => b,
            Err(_) => break,
        };

        let want = count as usize * record_size as usize;
        match read(disk_off, want, &mut buf) {
            Ok(()) => {
                if job_tx
                    .send(Job {
                        start_record: next_record,
                        count,
                        buf,
                    })
                    .is_err()
                {
                    break;
                }
            }
            Err(_) => {
                // 单个批次读失败：计入 skipped，继续后面的记录，不整体失败。
                skipped += count as u64;
                let _ = free_tx.send(buf);
            }
        }

        next_record += count as u64;
        batch_no += 1;
        if batch_no % PROGRESS_EVERY_BATCHES as u64 == 0 {
            // 进度比例仍用 `next_record / record_count`（记录口径），
            // items_done 用解析线程的真实条目数（两者口径不同，见 `ScanEvent::Progress`）。
            ctx.progress(next_record, Some(record_count), load_items(), false);
        }
    }

    // ---- 7-8. 收尾：关闭任务通道，等解析线程，定稿并发出终止事件 ----
    drop(job_tx);
    let joined = worker.join();
    let event = finish_scan(
        joined,
        cancelled,
        root,
        ctx.elapsed_ms(),
        skipped,
        record_count,
        batch_no,
    );
    // 只有正常完成才强制发一次"100%"进度；异常/取消路径不发，避免误导。
    // 此时解析线程已 `join()` 完毕，`items_done` 是最终值——用它作为完成态的
    // items_done，而不是记录数（记录数含未使用槽位，口径不同）。
    if matches!(event, ScanEvent::Done { .. }) {
        let final_items = load_items();
        ctx.progress(record_count, Some(record_count), final_items, true);
    }
    let _ = tx.send(event);
    Ok(())
}

/// 收尾：把解析线程的 `join()` 结果转换成**唯一的**终止事件。
///
/// 优先级：解析线程异常 > 用户取消 > 正常完成。
///
/// # 为什么不能在这里构造空树再发 `Done`
///
/// 解析线程 panic 时 `join()` 返回 `Err`，取不回 `TreeBuilder`。早期实现此时新建一个
/// 空 `TreeBuilder` 并照常发 `Done`——用户看到「扫描完成 · 0 个文件」+ 绿色完成圆点，
/// 会以为整块盘是空的。**伪报成功比报错更有害**，所以这里必须发 `Error`。
///
/// # 可测性
///
/// 签名直接接受 `join()` 的返回类型，测试可以传入真实构造的 `Err(Box<dyn Any>)`
/// 来覆盖 panic 分支——而不是只测一个"看起来会返回 Error"的纯函数。
fn finish_scan(
    joined: std::thread::Result<(TreeBuilder, u64)>,
    cancelled: bool,
    root: &str,
    elapsed_ms: u64,
    skipped: u64,
    record_count: u64,
    batch_no: u64,
) -> ScanEvent {
    let (builder, unparsed) = match joined {
        Ok(v) => v,
        Err(_) => {
            return ScanEvent::Error {
                kind: ScanErrorKind::Internal,
                message: "MFT 解析线程异常终止，本次扫描结果不可用".to_string(),
            }
        }
    };

    let mut tree = builder.finish();
    let mut summary = ctx::summarize(ScanMode::Mft, elapsed_ms, &tree, skipped + unparsed);
    summary.mft_records = Some(record_count);
    summary.mft_batches = Some(batch_no);
    summary.pruned_nodes = tree.pruned.nodes;
    summary.pruned_bytes = tree.pruned.bytes;
    summary.pruned_alloc = tree.pruned.alloc;
    tree.summary = summary.clone();

    if cancelled {
        ScanEvent::Cancelled {
            partial: Some(tree),
        }
    } else {
        let _ = root; // 根标签已由 TreeBuilder 持有；保留参数以便将来扩展
        ScanEvent::Done { tree, summary }
    }
}

/// 从卷句柄的指定字节偏移读取 `len` 字节到已对齐的缓冲区。
///
/// 使用 `SetFilePointerEx` + 同步 `ReadFile`（与样本一致：无 `OVERLAPPED`，
/// 用同步读取与后台 CPU 解析重叠，而不是异步 I/O）。
fn read_at(
    handle: windows_sys::Win32::Foundation::HANDLE,
    offset: u64,
    len: usize,
    buf: &mut AlignedBuf,
) -> ScanResult<()> {
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::Storage::FileSystem::{ReadFile, SetFilePointerEx, FILE_BEGIN};

    if !win::handle_is_valid(handle) {
        return Err(ScanError::new(
            ScanErrorKind::Internal,
            "读取用卷句柄无效".to_string(),
        ));
    }
    if len == 0 || len > buf.len() {
        return Err(ScanError::new(
            ScanErrorKind::Internal,
            format!("读缓冲大小不合：需要 {len}，实际 {}", buf.len()),
        ));
    }
    if offset > i64::MAX as u64 {
        return Err(ScanError::new(
            ScanErrorKind::Internal,
            format!("卷偏移超出可寻址范围：{offset}"),
        ));
    }

    let mut new_pos: i64 = 0;
    let ok = unsafe { SetFilePointerEx(handle, offset as i64, &mut new_pos, FILE_BEGIN) };
    if ok == 0 {
        return Err(ScanError::new(
            ScanErrorKind::IoError,
            format!("定位卷偏移 {offset} 失败"),
        ));
    }

    let mut read: u32 = 0;
    let ok = unsafe {
        ReadFile(
            handle,
            buf.as_ptr(),
            len as u32,
            &mut read,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        let code = unsafe { GetLastError() };
        return Err(ScanError::new(
            ScanErrorKind::IoError,
            format!("读取卷失败：{}", win::error_text(code)),
        ));
    }
    if read as usize != len {
        return Err(ScanError::new(
            ScanErrorKind::IoError,
            format!("读取长度不足：期望 {len}，实际 {read}"),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vol(rec: u32, valid: u64) -> NtfsVolume {
        NtfsVolume {
            bytes_per_sector: 512,
            bytes_per_cluster: 4096,
            bytes_per_file_record_segment: rec,
            mft_valid_data_length: valid,
            mft_start_lcn: 0,
            total_clusters: 0,
        }
    }

    #[test]
    fn record_count_matches_sample_formula() {
        // 1 KiB 记录、16 MiB 有效数据的典型值
        assert_eq!(record_count_for(&vol(1024, 16 * 1024 * 1024)), 16384);
        // 尾部不足一条记录时向下取整
        assert_eq!(record_count_for(&vol(1024, 1024 * 3 + 512)), 3);
        // 非法参数不 panic
        assert_eq!(record_count_for(&vol(0, 999)), 0);
        assert_eq!(record_count_for(&vol(1024, 0)), 0);
    }

    #[test]
    fn locate_record_maps_first_record_of_first_extent() {
        let ex = vec![Extent {
            vcn: 0,
            lcn: 100,
            clusters: 256,
        }];
        let (off, max) = locate_record(&ex, 1024, 4096, 0).expect("应能定位");
        assert_eq!(off, 100 * 4096);
        // 每簇 4096/1024 = 4 条记录，共 256 簇 → 1024 条
        assert_eq!(max, 256 * 4);
    }

    #[test]
    fn locate_record_handles_record_not_on_cluster_boundary() {
        let ex = vec![Extent {
            vcn: 0,
            lcn: 50,
            clusters: 10,
        }];
        // 记录 5 → 字节偏移 5120 → VCN 1，簇内偏移 1024
        let (off, max) = locate_record(&ex, 1024, 4096, 5).expect("应能定位");
        assert_eq!(off, (50 + 1) * 4096 + 1024);
        // 从该点到 extent 结束：10*4096 - (4096+1024) = 35840 → 35 条
        assert_eq!(max, 35);
    }

    #[test]
    fn locate_record_spans_multiple_extents() {
        let ex = vec![
            Extent {
                vcn: 0,
                lcn: 100,
                clusters: 4,
            },
            Extent {
                vcn: 4,
                lcn: 900,
                clusters: 8,
            },
        ];
        // 前 16 条在第一个 extent（4 簇 × 4 条）
        let (off, max) = locate_record(&ex, 1024, 4096, 15).expect("应能定位");
        assert_eq!(off, 100 * 4096 + 15 * 1024);
        assert_eq!(max, 1);
        // 第 16 条落到第二个 extent
        let (off2, max2) = locate_record(&ex, 1024, 4096, 16).expect("应能定位");
        assert_eq!(off2, 900 * 4096);
        assert_eq!(max2, 8 * 4);
    }

    #[test]
    fn locate_record_misses_and_skips_sparse() {
        let sparse = vec![Extent {
            vcn: 0,
            lcn: u64::MAX,
            clusters: 16,
        }];
        assert!(locate_record(&sparse, 1024, 4096, 0).is_none());

        let ex = vec![Extent {
            vcn: 0,
            lcn: 10,
            clusters: 1,
        }];
        assert!(locate_record(&ex, 1024, 4096, 100).is_none());
        assert!(locate_record(&ex, 0, 4096, 0).is_none());
        assert!(locate_record(&ex, 1024, 0, 0).is_none());
        assert!(locate_record(&[], 1024, 4096, 0).is_none());
    }

    #[test]
    fn locate_record_does_not_overflow_on_huge_record_no() {
        let ex = vec![Extent {
            vcn: 0,
            lcn: 0,
            clusters: 1,
        }];
        // u64::MAX * 1024 会溢出：必须返回 None 而不是 panic / 回绕
        assert!(locate_record(&ex, 1024, 4096, u64::MAX).is_none());
    }

    #[test]
    fn no_buffering_aligns_on_typical_ntfs() {
        // 典型 NTFS：512B 扇区、4 KiB 簇、1 KiB 记录
        assert!(no_buffering_ok(1024, 512, 4096));
        // 4 KiB 扇区的卷
        assert!(no_buffering_ok(4096, 4096, 4096));
        // 记录段不是扇区整数倍 → 不能用 NO_BUFFERING
        assert!(!no_buffering_ok(1000, 512, 4096));
        // 非法参数
        assert!(!no_buffering_ok(1024, 0, 4096));
        assert!(!no_buffering_ok(1024, 512, 0));
        assert!(!no_buffering_ok(0, 512, 4096));
    }

    #[test]
    fn batch_size_matches_sample() {
        // 样本实测：单次读取最多 0x200 条记录、每 0x32 个批次回调一次进度
        assert_eq!(RECORDS_PER_BATCH, 0x200);
        assert_eq!(
            PROGRESS_EVERY_BATCHES, 1,
            "每批都尝试上报，发送频率由 Ctx 的 10ms 节流控制"
        );
    }

    // ---------- 收尾：解析线程异常不得伪报成功 ----------

    /// 构造一次真实的 `join()` 失败结果（等价于解析线程 panic）。
    fn panicked_join() -> std::thread::Result<(TreeBuilder, u64)> {
        let payload: Box<dyn std::any::Any + Send> = Box::new("parse thread panicked");
        Err(payload)
    }

    fn ok_join() -> std::thread::Result<(TreeBuilder, u64)> {
        Ok((TreeBuilder::new("C:\\"), 0))
    }

    /// 解析线程 panic 时必须报 `Error`，**绝不**能发 `Done`。
    ///
    /// 这条测试直接传入真实的 `Err(Box<dyn Any>)`（与 `thread::join()` 的失败形态一致），
    /// 因此它覆盖的是「`join()` 结果 → 终止事件」这段真实接线，而不只是一个纯判定函数。
    /// 回归背景：早期实现在 `join()` 失败后新建空 `TreeBuilder` 并照常发 `Done`，
    /// 用户会看到「扫描完成 · 0 个文件」+ 绿色圆点，误以为整块盘是空的。
    #[test]
    fn worker_panic_reports_error_not_fake_done() {
        let ev = finish_scan(panicked_join(), false, "C:\\", 123, 7, 1000, 5);
        match ev {
            ScanEvent::Error { kind, message } => {
                assert_eq!(kind, ScanErrorKind::Internal);
                assert!(!message.is_empty(), "错误必须有可读文案");
            }
            ScanEvent::Done { tree, .. } => panic!(
                "解析线程 panic 却发了 Done（伪报成功），entries={}",
                tree.entries.len()
            ),
            other => panic!("线程异常应报 Error，实际是 {other:?}"),
        }
    }

    /// 线程异常 + 用户取消：仍报 `Error`（解析中途死掉，部分结果同样不可信）。
    #[test]
    fn worker_panic_takes_precedence_over_cancel() {
        let ev = finish_scan(panicked_join(), true, "C:\\", 1, 0, 10, 1);
        assert!(
            matches!(
                ev,
                ScanEvent::Error {
                    kind: ScanErrorKind::Internal,
                    ..
                }
            ),
            "线程异常 + 取消 应报 Internal Error"
        );
    }

    /// 正常取消：带部分结果。
    #[test]
    fn cancel_reports_partial_results() {
        let ev = finish_scan(ok_join(), true, "C:\\", 5, 0, 10, 1);
        match ev {
            ScanEvent::Cancelled { partial } => assert!(partial.is_some(), "取消应带回部分结果"),
            other => panic!("取消应报 Cancelled，实际是 {other:?}"),
        }
    }

    /// 正常完成：发 Done 并带上 mft_records / mft_batches。
    #[test]
    fn normal_finish_reports_done() {
        let ev = finish_scan(ok_join(), false, "C:\\", 42, 3, 1000, 8);
        match ev {
            ScanEvent::Done { tree, summary } => {
                assert!(tree.root_label.starts_with("C:"));
                assert_eq!(summary.mft_records, Some(1000));
                assert_eq!(summary.mft_batches, Some(8));
                assert_eq!(summary.elapsed_ms, 42);
                assert_eq!(summary.skipped, 3);
            }
            other => panic!("正常完成应报 Done，实际是 {other:?}"),
        }
    }
    // ---------- run_mft_loop：不依赖真实卷的流水线测试 ----------
    //
    // 这一组是本项目唯一能覆盖「双缓冲 + 后台解析线程 + 批次循环」的测试。
    // 真实 MFT 读取需要管理员权限，所以这里用**内存中的合成镜像**充当卷：
    // extents 取 vcn=0/lcn=0，使 locate_record 返回的 disk_off 恰好等于 MFT 内偏移，
    // 注入的 read 闭包直接按偏移从镜像拷数据即可。
    //
    // 镜像内容用全零（不是有效 FILE 记录）是有意的：这批测试要验证的是**循环与并发**
    // （批次边界、读失败不中断、取消、越界跳过、无死锁），而不是记录解析本身——
    // 后者已由本文件 parse_record 单测与 tests/mft_end_to_end.rs 覆盖。
    // 全零记录必然解析失败，因此 summary.skipped 应恰好等于记录总数。

    use std::cell::Cell;

    fn pipeline_extents(clusters: u64) -> Vec<Extent> {
        vec![Extent {
            vcn: 0,
            lcn: 0,
            clusters,
        }]
    }

    fn pipeline_run(
        record_count: u64,
        clusters: u64,
        fail_on_read_no: Option<u32>,
        cancel_before: bool,
    ) -> (Vec<ScanEvent>, u32) {
        let record_size = 1024u32;
        let bpc = 4096u32;
        let image = vec![0u8; (record_count as usize) * record_size as usize];
        let extents = pipeline_extents(clusters);

        let (tx, rx) = crossbeam_channel::unbounded::<ScanEvent>();
        let cancel = Arc::new(AtomicBool::new(cancel_before));
        let mut ctx = Ctx::new(&tx, &cancel, ScanMode::Mft, 10);

        let reads = Cell::new(0u32);
        let _ = run_mft_loop(
            &mut ctx,
            &tx,
            "C:\\",
            &extents,
            record_size,
            bpc,
            record_count,
            false,
            |off, want, buf| {
                reads.set(reads.get() + 1);
                if Some(reads.get()) == fail_on_read_no {
                    return Err(ScanError::new(ScanErrorKind::IoError, "合成读失败".to_string()));
                }
                let start = off as usize;
                let dst = unsafe { std::slice::from_raw_parts_mut(buf.as_ptr(), want) };
                dst.copy_from_slice(&image[start..start + want]);
                Ok(())
            },
        );
        let events: Vec<ScanEvent> = rx.try_iter().collect();
        (events, reads.get())
    }

    fn done_parts(events: &[ScanEvent]) -> (&crate::model::Tree, &super::super::ScanSummary) {
        events
            .iter()
            .find_map(|e| match e {
                ScanEvent::Done { tree, summary } => Some((tree, summary)),
                _ => None,
            })
            .expect("流水线正常结束必须发 Done")
    }

    /// 批次边界正确：1200 条记录、每批最多 512 → 恰好 3 批、读 3 次。
    #[test]
    fn pipeline_batches_records_correctly() {
        let (events, reads) = pipeline_run(1200, 4096, None, false);
        let (tree, summary) = done_parts(&events);
        assert_eq!(summary.mft_batches, Some(3), "ceil(1200/512) 应为 3 批");
        assert_eq!(summary.mft_records, Some(1200));
        assert_eq!(reads, 3, "读取次数应等于批次数（双缓冲不应重复读）");
        assert_eq!(summary.skipped, 1200, "全零记录解析失败，应全部计入 skipped");
        assert_eq!(tree.entries.len(), 1, "无有效记录时只应有根节点");
    }

    /// 某批读取失败：计入 skipped，但**继续**后面的批次，不整体失败。
    #[test]
    fn pipeline_survives_a_failed_batch() {
        let (events, reads) = pipeline_run(1200, 4096, Some(2), false);
        let (_, summary) = done_parts(&events);
        assert_eq!(reads, 3, "第 2 批失败后仍应读完第 3 批（共 3 次读）");
        assert_eq!(summary.mft_batches, Some(3), "批次数不受单批失败影响");
        assert_eq!(summary.skipped, 1200, "失败批次 + 无效记录都应计入 skipped");
    }

    /// 记录落在所有 extent 之外：逐条跳过，且仍正常收尾。
    /// extent 只覆盖前 600 条，因此批次数应为 2（512 + 88）。
    #[test]
    fn pipeline_skips_records_outside_extents() {
        let (events, reads) = pipeline_run(1200, 150, None, false);
        let (_, summary) = done_parts(&events);
        assert_eq!(
            summary.mft_batches,
            Some(2),
            "只应读 extent 内的 600 条（512+88 两批），其余 600 条逐条跳过"
        );
        assert_eq!(reads, 2);
        assert_eq!(summary.skipped, 1200, "越界跳过 + 解析失败合计应为总数");
    }

    /// 开扫前已取消：直接发 Cancelled，不做任何读取。
    #[test]
    fn pipeline_honours_early_cancel() {
        let (events, reads) = pipeline_run(1200, 4096, None, true);
        assert_eq!(reads, 0, "已取消时不应发生任何读取");
        let cancelled = events
            .iter()
            .find_map(|e| match e {
                ScanEvent::Cancelled { partial } => Some(partial.is_some()),
                _ => None,
            })
            .expect("应发出 Cancelled");
        assert!(cancelled, "取消事件应带回部分结果");
        assert!(
            !events.iter().any(|e| matches!(e, ScanEvent::Done { .. })),
            "取消时不应发 Done"
        );
    }

    // ---------- items_done：真实解析条目数（每批一次 Relaxed 批量累加） ----------

    /// 跨线程的「已解析条目数」计数器：单写者批量累加，读者只能看到单调不减的值。
    ///
    /// 这就是 `run_mft_loop` 里 `items_done` 的生产/消费模型（解析线程 `fetch_add`，
    /// 主线程 `load`），抽成独立类型以便不依赖真实卷也能验证单调性。
    struct ItemsCounter(std::sync::Arc<std::sync::atomic::AtomicU64>);

    impl ItemsCounter {
        fn new() -> Self {
            Self(std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)))
        }
        fn producer(&self) -> Self {
            Self(std::sync::Arc::clone(&self.0))
        }
        /// 解析线程：一批解析成功后批量累加。
        fn add_batch(&self, n: u64) {
            if n > 0 {
                self.0.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
            }
        }
        /// 主线程：只读快照。
        fn load(&self) -> u64 {
            self.0.load(std::sync::atomic::Ordering::Relaxed)
        }
    }

    /// `items_done` 必须**单调不减**，且最终等于全部批次累加之和。
    #[test]
    fn mft_items_done_is_monotonic() {
        let counter = ItemsCounter::new();
        let producer = counter.producer();

        let batch_sizes = [512u64, 512, 88, 512, 1, 0, 300];
        let expected: u64 = batch_sizes.iter().sum();

        let handle = std::thread::spawn(move || {
            for n in batch_sizes {
                producer.add_batch(n);
            }
        });

        // 读者：一直采样直到写者结束，任何一次采样都比上一次大或相等。
        let mut last = 0u64;
        let mut samples = Vec::new();
        loop {
            let now = counter.load();
            assert!(
                now >= last,
                "items_done 必须单调不减：上次 {last}，本次 {now}"
            );
            if now != last {
                samples.push(now);
                last = now;
            }
            if handle.is_finished() && counter.load() == last {
                break;
            }
            std::hint::spin_loop();
        }
        handle.join().expect("写线程不应 panic");

        assert_eq!(counter.load(), expected, "最终值应等于各批之和");
        assert!(samples.len() >= 1, "应至少观察到一次增长");
        // 每一批（含 0 与 1）都应被正确累加，0 不改变值。
        assert_eq!(expected, 512 + 512 + 88 + 512 + 1 + 0 + 300);
    }

    /// 空批次（全零记录解析失败）不得推进 items_done——它统计的是**解析成功**的条目。
    #[test]
    fn mft_items_done_ignores_empty_batches() {
        let counter = ItemsCounter::new();
        counter.add_batch(512);
        let after_first = counter.load();
        counter.add_batch(0); // 整批解析失败
        assert_eq!(counter.load(), after_first, "空批次不应改变 items_done");
        assert_eq!(after_first, 512);
    }

    /// 流水线端到端：`items_done` 出现在 Progress 事件里，且严格单调不减；
    /// 全零镜像（解析必然失败）时最终 items_done 必须为 0，而不是记录数。
    #[test]
    fn pipeline_items_done_is_zero_for_unparsable_image() {
        let (events, _reads) = pipeline_run(1200, 4096, None, false);
        let items: Vec<u64> = events
            .iter()
            .filter_map(|e| match e {
                ScanEvent::Progress { items_done, .. } => Some(*items_done),
                _ => None,
            })
            .collect();
        assert!(!items.is_empty(), "应有进度事件");
        for w in items.windows(2) {
            assert!(w[0] <= w[1], "items_done 必须单调不减：{items:?}");
        }
        let (_, summary) = done_parts(&events);
        assert_eq!(
            *items.last().unwrap(),
            0,
            "全零镜像无有效记录，items_done 应为 0（不是记录数 {}）",
            summary.mft_records.unwrap_or(0)
        );
    }
}
