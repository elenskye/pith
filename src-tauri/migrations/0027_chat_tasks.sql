-- 2.0.0 第 13 期：后台的活（decisions/0061「后台的活」）。delegate background=true 派出去的查、搜、读，一件一行。
-- 只建表（transfer/tests.rs 的 migrations_only_add）。关 App 时在跑的，下次打开标成 unfinished，不重跑。

CREATE TABLE chat_tasks (
  id              INTEGER PRIMARY KEY,
  uid             TEXT NOT NULL UNIQUE,
  conversation_id INTEGER NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  kind            TEXT NOT NULL,                     -- find / search / read
  title           TEXT NOT NULL DEFAULT '',
  task            TEXT NOT NULL DEFAULT '',          -- 交给它的事
  status          TEXT NOT NULL DEFAULT 'running',   -- running / done / unfinished / stopped / failed
  report          TEXT NOT NULL DEFAULT '',          -- 交回的报告（编号照原样 [P123]）
  note            TEXT NOT NULL DEFAULT '',          -- 没做成、停了的一句
  cost_usd        REAL NOT NULL DEFAULT 0,
  steps           TEXT NOT NULL DEFAULT '[]',        -- JSON：它的步骤
  posted_at       TEXT,                              -- 对话里那张卡存下的时候；做完了还没存（等主角色答完、等 ASK 卡）是 NULL
  started_at      TEXT NOT NULL,
  finished_at     TEXT
) STRICT;

CREATE INDEX chat_tasks_conv ON chat_tasks(conversation_id);
