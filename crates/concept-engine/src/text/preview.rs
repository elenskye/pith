//! 文本层结构预览：角色计数、单元与页码范围。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{Text, Numbering, UnitKind, Role};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleCounts {
    pub body: usize,
    pub heading: usize,
    pub sidenote: usize,
    pub note: usize,
    pub guide: usize,
    pub matter: usize,
}

impl RoleCounts {
    fn add(&mut self, r: Role) {
        match r {
            Role::Body => self.body += 1,
            Role::Heading => self.heading += 1,
            Role::Sidenote => self.sidenote += 1,
            Role::Note => self.note += 1,
            Role::Guide => self.guide += 1,
            Role::Matter => self.matter += 1,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnitPreview {
    pub index: usize,
    pub key: String,
    pub label: String,
    pub kind: UnitKind,
    pub depth: u32,
    pub counts: RoleCounts,
    /// 第一页、最后一页
    pub pages: Option<(String, String)>,
    /// 第一段正文的开头几个字（看认得对不对）
    pub first: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub title: String,
    pub language: String,
    pub format: String,
    pub numbering: Option<Numbering>,
    pub page_source: String,
    pub has_pages: bool,
    pub totals: RoleCounts,
    pub paragraphs: usize,
    pub chars: usize,
    pub units: Vec<UnitPreview>,
    pub warnings: Vec<String>,
}

pub fn preview(t: &Text) -> Preview {
    let mut totals = RoleCounts::default();
    let mut per: BTreeMap<usize, (RoleCounts, Option<String>, Option<String>, String)> = BTreeMap::new();
    for p in &t.paragraphs {
        totals.add(p.role);
        let e = per.entry(p.unit).or_default();
        e.0.add(p.role);
        if p.role == Role::Body {
            if e.1.is_none() {
                e.1 = p.page.clone();
            }
            if let Some(last) = t.paragraph_pages(p.seq) {
                e.2 = Some(last.rsplit('–').next().unwrap_or(&last).to_string());
            }
            if e.3.is_empty() {
                e.3 = p.text.chars().take(24).collect();
            }
        }
    }
    let units = per
        .into_iter()
        .map(|(u, (counts, first_page, last_page, first))| {
            let unit = &t.units[u];
            UnitPreview { index: u, key: unit.key.clone(), label: unit.label.clone(), kind: unit.kind, depth: unit.depth, counts, pages: first_page.zip(last_page), first }
        })
        .collect();
    Preview {
        title: t.title.clone(),
        language: t.language.clone(),
        format: t.format.clone(),
        numbering: t.numbering,
        page_source: t.page_source.clone(),
        has_pages: t.paragraphs.iter().any(|p| p.page.is_some()),
        totals,
        paragraphs: t.paragraphs.len(),
        chars: t.paragraphs.iter().map(|p| p.text.chars().count()).sum(),
        units,
        warnings: t.warnings.clone(),
    }
}
