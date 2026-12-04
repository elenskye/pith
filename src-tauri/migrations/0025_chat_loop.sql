-- 2.0.0 第 10 期：研究的循环（一）——证据账、上下文压缩、重答留旧版本（decisions/0061 第 10 期、0063）。
-- 只建表、加列（transfer/tests.rs 的 migrations_only_add）：老消息的 parent_id 空着，程序把它当成「按先后的上一条」。

-- 重答：消息连成一棵树，看着的是从头到 leaf 的那一支。parent_id 0 = 这一支的第一条；NULL = 老消息（上一条按 position）
ALTER TABLE messages ADD COLUMN parent_id INTEGER;
-- 同一处重答的第几版（站主那一句的几版，从 1 起）
ALTER TABLE messages ADD COLUMN variant INTEGER NOT NULL DEFAULT 1;
-- 看着的那一支的最后一条（NULL：position 最大的那条）
ALTER TABLE conversations ADD COLUMN leaf_id INTEGER;

CREATE INDEX messages_parent ON messages(parent_id);

-- 证据账：这段对话读过、引过的原文，一段一笔（派生的：能从回答里存下的工具结果重建）
CREATE TABLE chat_evidence (
  id              INTEGER PRIMARY KEY,
  conversation_id INTEGER NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  message_id      INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,  -- 第一次读到的那一回
  key             TEXT NOT NULL,                 -- P123 / W45；没编号的：资料#位置
  handle          TEXT,                          -- P123 / W45（没编号的空着）
  source          TEXT NOT NULL DEFAULT '',      -- 没编号的：哪份资料（PDF-12、项目里的路径）
  locator         TEXT NOT NULL DEFAULT '',      -- 没编号的：位置（pages=3-5、offset=40）
  quote           TEXT NOT NULL DEFAULT '',      -- 没编号的：原话的前 200 字（有编号的从库里取）
  tool            TEXT NOT NULL,                 -- 哪个工具读到的
  cited           INTEGER NOT NULL DEFAULT 0,    -- 回答里引过
  created_at      TEXT NOT NULL,
  UNIQUE (conversation_id, key)
) STRICT;

-- 压缩：较早的回合换成一份交接摘要（原消息不动）
CREATE TABLE chat_summaries (
  id              INTEGER PRIMARY KEY,
  conversation_id INTEGER NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  upto_id         INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,  -- 盖到这一条（含）
  summary         TEXT NOT NULL,                 -- JSON：{text 模型写的, block 发给模型的整块, handles}
  tokens_before   INTEGER NOT NULL DEFAULT 0,    -- 压之前、之后这段对话的估计（和发请求时同一个估法）
  tokens_after    INTEGER NOT NULL DEFAULT 0,
  cost_usd        REAL NOT NULL DEFAULT 0,
  model           TEXT NOT NULL DEFAULT '',
  created_at      TEXT NOT NULL
) STRICT;

CREATE INDEX chat_summaries_conv ON chat_summaries(conversation_id);
