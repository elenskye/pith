-- 2.0.0 第 4 期（decisions/0055）：段落块的编号永不重用。
-- 以前 passages.id 是普通的 INTEGER PRIMARY KEY：删了编号最大的材料，下一份会用掉同样的编号，存着的 [P123] 就指到新字上。
-- 从这一版起外面的 Agent 会把编号写进报告，所以重建成 AUTOINCREMENT（sqlite_sequence 从现在最大的编号接着排）。
-- 编号原样保留；search.db 里按编号存的（kb_fts 的 rowid、kb_vecs）不用动。
-- kb_images.passage_id 外键指向这张表：删旧表时会被置空，先记下、换好以后写回（升级测试 transfer/tests.rs 核对）。

CREATE TEMP TABLE keep_image_passages AS SELECT id, passage_id FROM kb_images WHERE passage_id IS NOT NULL;

CREATE TABLE passages_v22 (
  id            INTEGER PRIMARY KEY AUTOINCREMENT,
  material_id   INTEGER NOT NULL REFERENCES kb_materials(id) ON DELETE CASCADE,
  seq           INTEGER NOT NULL,
  role          TEXT NOT NULL DEFAULT 'body',
  key           TEXT NOT NULL DEFAULT '',
  unit_key      TEXT NOT NULL DEFAULT '',
  unit_label    TEXT NOT NULL DEFAULT '',
  page          TEXT,
  text          TEXT NOT NULL,
  attachment_id INTEGER,
  pdf_page      INTEGER,
  anchor        TEXT,
  loc           TEXT NOT NULL DEFAULT '',
  UNIQUE (material_id, seq)
) STRICT;

INSERT INTO passages_v22 (id, material_id, seq, role, key, unit_key, unit_label, page, text, attachment_id, pdf_page, anchor, loc)
  SELECT id, material_id, seq, role, key, unit_key, unit_label, page, text, attachment_id, pdf_page, anchor, loc FROM passages;

DROP TABLE passages;
ALTER TABLE passages_v22 RENAME TO passages;
CREATE INDEX passages_anchor ON passages(material_id, anchor);

UPDATE kb_images SET passage_id = (SELECT k.passage_id FROM keep_image_passages k WHERE k.id = kb_images.id)
  WHERE id IN (SELECT id FROM keep_image_passages);
DROP TABLE keep_image_passages;
