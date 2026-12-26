//! 文献入库：联网补全（lookup）。

use std::sync::atomic::{AtomicBool, Ordering};

use crate::edit::CreatorInput;
use crate::metadata::Db as _;
use crate::metadata::net::{self, Http, NetError, Outcome, Pacer};
use crate::metadata::openalex::{self, OpenAlexEnv, OpenAlexOutcome, OpenAlexRecord};
use crate::metadata::{FoundCreator, Identifier};
use crate::text;
use super::{BACKOFF_MIN, MAX_ATTEMPTS, COMPLETING, DONE, Deps, Found, Got, Guard, Job, Next, iso, save};

pub fn got_of_found(f: crate::metadata::Found) -> Got {
    let creators = f.creators.into_iter().map(|c: FoundCreator| CreatorInput { role: c.role, family: c.family, given: c.given, literal: c.literal }).collect();
    Got { item_type: f.item_type, fields: f.fields, creators, detail: Some(f.source) }
}

/// 把 OpenAlex 查到的补进已有的 `Got`：只补空着的字段和作者
pub fn merge_got_from_openalex(dst: &mut Got, extra: crate::metadata::Found) {
    if (dst.item_type.is_empty() || dst.item_type == "document") && extra.item_type != "document" {
        dst.item_type = extra.item_type;
    }
    let has_container = crate::fields::CONTAINER_FIELDS
        .iter()
        .any(|f| dst.fields.get(*f).is_some_and(|v| !v.trim().is_empty()));
    for (k, v) in extra.fields {
        if v.trim().is_empty() {
            continue;
        }
        if crate::fields::CONTAINER_FIELDS.contains(&k.as_str()) {
            if !has_container
                && let Some(target) = crate::fields::natural_container(&dst.item_type)
            {
                dst.fields.insert(target.into(), v);
            }
            continue;
        }
        if dst.fields.get(&k).is_none_or(|cur| cur.trim().is_empty()) {
            dst.fields.insert(k, v);
        }
    }
    if dst.creators.is_empty() && !extra.creators.is_empty() {
        dst.creators = extra
            .creators
            .into_iter()
            .map(|c| CreatorInput { role: c.role, family: c.family, given: c.given, literal: c.literal })
            .collect();
    }
}

/// 可信的题名（只认元数据、记录、站主写的，不拿文件名）
pub fn trusted_title(f: &Found) -> Option<String> {
    f.user_title
        .clone()
        .or_else(|| f.record.as_ref().and_then(|r| r.fields.get("title").cloned()))
        .or_else(|| f.file.as_ref().and_then(|r| r.fields.get("title").cloned()))
        .filter(|t| !t.trim().is_empty())
}

pub fn first_family(f: &Found) -> Option<String> {
    [f.record.as_ref(), f.file.as_ref(), f.model.as_ref()].into_iter().flatten().find_map(|g| g.creators.first()).and_then(|c| c.family.clone().or(c.literal.clone()))
}

pub fn year_of(f: &Found) -> Option<i64> {
    [f.lookup.as_ref(), f.record.as_ref(), f.model.as_ref(), f.file.as_ref()].into_iter().flatten().find_map(|g| g.fields.get("date")).and_then(|d| text::parse_date(d).year.map(i64::from))
}

/// 联网查：DOI → arXiv（有 DOI 再查 DOI）→ ISBN → 有可信的题名时 Crossref 认 DOI。查到的交回；也会补上认到的 DOI
pub fn fetch(http: &dyn Http, pacer: &mut Pacer, f: &mut Found) -> Result<Option<Got>, NetError> {
    let mut arxiv_got: Option<Got> = None;
    if f.doi.is_none()
        && let Some(a) = f.arxiv.clone()
        && let Outcome::Found(x) = net::lookup_arxiv(http, pacer, &a)?
    {
        let g = got_of_found(x);
        if let Some(d) = g.fields.get("DOI").and_then(|d| text::normalize_doi(d)) {
            f.doi = Some(d);
        }
        arxiv_got = Some(g);
    }
    if f.doi.is_none()
        && f.isbn.is_none()
        && arxiv_got.is_none()
        && let Some(t) = trusted_title(f)
    {
        let cands = net::crossref_search(http, pacer, &t)?;
        if let Some(d) = net::crossref_pick(&cands, &t, first_family(f).as_deref(), year_of(f)) {
            f.doi = Some(d);
        }
    }
    if let Some(d) = f.doi.clone()
        && let Outcome::Found(x) = net::lookup(http, pacer, &Identifier::Doi(d))?
    {
        let mut g = got_of_found(x);
        // 查到正式发表的：arXiv 那份只补它没有的（摘要、网址）
        if let Some(a) = arxiv_got {
            for (k, v) in a.fields {
                if !["repository", "archiveID"].contains(&k.as_str()) {
                    g.fields.entry(k).or_insert(v);
                }
            }
        }
        return Ok(Some(g));
    }
    if arxiv_got.is_some() {
        return Ok(arxiv_got);
    }
    if let Some(i) = f.isbn.clone()
        && let Outcome::Found(x) = net::lookup(http, pacer, &Identifier::Isbn(i))?
    {
        return Ok(Some(got_of_found(x)));
    }
    Ok(None)
}

