//! 联网的底子（1.3.0，`decisions/0044`）：engine-web 的接线。
//!
//! 抓取的规矩（只认 http(s)、不抓本机和内网、自己跟跳转、每一跳都查、大小和超时的上限、同一站点的间隔）都在引擎里；
//! Pith 只交设置：User-Agent 只有「Pith/版本」、同一站点隔 1.5 s（整个 App 一份）、模拟模式的合成网页（示例市）。
//! Tavily 的账也由引擎记（共用账本 `engine-web/tavily-ledger.jsonl`，App 名和 engine-pdf 的 Mathpix 一样）。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use engine_web::engine_core::Cancel;
use engine_web::engine_core::spend::Ledger;
use engine_web::transport::{Request, Response};
use engine_web::{Error, FetchOptions, HostPacer, PageCache, Transport};

/// 同一个站点两次请求之间至少隔多久（`decisions/0020`）
pub const HOST_GAP: Duration = Duration::from_millis(1500);

/// 整个 App 一份：事实调查、概念研究、对话的抓取都排在一起
pub fn pacer() -> Arc<HostPacer> {
    static PACER: OnceLock<Arc<HostPacer>> = OnceLock::new();
    PACER.get_or_init(|| Arc::new(HostPacer::new(HOST_GAP))).clone()
}

/// 整个 App 一份网页缓存（对话用；15 分钟、200 页、64 MB）：接着读、`web_find` 跟在 `web_fetch` 后面都不重抓。
/// 事实调查、概念研究不用（重查要看到变化）
pub fn page_cache() -> Arc<PageCache> {
    static CACHE: OnceLock<Arc<PageCache>> = OnceLock::new();
    CACHE.get_or_init(|| Arc::new(PageCache::new())).clone()
}

/// 真的联网时的抓取设置（App 直接调引擎时用：事实调查、概念研究；对话的工具另加缓存和渲染）
pub fn options() -> FetchOptions {
    FetchOptions {
        user_agent: crate::metadata::net::APP_UA.into(),
        timeout: Duration::from_secs(40),
        max_bytes: 25 * 1024 * 1024,
        pacer: Some(pacer()),
        headers: vec![("Accept-Language".into(), "zh-CN,zh;q=0.9,en;q=0.7".to_string().into())],
        ..Default::default()
    }
}

/// 模拟模式：合成的网页，不等、不查内网（合成网页的网站名解析不了）
pub fn mock_options() -> FetchOptions {
    FetchOptions { user_agent: crate::metadata::net::APP_UA.into(), allow_private: true, follow_other_sites: true, ..Default::default() }
}

/// 模拟模式、开发版：按路径给合成网页（`research::fixtures`，原是事实调查的夹具），不联网。`round` = 第几轮的那一版
pub struct Fixtures {
    pub round: u32,
}

impl Transport for Fixtures {
    fn resolve(&self, _host: &str, _port: u16) -> Result<Vec<std::net::IpAddr>, Error> {
        Ok(vec![std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)])
    }

    fn send(&self, req: &Request, cancel: &Cancel) -> Result<Response, Error> {
        cancel.check().map_err(|_| Error::Cancelled)?;
        let path = req.url.split_once("://").map(|(_, rest)| rest).and_then(|rest| rest.find('/').map(|i| &rest[i..])).unwrap_or("/");
        let page = crate::research::fixtures::page(path, self.round);
        Ok(Response::with(page.status, page.content_type, page.body))
    }

    fn simulated(&self) -> bool {
        true
    }
}

/// Pith 的停止标记交给引擎：抓取的时候旁边一个小线程看着，置上了就取消引擎的那一次
pub fn linked<R>(stop: &AtomicBool, f: impl FnOnce(&Cancel) -> R) -> R {
    let cancel = Cancel::new();
    if stop.load(Ordering::SeqCst) {
        cancel.cancel();
    }
    let done = AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            while !done.load(Ordering::SeqCst) {
                if stop.load(Ordering::SeqCst) {
                    cancel.cancel();
                    return;
                }
                std::thread::sleep(Duration::from_millis(30));
            }
        });
        let out = f(&cancel);
        done.store(true, Ordering::SeqCst);
        out
    })
}

