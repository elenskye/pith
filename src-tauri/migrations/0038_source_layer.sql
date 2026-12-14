-- 图片和段落都随材料级联删除。保留原文的表和段落序号。
DELETE FROM kb_materials
WHERE kind IN ('answer', 'note', 'excerpt', 'concept', 'report', 'wonder')
   OR source_kind = 'conversation';

UPDATE kb_materials SET kb_id = (SELECT MIN(id) FROM knowledge_bases);
DELETE FROM knowledge_bases WHERE id <> (SELECT MIN(id) FROM knowledge_bases);
UPDATE knowledge_bases SET name = '原文', note = '';

DROP TABLE kb_members;
DROP TABLE kb_folders;
ALTER TABLE conversations DROP COLUMN kbs;
ALTER TABLE projects DROP COLUMN kbs;
ALTER TABLE kb_materials DROP COLUMN stage;

DELETE FROM settings WHERE key IN ('kb.v11', 'kb.inbox');
