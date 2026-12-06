//! 测试夹具（只在测试里编译）

use crate::model::{Check, CheckStatus, Fact};
use crate::numbers::parse_value;
use crate::trust::{ProducerKind, Tier};

/// 一条已经核实的事实（测试用，不经过正文）
pub(crate) fn verified(id: &str, value: &str, unit: &str) -> Fact {
    Fact {
        id: id.into(),
        source: "S1".into(),
        sub_question: "Q1".into(),
        metric: "青年失业率".into(),
        value: value.into(),
        unit: unit.into(),
        region: "示例市".into(),
        population: "16–24 岁".into(),
        period: "2024 年".into(),
        definition: String::new(),
        producer: "示例市统计局".into(),
        producer_kind: ProducerKind::CnGovStats,
        relayed: false,
        quote: String::new(),
        unit_quote: String::new(),
        check: Check { status: CheckStatus::Verified, parsed: parse_value(value, unit).ok(), ..Default::default() },
        tier: Tier::Low,
    }
}
