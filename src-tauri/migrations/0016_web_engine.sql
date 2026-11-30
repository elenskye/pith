-- 1.3.0 第 2 期：对话里的联网交给 engine-web（decisions/0044）。
-- 网页的块记引擎给的段落编号（key：按这一段自己的字算的，网页别处改了、重抓以后不变）和位置的写法
-- （label：「〈小标题〉第 3 段」，合了几页时前面写第几页）；一页记渲染过没有、文献信息（engine-web 的 JSON，导入文献库用）。
-- 文中的图另一张表：网址、说明、在哪一块后面；下载了才有 sha256（文件在 数据目录/web/ 里，和网页快照一样只读、同内容一份）。
-- 以前存的块 key 是 NULL、label 是空的。只建表、加列、建索引（transfer/tests.rs 的 migrations_only_add）。

ALTER TABLE web_blocks ADD COLUMN key TEXT;
ALTER TABLE web_blocks ADD COLUMN label TEXT NOT NULL DEFAULT '';
ALTER TABLE web_pages ADD COLUMN rendered INTEGER NOT NULL DEFAULT 0;
ALTER TABLE web_pages ADD COLUMN paper TEXT;

CREATE INDEX web_blocks_key ON web_blocks(key);

CREATE TABLE web_images (
  id       INTEGER PRIMARY KEY,
  page_id  INTEGER NOT NULL REFERENCES web_pages(id) ON DELETE CASCADE,
  seq      INTEGER NOT NULL,
  url      TEXT NOT NULL,
  alt      TEXT NOT NULL DEFAULT '',
  caption  TEXT NOT NULL DEFAULT '',
  block_id INTEGER REFERENCES web_blocks(id) ON DELETE SET NULL,  -- 图前面最近的一块；在正文最前面时是 NULL
  sha256   TEXT,                                                  -- 下载了才有
  ext      TEXT,
  error    TEXT,                                                  -- 下载没成的原因
  UNIQUE (page_id, seq)
) STRICT;
