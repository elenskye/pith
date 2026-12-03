-- 2.0.0 第 5 期：等着的 ASK 卡（decisions/0047「ASK 卡」、0055 第 5 期）。模型调 ask_user 时这一回停在闸门上等站主；
-- 卡片连同这一批工具的其他结果存在这里，App 退出、点了停也还在，答了就从这个工具结果接着开一回（续写同一条消息）。
-- 一段对话最多一张；站主在这段对话里直接发新消息，这一行删掉（那张卡记成没回答）。只建表（transfer/tests.rs 的 migrations_only_add）。

CREATE TABLE chat_asks (
  id              INTEGER PRIMARY KEY,
  conversation_id INTEGER NOT NULL UNIQUE REFERENCES conversations(id) ON DELETE CASCADE,
  message_id      INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,  -- 这一回存成的那条消息（答了接着写进它）
  call_id         TEXT NOT NULL,                -- ask_user 那次调用的编号
  card            TEXT NOT NULL,                -- JSON：问题卡（questions[1–4]）
  results         TEXT NOT NULL,                -- JSON：这一批工具的结果（这张卡那一格是占位）
  created_at      TEXT NOT NULL
) STRICT;
