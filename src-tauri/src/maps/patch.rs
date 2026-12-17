//! 改导图的改动单（3.2.0 第 8 期，`docs/decisions/map.md`「改 JSON 的工具」）：动样式、结构、位置时用。
//!
//! 一张单子是几条操作，每条 = 主题编号 + 操作（`set` / `add` / `remove` / `move` / `link`）+ 值。操作和字段走白名单，
//! 逐条在一份副本上试，全过才交回新的画布；有一条不行，整单不要，交回每条出错的（第几条、原样、为什么）。

use std::collections::{BTreeSet, HashMap, HashSet};

use serde::Serialize;
use serde_json::Value;

use super::ojson::Json;
use super::tree::{self, id, kids};

#[derive(Debug, Serialize, PartialEq)]
pub struct OpError {
    /// 第几条（从 0 起）
    pub index: usize,
    pub op: Value,
    pub reason: String,
}

const FIELDS: &[&str] = &[
    "title",
    "note",
    "href",
    "labels",
    "markers",
    "refs",
    "folded",
    "width",
    "structure",
    "branchColor",
    "position",
];

const STYLE: &[&str] = &[
    "fo:font-size",
    "fo:font-weight",
    "fo:font-style",
    "fo:font-family",
    "fo:color",
    "fo:text-align",
    "fo:text-decoration",
    "svg:fill",
    "border-line-color",
    "border-line-width",
    "border-line-pattern",
    "shape-class",
    "line-class",
    "line-color",
    "line-width",
    "line-pattern",
];

const STRUCTURES: &[&str] = &[
    "org.xmind.ui.logic.right",
    "org.xmind.ui.logic.left",
    "org.xmind.ui.map",
    "org.xmind.ui.map.unbalanced",
    "org.xmind.ui.map.clockwise",
    "org.xmind.ui.map.anticlockwise",
    "org.xmind.ui.org-chart.down",
    "org.xmind.ui.org-chart.up",
    "org.xmind.ui.tree.right",
    "org.xmind.ui.tree.left",
    "org.xmind.ui.brace.right",
    "org.xmind.ui.brace.left",
    "org.xmind.ui.timeline.horizontal",
    "org.xmind.ui.timeline.vertical",
    "org.xmind.ui.timeline.vertical.right",
    "org.xmind.ui.timeline.vertical.left",
    "org.xmind.ui.org-chart",
    "org.xmind.ui.tree",
    "org.xmind.ui.timeline.through.horizontal",
    "org.xmind.ui.timeline.through.vertical",
    "org.xmind.ui.fishbone.leftHeaded",
    "org.xmind.ui.fishbone.rightHeaded",
];

struct Work {
    sheet: Json,
    /// 短编号、新主题自己起的编号 → 全的
    names: HashMap<String, String>,
}

impl Work {
    fn root(&self) -> &Json {
        self.sheet.get("rootTopic").expect("查过")
    }

    fn root_mut(&mut self) -> &mut Json {
        self.sheet.get_mut("rootTopic").expect("查过")
    }

