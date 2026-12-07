-- 2.0.3：删掉 v0.3 旧事实调查的九张表（0006、0007 建的，连索引；流程 2.0.0 第 16 期拿掉，迁成报告的读取 2.0.3 删了），
-- 和报告上记「从哪次旧调查迁来」的 legacy_run 列（先删它的索引，SQLite 才肯删列）。迁过的标记 reports.v1 一起清掉。
-- 先删子表：外键开着，删父表时会去查引用它的表。
DROP TABLE research_conclusion_facts;
DROP TABLE research_conclusions;
DROP TABLE research_calcs;
DROP TABLE research_facts;
DROP TABLE research_steps;
DROP TABLE research_sources;
DROP TABLE research_searches;
DROP TABLE research_runs;
DROP TABLE research_questions;

DROP INDEX reports_legacy_run;
ALTER TABLE reports DROP COLUMN legacy_run;

DELETE FROM settings WHERE key = 'reports.v1';
