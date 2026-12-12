//! 合成夹具：虚构的「示例市」几份来源的正文（开发版、测试里的合成网页用它）。
//!
//! 地名、机构、数字全部是编的（见 `fixtures/README.md`）。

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