/// 有 DOI 且填了 OpenAlex 密钥时，免费按 DOI 取一次单篇记录：补空着的字段、记参考文献。没取成的不挡
pub fn enrich(oa: Option<&dyn OpenAlexEnv>, email: Option<&str>, cancel: &AtomicBool, pacer: &mut Pacer, f: &mut Found, mut got: Option<Got>) -> Option<Got> {
    let (Some(doi), Some(oa)) = (f.doi.clone(), oa) else { return got };
    let Some(key) = oa.key().filter(|_| !cancel.load(Ordering::SeqCst)) else { return got };
    match crate::net::linked(cancel, |c| openalex::fetch_work(&key, email, oa.transport(), &oa.ledger(), pacer, &doi, c)) {
        Ok(OpenAlexOutcome::Found { record, found }) => {
            f.openalex = Some(record);
            match &mut got {
                Some(existing) => merge_got_from_openalex(existing, found),
                None => got = Some(got_of_found(found)),
            }
        }
        Ok(OpenAlexOutcome::NotFound { doi }) => f.openalex = Some(OpenAlexRecord::not_found(&doi)),
        Err(_) => {}
    }
    got
}

/// PDF 自带的编号（照 `Hint::fits` 认）、前两页里认到的（查到的题名印在前两页上才认，不然多半是脚注里引的别人的）一个个查：
/// 认了就当信得过的标识，交回查到的。已经有信得过的标识、或一个都没认上：候选丢掉。断网、限流交回错（候选留着，回头补时再核）
pub fn verify_page_ids(http: &dyn Http, pacer: &mut Pacer, f: &mut Found) -> Result<Option<Got>, NetError> {
    let cand = std::mem::take(&mut f.page_ids);
    let hint = std::mem::take(&mut f.embedded);
    if f.doi.is_some() || f.arxiv.is_some() || f.isbn.is_some() {
        return Ok(None);
    }
    let doi = |d: &Option<String>| Found { doi: d.clone(), ..Default::default() };
    let arxiv = |a: &Option<String>| Found { arxiv: a.clone(), ..Default::default() };
    let isbn = |i: &Option<String>| Found { isbn: i.clone(), ..Default::default() };
    // true：PDF 自带的
    let tries = [
        (true, doi(&hint.doi)),
        (true, doi(&hint.info.doi)),
        (false, doi(&cand.doi)),
        (true, arxiv(&hint.info.arxiv)),
        (false, arxiv(&cand.arxiv)),
        (true, isbn(&hint.info.isbn)),
        (false, isbn(&cand.isbn)),
    ];
    let mut seen = Vec::new();
    for (own, mut t) in tries {
        let id = (t.doi.clone(), t.arxiv.clone(), t.isbn.clone());
        if id == (None, None, None) || seen.contains(&id) {
            continue;
        }
        seen.push(id);
        let got = match fetch(http, pacer, &mut t) {
            Ok(g) => g,
            Err(e) => {
                (f.page_ids, f.embedded) = (cand, hint);
                return Err(e);
            }
        };
        let Some(got) = got else { continue };
        let verified = if own {
            hint.fits(&f.page, &got)
        } else {
            got.fields.get("title").is_some_and(|x| printed(&f.page, x))
        };
        if verified {
            (f.doi, f.arxiv, f.isbn) = (t.doi, t.arxiv, t.isbn);
            f.unverified.clear();
            return Ok(Some(got));
        }
        // 仅把容易混淆的近题名送去人工确认，脚注里无关的编号丢掉。
        if let Some(title) = got.fields.get("title") {
            let key = squash(&crate::search::folded(title));
            let near = |s: &str| {
                let other = squash(&crate::search::folded(s));
                !key.is_empty() && !other.is_empty() && (key.starts_with(&other) || other.starts_with(&key))
            };
            if hint.title.as_deref().is_some_and(near) || f.page.lines().any(near) {
                let ids = super::Ids { doi: t.doi, arxiv: t.arxiv, isbn: t.isbn };
                if !f.unverified.contains(&ids) {
                    f.unverified.push(ids);
                }
            }
        }
    }
    Ok(None)
}

