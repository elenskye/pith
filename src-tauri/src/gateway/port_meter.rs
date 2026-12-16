//! 按量计费工具的月上限：报价预览用 `check`，发送前用 `reserve` 把在途估算算进月上限。
//! 账本是 `agent/usage.jsonl`（和网关 `gateway::meter`、排版 Agent 共用一本账、一个月度上限）。

use research_engine::ports::{ErrorKind, PortError};

use crate::agent::usage::Ledger;

pub struct Meter {
    pub ledger: Ledger,
    pub budget_usd: f64,
    pub now: fn() -> String,
}

impl Meter {
    pub fn new(data_dir: &std::path::Path, budget_usd: f64) -> Self {
        Meter { ledger: Ledger::new(data_dir), budget_usd, now: crate::text::now_iso }
    }

    fn month(&self) -> String {
        (self.now)().get(..7).unwrap_or("").to_string()
    }

    /// 发送前：这次最多花 `worst_usd`，加上本月已花的、别的请求正占着的会不会超过上限（`usage::fits`）
    pub fn check(&self, worst_usd: f64, what: &str) -> Result<(), PortError> {
        match self.ledger.check(&self.month(), worst_usd, self.budget_usd) {
            Err(e) => Err(PortError::new(ErrorKind::Fatal, format!("{e}。为了不超支，现在不发请求。"))),
            Ok(Ok(())) => Ok(()),
            Ok(Err((spent, held))) => Err(PortError::new(
                ErrorKind::Budget,
                format!("{what}最多可能花 ${worst_usd:.2}，加上本月已花的 ${:.2} 会超过月度上限 ${:.2}，所以没有发送。可以在「设置 › 用量与费用」调高上限后点「继续」。", spent + held, self.budget_usd),
            )),
        }
    }

    /// 发送前占住这一笔最坏情况，直到调用结束（`Hold` 丢掉）。查和占在同一把锁里，几路并行不会都以为还有余量
    pub fn reserve(&self, worst_usd: f64, what: &str) -> Result<crate::agent::usage::Hold, PortError> {
        match self.ledger.reserve(&self.month(), worst_usd, self.budget_usd) {
            Err(e) => Err(PortError::new(ErrorKind::Fatal, format!("{e}。为了不超支，现在不发请求。"))),
            Ok(Ok(hold)) => Ok(hold),
            Ok(Err((spent, held))) => {
                let busy = if held > 0.0 { format!("、正在进行的请求最多 ${held:.3}") } else { String::new() };
                Err(PortError::new(
                    ErrorKind::Budget,
                    format!("{what}最多可能花 ${worst_usd:.3}，加上本月已花的 ${spent:.2}{busy} 会超过月度上限 ${:.2}，所以没有发送。可以在「设置 › 用量与费用」调高上限后点「继续」。", self.budget_usd),
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::usage::{Call, Tokens};
    use crate::db::tests::temp_dir;

    #[test]
    fn budget_is_checked_and_shared_with_the_format_agent() {
        let dir = temp_dir("research-meter");
        let mut m = Meter::new(&dir, 1.0);
        m.now = || "2026-11-12T09:00:00".into();
        // 排版 Agent 本月已经花了 $0.6
        m.ledger.append(&Call { at: "2026-11-02T10:00:00".into(), purpose: "extract".into(), provider: "anthropic".into(), kind: "model".into(), searches: 0, model: "claude-opus-5-5".into(), tokens: Tokens::default(), cost_usd: 0.6, estimated: false, mock: false, note: None, request_id: None, conversation: None }).unwrap();
        m.check(0.3, "这次计划").unwrap();
        let e = m.check(0.5, "这次计划").unwrap_err();
        assert_eq!(e.kind, ErrorKind::Budget);
        assert!(e.message.contains("本月已花的 $0.60") && e.message.contains("月度上限 $1.00"));
        // 账本坏了：不当成没花钱
        std::fs::write(dir.join("agent/usage.jsonl"), "{坏了\n").unwrap();
        assert_eq!(m.check(0.01, "x").unwrap_err().kind, ErrorKind::Fatal);
    }

    #[test]
    fn mathpix_reservations_count_toward_the_shared_in_flight_budget() {
        let dir = temp_dir("mathpix-budget");
        let mut mcp = Meter::new(&dir, 1.0);
        mcp.now = || "2026-11-12T09:00:00".into();
        let mut chat = Meter::new(&dir, 1.0);
        chat.now = mcp.now;
        let hold = mcp.reserve(0.6, "Mathpix 识别这几页").unwrap();
        let Err(e) = chat.reserve(0.5, "Mathpix 识别这几页") else { panic!("在途的报价要计入月上限") };
        assert_eq!(e.kind, ErrorKind::Budget);
        assert!(e.message.contains("正在进行的请求"));
        drop(hold);
        assert!(chat.reserve(0.5, "Mathpix 识别这几页").is_ok());
    }
}
