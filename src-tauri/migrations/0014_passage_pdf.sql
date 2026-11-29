-- 1.2.0 第 3 期：PDF 进知识库（decisions/0042）。段落块记它出自哪个 PDF 附件、第几页（物理页码，从 1 起），
-- 引用点开时在阅读器里跳到那一页、亮出那一段。页标签（印刷的页码）照旧写在 page 里（显示用）。
-- 文献库的 PDF 种进来是一份材料（source_kind = attachment、source_ref = 附件 id），它的块从 pdf-text.db 切；
-- 概念研究从 PDF 解析的书，块也补上附件和物理页码。别的材料两列都是 NULL。只加列（transfer/tests.rs 的 migrations_only_add）。
-- 不加外键：附件永久删掉后块还在（正文是材料自己的一份），只是点不回阅读器了。

ALTER TABLE passages ADD COLUMN attachment_id INTEGER;
ALTER TABLE passages ADD COLUMN pdf_page INTEGER;
