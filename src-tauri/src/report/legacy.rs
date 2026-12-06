//! 旧事实调查迁成报告（2.0.0 第 16 期，`decisions/0069` §6）：启动时一次（设置里记 `reports.v1`），先做「导入前」备份。
//!
//! - 每个问题最新的、做完的那次调查 → 一份报告（`reports.legacy_run` 记旧调查的 uid），第 1 版由 `research_engine::report::build` 转成块：
//!   结论 → 短答；读之前要知道的、依据（每条核实过的事实一段 + 原文摘录的引文块）、计算、和上一次比 → 标题加段落 / 列表；
//!   来源 → `sources`（等级照站主现在的名单）；没查到的 → `gaps`。
//! - 旧报告的编号（事实 F3、来源 S2、计算 C1）照原样留成纯文字「〔F3〕」，不是新报告的 `[P..]` / `[W..]` / `[C..]`，
//!   所以这一版的证据账是空的，`report_write` 的核对也不会去找它们（以后在对话里接着改，新加的编号照常核）。
//! - 已经种进知识库的那份材料（`source_kind = research_run`，同一问题的哪一次都算，取最早的一份）改指新报告（`source_kind = report`），
//!   正文和块不动：旧对话里的 `[P..]` 照旧指得到。重查时又种的几份原样留着（`research_run`），知识库里点开由 `resolve` 认到这份报告。
//!   没种过的种进暂存箱。以后在对话里接着改（`report_write`），正文换成新的一版、块按块的 id 重切，旧的编号那时才换。
//! - 一次调查迁不了就跳过（记一行），别的照迁，标记照记；备份只做一次。
//! - 旧的调查对话（`conversations.skill = research`）：`ref_uid` 换成新报告的 uid（没迁的清空），报告还没有对话的连上它。
//! - 旧表不删、迁完不再读（`0047`：留到 2.0 收口）。跑几次都一样：有标记就不做；按 `legacy_run` 认，已经迁过的不再建。

use std::path::Path;

use research_engine::model::{Segment, Uncertainty};
use research_engine::report::{self as old, Report};
use research_engine::trust::{ProducerKind, TrustTable};
use rusqlite::{Connection, OptionalExtension, params};

use super::{Block, Doc, Source, render, store};
use crate::common::{Tx, err};
use crate::research::store as runs;

/// 迁过了（设置的键）
pub const MARK: &str = "reports.v1";
/// 旧调查的材料来源
const OLD_SOURCE: &str = "research_run";

pub fn on_startup(c: &Connection, backups: &Path) {
    match migrate(c, backups, &crate::text::now_iso()) {
        Ok(n) if n > 0 => eprintln!("旧调查迁成报告：{n} 份"),
        Ok(_) => {}
        Err(e) => eprintln!("旧调查迁成报告失败（下次启动再试）：{e}"),
    }
}

fn marked(c: &Connection) -> Result<bool, String> {
    Ok(crate::metadata::setting(c, MARK)?.is_some())
}

/// 迁一遍：交回新建了几份报告。一次调查迁不了（旧数据坏了）就跳过它、记一行，别的照迁，标记照记
pub fn migrate(c: &Connection, backups: &Path, now: &str) -> Result<usize, String> {
    if marked(c)? {
        return Ok(0);
    }
    let questions = runs::questions_list(c)?;
    let olds: i64 = c.query_row("SELECT COUNT(*) FROM kb_materials WHERE source_kind = ?1", [OLD_SOURCE], |r| r.get(0)).map_err(err)?;
    let convs: i64 = c.query_row("SELECT COUNT(*) FROM conversations WHERE skill = 'research'", [], |r| r.get(0)).map_err(err)?;
    if questions.is_empty() && olds == 0 && convs == 0 {
        crate::metadata::put_setting(c, MARK, Some("1"))?;
        return Ok(0);
    }
    // 备份在事务外面（VACUUM INTO 不能在事务里跑），只做一次
    crate::import::backup_before(c, backups)?;
    let trust = super::commands::trust_in(c);
    let tx = Tx::begin(c)?;
    let mut made = 0;
    for q in &questions {
        let Some(latest) = q.runs.iter().find(|r| r.status == "done") else { continue };
        // 一个问题一个保存点：迁到一半出错的，这个问题的改动全退回
        let one = Tx::begin(&tx)?;
        match migrate_one(&one, q, &latest.uid, &trust, now) {
            Ok(new) => {
                one.commit()?;
                made += usize::from(new);
            }
            Err(e) => eprintln!("旧调查 {} 迁不了，跳过：{e}", latest.uid),
        }
    }
    // 没迁的（问题没有做完的那次、调查删了、迁不了的）：对话不再指旧调查
    tx.execute("UPDATE conversations SET ref_uid = NULL WHERE skill = 'research' AND ref_uid IS NOT NULL AND ref_uid NOT IN (SELECT uid FROM reports)", []).map_err(err)?;
    crate::metadata::put_setting(&tx, MARK, Some("1"))?;
    tx.commit()?;
    Ok(made)
}

