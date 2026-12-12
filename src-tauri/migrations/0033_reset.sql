-- 3.0.0：旧数据都是测试数据，升级时清空（docs/brief-3.x.md 开头「开工时定的」）。升级前的自动备份（before-v33）是反悔的唯一依据，永不自动删（backup.rs）。
-- 留着的：settings（设置、模型和预设；按对话记的编号账除外）、prompts（提示词库）、signatures（签名）、roles 里 Picky 那一行（uid = 'pith'）。
-- 数据目录里的旧文件（附件、知识库的文件、网页快照、对话里的图、快照……）不碰；search.db、pdf-text.db 是派生的，启动时对不上就重建。
-- 外键开着：先删子表，再删父表。

-- 一、去掉的功能留下的表（第 1 步删了读写它们的代码；索引跟着表一起删）
-- 概念研究（0008）
DROP TABLE concept_anchors;
DROP TABLE concept_sentences;
DROP TABLE concept_cards;
DROP TABLE concept_relations;
DROP TABLE concept_sources;
DROP TABLE concept_rejected;
DROP TABLE concept_steps;
DROP TABLE concept_runs;
-- v0.4 的对齐段落（0009 起不再写）
DROP TABLE concept_aligned;
-- 调查报告（0029）、后台的活（0027）、项目的交接单（0021）
DROP TABLE report_versions;
DROP TABLE reports;
DROP TABLE chat_tasks;
DROP TABLE project_tasks;

-- 二、清空（表留着）
-- 对话和它带的
DELETE FROM chat_asks;
DELETE FROM chat_evidence;
DELETE FROM chat_summaries;
DELETE FROM web_images;
DELETE FROM web_blocks;
DELETE FROM web_pages;
-- 知识库
DELETE FROM kb_images;
DELETE FROM passages;
DELETE FROM kb_members;
DELETE FROM kb_materials;
DELETE FROM knowledge_bases;
DELETE FROM kb_files;
DELETE FROM kb_folders;
DELETE FROM messages;
DELETE FROM conversations;
-- 项目：以后靠文件夹里的 .pith/project.json 认回来
DELETE FROM project_folders;
DELETE FROM projects;
-- 角色：只留 Picky
DELETE FROM roles WHERE uid <> 'pith';
-- 文本层
DELETE FROM concept_aligned_pairs;
DELETE FROM concept_alignments;
DELETE FROM concept_paragraphs;
DELETE FROM concept_units;
DELETE FROM concept_texts;
-- 导入、补全、入库
DELETE FROM import_queue;
DELETE FROM library_watch;
DELETE FROM field_sources;
DELETE FROM metadata_lookups;
-- 文献库
DELETE FROM duplicate_dismissals;
DELETE FROM reader_states;
DELETE FROM annotation_tags;
DELETE FROM note_tags;
DELETE FROM attachment_tags;
DELETE FROM item_tags;
DELETE FROM tags;
DELETE FROM collection_attachments;
DELETE FROM collection_notes;
DELETE FROM collection_items;
DELETE FROM collections;
DELETE FROM annotations;
DELETE FROM attachments;
DELETE FROM notes;
DELETE FROM creators;
DELETE FROM item_fields;
DELETE FROM item_relations;
DELETE FROM items;
DELETE FROM files;
DELETE FROM import_runs;
-- 设置表里按对话记的编号账（chat_numbers:<对话 uid>）是对话的数据，跟着对话走
DELETE FROM settings WHERE key LIKE 'chat_numbers:%';
