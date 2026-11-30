-- 1.3.0 第 4 期：书和图进知识库（decisions/0044）。
-- 知识库里的图：图片文件种进来（第十一种材料「图片」，本机识别图里的字成段落块）、材料里带的图（EPUB 的插图、Markdown 里插的本机图）。
-- 一张图一行：哪份材料、跟在哪一块后面（passage_id；图片材料自己那张是 NULL）、第几张、原来写的位置（EPUB 里的路径、Markdown 的相对路径）、
-- 说明（alt / 图注），文件和本机文件存在一起（数据目录/kb/files/，按 sha256、只读；没拿到的记 error）。
-- 种进来的网页的图照旧在 web_images（1.3.0 第 2 期），按段落编号对回块。只建表、建索引（transfer/tests.rs 的 migrations_only_add）。

CREATE TABLE kb_images (
  id          INTEGER PRIMARY KEY,
  material_id INTEGER NOT NULL REFERENCES kb_materials(id) ON DELETE CASCADE,
  passage_id  INTEGER REFERENCES passages(id) ON DELETE SET NULL,
  seq         INTEGER NOT NULL,
  src         TEXT NOT NULL,
  caption     TEXT NOT NULL DEFAULT '',
  sha256      TEXT,
  ext         TEXT,
  error       TEXT,
  UNIQUE (material_id, seq)
) STRICT;

CREATE INDEX kb_images_passage ON kb_images(passage_id);
