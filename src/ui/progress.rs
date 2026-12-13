//! 进度条显示的平滑器。
//!
//! # 为什么需要它
//!
//! 扫描器上报的是**真实**进度，但真实进度的形状并不总是适合直接画：
//!
//! - 目录枚举模式没有总数，只能用「根的直接子目录数」当分母。实测 `C:\Windows`：
//!   前 35 个顶层目录都是空的小目录，**102 ms 就报到 43%**，随后 6 秒卡在大目录里不动
//!   ——用户看到的是「一开始就跳很高，然后半天不动」。
//! - 快卷 MFT 扫描只要几百毫秒，中间点很少，条子会从几 % 直接跳到 100%。
//!
//! # 规则（只往「少报」方向修正）
//!
//! 1. **时间上限**：显示值不超过 `elapsed * 3`。扫描刚开始时无论原始比例多高，
//!    都不会瞬间跳上去；随扫描进行这个上限自然放开。
//! 2. **指数平滑**：以约 0.35 s 的时间常数逼近目标，避免台阶式跳动。
//! 3. **单调不减**：同一次扫描内只许前进，不回退（回退比不平滑更让人困惑）。
//! 4. **完成即满**：目标为 100% 时直接置满，避免"扫完了条子还在爬"。
//!
//! 显示的永远是 `min(真实, 时间上限)` 再经平滑，所以**不会出现比真实更超前的假进度**；
//! 最坏情况是中途略微滞后，扫描结束时立刻满格。
//!
//! # 只有确定性条（用户 2026-11-24 改判）
//!
//! 曾短暂实现过「无分母时来回滑动的不确定条」（task-19 方案 B1），用户明确改判：
//! **「我要的就是假百分比，不要不确定样式」**。扫描侧首扫也会给出分母
//! （顶层目录数），因此界面只保留**百分比条**；分母尚未就绪的极短窗口内**不画条**，
//! 绝不闪一条不确定条。

/// 顶部进度条应当画成什么（纯函数）。
///
/// 两种情形：
/// - 不在扫描，或扫描中但还没有显示比例 → [`BarState::Hidden`]（不画条）；
/// - 扫描中且有显示比例 → [`BarState::Determinate`]。
///
/// 比例一律来自平滑器 `ProgressAnim`（其平滑与限速规则不受本函数影响）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BarState {
    /// 不画进度条。
    Hidden,
    /// 确定性进度，值为 0.0–1.0 的显示比例。
    Determinate(f32),
}

/// `has_total` 目前不参与判断（扫描侧首扫也会给分母），保留参数是为了让调用方
/// 的语义完整、并在将来若又需要区分「有无分母」时不必改接口。
pub fn progress_bar_state(scanning: bool, _has_total: bool, ratio: Option<f32>) -> BarState {
    match (scanning, ratio) {
        (true, Some(r)) => BarState::Determinate(r.clamp(0.0, 1.0)),
        // 非扫描态，或首帧还没有比例：不画条（不要闪不确定样式）。
        _ => BarState::Hidden,
    }
}

/// 指数平滑的时间常数（秒）。越小越跟手，越大越平滑。
const TAU_SECS: f64 = 0.35;

/// 时间上限系数：显示值 ≤ `elapsed * RATE_CAP`。
///
/// 3 的含义：如果整场扫描只有 0.33 s，条子最慢可以在 0.33 s 内走满；
/// 对 5 秒以上的扫描，这个上限只在最开始一两百毫秒起作用。
const RATE_CAP: f64 = 3.0;

/// 进度显示状态（一次扫描一份）。
#[derive(Clone, Debug, Default)]
pub struct ProgressAnim {
    /// 当前显示的比例（0.0–1.0）。
    shown: f32,
    /// 是否已经收到过目标值（用于区分"刚重置"与"真的 0%"）。
    active: bool,
}

impl ProgressAnim {
    /// 新一次扫描开始时调用。
    pub fn reset(&mut self) {
        self.shown = 0.0;
        self.active = false;
    }

