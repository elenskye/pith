-- 本机 PDF 的阅读位置，按原文层已有的内容 SHA-256 认回。
CREATE TABLE local_reader_states (
  sha256     TEXT PRIMARY KEY,
  state      TEXT NOT NULL,
  updated_at TEXT NOT NULL
) STRICT;
