//! 快照（3.6.0 第 4 期）：存下一组参数和一句心得，就是一篇笔记。笔记是唯一的正本，列表每次从笔记头部的 `lab` 读。

use std::path::Path;
use std::sync::atomic::AtomicBool;

use serde::Serialize;
use serde_json::{Value, json};

use super::spec::{self, Kind, Spec, Values};
use super::{Draft, LabError, Pair, check, twins};
use crate::Studio;
use crate::local::LocalModels;
use crate::notes::{self, Edit, EditError, Saved, markdown};

const COPIED: &str = "复制的实验还没换好编号，等一会再存。";
const BROKEN: &str = "这个实验没过检查，修好再来。";

#[derive(Debug, Serialize)]
pub struct Snapshot {
    /// 笔记编号；编号被外面删掉了的给路径
    pub note: String,
    /// 相对 Studio
    pub path: String,
    pub claim: String,
    /// 每个参数都有，照现在的声明核过
    pub values: Values,
    /// 分步型：第几步，从 0 起
    pub step: Option<usize>,
    /// 推演型：第几轮，0 是开局
    pub round: Option<u32>,
    pub created: String,
}

fn parse(text: Option<String>) -> Result<Spec, LabError> {
    spec::parse(&text.ok_or(LabError::Missing)?).map_err(|_| LabError::Invalid(BROKEN.into()))
}

/// 界面上开着的那一份（`rev`）；磁盘上已经不是它就不给，免得参数、出处的序号对到别的内容上
pub(super) fn opened(studio: &Studio, name: &str, rev: &str) -> Result<Spec, LabError> {
    let pair = Pair::load(studio, name)?;
    if pair.rev(studio, name) != rev {
        return Err(LabError::Stale);
    }
    parse(pair.spec)
}

/// 手写的实验还没有编号：照写入那条路补上，不然快照认不回来
fn with_id(data: &Path, studio: &Studio, name: &str, rev: &str) -> Result<Spec, LabError> {
    let spec = opened(studio, name, rev)?;
    if !spec.id.is_empty() {
        return Ok(spec);
    }
    let draft = Draft { name, spec: None, canvas: None, rev: Some(rev) };
    super::write(data, || studio.clone(), &draft, ("pith", ""), &AtomicBool::new(false)).map(|done| done.spec).map_err(|e| match e {
        LabError::NotPassed { .. } => LabError::Invalid(BROKEN.into()),
        e => e,
    })
}

/// 双链的显示字里不能有方括号、竖线
fn label(title: &str) -> String {
    title.chars().map(|c| match c { '[' => '［', ']' => '］', '|' => '｜', c => c }).collect()
}

/// 存一篇。`name` 是磁盘上的名字，`rev` 是界面上开着的那一份；`values`、`step`、`round` 是外壳交回的（用不到的那两个不看）
pub(super) fn save(data: &Path, studio: &Studio, (name, rev): (&str, &str), insight: &str, values: &Value, (step, round): (Option<u64>, Option<u64>), local: &LocalModels) -> Result<Saved, LabError> {
    let spec = with_id(data, studio, name, rev)?;
    if twins::copied(studio, name, &spec.id)? {
        return Err(LabError::Invalid(COPIED.into()));
    }
    let given = values.as_object().ok_or(LabError::Stale)?;
    if given.keys().any(|id| spec.param(id).is_none()) {
        return Err(LabError::Stale);
    }
    let mut values = spec.defaults();
    for param in &spec.params {
        if let Some(value) = given.get(&param.id) {
            values.set(&param.id, param.accept(value).map_err(|_| LabError::Stale)?);
        }
    }
    let within = |n: Option<u64>, default: u64, most: u64| Some(n.unwrap_or(default)).filter(|n| *n <= most).ok_or(LabError::Stale);
    let step = if spec.kind == Kind::Steps { Some(within(step, 0, spec.steps.len() as u64 - 1)? as usize) } else { None };
    let round = match &spec.rounds {
        Some(r) => Some(within(round, r.default.into(), r.max.into())? as u32),
        None => None,
    };
    let mut lab = json!({ "id": spec.id });
    if let Some(step) = step {
        lab["step"] = step.into();
    }
    if let Some(round) = round {
        lab["round"] = round.into();
    }
    // 头部记站主调的那组，停在哪一步另记；正文写真正生效的
    lab["values"] = json!(values);
    let shown = spec.say(&spec.values(&values, step), step, round);

    let insight = insight.split_whitespace().collect::<Vec<_>>().join(" ");
    // 一句话，不当成小标题、代码块。实验写编号：改了名、旧名给了别的实验也指得对
    let escape = if insight.starts_with(['#', '`', '~']) { "\\" } else { "" };
    let text = format!(
        "---\nclaim: {}\nconfidence: 中\n---\n\n## 结论\n\n{escape}{insight}\n\n## 依据\n\n实验 [[{}|{}]]：{shown}。\n",
        json!(insight), spec.id, label(&spec.title),
    );
    notes::store(data, studio, Edit::Snapshot(&lab), &text, "pith", "", local).map_err(|e| match e {
        EditError::Rejected(e) => LabError::Invalid(e),
        EditError::Failed(e) => LabError::Failed(e),
        EditError::Missing | EditError::Conflict(_) => LabError::Failed("笔记没存成。".into()),
    })
}

/// 这个实验的快照，按时间先后；还没换成编号的副本没有。只扫笔记头部，不拿写锁
pub(super) fn list(studio: &Studio, name: &str, spec: &Spec) -> Result<Vec<Snapshot>, LabError> {
    if spec.id.is_empty() || twins::copied(studio, name, &spec.id)? {
        return Ok(Vec::new());
    }
    let mut out: Vec<Snapshot> = notes::scan(studio).map_err(LabError::Failed)?.into_iter().filter_map(|note| {
        let lab = markdown::mapping(&note.fields["lab"]).filter(|lab| lab["id"] == spec.id.as_str())?;
        // 对不上现在的声明：参数用默认，步、轮夹进范围
        let mut values = spec.defaults();
        for param in &spec.params {
            if let Ok(value) = param.accept(&lab["values"][&param.id]) {
                values.set(&param.id, value);
            }
        }
        let number = |key: &str| lab[key].as_i64().map(|n| n.max(0) as u64);
        let text = |key: &str| note.fields[key].as_str().unwrap_or_default().trim().to_string();
        let path = studio.rel(&note.path)?;
        Some(Snapshot {
            note: note.id.clone().unwrap_or_else(|| path.clone()),
            path,
            claim: text("claim"),
            values,
            step: (spec.kind == Kind::Steps).then(|| number("step").unwrap_or(0).min(spec.steps.len() as u64 - 1) as usize),
            round: spec.rounds.as_ref().map(|r| number("round").unwrap_or(r.default.into()).min(r.max.into()) as u32),
            created: text("created"),
        })
    }).collect();
    out.sort_by(|a, b| (&a.created, &a.note).cmp(&(&b.created, &b.note)));
    Ok(out)
}

pub(super) fn of(studio: &Studio, name: &str) -> Result<Vec<Snapshot>, LabError> {
    list(studio, name, &parse(super::part(studio, name, check::SPEC, spec::SPEC_BYTES)?)?)
}
