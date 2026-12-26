-- 0042 标签、作者的编号永不重用（3.7.1）。
-- 撤销（SQLite session）按编号认行。普通的 INTEGER PRIMARY KEY 删了编号最大的，下一个会用掉同样的编号：
-- 撤「去掉标签」时新标签占着旧编号，误报「又改过」；只记着关联行的更会挂到别的标签上。重建成 AUTOINCREMENT，编号原样保留。
-- 四张标签关联表的外键指向 tags：删旧表时会级联清空，先记下、换好以后写回。
-- 本机 MCP 记下、还没收的撤销步是照旧编号记的：作废。

CREATE TEMP TABLE keep_item_tags AS SELECT * FROM item_tags ORDER BY rowid;
CREATE TEMP TABLE keep_attachment_tags AS SELECT * FROM attachment_tags ORDER BY rowid;
CREATE TEMP TABLE keep_note_tags AS SELECT * FROM note_tags ORDER BY rowid;
CREATE TEMP TABLE keep_annotation_tags AS SELECT * FROM annotation_tags ORDER BY rowid;

CREATE TABLE tags_v42 (
  id   INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL UNIQUE
) STRICT;
INSERT INTO tags_v42 (id, name) SELECT id, name FROM tags ORDER BY id;
DROP TABLE tags;
ALTER TABLE tags_v42 RENAME TO tags;

INSERT OR REPLACE INTO item_tags (item_id, tag_id, kind) SELECT item_id, tag_id, kind FROM keep_item_tags ORDER BY rowid;
INSERT OR REPLACE INTO attachment_tags (attachment_id, tag_id, kind) SELECT attachment_id, tag_id, kind FROM keep_attachment_tags ORDER BY rowid;
INSERT OR REPLACE INTO note_tags (note_id, tag_id, kind) SELECT note_id, tag_id, kind FROM keep_note_tags ORDER BY rowid;
INSERT OR REPLACE INTO annotation_tags (annotation_id, tag_id, kind) SELECT annotation_id, tag_id, kind FROM keep_annotation_tags ORDER BY rowid;
DROP TABLE keep_item_tags;
DROP TABLE keep_attachment_tags;
DROP TABLE keep_note_tags;
DROP TABLE keep_annotation_tags;

CREATE TABLE creators_v42 (
  id       INTEGER PRIMARY KEY AUTOINCREMENT,
  item_id  INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
  role     TEXT NOT NULL,                        -- author / editor / translator / …
  family   TEXT,
  given    TEXT,
  literal  TEXT,                                 -- Zotero fieldMode=1
  position INTEGER NOT NULL,
  UNIQUE (item_id, position)
) STRICT;
INSERT INTO creators_v42 (id, item_id, role, family, given, literal, position)
  SELECT id, item_id, role, family, given, literal, position FROM creators ORDER BY id;
DROP TABLE creators;
ALTER TABLE creators_v42 RENAME TO creators;

DELETE FROM library_steps;
