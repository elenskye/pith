//! Pith 的 Word 插件这一侧：引文、VBA 工程、Word 模板。包和 XML 树用 engine-word 的（排版、读 Word 也都在 engine-word）。
//!
//! - `cite`：Pith 引文：数据部件、刷新计划、Word 外写入、独立核对、Zotero 引文域转换
//! - `vba`：从源码生成、读回 vbaProject.bin
//! - `template`：RibbonX + VBA + 图标 → Pith.dotm
//! - `xml`：engine-word 的 XML 树，加上写入前去掉 XML 不允许的字符

pub mod cite;
pub mod report;
pub mod template;
pub mod vba;
pub mod xml;

pub use engine_word::NS_W;

/// 部件指纹用的十六进制
pub(crate) fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
