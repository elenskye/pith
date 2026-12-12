//! 文本层：书解析成章、段落号、页码，中英按段对齐。纯逻辑在 `concept-engine`；
//! 这里是 App 这一侧：主库存取、重新解析、文献库附件的接线、命令。包名、表名、命令名沿用以前的 `concept`。

pub mod commands;
pub mod reparse;
pub mod store;
#[cfg(test)]
mod reparse_tests;
#[cfg(test)]
pub(crate) mod tests;
