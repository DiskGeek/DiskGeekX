# 0.8.4 崩溃 dump 分析

## 样本

| 字段 | 值 |
| --- | --- |
| 文件 | `DiskGeekX.DMP`（用户提供，649,344,945 字节） |
| 模块版本 | 0.8.4（模块 `versioninfo` 为 0.8.4） |
| 系统 | Windows 10.0.26300，AMD64，12 CPU |
| 线程 | 17 |
| 进程运行时长 | 1840 秒 |
| 异常流 | **无**（`MINIDUMP_EXCEPTION_STREAM` 缺失，属于手动/挂起时捕获的 dump） |

## 观察到的主线程状态

- 主线程 tid 79796，`RIP = ntdll!+0x14dec` 附近（`RtlpHandleStackOverflow` 的上下文捕获路径），`RSP = 0xd302000e60`。
- dump 中该线程的栈段从 `0xd302001000` 开始；**RSP 已经低于栈段起点 0x1A0**，落在保护页 / 未提交页。
- 栈上连续出现 531 份 `CONTEXT` 记录，间隔约 `0xF40`，是 `RtlCaptureContext` / `_Unwind_Backtrace` 在栈溢出处理路径上连续展开留下的。
- 主线程栈中属于应用 `.text` 的返回地址里，`winit::...::dispatch_peeked_messages` 中 **`DispatchMessageW` 返回点出现 532 次**，`core::fmt::write` 出现 33 次。

## 结论

主线程不是普通业务逻辑栈溢出，而是 **原生模态框的消息循环发生重入**：确认框 / 文件夹选择 / Shell 菜单在 `update()` 内打开后会自行泵消息；eframe 在模态期间再次进入 `update()`，又走到同一次点击/同一菜单动作，递归打开模态框。每层都叠加 `DispatchMessageW` 和原生对话框的栈帧，最终耗尽 2 MiB 主线程栈，进入 Windows 栈溢出处理。

## 修复

- `UiState` 新增 `native_modal_active`。
- 打开确认框、文件夹选择、另存为、Shell 菜单前置位，返回后清除。
- `SpaceLensApp::update()` 在模态期间直接返回，禁止重入执行界面动作。
- 规范写入 `AGENTS.md`，后续新增原生模态调用必须遵守。
