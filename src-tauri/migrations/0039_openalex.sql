-- 0039 OpenAlex 文献记录（3.4.0 第 1 期）：按 DOI 取到的 OpenAlex 编号与参考文献列表，供脉上画论文间引用的线。
-- 用过的 migration 永远不改，改结构写新编号。

CREATE TABLE item_openalex (
  item_id      INTEGER PRIMARY KEY REFERENCES items(id) ON DELETE CASCADE,
  doi          TEXT NOT NULL,              -- 查这一条时用的规范化小写 DOI（DOI 改过时据此重查）
  openalex_id  TEXT,                       -- OpenAlex 作品编号（如 W2100837269）；OpenAlex 没有收录时为 NULL
  refs         TEXT NOT NULL DEFAULT '[]', -- JSON 数组：referenced_works 的 W 编号列表
  fetched_at   TEXT NOT NULL
) STRICT;

CREATE INDEX item_openalex_work ON item_openalex(openalex_id) WHERE openalex_id IS NOT NULL;
