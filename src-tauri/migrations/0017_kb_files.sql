-- 1.3.0 第 3 期：网址和本机文件进知识库（decisions/0044）。
-- 段落块记引擎给的稳定编号（anchor：engine-txt 单元的 key、engine-web 段落的 key；再导一次、重抓以后按它对回同一块，
-- 块的 id 不变、引用 [P123] 照旧对得上）和位置的写法（loc：「〈小标题〉第 3 段」「第 120–135 行」「00:12:03–00:12:30」）。
-- 材料记它的块是怎么切的（chunking：0 是 1.1.0 起按空行切；1 是引擎切的）：已经在库里的材料照旧，正文改了才换新切法。
-- 本机文件（kb_files）：原文件在哪、存进 Pith 的那一份（数据目录/kb/files/ 下按 SHA-256 存、只读）、引擎读出的元数据；
-- 材料的 source_kind = 'file'、source_ref = kb_files.id。再种同一个文件（同一条路径或同样的内容）更新同一份材料。
-- 网页记是不是列表页（引擎说的），对话里取回时照实告诉模型。
-- 只建表、加列、建索引（transfer/tests.rs 的 migrations_only_add）。

ALTER TABLE passages ADD COLUMN anchor TEXT;
ALTER TABLE passages ADD COLUMN loc TEXT NOT NULL DEFAULT '';
ALTER TABLE kb_materials ADD COLUMN chunking INTEGER NOT NULL DEFAULT 0;
ALTER TABLE web_pages ADD COLUMN listing INTEGER NOT NULL DEFAULT 0;

CREATE INDEX passages_anchor ON passages(material_id, anchor);

CREATE TABLE kb_files (
  id          INTEGER PRIMARY KEY,
  path        TEXT NOT NULL,                -- 种进来时原文件的路径
  name        TEXT NOT NULL,                -- 文件名
  format      TEXT NOT NULL,                -- txt / markdown / rtf / subtitles / html / docx / doc
  sha256      TEXT NOT NULL,                -- 存进 Pith 的那一份
  ext         TEXT NOT NULL,
  bytes       INTEGER NOT NULL,
  modified    TEXT,                         -- 原文件的修改时间（种进来时）
  meta        TEXT NOT NULL DEFAULT '{}',   -- 引擎读出的：编码、标题、作者、存下的网页原来的网址……
  added_at    TEXT NOT NULL,
  updated_at  TEXT NOT NULL
) STRICT;

CREATE INDEX kb_files_path ON kb_files(path);
CREATE INDEX kb_files_sha ON kb_files(sha256);
