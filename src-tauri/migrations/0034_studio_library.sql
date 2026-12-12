-- 3.0.0：文献原件放进 Studio 的 Library/（`originals.rs`）。只加列。
-- path：相对 Studio 的位置（如 `Library/12/Smith 2020 Title.pdf`），没有文件的附件为空；站主在 Finder 里改名、挪动后认回来时更新。
-- auto_name：程序上次起的文件名；现在的文件名还是它，改题名时跟着改名，站主自己改过的不动。
ALTER TABLE attachments ADD COLUMN path TEXT;
ALTER TABLE attachments ADD COLUMN auto_name TEXT;
