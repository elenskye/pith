//! 模型、搜索、下载的接口（`ports`）交换的数据：搜索结果、一份来源、哪个模型。原是 v0.3 一次调查（`Run`）的一部分，
//! 调查拿掉以后只留这几样（概念研究、联网在用）。字段名在 JSON 里是 camelCase。

use serde::{Deserialize, Serialize};

use crate::trust::Tier;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Hit {
    pub url: String,
    pub title: String,
    pub snippet: String,
    pub published: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    #[default]
    Search,
    /// 用户手动加的网址或文件
    Manual,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Source {
    /// S1、S2……
    pub id: String,
    /// 网址；手动加的文件是它的路径
    pub url: String,
    pub origin: Origin,
    /// 哪些子问题搜到了它
    pub sub_questions: Vec<String>,
    pub title: String,
    // 下载（本机）之后
    pub final_url: Option<String>,
    pub fetched_at: Option<String>,
    pub sha256: Option<String>,
    /// html / pdf / xlsx / csv / text
    pub kind: Option<String>,
    pub content_type: Option<String>,
    /// 原件的扩展名（快照文件名用）
    pub ext: Option<String>,
    pub bytes: u64,
    pub text_chars: usize,
    /// 下载失败的原因
    pub fetch_error: Option<String>,
    /// 不是本机直接下载到的：`claude_web_fetch`（本机下载失败后改用 Claude 网页抓取，`decisions/0023`）
    pub fetched_via: Option<String>,
    /// 下载到了但取不出文字的原因（「取文字失败」，不静默）
    pub text_error: Option<String>,
    // 摘证据之后
    pub extracted: bool,
    /// 发给模型的字数；正文太长没读完时 `truncated`
    pub read_chars: usize,
    pub truncated: bool,
    pub extract_error: Option<String>,
    /// 模型从正文里读到的发布者、发布时间
    pub publisher: String,
    pub published: String,
    /// 由事实推出：这个来源里已核实事实的最高等级
    pub tier: Option<Tier>,
    /// 加入文献库后对应的条目
    pub item_id: Option<i64>,
    /// 正文。不进 JSON：存在快照的 .txt 里，用到时再读
    #[serde(skip)]
    pub text: Option<String>,
}

impl Source {
    pub fn usable(&self) -> bool {
        self.fetch_error.is_none() && self.text_error.is_none() && self.sha256.is_some()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ModelRef {
    /// anthropic / openai_compatible / mock
    pub provider: String,
    pub model: String,
}