/// 核身份只认完整题名。副标题要有分隔，检索用的简繁、同音近形折叠会混进别篇。
pub(super) fn same_title(a: &str, b: &str) -> bool {
    let main = |s: &str, short: &str| {
        s.match_indices([':', '：', '—', '–', '(', '（', '-']).any(|(i, sep)| {
            let (head, tail) = s.split_at(i);
            let spaced = head.ends_with(char::is_whitespace);
            let boundary = match sep {
                "(" | "（" => spaced && tail.trim_end().ends_with([')', '）']),
                "-" => spaced && tail[1..].starts_with(char::is_whitespace),
                _ => true,
            };
            boundary && !squash(tail).is_empty() && squash(head) == short
        })
    };
    let (left, right) = (squash(a), squash(b));
    !left.is_empty() && !right.is_empty() && (left == right || main(a, &right) || main(b, &left))
}

/// 长题名可跨行，短题名要独占一行。行尾可带注码。
pub fn printed(page: &str, title: &str) -> bool {
    let want = squash(title);
    if want.is_empty() {
        return false;
    }
    let width: usize = want.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum();
    let wrapped = width >= 10 && (!want.is_ascii() || text::title_norm(title).contains(' '));
    let mut lines = page.lines();
    while let Some(first) = lines.next() {
        let mut line = squash(first);
        if line.is_empty() {
            continue;
        }
        let mut raw = first.to_string();
        if wrapped {
            for more in lines.clone() {
                if line.len() >= want.len() || !want.starts_with(&line) || more.trim().is_empty() {
                    break;
                }
                line.push_str(&squash(more));
                raw.push(' ');
                raw.push_str(more);
            }
        }
        // 副标题和题名印在一行、题录里只有主标题的也算
        if line == want || line.trim_end_matches(|c: char| c.is_ascii_digit()) == want || (wrapped && same_title(&raw, title)) {
            return true;
        }
    }
    false
}

/// 去掉空白、归一以后比（页面上的字常被换行断开）
pub fn squash(s: &str) -> String {
    use unicode_normalization::UnicodeNormalization as _;
    text::title_norm(&s.nfkc().collect::<String>()).replace(' ', "")
}

/// `v` 在页面的字里（都归一、去空白以后）
pub fn on_page(page: &str, v: &str) -> bool {
    let (p, v) = (squash(page), squash(v));
    !p.is_empty() && !v.is_empty() && p.contains(&v)
}

/// 回头补（条目已经在了）查完以后去哪：核心字段还缺、还没搜过或还没读过第一页的去搜、去读（断网先入库的扫描件），不然 `then`
pub fn after_revisit(f: &Found, then: Next) -> Next {
    let model_left = !f.model_tried && f.answer.as_deref() != Some("noread");
    if core_missing(f) && (!f.searched || model_left) { Next::go(COMPLETING, "search") } else { then }
}

/// 第一次入库、查完以后：还缺题名、作者、年份的去 search，不缺的去 model（它自己跳过，不在 search 上停一步）
pub fn first_next(f: &Found) -> Next {
    Next::go(COMPLETING, if core_missing(f) { "search" } else { "model" })
}

/// 钥匙串还没读完：这一行原样留在这一步，过几秒再看
pub const KEYS_WAIT_SECS: i64 = 5;

pub fn keys_wait(now: i64, step: &'static str) -> Next {
    Next { next_try: Some(iso(now + KEYS_WAIT_SECS)), ..Next::go(COMPLETING, step) }
}

