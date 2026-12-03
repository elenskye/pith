-- 2.0.0 第 2 期：项目（decisions/0053、0055）。一个项目 = 一个真文件夹（主文件夹）加它的对话；还能挂几个别的文件夹（各只读或能改）。
-- 初始化过的主文件夹里有 .pith/project.json（记 uid），挂上的没有，靠这里记的路径认。删项目只删这里的记录，文件夹一个字不动。
-- 只建表、加列（transfer/tests.rs 的 migrations_only_add）。

CREATE TABLE projects (
  id              INTEGER PRIMARY KEY,
  uid             TEXT NOT NULL UNIQUE,
  name            TEXT NOT NULL,
  slug            TEXT NOT NULL,                -- 英文短名
  kind            TEXT,                         -- code / work / research（defaults/init 下的类型）；挂上的可以空
  root            TEXT NOT NULL UNIQUE,         -- 主文件夹（规范化后的绝对路径，能改）
  initialized     INTEGER NOT NULL DEFAULT 0,   -- 1：Pith 在空文件夹里写了骨架；0：只挂上
  kbs             TEXT NOT NULL DEFAULT '[]',   -- JSON：引用的知识库 uid
  preset          TEXT,                         -- 这个项目记住的预设（第 7 期起用）
  suggest_handoff INTEGER NOT NULL DEFAULT 1,   -- 活太重时提议交接（第 3 期起用）
  created_at      TEXT NOT NULL,
  updated_at      TEXT NOT NULL
) STRICT;

-- 挂的其他文件夹
CREATE TABLE project_folders (
  id         INTEGER PRIMARY KEY,
  project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  path       TEXT NOT NULL UNIQUE,
  writable   INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE INDEX project_folders_project ON project_folders(project_id);

-- 对话属于哪个项目（空：没有项目的；项目删了置空）
ALTER TABLE conversations ADD COLUMN project_id INTEGER REFERENCES projects(id) ON DELETE SET NULL;
CREATE INDEX conversations_project ON conversations(project_id);
