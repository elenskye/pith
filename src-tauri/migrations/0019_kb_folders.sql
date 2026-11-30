-- 1.3.0 第 5 期：文件夹进知识库、本机 PDF、导入文献库（decisions/0044）。
-- 导过的文件夹（kb_folders）：再导一次时认得出（改过的重读、新的加、原文件没了的标出来），「种进来」里一键再导。
-- 本机文件记原文件不在了（missing_at：再导那个文件夹时发现的；文件回来了清掉），和它是文献库里的哪个附件
-- （attachment_id：本机 PDF「导入文献库」以后，或者种的时候和文献库里的某份 PDF 内容一样；材料就是那个附件的）。
-- 材料记导入文献库建的条目（item_id：网页文献页导入以后；PDF 的条目看附件）。
-- 只建表、加列（transfer/tests.rs 的 migrations_only_add）。

CREATE TABLE kb_folders (
  id          INTEGER PRIMARY KEY,
  path        TEXT NOT NULL UNIQUE,         -- 文件夹的路径
  kb          TEXT NOT NULL,                -- 上次种进哪个知识库（uid）
  added_at    TEXT NOT NULL,
  planted_at  TEXT                          -- 上次种完（停下的也算）
) STRICT;

ALTER TABLE kb_files ADD COLUMN missing_at TEXT;
ALTER TABLE kb_files ADD COLUMN attachment_id INTEGER;
ALTER TABLE kb_materials ADD COLUMN item_id INTEGER;
