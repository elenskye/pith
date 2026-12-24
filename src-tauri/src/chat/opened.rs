//! Word 正开着的那份（规则 4，站主 2026-12-09 定）：同目录有 Word 的锁文件（`~$` 开头）的 .docx，改之前给站主看；
//! 别的 .docx（项目里的、挂进来的文件夹里的）模型直接改，「撤销这一回」能撤。
//!
//! - **哪份算开着**：[`open_in_office`]，只看锁文件（Word 开着一份就在同目录放一个 `~$` 开头、名字去掉前一两个字的隐藏文件）。
//! - **给看**：Word 的写工具先带 `check_only: true` 调一次，引擎交回的逐段对照（`data.items`）做成改库卡（[`card`]，
//!   和权限「先问」的那张同一个样子）；站主勾了才真写，真写照旧拍快照（回答下面「撤销这一回」）。
//! - **能勾掉几项**：每段带着它属于请求里的哪一项（`op`、`index`，引擎 `engines/word/docs/toolkit.md`「确认卡片」）时逐项勾，
//!   只交勾了的项（[`narrow`]，一项里有一段没勾就整项不做；`shared` 的几项一起去；`follow` 的段跟着它那一项走、单独去勾不算）；
//!   对不回去的（旧的引擎、`items_more`、整次一项的工具、没有逐段对照的格式改动）整张要或不要。
//! - **点了确认 Word 还开着这份**：先不写，卡换成「先关 Word」再等；关了再点才写（`ChatEnv::engine`）。卡出来以后文件被存过的，
//!   重新预览、重新出卡。

use std::path::Path;

use serde_json::Value;
use unicode_normalization::UnicodeNormalization;

use crate::harness::AskCard;
use crate::harness::perms::{CHANGE, ChangeItem};

/// 点了确认、Word 还开着这份时卡的标题
pub const CLOSE_FIRST: &str = "先关 Word";

/// Office 正开着这份：同目录有它的锁文件，认「`~$` + 原名的一截结尾，最多少两个字」。Office 照它手里那种写法（合成的 NFC 或拆开的 NFD）
/// 去掉开头的字，拆开的写法可能正好从一个字中间切开，所以两种写法各比一遍
pub fn open_in_office(path: &Path) -> bool {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) else { return false };
    if name.starts_with("~$") {
        return false;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return false };
    let fits = |name: String, rest: String| !rest.is_empty() && name.ends_with(&rest) && rest.chars().count() + 2 >= name.chars().count();
    entries.flatten().any(|e| {
        let n = e.file_name();
        let Some(rest) = n.to_str().and_then(|n| n.strip_prefix("~$")) else { return false };
        fits(name.nfc().collect(), rest.nfc().collect()) || fits(name.nfd().collect(), rest.nfd().collect())
    })
}

pub fn ppt_locked(path: &Path) -> String {
    format!("先在 PowerPoint 里保存并关掉「{}」。", path.file_name().unwrap_or_default().to_string_lossy())
}

/// 这次写工具会换掉的那份（Office 写工具）：只可能是原文件（在能改的地方才会被换掉）；`save_as` 写了别处的不换任何文件
pub fn target(f: &crate::project::read::Files, source: Option<&Path>, save_as: Option<&str>) -> Option<std::path::PathBuf> {
    let own = source.filter(|s| s.is_file() && f.resolve_write(&s.to_string_lossy()).is_ok_and(|p| p == *s))?;
    let onto = save_as.map(str::trim).filter(|s| !s.is_empty()).is_none_or(|raw| f.resolve_write(raw).is_ok_and(|p| p == own));
    onto.then(|| own.to_path_buf())
}

/// 逐段对照（`check_only` 的 `data`）做成改动卡。`label` 是文件名；`said` 是预览的文字（没有逐段对照时取第一行）
pub fn card(tool: &str, label: &str, data: &Value, said: &str) -> AskCard {
    let items = data["items"].as_array().cloned().unwrap_or_default();
    let more = data["items_more"].as_u64().unwrap_or(0) as usize;
    let mut changes: Vec<ChangeItem> = items
        .iter()
        .enumerate()
        .map(|(i, it)| {
            let text = |k: &str| it[k].as_str().map(str::to_string);
            let (before, after) = (text("before"), text("after"));
            let note = it["note"].as_str().unwrap_or("").trim();
            // 字没变（样式、格式变了）：改哪写说明
            let field = match it["kind"].as_str() {
                Some("added") => "加".to_string(),
                Some("deleted") => "删".to_string(),
                _ if before == after && !note.is_empty() => crate::text::short(note, 16),
                _ => "改".to_string(),
            };
            ChangeItem { id: (i + 1).to_string(), target: it["label"].as_str().unwrap_or("").to_string(), field, before, after, op: it.clone() }
        })
        .collect();
    if changes.is_empty() {
        // 只改了格式（样式、页面）这类，逐段对照里没有：一行写引擎的头一句
        let first = said.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("改格式");
        changes.push(ChangeItem { id: "1".into(), target: label.into(), field: "改".into(), before: None, after: Some(crate::text::short(first, 80)), op: Value::Null });
    }
    if more > 0 {
        changes.push(ChangeItem { id: "more".into(), target: format!("另 {more} 段"), field: String::new(), before: None, after: None, op: Value::Null });
    }
    let n = items.len() + more;
    let title = if n > 0 { format!("{label} · {n} 段") } else { label.to_string() };
    let whole = more > 0 || changes.iter().any(|c| unit(tool, &c.op).is_none());
    AskCard { kind: CHANGE.into(), tool: tool.into(), title, changes, whole, ..Default::default() }
}

