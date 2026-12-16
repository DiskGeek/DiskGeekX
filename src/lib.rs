//! SpaceLens 库入口。
//!
//! 目的有二：
//! 1. 让 `tests/` 集成测试可以 `use spacelens::…`（bin-only crate 无法被 link）；
//! 2. 为基准/对照脚本提供机器可读的扫描入口（见 [`cli`]）。
//!
//! 注意：`Cargo.toml` 同时声明了 `[lib]` 与 `[[bin]]`，两者共用 `src/` 下的同一批模块文件，
//! 因此**新增顶层模块时必须在此声明**，且不要在 `main.rs` 里重复 `mod` 声明。

pub mod app;
pub mod brand;
pub mod cli;
pub mod export;
pub mod i18n;
pub mod model;
pub mod reclaim;
pub mod report;
pub mod scan;
pub mod settings;
pub mod shell;
pub mod ui;
pub mod update;
