-- 2.0.0 第 3 期：交接单（decisions/0053、0055）。`/handoff` 在项目的 tasks/<三位编号>-<短名>/ 写一张 TASK.md，这里记一行；
-- `/takeover` 读那张单子旁边的 REPORT.md，种进知识库，记下哪一份材料。只建表（transfer/tests.rs 的 migrations_only_add）。

CREATE TABLE project_tasks (
  id              INTEGER PRIMARY KEY,
  project_id      INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  number          INTEGER NOT NULL,             -- 项目里的编号，从 1 接着排
  title           TEXT NOT NULL,
  dir             TEXT NOT NULL,                -- 相对主文件夹：tasks/007-short-name
  base_commit     TEXT,                         -- 交出去时的 HEAD（没有 Git 就空）
  handed_at       TEXT NOT NULL,
  taken_at        TEXT,                         -- 最近一次接回来的时间（空：还没接回）
  report_material TEXT,                         -- REPORT.md 种成的材料 uid
  UNIQUE (project_id, number)
) STRICT;
