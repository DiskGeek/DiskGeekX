//! 各语言的文案表。
//!
//! **每个语言文件都必须对 [`crate::i18n::Key`] 做穷尽 `match`**：
//! 漏掉任何一个 key 都会编译失败，这是"漏翻"的编译期防线。
//!
//! 新增语言时：
//! 1. 在 `lang/` 下加 `<tag>.rs`，实现 `pub fn t(k: Key) -> &'static str`；
//! 2. 在 `i18n/mod.rs` 的 [`crate::i18n::Lang`] 加枚举值、`ALL`、`tag()`、
//!    `display_name()`、`from_u8()`、`t_in()` 的分支。
//!
//! 新增 key 时：在 `keys.rs` 的 `define_keys!` 里加一行，然后**所有语言文件都会报错**，
//! 按编译器提示逐语言补齐即可。

pub mod cs;
pub mod de;
pub mod el;
pub mod en;
pub mod es;
pub mod fr;
pub mod it;
pub mod ja;
pub mod nl;
pub mod pl;
pub mod pt;
pub mod ru;
pub mod tr;
pub mod zh_cn;
pub mod zh_tw;
