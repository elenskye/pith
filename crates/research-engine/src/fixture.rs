//! 合成夹具：虚构的「示例市」几份来源的正文和模拟搜索（开发版、测试里的联网搜索和合成网页用它）。
//!
//! 地名、机构、数字全部是编的（见 `fixtures/README.md`）。

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::model::Hit;
use crate::ports::{PortError, Search, SearchReply, Usage};

pub const QUESTION: &str = "2022–2024 年示例市 16–24 岁青年的就业情况怎么样？和样本市比呢？";
/// 模拟来源的网址前缀（.invalid 是保留域名，永远解析不到）
pub const BASE: &str = "https://fixture.example.invalid";

/// 一份合成来源
pub struct Doc {
    /// 网址里的路径，也是这份来源的名字
    pub path: &'static str,
    pub title: &'static str,
    /// 原始格式：html / csv / pdf / xlsx
    pub kind: &'static str,
    /// 取出来的正文（第 1 轮）
    pub text: &'static str,
    /// 第 2 轮（重查）时的正文：`None` = 和第 1 轮一样
    pub text_r2: Option<&'static str>,
    /// 只在某一轮存在：1 = 第 2 轮消失了，2 = 第 2 轮新出现
    pub only_round: Option<u32>,
}

pub const DOCS: &[Doc] = &[
    Doc {
        path: "/stats/bulletin-2024.html",
        title: "示例市 2024 年国民经济和社会发展统计公报",
        kind: "html",
        text: include_str!("../fixtures/text/bulletin-2024.txt"),
        text_r2: Some(include_str!("../fixtures/text/bulletin-2024-r2.txt")),
        only_round: None,
    },
    Doc {
        path: "/stats/labour-table.csv",
        title: "表 3 示例市劳动力市场主要指标",
        kind: "csv",
        text: include_str!("../fixtures/text/labour-table.txt"),
        text_r2: None,
        only_round: None,
    },
    Doc {
        path: "/survey/youth-survey-2024.pdf",
        title: "示例市青年就业调查报告（2024）",
        kind: "pdf",
        text: include_str!("../fixtures/text/youth-survey-2024.txt"),
        text_r2: None,
        only_round: None,
    },
    Doc {
        path: "/platform/platform-2024q4.xlsx",
        title: "示例招聘平台 2024 年第四季度岗位数据",
        kind: "xlsx",
        text: include_str!("../fixtures/text/platform-2024q4.txt"),
        text_r2: None,
        only_round: None,
    },
    Doc {
        path: "/news/daily-relay.html",
        title: "示例市青年就业形势总体稳定",
        kind: "html",
        text: include_str!("../fixtures/text/daily-relay.txt"),
        text_r2: None,
        only_round: None,
    },
    Doc {
        path: "/blog/blog-rumor.html",
        title: "示例市的年轻人到底好不好找工作",
        kind: "html",
        text: include_str!("../fixtures/text/blog-rumor.txt"),
        text_r2: None,
        only_round: Some(1),
    },
    Doc {
        path: "/stats/sample-city-2024.html",
        title: "样本市 2024 年国民经济和社会发展统计公报",
        kind: "html",
        text: include_str!("../fixtures/text/sample-city-2024.txt"),
        text_r2: None,
        only_round: None,
    },
    Doc {
        path: "/stats/h1-2025.html",
        title: "2025 年上半年示例市就业情况",
        kind: "html",
        text: include_str!("../fixtures/text/h1-2025.txt"),
        text_r2: None,
        only_round: Some(2),
    },
];

/// 搜得到、但下载会失败的网址（404）
pub const MISSING: &str = "/stats/report-2023-missing.html";
/// 下载得到、但取不出文字的文件（扫描版 PDF）
pub const SCANNED: &str = "/scan/yearbook-scan.pdf";

impl Doc {
    pub fn exists_in(&self, round: u32) -> bool {
        match self.only_round {
            None => true,
            Some(1) => round <= 1,
            Some(_) => round >= 2,
        }
    }

