//! 重排（本机 8082，`/v1/rerank`）：给每段文字打一个「能不能回答这个问题」的分，用来给检索结果重新排序。
//! 用哪个模型照清单（`super::models`），只送问题和段落。
//! - 每批：清单那一项的 `candidates` 段（listwise，一批里的段落放在一起比），每段最多 `documentTokens` 个字、
//!   问题最多 `queryTokens` 个字（按一字至少一个 token 估，宁短勿长；服务自己也会截断超长的）；清单里读不到用 24 段、1500 字。
//! - 分数：LLM 文件夹的说明里，jina-reranker-v3.5 的分数是余弦（约 −0.2…0.8），不是概率：实测相关的 ≥ 0.19，
//!   无关的中位 −0.13、最高 0.08；柚儿园低于 0.05 的当无关。Pith 照柚儿园用同一个门槛 `FLOOR`。
//!   余弦和批次无关，几批的分数放在一起排。
//! - 模拟：模拟向量的余弦（0…1，有共同字词的高），同一个门槛；问题里含「重排失败测试」的当作服务不可用。

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::embed::{clip, dot, mock_vector, normalized};
use super::{LocalModels, ServiceModel, Svc};

pub const MOCK_FAILURE: &str = "重排失败测试";
/// 低于这个分数的和问题无关（jina-reranker-v3.5 的余弦：相关的 ≥ 0.19，无关的最高 0.08；和柚儿园同一个数）
pub const FLOOR: f32 = 0.05;
/// 清单里没写 `candidates` 时一批几段
pub const BATCH: usize = 24;
/// 清单里没写 `documentTokens` / `queryTokens` 时每段、问题最多几个字
pub const MAX_CHARS: usize = 1500;
const TIMEOUT: &str = "本机的重排服务来不及回答。";

fn limit(v: Option<i64>, default: usize) -> usize {
    v.and_then(|n| usize::try_from(n).ok()).filter(|n| *n > 0).unwrap_or(default)
}

/// 每段一个分数，顺序和 `passages` 一样
pub fn scores(rt: &LocalModels, model: &ServiceModel, question: &str, passages: &[String]) -> Result<Vec<f32>, String> {
    scores_within(rt, model, question, passages, None)
}

/// 同上，有截止时间时，各批都用这一个截止时间。
pub fn scores_within(rt: &LocalModels, model: &ServiceModel, question: &str, passages: &[String], until: Option<Instant>) -> Result<Vec<f32>, String> {
    rt.check_current()?;
    if until.is_some_and(|end| Instant::now() >= end) {
        return Err(TIMEOUT.into());
    }
    if passages.is_empty() {
        return Ok(Vec::new());
    }
    if rt.is_mock() {
        if question.contains(MOCK_FAILURE) {
            return Err("模拟：本机的重排服务没有就绪。".into());
        }
        let q = normalized(mock_vector(question));
        return Ok(passages.iter().map(|p| dot(&q, &normalized(mock_vector(p))).max(0.0)).collect());
    }
    let agent = LocalModels::agent(Duration::from_secs(120));
    let mut out = Vec::with_capacity(passages.len());
    let (batch_size, doc_chars, query_chars) = (limit(model.candidates, BATCH), limit(model.document_tokens, MAX_CHARS), limit(model.query_tokens, MAX_CHARS));
    for batch in passages.chunks(batch_size) {
        rt.check_current()?;
        let docs: Vec<String> = batch.iter().map(|p| clip(p, doc_chars)).collect();
        let body = json!({ "model": model.key, "query": clip(question, query_chars), "documents": docs, "top_n": docs.len() }).to_string();
        let request = agent.post(format!("{}/v1/rerank", rt.url(Svc::Rerank))).header("content-type", "application/json");
        let mut resp = LocalModels::request_before(request, until).ok_or(TIMEOUT)?
            .send(body).map_err(|_| "连不上本机的重排服务（127.0.0.1:8082）。".to_string())?;
        rt.check_current()?;
        let status = resp.status().as_u16();
        let text = resp.body_mut().read_to_string().unwrap_or_default();
        if status != 200 {
            return Err("本机的重排服务返回了错误。".into());
        }
        let v: Value = serde_json::from_str(&text).map_err(|_| "本机的重排服务返回了读不懂的结果。".to_string())?;
        let mut got = vec![f32::NAN; batch.len()];
        for r in v["results"].as_array().into_iter().flatten() {
            let (Some(i), Some(s)) = (r["index"].as_u64(), r["relevance_score"].as_f64()) else { continue };
            if let Some(slot) = got.get_mut(i as usize) {
                *slot = s as f32;
            }
        }
        if got.iter().any(|s| s.is_nan()) {
            return Err("本机的重排服务返回的数量不对。".into());
        }
        out.extend(got);
    }
    Ok(out)
}

/// 按分数从高到低排（同分保持原来的顺序），丢掉低于 `FLOOR` 的；返回下标
pub fn order(scores: &[f32], keep: usize) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..scores.len()).filter(|i| scores[*i] >= FLOOR).collect();
    idx.sort_by(|a, b| scores[*b].total_cmp(&scores[*a]).then(a.cmp(b)));
    idx.truncate(keep);
    idx
}

#[cfg(test)]
mod tests {
    use super::super::Mode;
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn order_keeps_the_best_above_the_floor() {
        assert_eq!(order(&[0.2, 0.9, 0.001, 0.2], 2), [1, 0]);
        // 余弦：负的、接近 0 的都是无关
        assert_eq!(order(&[-0.13, 0.02, 0.19], 6), [2]);
        assert!(order(&[0.049, -0.2], 6).is_empty());
        assert_eq!((limit(Some(25), BATCH), limit(None, BATCH), limit(Some(0), MAX_CHARS)), (25, 24, 1500));
    }

    #[test]
    fn mock_scores_follow_shared_words() {
        let rt = LocalModels::new(Mode::Mock, PathBuf::from("/nonexistent"));
        let m = rt.ensure(Svc::Rerank).unwrap();
        let docs = ["周末去公园散步。", "分工的程度受市场范围的限制。"].map(String::from);
        let s = scores(&rt, &m, "市场范围和分工", &docs).unwrap();
        assert!(s[1] > s[0]);
        assert!(scores(&rt, &m, "x", &[]).unwrap().is_empty());
        assert!(scores(&rt, &m, MOCK_FAILURE, &docs).is_err());
    }

    /// 连真实的 8082（没在跑会经 llmctl.sh 启动重排服务）：
    /// `PITH_LOCAL_MODELS=real PITH_LLM_DIR=<LLM 文件夹> cargo test -p pith real_rerank -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_rerank() {
        let rt = LocalModels::detect(PathBuf::new());
        assert_eq!(rt.mode(), Mode::Real, "先设 PITH_LOCAL_MODELS=real 和 PITH_LLM_DIR");
        let m = rt.ensure(Svc::Rerank).unwrap();
        let docs = ["The division of labour is limited by the extent of the market.", "今天读完了一本小说，结尾很震撼。", "在偏僻的乡村，农民必须自己兼做屠夫、面包师和酿酒师，因为市场太小。"].map(String::from);
        let s = scores(&rt, &m, "为什么分工受市场范围的限制？", &docs).unwrap();
        println!("{s:?}");
        assert!(s[0] > s[1] && s[2] > s[1] && s[0] > 0.15 && s[1] < FLOOR);
    }
}
