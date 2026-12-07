//! 模型、搜索的接口（`ports`）交换的数据：搜索结果、哪个模型。原是 v0.3 一次调查（`Run`）的一部分，
//! 调查拿掉以后只留这两样（概念研究、联网在用）。字段名在 JSON 里是 camelCase。

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Hit {
    pub url: String,
    pub title: String,
    pub snippet: String,
    pub published: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ModelRef {
    /// anthropic / openai_compatible / mock
    pub provider: String,
    pub model: String,
}
