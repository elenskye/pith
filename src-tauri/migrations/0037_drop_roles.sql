-- 提示词是原文，模型格子是一个 JSON 对象。
INSERT INTO settings (key, value)
SELECT 'chat.prompt', prompt FROM roles WHERE uid = 'pith'
ON CONFLICT (key) DO UPDATE SET value = excluded.value;

-- 早期的 chat 格已经停用过，以迁移前实际使用的角色预设为准。
UPDATE settings SET value = json_remove(value, '$.chat')
WHERE key = 'model.slots'
  AND CASE WHEN json_valid(value) THEN json_type(value, '$.chat') IS NOT NULL ELSE 0 END;

INSERT INTO settings (key, value)
SELECT 'model.slots', json_object('chat', model) FROM roles WHERE uid = 'pith' AND trim(model) <> ''
ON CONFLICT (key) DO UPDATE SET value = json_set(
    CASE WHEN json_type(CASE WHEN json_valid(settings.value) THEN settings.value END) = 'object' THEN settings.value ELSE '{}' END,
    '$.chat', json_extract(excluded.value, '$.chat')
);

DROP TABLE roles;
ALTER TABLE conversations DROP COLUMN role_uid;
ALTER TABLE projects DROP COLUMN preset;
ALTER TABLE projects DROP COLUMN suggest_handoff;
ALTER TABLE web_pages DROP COLUMN via;
