-- 2.0.0 第 12 期：角色的头像（Pith 的头像库里的一张，`marks/avatars/<键>.svg`）；空的照旧用头像字（`mark`）
ALTER TABLE roles ADD COLUMN avatar TEXT NOT NULL DEFAULT '';
