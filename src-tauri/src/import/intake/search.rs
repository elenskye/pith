//! 文献入库：还缺题录时的搜索（先 OpenAlex 后付费联网搜）。

use std::sync::atomic::Ordering;

use crate::metadata::Db as _;
use crate::metadata::net::{self, Pacer};
use crate::text;
use super::identify;
use super::{COMPLETING, Deps, Found, Guard, Job, Next, iso, save, best_title, core_missing, first_family, year_of, got_of_found, merge_got_from_openalex, keys_wait, retry_later, known_of, on_page, squash};

// ---------------- search：还缺题录，先免费的 OpenAlex、再付费的联网搜索 ----------------

/// 付费联网搜索要几条（入库只要认出这一篇）
pub const WEB_HITS: usize = 5;
/// OpenAlex 按题名搜前几条
pub const OA_HITS: u64 = 5;
/// 搜索词最长多少字（引擎 `web_search` 收 1–200 字）
pub const QUERY_CHARS: usize = 200;
/// 前两页里找题名只看开头这么多行
pub const TITLE_LINES: usize = 40;
/// 从前两页认搜到的题名：归一、去空白后至少这么多字才算（太短的到处都有）
pub const ON_PAGE_MIN: usize = 10;

/// 题名、作者名只认第 1 页开头这么多字（再往下多半是正文、脚注、参考文献里别的文章）
pub const HEAD_CHARS: usize = 1500;
/// 读第一页的估价里，一条搜到的结果按这么长算（题名、网址、摘录写满）
pub const HIT_GUESS_CHARS: usize = 800;

/// 第 1 页开头那一段到哪为止：「Abstract」「摘要」或「References」「参考文献」起头的那一行
pub static HEAD_END: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?im)^[\s\[【（(]*(?:abstract\b|摘\s*要|内容提要|references\b|bibliography\b|works\s+cited\b|参\s*考\s*文\s*献)").expect("页头收尾的正则")
});
/// 中文刊头的卷期（「第 41 卷第 2 期」）
pub static VOL_ISSUE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"第\s*\d+\s*[卷期辑]").expect("卷期的正则"));

/// 第 1 页开头那一段：「Abstract / 摘要」之前，最多前 1500 字；「References / 参考文献」之后的不算
pub fn page_head(page: &str) -> String {
    let head: String = page.chars().take(HEAD_CHARS).collect();
    let cut = HEAD_END.find(&head).map_or(head.len(), |m| m.start());
    head[..cut].to_string()
}

/// 前两页的字里最像题名的一行（手里没有题名时拿来搜）。只看开头 40 行，取第一行：
/// 中文至少 8 个汉字，不然至少 3 个词、15 个字；不超过 200 字；数字不到三成；不以句号收尾；
/// 不像页眉页脚、出版信息、作者单位（网址、邮箱、DOI、arXiv、ISSN、版权、许可、卷期页、期刊会议名、出版商的样板话、大学院系、
/// 收稿日期、「Abstract」「摘要」「Keywords」「关键词」、中图分类号、基金项目这类）。只拿来搜，认不认还看搜到的（`pick_work`）
pub fn title_line(page: &str) -> Option<String> {
    const NOISE: [&str; 45] = [
        "http", "www.", "@", "doi:", "doi.org", "arxiv", "issn", "isbn", "©", "copyright", "vol.", "volume", "pp.", "no.", "journal", "proceedings", "university",
        "department", "received", "accepted", "published", "abstract", "keywords", "sciencedirect", "contents lists", "article in press", "check for updates",
        "related articles", "downloaded", "cite this", "available online", "creative commons", "license:", "licence:", "licensed under", "licenced under", "摘要",
        "关键词", "学报", "收稿", "中图分类号", "文献标志码", "文章编号", "基金项目", "作者简介",
    ];
    for line in page.lines().map(str::trim).filter(|l| !l.is_empty()).take(TITLE_LINES) {
        let chars = line.chars().count();
        let low = line.to_lowercase();
        if chars > QUERY_CHARS || NOISE.iter().any(|n| low.contains(n)) || VOL_ISSUE.is_match(line) || unit_line(line) || line.ends_with('.') || line.ends_with('。') {
            continue;
        }
        let digits = line.chars().filter(char::is_ascii_digit).count();
        if digits * 10 >= chars * 3 {
            continue;
        }
        let han = line.chars().filter(|c| is_han(*c)).count();
        let words = line.split_whitespace().filter(|w| w.chars().any(|c| c.is_alphabetic() && !is_han(c))).count();
        // 中文至少 8 个汉字；中英混排的至少 6 个汉字、带英文词、一共 10 个字（刊名的中英对照多半不到 6 个汉字）；纯英文至少 3 个词、15 个字
        if han >= 8 || (han >= 6 && words >= 1 && chars >= 10) || (han == 0 && words >= 3 && chars >= 15) {
            return Some(line.to_string());
        }
    }
    None
}