/// search、model 断网（限流）没做成：记下 `offline` 和下一次什么时候试（照断网的次数往后推，和 lookup 同一个计数），
/// 交回 `next_try`；试了太多次交回 None（就这样了，`offline` 清掉）
pub fn retry_later(j: &mut Job, now: i64) -> Option<String> {
    j.attempts += 1;
    if j.attempts >= MAX_ATTEMPTS {
        j.found.offline = false;
        return None;
    }
    j.found.offline = true;
    Some(iso(now + BACKOFF_MIN[(j.attempts as usize - 1).min(BACKOFF_MIN.len() - 1)] * 60))
}

/// lookup：联网补全（关着就跳过）。断网、限流：记下 next_try，先往下走（已经入库的就等着）
pub fn lookup(g: &Guard, deps: &Deps, pacer: &mut Pacer, j: &mut Job, now: i64) -> Result<bool, String> {
    let stamp = iso(now);
    let settings = g.with(crate::metadata::settings_get)?;
    let revisit = j.item_id.is_some();
    if settings.enabled != Some(true) {
        j.found.offline = false;
        let next = if revisit { Next::go(DONE, "done") } else { Next::go(COMPLETING, "model") };
        g.with(|c| save(c, j, &next, &stamp))?;
        return Ok(false);
    }
    // 钥匙串还没读完（正式版刚打开、授权框还开着）：先不查，等一会儿（不然按 DOI 取 OpenAlex 那段会当成没交密钥）
    if deps.openalex.is_some() && !(deps.keys_ready)() {
        g.with(|c| save(c, j, &keys_wait(now, "lookup"), &stamp))?;
        return Ok(false);
    }
    let fetched = match verify_page_ids(deps.http, pacer, &mut j.found) {
        Ok(Some(got)) => Ok(Some(got)),
        Ok(None) => fetch(deps.http, pacer, &mut j.found),
        Err(e) => Err(e),
    };
    match fetched {
        Ok(got) => {
            let got = enrich(deps.openalex, settings.email.as_deref(), deps.cancel, pacer, &mut j.found, got);
            j.found.offline = false;
            if let Some(got) = got {
                j.found.lookup = Some(got);
            }
            // 回头补的：写进已有的那一条（还缺的先搜、读第一页）；第一次：往下走（还缺的去搜，不缺的经 model 直接去写）
            let next = if revisit { after_revisit(&j.found, Next::go(COMPLETING, "write")) } else { first_next(&j.found) };
            g.with(|c| save(c, j, &next, &stamp))?;
        }
        Err(e) => {
            j.attempts += 1;
            let give_up = j.attempts >= MAX_ATTEMPTS || (matches!(e, NetError::Other(_)) && j.attempts >= 3);
            if give_up {
                // 补不成就算了：条目已经在（还缺的搜、读第一页），或往下用手里有的入库
                j.found.offline = false;
                let next = if revisit { after_revisit(&j.found, Next::go(DONE, "done")) } else { first_next(&j.found) };
                g.with(|c| save(c, j, &next, &stamp))?;
                return Ok(false);
            }
            j.found.offline = true;
            let wait = BACKOFF_MIN[(j.attempts as usize - 1).min(BACKOFF_MIN.len() - 1)] * 60;
            let next_try = Some(iso(now + wait));
            let next = if revisit { Next { next_try, ..Next::go(COMPLETING, "lookup") } } else { Next { next_try, ..Next::go(COMPLETING, "write") } };
            g.with(|c| save(c, j, &next, &stamp))?;
        }
    }
    Ok(false)
}

/// 手里最好的题名：站主写的 → 查到的 → 记录 → 模型 → PDF 属性
pub fn best_title(f: &Found) -> Option<String> {
    f.user_title
        .clone()
        .or_else(|| [f.lookup.as_ref(), f.record.as_ref(), f.model.as_ref(), f.file.as_ref()].into_iter().flatten().find_map(|g| g.fields.get("title").cloned()))
        .filter(|t| !t.trim().is_empty())
}

/// 题名、作者、年份还缺哪一样（PDF 属性的题名算有）
pub fn core_missing(f: &Found) -> bool {
    let layers = [f.lookup.as_ref(), f.record.as_ref(), f.file.as_ref()];
    let title = f.user_title.is_some() || layers.iter().flatten().any(|g| g.fields.get("title").is_some_and(|t| !t.trim().is_empty()));
    let creators = layers.iter().flatten().any(|g| !g.creators.is_empty());
    let year = layers.iter().flatten().any(|g| g.fields.get("date").is_some_and(|d| text::parse_date(d).year.is_some()));
    !(title && creators && year)
}

