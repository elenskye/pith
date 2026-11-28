-- 1.2.0 第 1 期：PDF 交给 engine-pdf（decisions/0042）。联网取回的 PDF 按页切块，块记物理页码（从 1 起）；
-- 网页、别的文件是 NULL。只加列（transfer/tests.rs 的 migrations_only_add）。

ALTER TABLE web_blocks ADD COLUMN page INTEGER;
