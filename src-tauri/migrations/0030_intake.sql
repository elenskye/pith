-- 2.0.0 第 17 期：文献入库（`decisions/0070`）。
-- library_watch：盯着的文件夹（Pith 开着时每 20 秒看一遍第一层，只收 since 以后新建的 PDF）；
-- import_queue：入库的队列（过程数据，不进整库导出），一行一份：拖进来的文件、盯到的 PDF、贴的标识、BibTeX / RIS 的一条，
--   每步写回 step、found、status，App 重开从 step 接着来；
-- field_sources：条目每个字段从哪来（站主改的 user 不被入库、补全换掉），作者整组是 'creators'。⌘Z 撤字段时它不跟着撤。
CREATE TABLE library_watch (
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    enabled INTEGER NOT NULL DEFAULT 1,
    missing INTEGER NOT NULL DEFAULT 0,
    since TEXT NOT NULL,
    last_scan TEXT
) STRICT;

CREATE TABLE import_queue (
    id INTEGER PRIMARY KEY,
    uid TEXT NOT NULL UNIQUE,
    kind TEXT NOT NULL,
    source TEXT NOT NULL,
    label TEXT NOT NULL,
    staged TEXT,
    watch_id INTEGER REFERENCES library_watch(id) ON DELETE SET NULL,
    file_size INTEGER,
    file_mtime TEXT,
    sha256 TEXT,
    status TEXT NOT NULL,
    step TEXT NOT NULL,
    reason TEXT,
    found TEXT NOT NULL DEFAULT '{}',
    item_id INTEGER REFERENCES items(id) ON DELETE SET NULL,
    error TEXT,
    attempts INTEGER NOT NULL DEFAULT 0,
    next_try TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
) STRICT;
CREATE INDEX import_queue_status ON import_queue(status);
CREATE INDEX import_queue_source ON import_queue(source);
CREATE INDEX import_queue_sha ON import_queue(sha256);
CREATE INDEX import_queue_watch ON import_queue(watch_id);
CREATE INDEX import_queue_item ON import_queue(item_id);

CREATE TABLE field_sources (
    item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    field TEXT NOT NULL,
    source TEXT NOT NULL,
    detail TEXT,
    at TEXT NOT NULL,
    PRIMARY KEY (item_id, field)
) STRICT;
