//! 角色（`decisions/0030`「角色」）：循环拼系统提示（`prompt`）、请来别的角色（`crew`）要的那几样。存取在 `chat::store`。

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Role {
    pub uid: String,
    pub name: String,
    pub mark: String,
    pub line: String,
    pub prompt: String,
    /// 角色的预设（预设的 id；2.0.0 第 15 期起每个角色都有：没设的、认不得的读出来是「日常」，存的时候必填）
    pub model: String,
    /// 头像（2.0.0 第 12 期）：Pith 头像库里的一张（`marks/avatars/<键>.svg`）；空的用头像字
    #[serde(default)]
    pub avatar: String,
    /// 内置的（不能删，只能改回默认）
    #[serde(default)]
    pub builtin: bool,
    /// 内置的改过了
    #[serde(default)]
    pub edited: bool,
}
