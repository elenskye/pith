//! 报告进知识库（`report_write` 写好以后那一步）：撤销 = 那份材料移出知识库，报告本身不删。

use rusqlite::Connection;
use serde_json::{Value, json};

use super::{Doer, Op, change, plan_of, text};
use crate::common::Tx;
use crate::harness::perms::Plan;

/// 算计划，在回滚的事务里试一遍
pub(super) fn plan(d: &Doer, input: &Value) -> Result<Plan, String> {
    let p = d.state.with_db(|c| report_plan(c, input))?;
    // 试一遍：真种再回滚
    d.state.with_db(|c| {
        let tx = Tx::begin(c)?;
        crate::report::plant(&tx, &text(input, "report"), &crate::text::now_iso())?;
        drop(tx);
        Ok(())
    })?;
    Ok(p)
}

/// 报告种进知识库：第一次是种进哪个库，之后是正文换成第几版
fn report_plan(c: &Connection, input: &Value) -> Result<Plan, String> {
    let uid = text(input, "report");
    let v = crate::report::store::version(c, &uid, None)?;
    let target = crate::text::short(&v.doc.title, 60);
    let op = Op::Report { report: uid.clone() };
    let item = match crate::kb::store::by_source(c, crate::report::SOURCE, &uid)? {
        Some(_) => change(0, target, "正文", Some(format!("第 {} 版", v.version - 1)), Some(format!("第 {} 版", v.version)), &op),
        None => change(0, target, "知识库", None, Some(crate::report::home(c, &uid)?.1), &op),
    };
    Ok(plan_of("report_write", vec![item], None))
}

/// 照计划做
pub(super) fn apply(d: &Doer, ops: &[Op]) -> Result<(Value, String), String> {
    let Op::Report { report } = &ops[0] else { return Err("卡上的这一项不是报告进知识库。".into()) };
    let now = crate::text::now_iso();
    let p = d.state.with_db(|c| {
        let tx = Tx::begin(c)?;
        let p = crate::report::plant(&tx, report, &now)?;
        tx.commit()?;
        Ok(p)
    })?;
    (d.planted)();
    // 撤销 = 这份材料移出知识库（报告本身不删）；手改过、这一版没换进去的没动，没什么可撤
    let undo = if p.kept { Value::Null } else { json!({ "kind": "kb", "steps": [{ "op": "drop", "material": p.material }] }) };
    Ok((undo, p.said))
}
