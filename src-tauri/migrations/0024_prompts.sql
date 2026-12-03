-- 2.0.0 第 8 期：提示词库（decisions/0055 第 8 期、0058）。从空的开始，不导入 Peck 的。
-- 输入框 `/` 单子里命令后面列出来、选了填进输入框；⌘K 找得到，改名、改、删在 ⌘K 的条目上做。只建表（transfer/tests.rs 的 migrations_only_add）。

CREATE TABLE prompts (
  id         INTEGER PRIMARY KEY,
  uid        TEXT NOT NULL UNIQUE,
  name       TEXT NOT NULL,                -- 单子里看到的名字
  body       TEXT NOT NULL,                -- 填进输入框的全文
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
) STRICT;