/// 中文作者单位那一行：带「大学」「学院」「研究所」这类词，并且像单位（以单位名收尾、带邮编、带逗号分隔的地名，
/// 或以作者编号开头）。只带这些词的正经题名（「中国大学通识教育改革的制度逻辑」）不算
pub fn unit_line(line: &str) -> bool {
    const UNITS: [&str; 5] = ["大学", "学院", "研究所", "研究院", "研究中心"];
    const ENDS: [&str; 9] = ["大学", "学院", "研究所", "研究院", "中心", "系", "实验室", "学部", "学校"];
    if !UNITS.iter().any(|u| line.contains(u)) {
        return false;
    }
    let tail = line.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, ')' | '）' | ']' | '】'));
    let numbered = UNIT_NUMBER.is_match(line);
    let location = tail.rsplit_once(['，', ',', ';', '；']).is_some_and(|(unit, place)| {
        let place = place.trim();
        ENDS.iter().any(|e| unit.trim_end().ends_with(e))
            && (matches!(place, "北京" | "上海" | "天津" | "重庆" | "香港" | "澳门")
                || (place.chars().count() <= 8 && place.ends_with(['省', '市', '县', '区']) && place.chars().all(is_han)))
    });
    ENDS.iter().any(|e| tail.ends_with(e)) || POSTCODE.is_match(line) || location || numbered
}

pub static UNIT_NUMBER: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"^(?:[0-9]{1,2}[.．、)）\s]|[(（\[【][0-9]{1,2}[)）\]】]|[*¹²³])").expect("单位编号的正则")
});

/// 中文单位行里的邮编（六位数字）
pub static POSTCODE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(?:^|\D)\d{6}(?:\D|$)").expect("邮编的正则"));

pub fn is_han(c: char) -> bool {
    ('\u{4e00}'..='\u{9fff}').contains(&c) || ('\u{3400}'..='\u{4dbf}').contains(&c)
}

/// 拿什么搜：手里最好的题名，没有就从前两页取（`title_line`）；截到 200 字。交回（搜索词, 是不是从页上取的那一行）
pub fn search_title(f: &Found) -> Option<(String, bool)> {
    let (t, from_line) = match best_title(f) {
        Some(t) => (t, false),
        None => (title_line(&f.page)?, true),
    };
    Some((t.trim().chars().take(QUERY_CHARS).collect::<String>(), from_line)).filter(|(t, _)| !t.is_empty())
}

/// 付费搜索的搜索词：题名，有第一作者就带上（题名里已经整词有了的不重复），一共不超过 200 字
pub fn web_query(title: &str, author: Option<&str>) -> String {
    match author.map(str::trim).filter(|a| !a.is_empty() && !name_on_page(title, a)) {
        Some(a) => {
            let room = QUERY_CHARS.saturating_sub(a.chars().count() + 1);
            format!("{} {a}", title.chars().take(room).collect::<String>().trim_end())
        }
        None => title.to_string(),
    }
}

/// 名字在前两页上（拉丁字母的按整词比，免得「Doe」算在「Does」里）
pub fn name_on_page(page: &str, name: &str) -> bool {
    let n = text::title_norm(name);
    if n.chars().count() < 2 {
        return false;
    }
    if n.is_ascii() { format!(" {} ", text::title_norm(page)).contains(&format!(" {n} ")) } else { on_page(page, &n) }
}

/// 按题名搜到的几篇里认上的那一篇
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    /// 第一档：和 Crossref 按题名同一个标准，当查到的
    Sure(usize),
    /// 第二档：只当候选（可能是书评评的那本书、页上引的别人的），给模型对照第一页看
    Guess(usize),
}

/// 按题名搜到的几篇里认出这一篇。第一档照 Crossref 按题名那条同一个标准（`net::pick`：归一题名完全相同，第一作者的姓或年份对得上）。
/// 认不上、有第 1 页的字时第二档：搜到的题名（归一、去空白后至少 10 个字）在第 1 页开头那一段上（`page_head`），
/// 用页上取的那一行搜的还要包含这一行、长度不超过它的 3 倍；并且第一作者的姓或年份对得上、或搜到的第一作者的姓在开头那一段上
pub fn pick_work(cands: &[net::Candidate], f: &Found, title: &str, from_line: bool) -> Option<Pick> {
    let (fam, year) = (first_family(f), year_of(f));
    if let Some(i) = net::pick(cands, title, fam.as_deref(), year) {
        return Some(Pick::Sure(i));
    }
    let head = page_head(&f.page);
    if head.trim().is_empty() {
        return None;
    }
    let line = squash(title);
    let line_len = line.chars().count();
    cands
        .iter()
        .position(|c| {
            let t = squash(&c.title);
            let len = t.chars().count();
            let title_ok = len >= ON_PAGE_MIN && on_page(&head, &c.title);
            let tied = !from_line || (line_len > 0 && t.contains(&line) && len <= 3 * line_len);
            title_ok && tied && (net::author_or_year(c, fam.as_deref(), year) || c.first_family.as_deref().is_some_and(|n| name_on_page(&head, n)))
        })
        .map(Pick::Guess)
}