/// 迁一个问题（最新做完的那次）：交回是不是新建了报告
fn migrate_one(c: &Connection, q: &runs::QuestionSummary, latest: &str, trust: &TrustTable, now: &str) -> Result<bool, String> {
    let (uid, new) = match by_legacy(c, latest)? {
        Some(u) => (u, false),
        None => {
            let run = runs::run_load(c, latest)?;
            let previous = run.previous.as_deref().and_then(|p| runs::run_load(c, p).ok());
            let doc = convert(&old::build(&run, previous.as_ref()), trust);
            let created = run.finished_at.clone().unwrap_or_else(|| run.created_at.clone());
            let uid = store::create(c, None, &doc, &[], &created)?;
            c.execute("UPDATE reports SET legacy_run = ?2, created_at = ?3, updated_at = ?3 WHERE uid = ?1", params![uid, latest, created]).map_err(err)?;
            (uid, true)
        }
    };
    let all: Vec<&str> = q.runs.iter().map(|r| r.uid.as_str()).collect();
    replant(c, &uid, &all, now)?;
    for r in &all {
        relink(c, r, &uid)?;
    }
    Ok(new)
}

/// 迁过来的那份（旧调查的 uid → 报告的 uid）
pub fn by_legacy(c: &Connection, run: &str) -> Result<Option<String>, String> {
    c.query_row("SELECT uid FROM reports WHERE legacy_run = ?1 ORDER BY created_at LIMIT 1", [run], |r| r.get(0)).optional().map_err(err)
}

/// 指同一问题哪一次调查的材料：头一份改指新报告，正文和块原样留着（旧对话里的 `[P..]` 照旧指得到原来那一段）；
/// 别的几份（重查时又种的）也原样留着（`research_run`，知识库里点开照 `resolve` 开这份报告）。一份都没有就种进暂存箱
fn replant(c: &Connection, uid: &str, runs: &[&str], now: &str) -> Result<(), String> {
    use crate::kb::store as kbs;
    if kbs::by_source(c, super::SOURCE, uid)?.is_some() {
        return Ok(());
    }
    let mut first: Option<i64> = None;
    for r in runs {
        let id: Option<i64> = c.query_row("SELECT id FROM kb_materials WHERE source_kind = ?1 AND source_ref = ?2 ORDER BY id LIMIT 1", params![OLD_SOURCE, r], |x| x.get(0)).optional().map_err(err)?;
        first = match (first, id) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
    }
    match first {
        Some(id) => {
            c.execute("UPDATE kb_materials SET kind = 'report', source_kind = ?2, source_ref = ?3 WHERE id = ?1", params![id, super::SOURCE, uid]).map_err(err)?;
        }
        None => {
            let v = store::version(c, uid, None)?;
            let inbox = kbs::inbox_ensure(c, now)?;
            kbs::material_add(c, &kbs::Material { kb: inbox, kind: "report".into(), title: v.doc.title.clone(), body: render::markdown_raw(&v.doc, false), source_kind: Some(super::SOURCE.into()), source_ref: Some(uid.into()), ..Default::default() }, now)?;
        }
    }
    Ok(())
}

