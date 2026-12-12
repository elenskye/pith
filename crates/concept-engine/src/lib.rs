//! Pith 的文本层：把一本书解析成章、段落号、页码，中英按段对齐。纯逻辑：不联网、不碰数据库、不依赖 Tauri 和 macOS。
//!
//! - `epub`（拼好的书：块、目录项；读 EPUB 交给 engine-txt，`epub_engine`）
//! - `text`（单元、角色、段落号、页码、结构预览）
//! - `mathpix`（Mathpix 的 lines.json 或本机取的每页文字 → 段落）
//! - `align`（中英对齐）
//! - `fixture`：夹具（公有领域英文本 + 合成中文），现拼成 EPUB

pub mod epub;
pub mod epub_engine;
pub mod text;
pub mod align;
pub mod mathpix;
pub mod fixture;
