//! 占位：对照基准的核对由包 B 写，合并时整份换掉。这里只放接口，不写逻辑。

use super::numbers;

/// 一边的稿子：文件名和全文。章节按大纲的先后
#[allow(dead_code)]
pub(super) struct Side<'a> {
    pub(super) outline: Option<&'a str>,
    pub(super) references: Option<&'a str>,
    pub(super) chapters: Vec<(&'a str, &'a str)>,
}

#[derive(Default)]
pub(super) struct Compared {
    pub(super) findings: Vec<numbers::Finding>,
    pub(super) notices: Vec<String>,
}

/// `terms`：基准大纲头里的术语
pub(super) fn compare(_base: &Side<'_>, _now: &Side<'_>, _terms: &[String]) -> Compared {
    Compared::default()
}