    fn full(&self, v: &Value, key: &str) -> Result<String, String> {
        let a = v
            .get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| format!("缺 `{key}`（主题编号）。"))?;
        let a = a.trim_start_matches('^');
        self.names
            .get(a)
            .cloned()
            .ok_or_else(|| format!("找不到编号 ^{a}。"))
    }

    fn topic_ids(&self) -> BTreeSet<String> {
        let mut all = Vec::new();
        tree::walk(self.root(), &mut all);
        all.into_iter().map(|t| id(t).to_string()).collect()
    }

    fn is_topic(&self, full: &str) -> bool {
        self.topic_ids().contains(full)
    }

    /// 改了某个主题的附着子主题以后：概要、外框的范围跟着挪，缩到范围里还剩下的那几个（一头或中间挪走、删掉都照这样）；
    /// 一个都不剩了才拿掉（拿掉的概要交回 true，调用方清掉指着它的联系线）
    fn fix_ranges(&mut self, parent: &str, before: &[String]) -> bool {
        let Some(p) = tree::find_mut(self.root_mut(), parent) else {
            return false;
        };
        let after: Vec<String> = kids(p, "attached")
            .iter()
            .map(|t| id(t).to_string())
            .collect();
        if after == before {
            return false;
        }
        let remap = |r: &str| -> Option<String> {
            let (i, j) = tree::range(r)?;
            let left: Vec<usize> = before
                .get(i..=j)?
                .iter()
                .filter_map(|a| after.iter().position(|t| t == a))
                .collect();
            Some(tree::range_text(*left.iter().min()?, *left.iter().max()?))
        };
        let mut dropped_summaries: Vec<String> = Vec::new();
        for key in ["summaries", "boundaries"] {
            let Some(list) = p.get(key).and_then(Json::as_arr).cloned() else {
                continue;
            };
            let mut out = Vec::new();
            for mut e in list {
                let r = e
                    .get("range")
                    .and_then(Json::as_str)
                    .unwrap_or_default()
                    .to_string();
                if tree::range(&r).is_none() {
                    out.push(e);
                    continue;
                }
                match remap(&r) {
                    Some(n) => {
                        if n != r {
                            e.set("range", Json::str(n));
                        }
                        out.push(e);
                    }
                    None if key == "summaries" => dropped_summaries
                        .extend(e.get("topicId").and_then(Json::as_str).map(str::to_string)),
                    None => {}
                }
            }
            tree::set_list(p, key, out);
        }
        if !dropped_summaries.is_empty() {
            let keep: Vec<Json> = kids(p, "summary")
                .iter()
                .filter(|t| !dropped_summaries.iter().any(|d| d == id(t)))
                .cloned()
                .collect();
            tree::set_kids(p, "summary", keep);
        }
        !dropped_summaries.is_empty()
    }

    fn attached_ids(&self, parent: &str) -> Vec<String> {
        let mut all = Vec::new();
        tree::walk(self.root(), &mut all);
        all.iter()
            .find(|t| id(t) == parent)
            .map(|p| {
                kids(p, "attached")
                    .iter()
                    .map(|t| id(t).to_string())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// 拿掉一个主题（连它的子主题），交回它
    fn take(&mut self, target: &str) -> Result<Json, String> {
        let parents = tree::parents(self.root());
        let (parent, kind, at) = parents
            .get(target)
            .cloned()
            .ok_or("中心主题不能删、不能挪。")?;
        let p = tree::find_mut(self.root_mut(), &parent).expect("父主题在");
        let mut list = kids(p, kind).to_vec();
        let t = list.remove(at);
        tree::set_kids(p, kind, list);
        if kind == "summary" {
            let rest: Vec<Json> = p
                .get("summaries")
                .and_then(Json::as_arr)
                .into_iter()
                .flatten()
                .filter(|s| s.get("topicId").and_then(Json::as_str) != Some(target))
                .cloned()
                .collect();
            tree::set_list(p, "summaries", rest);
        }
        Ok(t)
    }

    fn put(
        &mut self,
        parent: &str,
        kind: &str,
        index: Option<usize>,
        t: Json,
    ) -> Result<(), String> {
        let root = id(self.root()).to_string();
        if kind == "detached" && parent != root {
            return Err("游离主题只能挂在中心主题上。".into());
        }
        let p = tree::find_mut(self.root_mut(), parent).ok_or("找不到要放进去的主题。")?;
        let mut list = kids(p, kind).to_vec();
        let at = index.unwrap_or(list.len()).min(list.len());
        list.insert(at, t);
        tree::set_kids(p, kind, list);
        Ok(())
    }

    /// 拿掉以后：指着不在了的主题的联系线一起拿掉
    fn prune_relationships(&mut self) {
        let ids = self.topic_ids();
        let Some(list) = self
            .sheet
            .get("relationships")
            .and_then(Json::as_arr)
            .cloned()
        else {
            return;
        };
        let keep: Vec<Json> = list
            .into_iter()
            .filter(|r| {
                ["end1Id", "end2Id"].iter().all(|k| {
                    r.get(k)
                        .and_then(Json::as_str)
                        .is_some_and(|x| ids.contains(x))
                })
            })
            .collect();
        tree::set_list(&mut self.sheet, "relationships", keep);
    }

    fn new_name(&self, v: &Value, key: &str) -> Result<String, String> {
        match v.get(key) {
            None => Ok(tree::new_id()),
            Some(value) => {
                let n = value.as_str().ok_or("`id` 必须是字符串。")?;
                let ok = (4..=40).contains(&n.len())
                    && n.chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
                if !ok {
                    return Err(format!("`{key}` 只能用 4 到 40 个字母、数字、`-`、`_`。"));
                }
                if self.names.contains_key(n) {
                    return Err(format!("编号 {n} 已经有了。"));
                }
                Ok(n.to_string())
            }
        }
    }

    fn op(&mut self, v: &Value) -> Result<(), String> {
        let op = v
            .get("op")
            .and_then(Value::as_str)
            .ok_or("缺 `op`：set、add、remove、move、link 之一。")?;
        match op {
            "set" => {
                let target = self.full(v, "topic")?;
                if !self.is_topic(&target) {
                    return Err("set 只改主题。".into());
                }
                let field = v
                    .get("field")
                    .and_then(Value::as_str)
                    .ok_or("缺 `field`。")?;
                let value = v.get("value").ok_or("缺 `value`（拿掉就写 null）。")?;
                let detached = tree::parents(self.root())
                    .get(&target)
                    .is_some_and(|(_, k, _)| *k == "detached");
                let t = tree::find_mut(self.root_mut(), &target).expect("查过");
                set(t, field, value, detached)
            }
            "add" => {
                let parent = self.full(v, "topic")?;
                if !self.is_topic(&parent) {
                    return Err("add 要加在一个主题下面。".into());
                }
                let kind = kind(v)?;
                let value = v
                    .get("value")
                    .ok_or("缺 `value`：{title, note?, refs?}。")?;
                let title = value.get("title").ok_or("新主题要有 `title`。")?;
                let index = index(v)?;
                let name = self.new_name(v, "id")?;
                let mut t = tree::new_topic(&name, "");
                set(&mut t, "title", title, kind == "detached")?;
                for k in ["note", "refs", "position", "labels"] {
                    if let Some(x) = value.get(k) {
                        set(&mut t, k, x, kind == "detached")?;
                    }
                }
                let before = self.attached_ids(&parent);
                self.put(&parent, kind, index, t)?;
                if self.fix_ranges(&parent, &before) {
                    self.prune_relationships();
                }
                self.names.insert(name.clone(), name);
                Ok(())
            }
            "remove" => {
                let target = self.full(v, "topic")?;
                if self.is_topic(&target) {
                    let parents = tree::parents(self.root());
                    let (parent, _, _) = parents.get(&target).ok_or("中心主题不能删。")?;
                    let before = self.attached_ids(parent);
                    self.take(&target)?;
                    self.fix_ranges(parent, &before);
                    self.prune_relationships();
                    return Ok(());
                }
                // 联系线、外框
                if let Some(list) = self
                    .sheet
                    .get("relationships")
                    .and_then(Json::as_arr)
                    .cloned()
                    && list.iter().any(|r| id(r) == target)
                {
                    let keep = list.into_iter().filter(|r| id(r) != target).collect();
                    tree::set_list(&mut self.sheet, "relationships", keep);
                    return Ok(());
                }
                let mut found = false;
                tree::walk_mut(self.root_mut(), &mut |t| {
                    if let Some(list) = t.get("boundaries").and_then(Json::as_arr).cloned()
                        && list.iter().any(|b| id(b) == target)
                    {
                        found = true;
                        tree::set_list(
                            t,
                            "boundaries",
                            list.into_iter().filter(|b| id(b) != target).collect(),
                        );
                    }
                });
                if found {
                    Ok(())
                } else {
                    Err("这个编号不是主题、联系线或外框。".into())
                }
            }
            "move" => {
                let target = self.full(v, "topic")?;
                let to = self.full(v, "to")?;
                if !self.is_topic(&target) || !self.is_topic(&to) {
                    return Err("move 的两头都要是主题。".into());
                }
                // 不能挪进自己下面
                let parents = tree::parents(self.root());
                let mut at = Some(to.as_str());
                let mut seen = HashSet::new();
                while let Some(x) = at {
                    if x == target || !seen.insert(x) {
                        return Err("不能挪进它自己下面。".into());
                    }
                    at = parents.get(x).map(|(p, _, _)| p.as_str());
                }
                if parents
                    .get(&target)
                    .is_some_and(|(_, k, _)| *k == "summary")
                {
                    return Err("概要主题不能挪。".into());
                }
                let kind = kind(v)?;
                let index = index(v)?;
                let (parent, old_kind, from) = parents.get(&target).ok_or("中心主题不能挪。")?;
                let before = self.attached_ids(parent);
                if parent == &to && *old_kind == kind {
                    let size = if kind == "attached" {
                        before.len()
                    } else {
                        kids(self.root(), "detached").len()
                    };
                    if index.unwrap_or(size - 1).min(size - 1) == *from {
                        return Ok(());
                    }
                }
                let dest_before = (parent != &to).then(|| self.attached_ids(&to));
                let mut t = self.take(&target)?;
                tree::move_position(&mut t, *old_kind == "detached", kind == "detached");
                self.put(&to, kind, index, t)?;
                let dropped_here = self.fix_ranges(parent, &before);
                let dropped_there = dest_before.is_some_and(|ids| self.fix_ranges(&to, &ids));
                if dropped_here || dropped_there {
                    self.prune_relationships();
                }
                Ok(())
            }
            "link" => {
                let from = self.full(v, "topic")?;
                let to = self.full(v, "to")?;
                if !self.is_topic(&from) || !self.is_topic(&to) || from == to {
                    return Err("联系线的两头要是两个不同的主题。".into());
                }
                let name = self.new_name(v, "id")?;
                let mut r = Json::Obj(vec![
                    ("id".into(), Json::str(&name)),
                    ("end1Id".into(), Json::str(from)),
                    ("end2Id".into(), Json::str(to)),
                ]);
                if let Some(title) = v.get("title") {
                    let title = text(title, "title")?;
                    if !title.is_empty() {
                        r.set("title", Json::str(title));
                    }
                }
                let mut list = self
                    .sheet
                    .get("relationships")
                    .and_then(Json::as_arr)
                    .cloned()
                    .unwrap_or_default();
                list.push(r);
                self.sheet.set("relationships", Json::Arr(list));
                self.names.insert(name.clone(), name);
                Ok(())
            }
            other => Err(format!(
                "没有 `{other}` 这种操作：只有 set、add、remove、move、link。"
            )),
        }
    }
}

fn kind(v: &Value) -> Result<&str, String> {
    match v.get("kind") {
        None => Ok("attached"),
        Some(v) => v
            .as_str()
            .filter(|s| matches!(*s, "attached" | "detached"))
            .ok_or_else(|| "`kind` 是 attached 或 detached。".into()),
    }
}

const TEXT_MAX: usize = 4000;
pub const OPS_MAX_BYTES: usize = 1024 * 1024;

fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str, String> {
    v.as_str()
        .filter(|s| s.chars().count() <= TEXT_MAX)
        .ok_or_else(|| format!("`{key}` 必须是至多 {TEXT_MAX} 字的字符串。"))
}

fn index(v: &Value) -> Result<Option<usize>, String> {
    match v.get("index") {
        None => Ok(None),
        Some(x) => x
            .as_u64()
            .map(|n| Some(n as usize))
            .ok_or_else(|| "`index` 是从 0 起的整数。".into()),
    }
}

fn hex(s: &str) -> bool {
    s.strip_prefix('#')
        .is_some_and(|h| matches!(h.len(), 3 | 6 | 8) && h.chars().all(|c| c.is_ascii_hexdigit()))
}

/// 尺寸：数（按 pt）或「数字 + px / pt」；线宽可以是 0（不画线），字号要大于 0
fn size(v: &Value, zero: bool) -> Option<String> {
    let fits = |x: &f64| (if zero { *x >= 0.0 } else { *x > 0.0 }) && *x <= 400.0;
    match v {
        Value::Number(n) => n.as_f64().filter(fits).map(|x| format!("{x}pt")),
        Value::String(s) => {
            let num = s.strip_suffix("pt").or_else(|| s.strip_suffix("px"))?;
            let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
            if !num
                .split_once('.')
                .map_or_else(|| digits(num), |(a, b)| digits(a) && digits(b))
            {
                return None;
            }
            num.parse::<f64>().ok().filter(fits).map(|_| s.clone())
        }
        _ => None,
    }
}

fn shape(s: &str) -> bool {
    let Some((group, name)) = s.strip_prefix("org.xmind.").and_then(|s| s.split_once('.')) else {
        return false;
    };
    let options: &[&str] = match group {
        "topicShape" => &[
            "rect",
            "roundedRect",
            "rounded-rectangle",
            "singlebreakangle",
            "stack",
            "diamond",
            "hexagon",
            "roundedhexagon",
            "parallelogram",
            "ellipserect",
            "ellipticrectangle",
            "ellipse",
            "circle",
            "capsule",
            "underline",
            "noBorder",
            "cloud",
            "callout",
            "triangle",
            "pentagon",
            "octagon",
        ],
        "boundaryShape" => &[
            "rect",
            "roundedRect",
            "roundedPolygon",
            "polygon",
            "scallops",
        ],
        "relationshipShape" => &["curved", "straight", "zigzag"],
        "summaryShape" => &["round", "square", "straight"],
        _ => return false,
    };
    options.contains(&name)
}

/// 白名单里的一个字段
fn set(t: &mut Json, field: &str, value: &Value, detached: bool) -> Result<(), String> {
    let null = value.is_null();
    if let Some(prop) = field.strip_prefix("style.") {
        if !STYLE.contains(&prop) {
            return Err(format!(
                "样式里不能改 `{prop}`；能改的：{}。",
                STYLE.join("、")
            ));
        }
        let text = if null {
            None
        } else {
            let s = value.as_str();
            let ok = match prop {
                "fo:font-size" => size(value, false),
                "border-line-width" | "line-width" => size(value, true),
                "fo:font-weight" => s.map(str::to_string)
                    .or_else(|| value.as_f64().map(|n| n.to_string()))
                    .filter(|s| {
                        [
                            "normal", "bold", "100", "200", "300", "400", "500", "600", "700",
                            "800", "900",
                        ]
                        .contains(&s.as_str())
                    }),
                "fo:font-style" => s
                    .filter(|s| ["normal", "italic"].contains(s))
                    .map(str::to_string),
                "fo:text-align" => s
                    .filter(|s| ["left", "center", "right"].contains(s))
                    .map(str::to_string),
                "fo:text-decoration" => s
                    .filter(|s| ["none", "underline", "line-through"].contains(s))
                    .map(str::to_string),
                "fo:font-family" => s
                    .filter(|s| !s.trim().is_empty() && s.len() <= 100)
                    .map(str::to_string),
                "fo:color" | "border-line-color" | "line-color" => {
                    s.filter(|s| hex(s)).map(str::to_string)
                }
                "svg:fill" => s.filter(|s| hex(s) || *s == "none").map(str::to_string),
                "border-line-pattern" | "line-pattern" => s
                    .filter(|s| {
                        [
                            "solid",
                            "dash",
                            "dot",
                            "dash-dot",
                            "dash-dot-dot",
                            "handdrawn-solid",
                            "handdrawn-dash",
                        ]
                        .contains(s)
                    })
                    .map(str::to_string),
                "shape-class" => s.filter(|s| shape(s)).map(str::to_string),
                _ => s
                    .filter(|s| {
                        s.strip_prefix("org.xmind.branchConnection.")
                            .is_some_and(|name| {
                                [
                                    "bight",
                                    "curve",
                                    "elbow",
                                    "roundedElbow",
                                    "roundedfold",
                                    "straight",
                                    "fold",
                                ]
                                .contains(&name)
                            })
                    })
                    .map(str::to_string),
            };
            Some(ok.ok_or_else(|| format!("`{prop}` 的值不对：{value}。"))?)
        };
        if let Some(x) = text {
            let style = t.entry_obj("style");
            if style.get("id").is_none() {
                style.set("id", Json::str(tree::new_id()));
            }
            style.entry_obj("properties").set(prop, Json::str(x));
        } else if let Some(props) = t.get_mut("style").and_then(|s| s.get_mut("properties")) {
            props.remove(prop);
        }
        return Ok(());
    }
    if !FIELDS.contains(&field) {
        return Err(format!(
            "不能改 `{field}`；能改的：{}，样式写 `style.<属性>`。",
            FIELDS.join("、")
        ));
    }
    let strings = |v: &Value| -> Option<Vec<String>> {
        v.as_array()?
            .iter()
            .map(|x| x.as_str().map(str::to_string))
            .collect()
    };
    match field {
        "title" => {
            let s = text(value, "title")?;
            if s.trim().is_empty() {
                return Err("`title` 不能为空。".into());
            }
            tree::set_title(t, s);
        }
        "note" => {
            let s = if null {
                None
            } else {
                Some(text(value, "note")?)
            };
            tree::set_note(t, s.filter(|s| !s.trim().is_empty()));
        }
        "href" => {
            if null {
                t.remove("href");
            } else {
                let s = value
                    .as_str()
                    .filter(|s| {
                        ["http://", "https://", "mailto:"]
                            .iter()
                            .any(|p| s.starts_with(p))
                    })
                    .ok_or("`href` 要是 http、https 或 mailto 的链接。")?;
                t.set("href", Json::str(s));
            }
        }
        "labels" => {
            let list = if null {
                Vec::new()
            } else {
                strings(value)
                    .filter(|l| {
                        l.len() <= 20
                            && l.iter()
                                .all(|s| !s.trim().is_empty() && s.chars().count() <= TEXT_MAX)
                    })
                    .ok_or("`labels` 是不空的字的数组（最多 20 个）。")?
            };
            tree::set_list(t, "labels", list.into_iter().map(Json::str).collect());
        }
        "markers" => {
            let list = if null {
                Vec::new()
            } else {
                strings(value)
                    .filter(|l| {
                        l.len() <= 20
                            && l.iter().all(|s| {
                                !s.is_empty()
                                    && s.chars()
                                        .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
                            })
                    })
                    .ok_or("`markers` 是标记名的数组，如 [\"symbol-question\", \"star-red\"]。")?
            };
            let old: Vec<Json> = t
                .get("markers")
                .and_then(Json::as_arr)
                .cloned()
                .unwrap_or_default();
            let next = list
                .iter()
                .map(|m| {
                    old.iter()
                        .find(|o| o.get("markerId").and_then(Json::as_str) == Some(m.as_str()))
                        .cloned()
                        .unwrap_or_else(|| Json::Obj(vec![("markerId".into(), Json::str(m))]))
                })
                .collect();
            tree::set_list(t, "markers", next);
        }
        "refs" => {
            let list = if null {
                Vec::new()
            } else {
                strings(value)
                    .filter(|l| l.iter().all(|s| tree::is_ref(s)))
                    .ok_or("`refs` 是原文编号的数组，如 [\"P12\", \"W3\"]。")?
            };
            tree::set_refs(t, &list);
        }
        "folded" => {
            let on = value.as_bool().ok_or("`folded` 是 true 或 false。")?;
            if on {
                t.set("branch", Json::str("folded"));
            } else {
                t.remove("branch");
            }
        }
        "width" => {
            if null {
                t.remove("customWidth");
            } else {
                value
                    .as_f64()
                    .filter(|w| (20.0..=3000.0).contains(w))
                    .ok_or("`width` 是 20 到 3000 的数。")?;
                t.set("customWidth", Json::from_value(value));
            }
        }
        "structure" => {
            if null {
                t.remove("structureClass");
            } else {
                let s = value
                    .as_str()
                    .filter(|s| STRUCTURES.contains(s))
                    .ok_or_else(|| format!("`structure` 只能是：{}。", STRUCTURES.join("、")))?;
                t.set("structureClass", Json::str(s));
            }
        }
        "branchColor" => {
            let c = if null {
                None
            } else {
                Some(
                    value
                        .as_u64()
                        .filter(|c| (1..=5).contains(c))
                        .ok_or("`branchColor` 是 1 到 5 或 null。")?,
                )
            };
            tree::set_pith(t, "branchColor", c.map(|c| Json::Num(c.to_string())));
        }
        _ => {
            let pos = if null {
                None
            } else {
                let num = |k: &str| {
                    value
                        .get(k)
                        .filter(|v| v.as_f64().is_some_and(f64::is_finite))
                        .cloned()
                };
                let (Some(x), Some(y)) = (num("x"), num("y")) else {
                    return Err("`position` 是 {x, y} 或 null。".into());
                };
                Some(Json::Obj(vec![
                    ("x".into(), Json::from_value(&x)),
                    ("y".into(), Json::from_value(&y)),
                ]))
            };
            if detached {
                match pos {
                    Some(p) => t.set("position", p),
                    None => {
                        t.remove("position");
                    }
                }
            } else {
                tree::set_pith(t, "position", pos);
            }
        }
    }
    Ok(())
}

/// 试整张单子：全过交回新的画布，有错交回每条出错的
pub fn apply(sheet: &Json, ops: &[Value]) -> Result<Json, Vec<OpError>> {
    let error = |reason: String| {
        vec![OpError {
            index: 0,
            op: Value::Null,
            reason,
        }]
    };
    tree::validate(sheet).map_err(error)?;
    if ops.len() > 500 || serde_json::to_vec(ops).map_or(true, |bytes| bytes.len() > OPS_MAX_BYTES)
    {
        return Err(error("改动单最多 500 条、1 MiB。".into()));
    }
    let ids = tree::all_ids(sheet);
    let mut names: HashMap<String, String> = tree::aliases(&ids)
        .into_iter()
        .map(|(full, a)| (a, full))
        .collect();
    for i in &ids {
        names.insert(i.clone(), i.clone());
    }
    let mut work = Work {
        sheet: sheet.clone(),
        names,
    };
    let mut errors = Vec::new();
    if ops.is_empty() {
        errors.push(OpError {
            index: 0,
            op: Value::Null,
            reason: "改动单是空的。".into(),
        });
    }
    for (index, op) in ops.iter().enumerate() {
        let before = work.sheet.clone();
        if let Err(reason) = work.op(op) {
            work.sheet = before;
            errors.push(OpError {
                index,
                op: op.clone(),
                reason,
            });
        }
    }
    if errors.is_empty() {
        tree::validate(&work.sheet).map_err(error)?;
        Ok(work.sheet)
    } else {
        Err(errors)
    }
}