/// 请求里的一项：（参数里放它的那个数组的名字, 第几个，从 0 数）
type Unit = (&'static str, usize);

/// 引擎说的 `op`、`index` → 请求里的哪一项。整次一项的工具（新建、排版、清稿这类）和 `word_revise` 的 `all` 没有能单独拿掉的项
fn unit_of(tool: &str, op: &str, index: usize) -> Option<Unit> {
    let list = match (tool, op) {
        ("word_edit", "edit") => "edits",
        ("word_revise", "accept") => "accept",
        ("word_revise", "reject") => "reject",
        ("word_comment" | "word_math_edit" | "word_image" | "word_note" | "word_ref" | "word_table", _) => "ops",
        _ => return None,
    };
    Some((list, index))
}

/// 这一段属于请求里的哪一项
fn unit(tool: &str, it: &Value) -> Option<Unit> {
    unit_of(tool, it["op"].as_str()?, it["index"].as_u64()? as usize)
}

/// 这一段是哪几项改出来的：自己那一项，加上 `shared` 里一起的（分不开，去勾要一起去）
fn units(tool: &str, it: &Value) -> Vec<Unit> {
    let mut out: Vec<Unit> = unit(tool, it).into_iter().collect();
    for s in it["shared"].as_array().into_iter().flatten() {
        if let Some(u) = unit(tool, s).filter(|u| !out.contains(u)) {
            out.push(u);
        }
    }
    out
}

/// 站主勾了的那几项 → 真写时交的参数。整张卡的：勾了就是原样；逐项的：没勾的项从它那个数组里拿掉（一项里有一段没勾，整项不做；
/// 和它分不开的项连带拿掉）。跟着变的段（`follow`）不能单独去掉：它那一项还在就照旧会变。交回 `None`：什么都不做了
pub fn narrow(card: &AskCard, input: &Value, checked: &[String]) -> Option<Value> {
    if checked.is_empty() {
        return None;
    }
    if card.whole || checked.len() >= card.changes.len() {
        return Some(input.clone());
    }
    let tool = card.tool.as_str();
    let all: std::collections::BTreeSet<Unit> = card.changes.iter().flat_map(|c| units(tool, &c.op)).collect();
    let mut drop: std::collections::BTreeSet<Unit> =
        card.changes.iter().filter(|c| !checked.contains(&c.id) && c.op["follow"].as_bool() != Some(true)).flat_map(|c| units(tool, &c.op)).collect();
    // 连带：拿掉的项和别的项共有一段，那几项也拿掉，到不再增加为止
    loop {
        let n = drop.len();
        for c in &card.changes {
            let us = units(tool, &c.op);
            if us.iter().any(|u| drop.contains(u)) {
                drop.extend(us);
            }
        }
        if drop.len() == n {
            break;
        }
    }
    if drop.is_empty() {
        return Some(input.clone());
    }
    // 每一项都拿掉了：什么都不做
    if all.iter().all(|u| drop.contains(u)) {
        return None;
    }
    let mut out = input.clone();
    // 同一个数组里从后往前拿（位置照改之前写，拿掉不挪别的项的位置）
    for (list, i) in drop.iter().rev() {
        let list = out.get_mut(*list).and_then(Value::as_array_mut)?;
        if *i < list.len() {
            list.remove(*i);
        }
    }
    Some(out)
}

/// 交回模型的一句：站主看过、勾了几项
pub fn said_of(card: &AskCard, checked: &[String]) -> String {
    if card.whole || checked.len() >= card.changes.len() {
        "这份在 Word 里开着，站主看过改动、确认了。".into()
    } else {
        format!("这份在 Word 里开着，站主看过改动，只勾了 {} 项（共 {} 项），只改了勾了的。", checked.len(), card.changes.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_lock_file_means_word_has_it_open() {
        let dir = std::env::temp_dir().join(format!("pith-opened-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for n in ["论文终稿第三版.docx", "abc.docx", "Document1.docx", "别的.docx"] {
            std::fs::write(dir.join(n), b"x").unwrap();
        }
        // 长名去掉开头两个字、短名整个留着、七个字的去一个
        std::fs::write(dir.join("~$终稿第三版.docx"), b"x").unwrap();
        std::fs::write(dir.join("~$abc.docx"), b"x").unwrap();
        std::fs::write(dir.join("~$cument1.docx"), b"x").unwrap();
        assert!(open_in_office(&dir.join("论文终稿第三版.docx")));
        assert!(open_in_office(&dir.join("abc.docx")));
        assert!(open_in_office(&dir.join("Document1.docx")));
        assert!(!open_in_office(&dir.join("别的.docx")));
        assert!(!open_in_office(&dir.join("~$abc.docx")));
        std::fs::remove_file(dir.join("~$终稿第三版.docx")).unwrap();
        assert!(!open_in_office(&dir.join("论文终稿第三版.docx")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn office_lock_names_are_normalized() {
        let dir = crate::db::tests::temp_dir("office-lock-unicode");
        for (nfc, nfd, ext) in [
            ("é", "e\u{0301}", "docx"),
            ("が", "か\u{3099}", "pptx"),
            ("한", "\u{1112}\u{1161}\u{11AB}", "xlsx"),
        ] {
            let names = [nfc, nfd].map(|s| format!("{s}{s}研究{s}.{ext}"));
            std::fs::write(dir.join(&names[1]), b"file").unwrap();
            for &name in &[nfc, nfd] {
                let lock = dir.join(format!("~$研究{name}.{ext}"));
                std::fs::write(&lock, b"lock").unwrap();
                for name in &names {
                    assert!(open_in_office(&dir.join(name)), "{name}");
                    assert!(!open_in_office(&dir.join(format!("另{name}"))));
                }
                std::fs::remove_file(lock).unwrap();
            }
            assert!(!open_in_office(&dir.join(&names[1])));
            // 拆开的写法从第一个字中间切开（只去掉基字，留下附加符号）
            let cut: String = names[1].chars().skip(1).collect();
            let lock = dir.join(format!("~${cut}"));
            std::fs::write(&lock, b"lock").unwrap();
            assert!(open_in_office(&dir.join(&names[0])), "{cut}");
            std::fs::remove_file(lock).unwrap();
        }
    }

    fn data(with_units: bool) -> Value {
        let u = |op: &str, i: usize| if with_units { json!({ "op": op, "index": i }) } else { json!({}) };
        let mut items = vec![
            json!({ "kind": "changed", "para": 2, "old_para": 2, "label": "第 2 段", "before": "市场限制分工。", "after": "市场的大小限制分工。" }),
            json!({ "kind": "deleted", "para": 3, "old_para": 3, "label": "第 3 段", "before": "删掉的一段" }),
            json!({ "kind": "changed", "para": 5, "old_para": 5, "label": "第 5 段", "before": "标题", "after": "标题", "note": "样式 正文 → 标题 2" }),
        ];
        for (it, (op, i)) in items.iter_mut().zip([("edit", 0), ("edit", 1), ("edit", 2)]) {
            for (k, v) in u(op, i).as_object().unwrap() {
                it[k] = v.clone();
            }
        }
        json!({ "check_only": true, "items": items })
    }

    #[test]
    fn items_become_a_card() {
        let c = card("word_edit", "论文.docx", &data(true), "只预览");
        assert_eq!(c.title, "论文.docx · 3 段");
        assert!(!c.whole);
        assert_eq!(c.changes.iter().map(|x| x.field.as_str()).collect::<Vec<_>>(), ["改", "删", "样式 正文 → 标题 2"]);
        assert_eq!(c.changes[1].after, None);
        // 旧的引擎（items 没有 op、index）：整张要或不要
        assert!(card("word_edit", "论文.docx", &data(false), "").whole);
        // 只改格式、没有逐段对照：一行
        let s = card("word_style", "论文.docx", &json!({ "items": [] }), "只预览「论文.docx」，没交文件：改了 2 个样式");
        assert!(s.whole && s.changes.len() == 1 && s.changes[0].after.as_deref().unwrap().contains("2 个样式"));
        // 多了没列的：整张
        let mut d = data(true);
        d["items_more"] = json!(40);
        let m = card("word_edit", "论文.docx", &d, "");
        assert!(m.whole && m.title == "论文.docx · 43 段");
    }

    #[test]
    fn only_the_checked_units_are_written() {
        let c = card("word_edit", "论文.docx", &data(true), "");
        let input = json!({ "file": "论文.docx", "edits": [{ "para": 2 }, { "para": 3 }, { "para": 5 }] });
        let all: Vec<String> = c.changes.iter().map(|x| x.id.clone()).collect();
        assert_eq!(narrow(&c, &input, &all).unwrap(), input);
        let some = narrow(&c, &input, &["1".into(), "3".into()]).unwrap();
        assert_eq!(some["edits"], json!([{ "para": 2 }, { "para": 5 }]));
        assert_eq!(narrow(&c, &input, &[]), None);
        // 整张的卡：勾了就是原样
        let w = card("word_edit", "论文.docx", &data(false), "");
        assert_eq!(narrow(&w, &input, &["1".into()]).unwrap(), input);
        assert!(said_of(&c, &["1".into()]).contains("只勾了 1 项"));
    }

    fn table_card(items: Value) -> AskCard {
        card("word_table", "表.docx", &json!({ "items": items }), "")
    }

    #[test]
    fn ops_tools_drop_from_ops_and_shared_units_go_together() {
        let input = json!({ "file": "表.docx", "ops": [{ "op": "insert_rows" }, { "op": "set_cells" }, { "op": "delete_rows" }] });
        // 三项各一段：去勾第二段只拿掉 ops[1]
        let c = table_card(json!([
            { "kind": "added", "label": "a", "after": "甲", "op": "insert_rows", "index": 0 },
            { "kind": "changed", "label": "b", "before": "乙", "after": "丙", "op": "set_cells", "index": 1 },
            { "kind": "deleted", "label": "c", "before": "丁", "op": "delete_rows", "index": 2 },
        ]));
        assert!(!c.whole);
        assert_eq!(narrow(&c, &input, &["1".into(), "3".into()]).unwrap()["ops"], json!([{ "op": "insert_rows" }, { "op": "delete_rows" }]));
        // 第一段是前两项一起改出来的：去勾它，两项都拿掉；去勾第二项自己的那段，连带第一项
        let s = table_card(json!([
            { "kind": "changed", "label": "a", "before": "甲", "after": "乙", "op": "insert_rows", "index": 0, "shared": [{ "op": "insert_rows", "index": 0 }, { "op": "set_cells", "index": 1 }] },
            { "kind": "changed", "label": "b", "before": "乙", "after": "丙", "op": "set_cells", "index": 1 },
            { "kind": "deleted", "label": "c", "before": "丁", "op": "delete_rows", "index": 2 },
        ]));
        assert_eq!(narrow(&s, &input, &["2".into(), "3".into()]).unwrap()["ops"], json!([{ "op": "delete_rows" }]));
        assert_eq!(narrow(&s, &input, &["1".into(), "3".into()]).unwrap()["ops"], json!([{ "op": "delete_rows" }]));
        // 跟着变的段单独去勾不算；它那一项去掉了它也就没了
        let f = table_card(json!([
            { "kind": "added", "label": "a", "after": "甲", "op": "insert_rows", "index": 0 },
            { "kind": "changed", "label": "b", "before": "表 1", "after": "表 2", "op": "insert_rows", "index": 0, "follow": true },
            { "kind": "deleted", "label": "c", "before": "丁", "op": "delete_rows", "index": 2 },
        ]));
        assert_eq!(narrow(&f, &input, &["1".into(), "3".into()]).unwrap(), input);
        assert_eq!(narrow(&f, &input, &["2".into(), "3".into()]).unwrap()["ops"], json!([{ "op": "set_cells" }, { "op": "delete_rows" }]));
    }

    #[test]
    fn revise_lists_and_whole_tools() {
        let input = json!({ "file": "稿.docx", "accept": [3, 4], "reject": [7] });
        let c = card("word_revise", "稿.docx", &json!({ "items": [
            { "kind": "changed", "label": "a", "before": "甲", "after": "乙", "op": "accept", "index": 0 },
            { "kind": "changed", "label": "b", "before": "丙", "after": "丁", "op": "accept", "index": 1 },
            { "kind": "changed", "label": "c", "before": "戊", "after": "己", "op": "reject", "index": 0 },
        ] }), "");
        assert!(!c.whole);
        assert_eq!(narrow(&c, &input, &["2".into()]).unwrap(), json!({ "file": "稿.docx", "accept": [4], "reject": [] }));
        // 全部接受、整次一项的工具：整张要或不要
        assert!(card("word_revise", "稿.docx", &json!({ "items": [{ "kind": "changed", "label": "a", "op": "all", "index": 0 }] }), "").whole);
        assert!(card("word_clean", "稿.docx", &json!({ "items": [{ "kind": "changed", "label": "a", "op": "clean", "index": 0 }] }), "").whole);
    }
}