/// 指这次旧调查的对话：换成指报告；报告还没有对话的连上头一段
fn relink(c: &Connection, run: &str, report: &str) -> Result<(), String> {
    let convs: Vec<String> = {
        let mut st = c.prepare("SELECT uid FROM conversations WHERE skill = 'research' AND ref_uid = ?1 ORDER BY id").map_err(err)?;
        st.query_map([run], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?
    };
    for conv in convs {
        c.execute("UPDATE conversations SET ref_uid = ?2 WHERE uid = ?1", params![conv, report]).map_err(err)?;
        // 一段对话最多一份报告：这段已经有自己的就不连
        if store::of_conversation(c, &conv)?.is_none() {
            c.execute("UPDATE reports SET conversation = ?2 WHERE uid = ?1 AND conversation IS NULL", params![report, conv]).map_err(err)?;
        }
    }
    Ok(())
}

/// 旧报告里的方括号（`[P12]` 这类新报告会当编号认，`[3]` 这类页上会当旁注的号）：换成全角的，原样是字
fn plain(t: &str) -> String {
    if super::refs::groups(t).is_empty() && super::refs::bare(t).is_none() { t.to_string() } else { t.replace('[', "［").replace(']', "］").replace('【', "〖").replace('】', "〗") }
}

/// 旧的编号写成纯文字
fn tag(ids: &[String]) -> String {
    if ids.is_empty() { String::new() } else { format!("〔{}〕", ids.join("、")) }
}

fn sentence(t: &str) -> String {
    let t = t.trim();
    if t.is_empty() || t.ends_with(['。', '！', '？', '.', '!', '?', '；']) { t.to_string() } else { format!("{t}。") }
}

/// 一条结论写成一句：填好的数后面跟它的编号，对不上的标出来，不确定的类型、备注接在后面
fn conclusion_text(k: &research_engine::model::Conclusion) -> String {
    let mut out = String::new();
    for s in &k.segments {
        match s {
            Segment::Text { text } => out.push_str(text),
            Segment::Fact { id, text } | Segment::Calc { id, text } => out.push_str(&format!("{text}〔{id}〕")),
            Segment::Unmatched { text, why } => out.push_str(&format!("{text}（没对上：{why}）")),
        }
    }
    let mut out = sentence(&out);
    let unsure: Vec<&str> = k.uncertainty.iter().map(|u| Uncertainty::label(*u)).collect();
    if !unsure.is_empty() {
        out.push_str(&format!("（{}）", unsure.join("、")));
    }
    if !k.note.trim().is_empty() {
        out.push_str(&format!("（{}）", k.note.trim()));
    }
    plain(&out)
}

/// 一份旧报告 → 新报告的第 1 版
pub fn convert(r: &Report, trust: &TrustTable) -> Doc {
    let mut blocks: Vec<Block> = Vec::new();
    let mut n = 0;
    let mut id = || {
        n += 1;
        format!("b{n}")
    };
    let short = if r.conclusions.is_empty() { "这次调查没有得出结论。".to_string() } else { r.conclusions.iter().map(conclusion_text).collect::<Vec<_>>().join("") };
    if !r.notes.is_empty() {
        blocks.push(Block::Heading { id: id(), text: "读之前要知道".into() });
        blocks.push(Block::List { id: id(), items: r.notes.iter().map(|x| plain(x)).collect() });
    }
    // 依据：核实过的事实（已经按可信度排好），每条一段说明 + 原文摘录
    let facts: Vec<&old::FactRow> = r.facts.iter().filter(|f| f.fact.verified()).collect();
    if !facts.is_empty() {
        blocks.push(Block::Heading { id: id(), text: "依据".into() });
        for f in facts {
            let x = &f.fact;
            let scope = [x.region.as_str(), x.population.as_str(), x.period.as_str(), x.definition.as_str()].iter().filter(|s| !s.trim().is_empty()).copied().collect::<Vec<_>>().join("；");
            let scope = if scope.is_empty() { String::new() } else { format!("（{scope}）") };
            let who = format!("{}，{}{}", x.producer.trim(), f.producer_kind_label, if x.relayed { "，转述" } else { "" });
            blocks.push(Block::Para { id: id(), text: plain(&format!("〔{}〕{}{scope}：{}。{who}，可信度{}。", x.id, x.metric.trim(), x.shown(), f.tier_label)) });
            let from = if f.source_title.trim().is_empty() { tag(std::slice::from_ref(&x.source)) } else { format!("{}{}", f.source_title.trim(), tag(std::slice::from_ref(&x.source))) };
            blocks.push(Block::Quote { id: id(), text: plain(&format!("{}——{from}", x.quote.trim())), cite: String::new() });
        }
    }
    if !r.calcs.is_empty() {
        blocks.push(Block::Heading { id: id(), text: "计算".into() });
        let items = r
            .calcs
            .iter()
            .map(|k| {
                let how = match &k.error {
                    Some(e) => format!("算不了：{e}"),
                    None => k.steps.clone(),
                };
                plain(&format!("〔{}〕{}：{how}", k.id, k.label.trim()))
            })
            .collect();
        blocks.push(Block::List { id: id(), items });
    }
    if let Some(d) = &r.diff
        && !d.nothing_changed()
    {
        let mut items: Vec<String> = d.changed.iter().map(|c| format!("{}（{}）：{} → {}〔{}〕", c.new.metric, [c.new.region.as_str(), c.new.period.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join("；"), c.old.value, c.new.value, c.new.id)).collect();
        items.extend(d.added.iter().map(|f| format!("新查到：{} {}〔{}〕", f.metric, f.value, f.id)));
        items.extend(d.removed.iter().map(|f| format!("这次没查到：{} {}", f.metric, f.value)));
        items.extend(d.sources_added.iter().map(|s| format!("新增的来源：{}", if s.title.trim().is_empty() { &s.url } else { &s.title })));
        items.extend(d.sources_removed.iter().map(|s| format!("消失的来源：{}", if s.title.trim().is_empty() { &s.url } else { &s.title })));
        if !items.is_empty() {
            blocks.push(Block::Heading { id: id(), text: "和上一次比".into() });
            blocks.push(Block::List { id: id(), items: items.iter().map(|x| plain(x)).collect() });
        }
    }
    if blocks.is_empty() {
        blocks.push(Block::Para { id: id(), text: "这次调查没有核实过的事实。".into() });
    }
    // 来源：读到了、摘到过事实的；生产者取它核实过的事实里等级最高的那一类，等级照现在的名单
    let sources = r
        .sources
        .iter()
        .filter(|s| s.state == "ok" && s.facts > 0)
        .map(|s| {
            let x = &s.source;
            let kinds: Vec<ProducerKind> = r.facts.iter().filter(|f| f.fact.source == x.id && f.fact.verified()).map(|f| f.fact.producer_kind).collect();
            let kind = kinds.iter().copied().max_by_key(|k| trust.tier(*k)).unwrap_or(ProducerKind::Unknown);
            let (tier, reason) = super::rank(trust, kind.key());
            let title = if x.title.trim().is_empty() { x.url.clone() } else { x.title.trim().to_string() };
            Source { cite: String::new(), title: plain(&format!("〔{}〕{title}", x.id)), url: super::web_url(x.final_url.as_deref().unwrap_or(&x.url)), producer: kind.key().into(), tier: Some(tier), reason }
        })
        .collect();
    Doc { title: crate::chat::store::title_of(&r.question), short, blocks, sources, gaps: plain(&r.gaps.join("；")) }
}

/// 一份报告：uid 或旧调查的 uid（`@` 旧的引用、旧链接；同一问题较早的那几次也认到迁过来的那份）→ 报告的 uid
pub fn resolve(c: &Connection, uid: &str) -> Result<Option<String>, String> {
    let uid = uid.trim();
    if c.query_row("SELECT 1 FROM reports WHERE uid = ?1", [uid], |_| Ok(())).optional().map_err(err)?.is_some() {
        return Ok(Some(uid.to_string()));
    }
    if let Some(r) = by_legacy(c, uid)? {
        return Ok(Some(r));
    }
    c.query_row(
        "SELECT r.uid FROM reports r JOIN research_runs a ON a.uid = r.legacy_run JOIN research_runs b ON b.question_id = a.question_id WHERE b.uid = ?1 ORDER BY r.created_at LIMIT 1",
        [uid],
        |r| r.get(0),
    )
    .optional()
    .map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transfer::tests::rich_library;

    const NOW: &str = "2026-12-05T10:00:00.000Z";
    const RUN1: &str = "01JRESEARCHRUN000000000001";
    const RUN2: &str = "01JRESEARCHRUN000000000002";

    fn count(c: &Connection, sql: &str) -> i64 {
        c.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn old_investigations_become_reports_once() {
        let lib = rich_library("legacy-reports");
        let c = &lib.c;
        // 第一次调查种进过一个库、开过一段调查的对话
        let kb: String = c.query_row("SELECT uid FROM knowledge_bases ORDER BY id LIMIT 1", [], |r| r.get(0)).unwrap();
        let m = crate::kb::store::material_add(c, &crate::kb::store::Material { kb: kb.clone(), kind: "report".into(), title: "旧调查".into(), body: "旧报告的正文。".into(), stage: 2, source_kind: Some(OLD_SOURCE.into()), source_ref: Some(RUN1.into()), ..Default::default() }, NOW).unwrap();
        let conv = crate::chat::store::ensure_for_ref(c, "research", RUN1, "旧调查", NOW).unwrap();
        // 重查的那次又种进了另一个库：迁的时候并成一份
        let other = crate::kb::store::kb_create(c, "另一个库", "", NOW).unwrap();
        crate::kb::store::material_add(c, &crate::kb::store::Material { kb: other.clone(), kind: "report".into(), title: "旧调查（重查）".into(), stage: 1, source_kind: Some(OLD_SOURCE.into()), source_ref: Some(RUN2.into()), ..Default::default() }, NOW).unwrap();
        let names = || -> Vec<String> { std::fs::read_dir(&lib.paths.backups).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect() };
        let before = names();
        let passages_of = |id: i64| -> Vec<(i64, String)> { c.prepare("SELECT id, text FROM passages WHERE material_id = ?1 ORDER BY seq").unwrap().query_map([id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect() };
        let old_passages = passages_of(m.id);
        assert!(!old_passages.is_empty());

        assert_eq!(migrate(c, &lib.paths.backups, NOW).unwrap(), 1, "一个问题一份");
        assert!(names().iter().any(|n| !before.contains(n) && n.contains(crate::import::BEFORE_IMPORT)), "迁之前备份了：{:?}", names());
        // 合成库里本来有一份这段对话写的报告（不是迁来的）
        let rows: Vec<_> = super::super::commands::list(c).unwrap().into_iter().filter(|r| r.legacy_run.is_some()).collect();
        assert_eq!(rows.len(), 1);
        let r = &rows[0];
        assert_eq!(r.legacy_run.as_deref(), Some(RUN2), "最新做完的那次");
        assert_eq!(r.conversation.as_deref(), Some(conv.as_str()), "连上了旧的调查对话");

        // 报告读得出来；旧编号是纯文字，新报告的编号一个都没有（证据账是空的，核对不去找它们）
        let view = render::view(c, &r.uid, None).unwrap();
        let v = store::version(c, &r.uid, None).unwrap();
        assert!(v.ledger.is_empty());
        assert!(!v.doc.short.is_empty() && !v.doc.sources.is_empty() && view.version == 1);
        let mut texts = vec![v.doc.short.clone(), v.doc.gaps.clone()];
        for b in &v.doc.blocks {
            match b {
                Block::Heading { text, .. } | Block::Para { text, .. } | Block::Quote { text, .. } => texts.push(text.clone()),
                Block::List { items, .. } => texts.extend(items.iter().cloned()),
                _ => {}
            }
        }
        texts.extend(v.doc.sources.iter().map(|s| s.title.clone()));
        assert!(texts.iter().all(|t| super::super::refs::groups(t).is_empty()), "没有会被当成编号的方括号");
        assert!(texts.iter().any(|t| t.contains("〔F")) && texts.iter().any(|t| t.contains("〔S")));
        assert!(v.doc.blocks.iter().any(|b| matches!(b, Block::Heading { text, .. } if text == "和上一次比")), "重查的那次带着和上一次比");
        assert!(v.doc.sources.iter().all(|s| s.tier.is_some() && !s.reason.is_empty()));

        // 旧引用、旧链接：两次调查的 uid 都认到这份
        assert_eq!(resolve(c, RUN1).unwrap().as_deref(), Some(r.uid.as_str()));
        assert_eq!(resolve(c, RUN2).unwrap().as_deref(), Some(r.uid.as_str()));
        assert_eq!(resolve(c, &r.uid).unwrap().as_deref(), Some(r.uid.as_str()));
        assert_eq!(resolve(c, "没有这个").unwrap(), None);
        // 对话指新报告
        assert_eq!(crate::chat::store::by_ref(c, "research", &r.uid).unwrap().as_deref(), Some(conv.as_str()));

        // 知识库：头一份材料改指报告，库、阶段、正文、块都不变（旧对话里的 [P..] 照旧指得到）；重查时种的那份原样留着
        let got = crate::kb::store::material_get(c, &m.uid).unwrap();
        assert_eq!((got.kind.as_str(), got.source_kind.as_deref(), got.source_ref.as_deref(), got.stage), ("report", Some(super::super::SOURCE), Some(r.uid.as_str()), 2));
        assert_eq!((got.kbs.clone(), got.body.as_str()), (vec![kb.clone()], "旧报告的正文。"));
        assert_eq!(passages_of(m.id), old_passages, "段落编号和字都没变");
        assert_eq!(count(c, "SELECT COUNT(*) FROM kb_materials WHERE source_kind = 'report'"), 1);
        let dup: (String, String) = c.query_row("SELECT source_ref, (SELECT uid FROM knowledge_bases WHERE id = kb_id) FROM kb_materials WHERE source_kind = 'research_run'", [], |x| Ok((x.get(0)?, x.get(1)?))).unwrap();
        assert_eq!(dup, (RUN2.to_string(), other.clone()), "重查的那份留着");
        assert_eq!(resolve(c, &dup.0).unwrap().as_deref(), Some(r.uid.as_str()), "点开它开的是这份报告");

        // 迁过来的报告接着改得了：原样留着的旧块、旧来源（引文、来源的 ref 空着）不再核，改了的照新规矩核
        let para = v.doc.blocks.iter().find(|b| matches!(b, Block::Para { .. })).unwrap().id().to_string();
        let quote = v.doc.blocks.iter().find(|b| matches!(b, Block::Quote { .. })).unwrap().id().to_string();
        let edit = |input: serde_json::Value| super::super::write(c, &conv, &input, &super::super::Seen::default(), &TrustTable::default(), NOW);
        let sources = serde_json::to_value(&v.doc.sources).unwrap();
        let e = edit(serde_json::json!({ "action": "edit", "ops": [{ "op": "replace", "id": quote, "block": { "type": "quote", "text": "改过的原话", "ref": "" } }] })).unwrap_err();
        assert!(e.contains(&format!("引文 {quote} 的 ref 要写原文的编号")), "{e}");
        let e = edit(serde_json::json!({ "action": "edit", "ops": [{ "op": "replace", "id": para, "block": { "type": "para", "text": "改过的一段 [W999]。" } }] })).unwrap_err();
        assert!(e.contains("[W999] 不在这段对话读过的原文里"), "{e}");
        let ok = edit(serde_json::json!({ "action": "edit", "ops": [{ "op": "replace", "id": para, "block": { "type": "para", "text": "站主追问以后改的一段。" } }], "sources": sources, "gaps": v.doc.gaps })).unwrap();
        assert_eq!((ok.card.uid.as_str(), ok.card.version), (r.uid.as_str(), 2));
        let materials_now = count(c, "SELECT COUNT(*) FROM kb_materials WHERE source_kind = 'report'");
        assert_eq!(materials_now, 1, "还是那份材料，正文换成新的一版");

        // 再跑：有标记不做；标记没了也按 legacy_run 认，不重复建
        let materials = count(c, "SELECT COUNT(*) FROM kb_materials");
        assert_eq!(migrate(c, &lib.paths.backups, NOW).unwrap(), 0);
        crate::metadata::put_setting(c, MARK, None).unwrap();
        assert_eq!(migrate(c, &lib.paths.backups, NOW).unwrap(), 0);
        assert_eq!(count(c, "SELECT COUNT(*) FROM reports WHERE legacy_run IS NOT NULL"), 1);
        assert_eq!(count(c, &format!("SELECT COUNT(*) FROM report_versions WHERE report = '{}'", r.uid)), 2);
        assert_eq!(count(c, "SELECT COUNT(*) FROM kb_materials"), materials);
        // 旧表原样留着
        assert_eq!(count(c, "SELECT COUNT(*) FROM research_runs"), 2);
    }

    #[test]
    fn unplanted_reports_go_to_the_inbox_and_empty_libraries_just_mark() {
        let tmp = crate::db::tests::temp_dir("legacy-inbox");
        let dir = tmp.join("backups");
        let c = crate::db::tests::memory_db();
        // 什么旧调查都没有：只记标记，不备份
        assert_eq!(migrate(&c, &dir, NOW).unwrap(), 0);
        assert!(marked(&c).unwrap());
        assert!(std::fs::read_dir(&dir).map(|d| d.count() == 0).unwrap_or(true));

        let c = crate::db::tests::memory_db();
        let q = runs::question_create(&c, research_engine::fixture::QUESTION, "2026-11-12T08:59:00.000Z").unwrap();
        runs::tests::investigate(&c, q, RUN1, 1, None);
        assert_eq!(migrate(&c, &dir, NOW).unwrap(), 1);
        let uid = by_legacy(&c, RUN1).unwrap().unwrap();
        let m = crate::kb::store::by_source(&c, super::super::SOURCE, &uid).unwrap().expect("种进去了");
        let inbox = crate::kb::store::inbox_id(&c).unwrap().unwrap();
        let home: i64 = c.query_row("SELECT kb_id FROM kb_materials WHERE uid = ?1", [&m], |r| r.get(0)).unwrap();
        assert_eq!(home, inbox, "没种过的进暂存箱");
        // 第一次查的没有「和上一次比」
        let v = store::version(&c, &uid, None).unwrap();
        assert!(!v.doc.blocks.iter().any(|b| matches!(b, Block::Heading { text, .. } if text == "和上一次比")));
    }

    #[test]
    fn a_broken_old_run_is_skipped_and_the_rest_still_migrate() {
        let tmp = crate::db::tests::temp_dir("legacy-broken");
        let dir = tmp.join("backups");
        let c = crate::db::tests::memory_db();
        let q1 = runs::question_create(&c, research_engine::fixture::QUESTION, "2026-11-12T08:59:00.000Z").unwrap();
        runs::tests::investigate(&c, q1, RUN1, 1, None);
        let q2 = runs::question_create(&c, "另一个问题：日本的青年失业率怎么算？", "2026-11-12T09:00:00.000Z").unwrap();
        runs::tests::investigate(&c, q2, RUN2, 1, None);
        // 第二次的旧数据坏了：读不回来
        c.execute("UPDATE research_runs SET config = '{坏', plan = '{坏' WHERE uid = ?1", [RUN2]).unwrap();
        assert!(runs::run_load(&c, RUN2).is_err());
        assert_eq!(migrate(&c, &dir, NOW).unwrap(), 1);
        assert!(by_legacy(&c, RUN1).unwrap().is_some() && by_legacy(&c, RUN2).unwrap().is_none());
        assert!(marked(&c).unwrap(), "标记照记");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "备份只做一次");
        assert_eq!(count(&c, "SELECT COUNT(*) FROM reports"), 1);
        assert_eq!(count(&c, "SELECT COUNT(*) FROM report_versions"), 1, "迁到一半的退回了");
    }
}