    pub fn text_in(&self, round: u32) -> &'static str {
        if round >= 2 { self.text_r2.unwrap_or(self.text) } else { self.text }
    }
}

pub fn doc_for(url: &str) -> Option<&'static Doc> {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    DOCS.iter().find(|d| path.ends_with(d.path))
}

/// 每个搜索词搜到哪些来源（按路径；第 2 轮有一处不同）
pub fn hits_for(query: &str, round: u32) -> Vec<&'static str> {
    let q: String = query.chars().filter(|c| !c.is_whitespace()).collect();
    let has = |words: &[&str]| words.iter().all(|w| q.contains(w));
    let mut paths: Vec<&'static str> = if has(&["样本市"]) {
        vec!["/stats/sample-city-2024.html"]
    } else if has(&["招聘"]) || has(&["岗位"]) {
        vec!["/platform/platform-2024q4.xlsx"]
    } else if has(&["调查", "大学"]) || has(&["独立"]) || has(&["学术"]) {
        vec!["/survey/youth-survey-2024.pdf"]
    } else if has(&["求人倍率"]) {
        vec!["/stats/labour-table.csv"]
    } else if has(&["工资"]) {
        vec!["/stats/bulletin-2024.html", SCANNED]
    } else if has(&["16-24岁"]) || has(&["调查失业率"]) {
        vec!["/stats/labour-table.csv", "/stats/bulletin-2024.html"]
    } else if has(&["失业率"]) {
        vec!["/stats/bulletin-2024.html", "/news/daily-relay.html", "/blog/blog-rumor.html", "/stats/h1-2025.html", MISSING]
    } else {
        // 别的搜索词（用户自己改的）：给主要的几份
        vec!["/stats/bulletin-2024.html", "/survey/youth-survey-2024.pdf", "/platform/platform-2024q4.xlsx"]
    };
    paths.retain(|p| doc_for(p).is_none_or(|d| d.exists_in(round)));
    paths
}

fn pause(delay: Duration, cancel: &AtomicBool) -> Result<(), PortError> {
    let steps = (delay.as_millis() / 50).max(1) as u32;
    for _ in 0..steps {
        if cancel.load(Ordering::SeqCst) {
            return Err(PortError::cancelled());
        }
        if !delay.is_zero() {
            std::thread::sleep(delay / steps);
        }
    }
    Ok(())
}

// ---------- 模拟搜索 ----------

fn hit(path: &str) -> Hit {
    let title = doc_for(path).map(|d| d.title).unwrap_or(if path == SCANNED { "示例市统计年鉴（扫描件）" } else { "示例市 2023 年统计公报" });
    Hit { url: format!("{BASE}{path}"), title: title.to_string(), snippet: format!("（合成的搜索结果）{title}"), published: None }
}

pub struct MockSearch {
    pub round: u32,
    /// 来源网址的前缀：测试里换成本地假服务器的地址
    pub base: String,
    pub delay: Duration,
    pub fail: Option<PortError>,
}

impl MockSearch {
    pub fn new(round: u32) -> Self {
        MockSearch { round, base: BASE.into(), delay: Duration::ZERO, fail: None }
    }
}

impl Search for MockSearch {
    fn engine(&self) -> String {
        "mock".into()
    }

    fn is_mock(&self) -> bool {
        true
    }

    fn search(&self, query: &str, max_results: usize, cancel: &AtomicBool) -> Result<SearchReply, PortError> {
        pause(self.delay, cancel)?;
        if let Some(e) = &self.fail {
            return Err(e.clone());
        }
        let hits = hits_for(query, self.round).into_iter().take(max_results).map(|p| Hit { url: format!("{}{p}", self.base), ..hit(p) }).collect();
        Ok(SearchReply { hits, usage: Usage { searches: 1, ..Default::default() } })
    }
}