    /// 当前显示比例；`None` 表示本次扫描还没开始上报。
    pub fn shown(&self) -> Option<f32> {
        if self.active {
            Some(self.shown)
        } else {
            None
        }
    }

    /// 喂入一个真实目标值，返回本次应显示的进度。
    ///
    /// - `target`：扫描器上报的比例；`None` 表示尚无分母（不画进度条）。
    /// - `elapsed_secs`：本次扫描已耗时（秒），用于时间上限。
    /// - `dt_secs`：距上次调用的间隔（秒）。
    pub fn sample(&mut self, target: Option<f32>, elapsed_secs: f64, dt_secs: f64) -> Option<f32> {
        let target = target?;
        let target = target.clamp(0.0, 1.0);
        if !self.active {
            // 首次收到目标：从 0 起步，让「出现进度条」这一刻的宽度是小的。
            self.active = true;
            self.shown = 0.0;
        }
        if target >= 1.0 {
            self.shown = 1.0;
            return Some(1.0);
        }
        let cap = ((elapsed_secs.max(0.0)) * RATE_CAP).clamp(0.0, 1.0) as f32;
        let goal = target.min(cap);
        if goal > self.shown {
            let dt = dt_secs.clamp(0.0, 1.0);
            let alpha = (1.0 - (-dt / TAU_SECS).exp()) as f32;
            self.shown += (goal - self.shown) * alpha;
            // 数值上可能略微越过目标（浮点误差），钳一下。
            self.shown = self.shown.clamp(0.0, goal);
        }
        // goal < shown（例如分母变化导致目标回退）时保持不动：本次扫描内单调不减。
        Some(self.shown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 用固定的 16ms 步长喂入一段进度序列，返回每一步的显示值。
    fn run(targets: &[(f64, f32)]) -> Vec<f32> {
        let mut anim = ProgressAnim::default();
        let mut out = Vec::new();
        let mut now = 0.0_f64;
        for (elapsed, target) in targets {
            let dt = (elapsed - now).max(0.0);
            now = *elapsed;
            if let Some(v) = anim.sample(Some(*target), *elapsed, dt) {
                out.push(v);
            }
        }
        out
    }

    /// 真实数据回归：`C:\Windows` 目录枚举的场景——102ms 就报到 43% 后长时间不动。
    /// 平滑后前 1 秒的显示值必须远低于 43%，且全程单调不减。
    #[test]
    fn suppresses_early_spike_from_real_trace() {
        // (elapsed_s, 真实比例)：取自 tests/progress_denominator 与 trace 实测。
        let trace = [
            (0.102, 0.43),
            (0.210, 0.46),
            (0.300, 0.46),
            (0.500, 0.46),
            (1.000, 0.46),
            (6.337, 0.72),
            (6.498, 0.83),
            (10.121, 0.99),
            (10.145, 1.0),
        ];
        let shown = run(&trace);
        assert_eq!(shown.len(), trace.len());
        // 关键断言：真实 43% 的那一刻，显示值必须很小。
        assert!(
            shown[0] < 0.10,
            "102ms 处显示值应远低于真实的 43%，实际 {}",
            shown[0]
        );
        // 单调不减
        for w in shown.windows(2) {
            assert!(w[0] <= w[1] + 1e-6, "显示值必须单调不减：{shown:?}");
        }
        // 结束满格
        assert_eq!(*shown.last().unwrap(), 1.0);
    }

    /// 时间上限：极早期的任意高目标都被压到 `elapsed * 3` 以内。
    #[test]
    fn rate_cap_limits_early_target() {
        let mut anim = ProgressAnim::default();
        let v = anim.sample(Some(0.9), 0.05, 0.016).unwrap();
        assert!(v <= 0.15 + 1e-6, "0.05s 时不应超过 0.15，实际 {v}");
    }

    /// 单调性：分母变大导致目标回退时，显示值不回退。
    #[test]
    fn never_regresses_when_target_drops() {
        let mut anim = ProgressAnim::default();
        let mut now = 0.0;
        let mut last = 0.0;
        for (t, target) in [(0.5, 0.5f32), (1.0, 0.4), (1.5, 0.2), (2.0, 0.1)] {
            let dt = t - now;
            now = t;
            let v = anim.sample(Some(target), t, dt).unwrap();
            assert!(v >= last - 1e-6, "不应回退：{last} -> {v}");
            last = v;
        }
    }

    /// 目标 100% 立即满格（扫描结束时不要还在爬）。
    #[test]
    fn snaps_to_full_on_completion() {
        let mut anim = ProgressAnim::default();
        let _ = anim.sample(Some(0.2), 1.0, 0.016);
        let v = anim.sample(Some(1.0), 1.1, 0.016).unwrap();
        assert_eq!(v, 1.0);
    }

    /// 无分母时不显示进度条；重新开始扫描会重置。
    #[test]
    fn none_means_no_bar_and_reset_clears() {
        let mut anim = ProgressAnim::default();
        assert_eq!(anim.sample(None, 0.1, 0.016), None);
        let _ = anim.sample(Some(0.8), 2.0, 0.016);
        assert!(anim.shown().is_some());
        anim.reset();
        assert_eq!(anim.shown(), None);
    }

    /// 正常增长的场景应逐步逼近目标（不是瞬间跳到位，也不会卡住）。
    #[test]
    fn approaches_target_over_time() {
        let mut anim = ProgressAnim::default();
        let mut now = 0.0_f64;
        let mut v = 0.0;
        // 目标恒为 50%，喂 2.5 秒（约 156 帧）；τ=0.35s 时约 3 个时间常数后应收敛。
        for _ in 0..156 {
            now += 0.016;
            v = anim.sample(Some(0.5), now, 0.016).unwrap();
        }
        assert!((v - 0.5).abs() < 0.02, "2.5 秒后应逼近 50%，实际 {v}");
    }

    // ------------------------------------------------------------------
    // 只有确定性条（用户 2026-11-24 改判，回退 task-19 的 B1）
    // ------------------------------------------------------------------

    /// 扫描中但还没有显示比例（首帧 / 分母未就绪）：**不画条**，绝不闪不确定样式。
    #[test]
    fn progress_bar_hidden_while_scanning_without_ratio() {
        assert_eq!(
            progress_bar_state(true, true, None),
            BarState::Hidden,
            "扫描中尚无比例 → 不画条（不要闪不确定条）"
        );
        assert_eq!(
            progress_bar_state(true, false, None),
            BarState::Hidden,
            "无分母且无比例 → 同样不画条"
        );
        // 平滑器在还没有目标时返回 None，这条真实路径也必须是 Hidden。
        let mut anim = ProgressAnim::default();
        assert_eq!(anim.sample(None, 0.3, 0.016), None);
        assert_eq!(
            progress_bar_state(true, true, anim.sample(None, 0.3, 0.016)),
            BarState::Hidden
        );
    }

    /// 扫描中且有显示比例 → 确定性百分比条；越界值被钳住。
    #[test]
    fn progress_bar_determinate_with_ratio() {
        assert_eq!(
            progress_bar_state(true, true, Some(0.42)),
            BarState::Determinate(0.42)
        );
        // 首扫「假百分比」路径：分母是顶层目录数，比例可能很早期就很高，仍然照画。
        assert_eq!(
            progress_bar_state(true, true, Some(0.9)),
            BarState::Determinate(0.9)
        );
        // 越界值被钳住，不会画出超过 100% 的条。
        assert_eq!(
            progress_bar_state(true, true, Some(1.7)),
            BarState::Determinate(1.0)
        );
        assert_eq!(
            progress_bar_state(true, true, Some(-0.2)),
            BarState::Determinate(0.0)
        );
    }

    /// 非扫描态（首页 / 结果态）一律不画条。
    #[test]
    fn progress_bar_hidden_when_idle() {
        assert_eq!(progress_bar_state(false, true, Some(0.5)), BarState::Hidden);
        assert_eq!(progress_bar_state(false, false, None), BarState::Hidden);
        assert_eq!(
            progress_bar_state(false, true, Some(1.0)),
            BarState::Hidden,
            "即使比例是 100%，非扫描态也不画"
        );
    }
}