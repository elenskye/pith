-- 2.0.0 第 15 期：这段对话换过的预设（站主 12-05 定）。NULL = 跟着主角色的预设；输入框下面换的只写这一列。
-- 项目的预设（projects.preset）从这一期起不读不写，列留着。
ALTER TABLE conversations ADD COLUMN preset TEXT;