/// 已经有核过的 DOI、搜到的那篇 DOI 不一样：不是同一篇（同题的预印本和正式版、同名的另一篇），不认
pub fn doi_conflicts(f: &Found, w: &engine_web::openalex::Work) -> bool {
    let theirs = w.doi.as_deref().and_then(text::normalize_doi);
    matches!((&f.doi, theirs), (Some(ours), Some(theirs)) if !ours.eq_ignore_ascii_case(&theirs))
}

/// c1：OpenAlex 按题名搜（填了 OpenAlex 密钥才搜），认上的那一篇和认的是哪一档（`true` = 第一档）
pub fn by_openalex(
    deps: &Deps,
    pacer: &mut Pacer,
    email: Option<&str>,
    f: &Found,
    title: &str,
    from_line: bool,
) -> Result<Option<(engine_web::openalex::Work, bool)>, crate::metadata::openalex::OpenAlexError> {
    use crate::metadata::openalex;
    let Some(oa) = deps.openalex else { return Ok(None) };
    let Some(key) = oa.key() else { return Ok(None) };
    let works = crate::net::linked(deps.cancel, |c| openalex::search_works(&key, email, oa.transport(), &oa.ledger(), pacer, title, OA_HITS, c))?;
    let works: Vec<_> = works.into_iter().filter(|w| !doi_conflicts(f, w)).collect();
    let cands: Vec<net::Candidate> = works.iter().map(openalex::candidate).collect();
    Ok(pick_work(&cands, f, title, from_line).map(|p| match p {
        Pick::Sure(i) => (works[i].clone(), true),
        Pick::Guess(i) => (works[i].clone(), false),
    }))
}

/// 认上的 OpenAlex 那一篇（第一档）当查到的（`lookup` 一层）补进去：有查到的只补空的；记编号和参考文献；带 DOI 的当核过的标识
pub fn take_work(f: &mut Found, work: &engine_web::openalex::Work) {
    use crate::metadata::openalex;
    let found = openalex::from_work(work);
    match &mut f.lookup {
        Some(existing) => merge_got_from_openalex(existing, found),
        None => f.lookup = Some(got_of_found(found)),
    }
    let rec = openalex::record_of(work);
    if f.doi.is_none() && !rec.doi.is_empty() {
        f.doi = Some(rec.doi.clone());
    }
    if f.openalex.as_ref().is_none_or(|o| o.openalex_id.is_none()) {
        f.openalex = Some(rec);
    }
}

/// 断网、限流时先去哪一步：还没入库的先入库（`write`），已经入库的等着从 `lookup` 回头补（和 `lookup` 断网时一样）
pub fn offline_step(j: &Job) -> &'static str {
    if j.item_id.is_some() { "lookup" } else { "write" }
}

/// search 断网、限流：付费的、读第一页多半也做不成，先入库（已经入库的等着），`next_try` 到了回头补时再搜；
/// 试了太多次就算了，往下走
pub fn went_offline(g: &Guard, j: &mut Job, now: i64) -> Result<bool, String> {
    let next = match retry_later(j, now) {
        Some(t) => Next { next_try: Some(t), ..Next::go(COMPLETING, offline_step(j)) },
        None => {
            j.found.searched = true;
            Next::go(COMPLETING, "model")
        }
    };
    g.with(|c| save(c, j, &next, &iso(now)))?;
    Ok(false)
}

/// 读第一页最多花多少（付费搜的卡上和搜一起问时估：搜到的按 5 条写满算）；没有能用的模型、没字可读是 0；
/// 价目里没有这个模型的价（算出来是 0）是 None：算不出（和 `model` 那一步同一个认法）
pub fn model_quote(deps: &Deps, j: &Job) -> Option<f64> {
    let Ok((m, meter)) = (deps.make_model)() else { return Some(0.0) };
    let mut known = known_of(&j.found);
    let full = "x".repeat(HIT_GUESS_CHARS / 2);
    known.hits = vec![crate::web::search::Hit { title: full.clone(), url: String::new(), snippet: full }; WEB_HITS];
    let Some(req) = identify::ask_request(&j.label, &j.found.page, &known) else { return Some(0.0) };
    Some(identify::ask_worst_usd(m.as_ref(), &meter, &req)).filter(|usd| *usd > 0.0)
}