/// 反过来：引擎交给 App 的取消（后备 `Fallback` 里）→ Pith 的停止标记（Claude 网页抓取认它）
pub fn unlinked<R>(cancel: &Cancel, f: impl FnOnce(&AtomicBool) -> R) -> R {
    let stop = AtomicBool::new(cancel.is_cancelled());
    let done = AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            while !done.load(Ordering::SeqCst) {
                if cancel.is_cancelled() {
                    stop.store(true, Ordering::SeqCst);
                    return;
                }
                std::thread::sleep(Duration::from_millis(30));
            }
        });
        let out = f(&stop);
        done.store(true, Ordering::SeqCst);
        out
    })
}

/// 网站回的状态码，说得具体一点（事实调查的来源清单、对话里取不到时给站主看）
pub fn status_message(status: u16) -> String {
    match status {
        401 | 403 => format!("网站拒绝访问（{status}），可能要登录或挡住了程序"),
        404 | 410 => format!("网站说没有这个网页（{status}）"),
        429 => "网站说请求太频繁（429）".into(),
        s if s >= 500 => format!("网站出错了（{s}）"),
        s => format!("网站返回了 {s}"),
    }
}

/// 引擎的错误 → 给站主看的一句（常见的几种照 Pith 以前的说法，别的用引擎的）
pub fn message(e: &Error) -> String {
    match e {
        Error::Cancelled => "已停止".into(),
        Error::PrivateAddress => "这个网址指向本机或内网，不下载".into(),
        Error::BadUrl => "只下载 http / https 的网址（网址里也不能带用户名或密码）".into(),
        Error::UnknownHost => "找不到这个网站（域名解析不了）".into(),
        Error::TooManyRedirects => "跳转太多次，放弃了".into(),
        Error::Network => "连不上这个网站".into(),
        Error::Timeout => "超时了，网站没有在规定时间内回应".into(),
        Error::HttpStatus { status } => status_message(*status),
        other => other.to_string().trim_end_matches('。').to_string(),
    }
}

/// engine 的共用账本（engine-web、engine-pdf 的 Mathpix、交给 `engine` 命令的都是这一份）：正式版、开发版都是共用的那份
/// （真花的钱各 App 合计）；`cargo test` 放在数据目录里，不碰共用的
pub fn ledger(data_dir: &std::path::Path) -> Ledger {
    if cfg!(test) { Ledger::At(data_dir.join("engine-ledger")) } else { Ledger::Shared }
}

/// 记进账本的 App 名（同 engine-pdf 的 Mathpix：正式版「Pith」，开发版、测试「Pith（测试）」）
pub fn app_name() -> &'static str {
    crate::pdf::app_name()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stop_flag_reaches_the_engine() {
        let stop = AtomicBool::new(false);
        assert!(!linked(&stop, |c| c.is_cancelled()));
        stop.store(true, Ordering::SeqCst);
        assert!(linked(&stop, |c| c.is_cancelled()));
        // 做到一半置上
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(80));
            flag.store(true, Ordering::SeqCst);
        });
        let waited = linked(&stop, |c| {
            let start = std::time::Instant::now();
            while !c.is_cancelled() && start.elapsed() < Duration::from_secs(3) {
                std::thread::sleep(Duration::from_millis(10));
            }
            start.elapsed()
        });
        t.join().unwrap();
        assert!(waited < Duration::from_secs(1), "{waited:?}");
    }

    #[test]
    fn messages() {
        assert_eq!(message(&Error::HttpStatus { status: 404 }), "网站说没有这个网页（404）");
        assert!(message(&Error::PrivateAddress).contains("本机或内网"));
        assert_eq!(message(&Error::Cancelled), "已停止");
        assert!(!message(&Error::NoArticle).ends_with('。'));
    }
}
