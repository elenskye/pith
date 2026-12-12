-- 3.0.0：非学术的原件放进 Studio 的 Sources/（`sources.rs`），Pith 的对话写进 Chats/Pith/（`chat::export`）。只加列。
-- path（kb_files 是 copy_path：它的 path 是原文件的位置）：相对 Studio 的位置，站主在 Finder 里改名、挪动后认回来时更新。
-- size：那份文件的字节数（认回来时先比大小；整库导出的清单用）。
ALTER TABLE web_pages ADD COLUMN path TEXT;
ALTER TABLE web_pages ADD COLUMN size INTEGER;
ALTER TABLE web_images ADD COLUMN path TEXT;
ALTER TABLE web_images ADD COLUMN size INTEGER;
ALTER TABLE kb_files ADD COLUMN copy_path TEXT;
ALTER TABLE kb_images ADD COLUMN path TEXT;
ALTER TABLE kb_images ADD COLUMN size INTEGER;
-- 这段对话写出来的 Markdown（`Chats/Pith/<日期> <标题> <uid 后 6 位>.md`）
ALTER TABLE conversations ADD COLUMN path TEXT;