/// search：题名、作者、年份还缺（联网补全开着）。先 OpenAlex 按题名搜（免费）：第一档认上的当查到的，第二档认上的只当候选给模型看，
/// 两种都不再付费搜；认不上再付费联网搜（只给 PDF，交了密钥的那几家；模型这一步一定不会读时不搜），结果存进 `found` 给模型那一步。
/// 花钱过门槛 → `needs_you`（`spend`，同意了连读第一页一起同意）；断网、限流 → 先入库、回头补时再搜（`went_offline`）；
/// 钥匙串还没读完 → 原样等几秒。做完都去 model（不缺了 model 自己跳过）
pub fn search(g: &Guard, deps: &Deps, pacer: &mut Pacer, j: &mut Job, now: i64) -> Result<bool, String> {
    use crate::metadata::openalex::{self, OpenAlexError};
    use crate::web::search::HitsError;
    let stamp = iso(now);
    let to_model = |g: &Guard, j: &mut Job| g.with(|c| save(c, j, &Next::go(COMPLETING, "model"), &stamp));
    let settings = g.with(crate::metadata::settings_get)?;
    if j.found.searched || settings.enabled != Some(true) || !core_missing(&j.found) {
        to_model(g, j)?;
        return Ok(false);
    }
    // 钥匙串还没读完：取不到密钥不等于没交，先不做决定
    if !(deps.keys_ready)() {
        g.with(|c| save(c, j, &keys_wait(now, "search"), &stamp))?;
        return Ok(false);
    }
    let Some((title, from_line)) = search_title(&j.found) else {
        // 没有能搜的字
        j.found.searched = true;
        to_model(g, j)?;
        return Ok(false);
    };
    if !j.found.oa_searched {
        match by_openalex(deps, pacer, settings.email.as_deref(), &j.found, &title, from_line) {
            Ok(Some((work, sure))) => {
                if sure {
                    take_work(&mut j.found, &work);
                } else {
                    j.found.oa_guess = Some(got_of_found(openalex::from_work(&work)));
                }
                j.found.oa_searched = true;
                j.found.searched = true;
                to_model(g, j)?;
                return Ok(false);
            }
            Ok(None) => j.found.oa_searched = true,
            // 退出：这一行停在这一步，下次接着搜
            Err(_) if deps.cancel.load(Ordering::SeqCst) => return Ok(false),
            Err(OpenAlexError::Offline(_)) => return went_offline(g, j, now),
            // 密钥不对、今天的免费额度用完了（有意接着付费搜，见 docs/decisions/library.md）、别的错：这一家算搜过
            Err(_) => j.found.oa_searched = true,
        }
        if deps.cancel.load(Ordering::SeqCst) {
            // 搜完才退出：搜过的记下，下次从付费搜接着来
            g.with(|c| save(c, j, &Next::go(COMPLETING, "search"), &stamp))?;
            return Ok(false);
        }
    }
    let model_off = j.found.model_tried || j.found.answer.as_deref() == Some("noread");
    let approved = match j.found.answer.as_deref() {
        Some("nosearch") => None,
        a => Some(a == Some("search")),
    };
    let web = deps.web.filter(|_| j.kind == "pdf" && !model_off);
    let (Some(web), Some(approved)) = (web, approved) else {
        j.found.searched = true;
        to_model(g, j)?;
        return Ok(false);
    };
    let q = web_query(&title, first_family(&j.found).as_deref());
    match crate::web::search::plain_hits(web, g, &q, WEB_HITS, approved, deps.cancel) {
        // 搜成了先存（钱已经花了），这时退出也不白搜
        Ok((via, hits)) => {
            j.found.web = hits;
            j.found.web_via = Some(via);
            j.found.searched = true;
        }
        Err(_) if deps.cancel.load(Ordering::SeqCst) => return Ok(false),
        Err(HitsError::NoKey) => j.found.searched = true,
        Err(HitsError::Ask(usd)) => {
            // 一行一张卡：同意了连读第一页一起同意，卡上写两样合计；读第一页算不出就整张卡写「算不出」
            j.found.spend_usd = model_quote(deps, j).map(|m| usd + m);
            g.with(|c| save(c, j, &Next::ask("spend", "search"), &stamp))?;
            return Ok(false);
        }
        Err(HitsError::Offline(e)) => {
            j.found.note = Some(format!("联网搜索没搜成：{e}"));
            return went_offline(g, j, now);
        }
        Err(HitsError::Failed(e)) => {
            // 月上限不够、接口出错：不卡住，往下走
            j.found.note = Some(format!("联网搜索没搜成：{e}"));
            j.found.searched = true;
        }
    }
    to_model(g, j)?;
    Ok(false)
}
