-- 0040 本机 MCP 改文献库的撤销步（3.4.0 第 8 期）：本机 MCP 是另一个进程，它改库的每一步记在这里，
-- App 下次撤销、改库前按 id 顺序收进自己的撤销那一摞（`edit::undo`），收了就删。最多留 100 行，超过 7 天的启动时清掉。
-- 过程数据：不进撤销记录本身、不进整库导出，整库恢复后是空的。
-- 用过的 migration 永远不改，改结构写新编号。

CREATE TABLE library_steps (
  id       INTEGER PRIMARY KEY,
  label    TEXT NOT NULL,              -- 撤销提示里的那几个字（「Claude · 改条目」）
  forward  BLOB NOT NULL,              -- 正向的 SQLite session changeset
  refs     TEXT NOT NULL DEFAULT '[]', -- JSON 数组：撤销、重做后要更新检索的文档（`DocRef`）
  caller   TEXT NOT NULL,              -- 调用方的显示名（Claude、ChatGPT……）
  at       TEXT NOT NULL               -- ISO 时间
) STRICT;
