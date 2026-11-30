//! 本机下载（`decisions/0020`「下载」；1.3.0 起抓取交给 engine-web，`decisions/0044`）：Pith 逐个下载来源，存原件和取出来的正文。
//!
//! - 抓取的规矩在引擎里：只认 http / https、不认带用户名密码的；不抓本机和内网；跳转自己跟、每一跳都查；超时、大小上限；
//!   同一个站点两次请求之间隔 1.5 s（整个 App 一份，`net::pacer`）。User-Agent 只有「Pith/版本号」，不带 Cookie、不带来源页。
//! - 事实调查、概念研究的网址来自搜索结果，跳到别的网站也跟（DOI 会跳到出版社）；不用缓存（重查要看到变化）。
//! - 只取这一个网址，不解析页面里的链接、不爬站。类型按内容判断（`content::sniff`）。下载失败、类型不认识的都返回原因，由调用方记下来。
//!
//! 发请求的那一层是引擎的 `Transport`：正式用 `engine_web::Ureq`，模拟模式用 `net::Fixtures`（不联网，给合成来源的原件）。

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use engine_web::{FetchOptions, Transport, Ureq};
use research_engine::model::Source;
use research_engine::ports::{Fetch, Fetched};

use super::content;
use super::snapshot::Snapshots;
use crate::net;

fn too_big(max_bytes: u64) -> String {
    let mb = max_bytes as f64 / 1024.0 / 1024.0;
    if mb >= 1.0 { format!("文件超过 {mb:.0} MB，没有下载") } else { format!("文件超过 {} KB，没有下载", max_bytes / 1024) }
}

// ---------- 下载器 ----------

pub struct Downloader {
    transport: Arc<dyn Transport>,
    opts: FetchOptions,
    snapshots: Snapshots,
    now: fn() -> String,
}

impl Downloader {
    pub fn new(transport: Arc<dyn Transport>, data_dir: &Path, opts: FetchOptions) -> Self {
        Downloader { transport, opts, snapshots: Snapshots::new(data_dir), now: crate::text::now_iso }
    }

    /// 真的联网下载
    pub fn real(data_dir: &Path) -> Self {
        Downloader::new(Arc::new(Ureq), data_dir, FetchOptions { follow_other_sites: true, ..net::options() })
    }

    /// 快照放到别的目录（对话里取回的网页在 `数据目录/web`，不被事实调查的清理删掉）
    pub fn into_snapshots(mut self, snapshots: Snapshots) -> Self {
        self.snapshots = snapshots;
        self
    }

    /// 模拟模式：合成来源，不联网、不等待
    pub fn mock(data_dir: &Path, round: u32) -> Self {
        Downloader::new(Arc::new(net::Fixtures { round }), data_dir, net::mock_options())
    }

    /// 下载一个网址（引擎自己跟跳转）。返回（最终网址, 类型, 字节）
    fn get(&self, url: &str, cancel: &AtomicBool) -> Result<(String, Option<String>, Vec<u8>), String> {
        let f = net::linked(cancel, |c| engine_web::fetch(url, &self.opts, &*self.transport, c)).map_err(|e| net::message(&e))?;
        if f.truncated {
            return Err(too_big(self.opts.max_bytes));
        }
        Ok((f.url, f.content_type, f.bytes))
    }

    pub(crate) fn keep(&self, final_url: String, content_type: Option<String>, body: &[u8]) -> Result<Fetched, String> {
        if body.len() as u64 > self.opts.max_bytes {
            return Err(too_big(self.opts.max_bytes));
        }
        let ex = content::extract(body, content_type.as_deref(), &final_url)?;
        let sha256 = self.snapshots.put(body, ex.ext)?;
        if let Ok(text) = &ex.text {
            self.snapshots.put_text(&sha256, text)?;
        }
        Ok(Fetched { final_url, fetched_at: (self.now)(), sha256, kind: ex.kind.key().to_string(), content_type, ext: ex.ext.to_string(), bytes: body.len() as u64, title: ex.title, text: ex.text, via: None })
    }

    /// 快照文件在哪（测试用；App 里直接用 `Snapshots::original_of`）
    #[cfg(test)]
    pub fn original_path(&self, source: &Source) -> Result<std::path::PathBuf, String> {
        self.snapshots.original_of(source)
    }
}

impl Fetch for Downloader {
    fn fetch(&self, url: &str, cancel: &AtomicBool) -> Result<Fetched, String> {
        let url = url.trim();
        if url.contains("://") {
            let (final_url, content_type, body) = self.get(url, cancel)?;
            return self.keep(final_url, content_type, &body);
        }
        // 用户手动加的本机文件
        let path = Path::new(url);
        let meta = std::fs::metadata(path).map_err(|e| format!("读不了这个文件：{e}"))?;
        if !meta.is_file() {
            return Err("这不是一个文件".into());
        }
        if meta.len() > self.opts.max_bytes {
            return Err(too_big(self.opts.max_bytes));
        }
        let body = std::fs::read(path).map_err(|e| format!("读不了这个文件：{e}"))?;
        let mut fetched = self.keep(url.to_string(), None, &body)?;
        if fetched.title.is_none() {
            fetched.title = path.file_name().map(|n| n.to_string_lossy().into_owned());
        }
        Ok(fetched)
    }

    fn text(&self, source: &Source) -> Result<String, String> {
        let sha = source.sha256.as_deref().ok_or_else(|| "这个来源没有下载到".to_string())?;
        self.snapshots.text(sha)
    }
}

// ---------- 本机下载失败时改用 Claude 网页抓取（`decisions/0023`） ----------

/// 先本机下载；失败了（网站挡程序、只认旧 TLS……）再让 Claude 抓一次。
/// 本机文件、指向本机或内网的网址、已经停止的，不改用。费用由 `ClaudeFetch` 自己查上限、记账，并随结果交给流程记成一步。
pub struct WithFallback {
    pub inner: Downloader,
    pub claude: Option<super::anthropic::ClaudeFetch>,
}

impl Fetch for WithFallback {
    fn fetch(&self, url: &str, cancel: &AtomicBool) -> Result<Fetched, String> {
        let first = self.inner.fetch(url, cancel);
        let (Err(why), Some(claude)) = (&first, &self.claude) else { return first };
        let u = url.trim();
        let web = u.starts_with("https://") || u.starts_with("http://");
        if !web || cancel.load(std::sync::atomic::Ordering::SeqCst) || why.contains("本机或内网") || why.contains("已停止") {
            return first;
        }
        match claude.fetch(u, cancel) {
            Ok(got) => {
                let mut f = self.inner.keep(got.url, Some(got.content_type), &got.body).map_err(|e| format!("{why}；改用 Claude 网页抓取拿到了内容，但存不下：{e}"))?;
                if f.title.is_none() {
                    f.title = got.title;
                }
                f.via = Some(research_engine::ports::Via { how: "claude_web_fetch".into(), download_error: why.clone(), provider: super::anthropic::PROVIDER.into(), model: got.model, usage: got.usage });
                Ok(f)
            }
            Err(e) => Err(format!("{why}；改用 Claude 网页抓取也没拿到：{e}")),
        }
    }

    fn text(&self, source: &Source) -> Result<String, String> {
        self.inner.text(source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::temp_dir;
    use crate::research::fixtures;
    use crate::research::testing::{FakeServer, Resp};
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};
    use zotero_import::util::sha256_hex;

    /// 连本地假网站：放开内网、不等
    fn local(dir: &Path) -> Downloader {
        let opts = FetchOptions { timeout: Duration::from_secs(5), max_bytes: 200_000, max_redirects: 3, allow_private: true, user_agent: crate::metadata::net::APP_UA.into(), ..Default::default() };
        Downloader::new(Arc::new(Ureq), dir, opts)
    }

    fn quiet() -> AtomicBool {
        AtomicBool::new(false)
    }

    /// 假网站：合成来源 + 几条专门测下载的路径
    fn site() -> FakeServer {
        FakeServer::start(|req| match req.path.as_str() {
            "/old" => Resp::redirect(301, "/moved/"),
            "/moved/" => Resp::redirect(302, "final.html?id=1"),
            "/moved/final.html?id=1" => Resp::new(200, "text/html; charset=utf-8", "<html><head><title>搬家后的页面</title></head><body><p>跳转两次之后的正文，够二十个字了吧。</p></body></html>"),
            "/loop" => Resp::redirect(302, "/loop"),
            "/nowhere" => Resp::new(302, "text/html", ""),
            "/to-file" => Resp::redirect(302, "file:///etc/passwd"),
            "/big" => Resp::new(200, "text/plain", vec![b'a'; 300_000]),
            "/image" => Resp::new(200, "text/html", b"\x89PNG\r\n\x1a\n0000".to_vec()),
            "/gbk" => Resp::new(200, "text/html; charset=gbk", encoding_rs::GBK.encode("<html><body><p>示例市统计局发布的数据，编码是 GBK。</p></body></html>").0.into_owned()),
            "/forbidden" => Resp::new(403, "text/html", "no"),
            "/error" => Resp::new(503, "text/html", "down"),
            path => {
                let page = fixtures::page(path, 1);
                Resp::new(page.status, page.content_type, page.body)
            }
        })
    }

    #[test]
    fn downloads_keep_the_original_the_text_and_where_it_came_from() {
        let (dir, server) = (temp_dir("research-download"), site());
        let d = local(&dir);
        let url = format!("{}/stats/bulletin-2024.html", server.base);
        let f = d.fetch(&url, &quiet()).unwrap();
        assert_eq!((f.final_url.as_str(), f.kind.as_str(), f.ext.as_str(), f.title.as_deref()), (url.as_str(), "html", "html", Some("示例市 2024 年国民经济和社会发展统计公报")));
        let original = fixtures::page("/stats/bulletin-2024.html", 1).body;
        assert_eq!((f.sha256.as_str(), f.bytes), (sha256_hex(&original).as_str(), original.len() as u64));
        assert!(f.fetched_at.starts_with("20") && f.content_type.as_deref() == Some("text/html; charset=utf-8"));
        let text = f.text.clone().unwrap();
        assert!(text.contains("调查失业率为 12.3%，比上年下降 1.1 个百分点。"));
        // 存下来的：原件一字节不差，正文是 .txt
        let folder = dir.join("research/sources").join(&f.sha256[..2]);
        assert_eq!(std::fs::read(folder.join(format!("{}.html", f.sha256))).unwrap(), original);
        assert_eq!(std::fs::read_to_string(folder.join(format!("{}.txt", f.sha256))).unwrap(), text);
        let source = Source { sha256: Some(f.sha256.clone()), ext: Some(f.ext.clone()), ..Default::default() };
        assert_eq!(d.text(&source).unwrap(), text);
        assert_eq!(d.original_path(&source).unwrap(), folder.join(format!("{}.html", f.sha256)));
        assert!(d.text(&Source::default()).is_err());

        // 请求头：不带个人信息、不带 Cookie
        let req = &server.requests()[0];
        assert_eq!(req.method, "GET");
        assert_eq!(req.header("user-agent"), Some(crate::metadata::net::APP_UA));
        assert!(req.header("cookie").is_none() && req.header("referer").is_none() && req.header("authorization").is_none());
        assert!(!crate::metadata::net::APP_UA.contains('@'));

        // 各种格式：按内容认，不看服务器说的类型
        let xlsx = d.fetch(&format!("{}/platform/platform-2024q4.xlsx", server.base), &quiet()).unwrap();
        assert_eq!((xlsx.kind.as_str(), xlsx.content_type.as_deref()), ("xlsx", Some("application/octet-stream")));
        assert!(xlsx.text.unwrap().contains("示例市\t2024Q4\t48200\t8520"));
        assert_eq!(d.fetch(&format!("{}/stats/labour-table.csv", server.base), &quiet()).unwrap().kind, "csv");
        let pdf = d.fetch(&format!("{}/survey/youth-survey-2024.pdf", server.base), &quiet()).unwrap();
        assert!(pdf.kind == "pdf" && pdf.text.is_ok());
        assert!(d.fetch(&format!("{}/gbk", server.base), &quiet()).unwrap().text.unwrap().contains("编码是 GBK"));
        // 取不出文字：原件照存，正文是失败原因
        let scan = d.fetch(&format!("{}{}", server.base, research_engine::fixture::SCANNED), &quiet()).unwrap();
        assert!(scan.text.clone().unwrap_err().contains("扫描件"));
        assert!(dir.join("research/sources").join(&scan.sha256[..2]).join(format!("{}.pdf", scan.sha256)).is_file());
        assert!(!dir.join("research/sources").join(&scan.sha256[..2]).join(format!("{}.txt", scan.sha256)).exists());
    }

    #[test]
    fn redirects_are_followed_and_the_final_url_is_recorded() {
        let (dir, server) = (temp_dir("research-redirect"), site());
        let d = local(&dir);
        let f = d.fetch(&format!("{}/old", server.base), &quiet()).unwrap();
        assert_eq!(f.final_url, format!("{}/moved/final.html?id=1", server.base));
        assert_eq!(f.title.as_deref(), Some("搬家后的页面"));
        assert_eq!(server.requests().iter().map(|r| r.path.as_str()).collect::<Vec<_>>(), ["/old", "/moved/", "/moved/final.html?id=1"]);
        assert!(d.fetch(&format!("{}/loop", server.base), &quiet()).unwrap_err().contains("跳转太多次"));
        assert!(d.fetch(&format!("{}/nowhere", server.base), &quiet()).is_err());
        // 跳到别的协议：不跟
        assert!(d.fetch(&format!("{}/to-file", server.base), &quiet()).unwrap_err().contains("没跟过去"));
    }

    #[test]
    fn failures_come_back_with_a_reason() {
        let (dir, server) = (temp_dir("research-download-fail"), site());
        let d = local(&dir);
        let err = |path: &str| d.fetch(&format!("{}{path}", server.base), &quiet()).unwrap_err();
        assert!(err(research_engine::fixture::MISSING).contains("没有这个网页（404）"));
        assert!(err("/forbidden").contains("拒绝访问（403）"));
        assert!(err("/error").contains("网站出错了（503）"));
        assert!(err("/big").contains("文件超过 195 KB"), "{}", err("/big"));
        assert!(err("/image").contains("图片"));
        // 连不上（端口上没有人听）
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        assert!(d.fetch(&format!("http://127.0.0.1:{closed}/"), &quiet()).unwrap_err().contains("连不上"));
        // 已经取消
        assert_eq!(d.fetch(&format!("{}/old", server.base), &AtomicBool::new(true)).unwrap_err(), "已停止");
        // 失败的不留快照
        assert!(!dir.join("research/sources").exists());
    }

    #[test]
    fn only_public_web_addresses_are_fetched() {
        let dir = temp_dir("research-download-private");
        let d = Downloader::new(Arc::new(Ureq), &dir, FetchOptions { follow_other_sites: true, ..Default::default() });
        for url in ["http://127.0.0.1/admin", "http://localhost:8080/", "http://10.0.0.8/", "http://192.168.1.1/", "http://169.254.169.254/latest/meta-data", "http://[::1]/", "http://[fd00::1]/x", "http://0.0.0.0/", "http://printer.local/", "http://100.64.1.1/"] {
            assert!(d.fetch(url, &quiet()).unwrap_err().contains("本机或内网"), "{url}");
        }
        assert!(d.fetch("ftp://files.example.invalid/a.csv", &quiet()).unwrap_err().contains("只下载 http / https"));
        assert!(d.fetch("https://user:pw@example.invalid/", &quiet()).unwrap_err().contains("用户名或密码"));
        assert!(d.fetch("https://fixture.example.invalid/x", &quiet()).unwrap_err().contains("域名解析不了"));
        assert!(d.fetch("javascript://alert(1)", &quiet()).is_err());
    }

    #[test]
    fn same_site_requests_are_spaced_out() {
        let dir = temp_dir("research-download-pace");
        let spaced = |gap| Downloader::new(Arc::new(net::Fixtures { round: 1 }), &dir, FetchOptions { pacer: Some(Arc::new(engine_web::HostPacer::new(gap))), ..net::mock_options() });
        let d = spaced(Duration::from_millis(120));
        let start = Instant::now();
        for path in ["/stats/bulletin-2024.html", "/news/daily-relay.html", "/blog/blog-rumor.html"] {
            d.fetch(&format!("https://fixture.example.invalid{path}"), &quiet()).unwrap();
        }
        assert!(start.elapsed() >= Duration::from_millis(240), "{:?}", start.elapsed());
        // 别的站点不用等
        let start = Instant::now();
        d.fetch("https://other.example.invalid/stats/sample-city-2024.html", &quiet()).unwrap();
        assert!(start.elapsed() < Duration::from_millis(100));
        // 等的时候可以取消
        let cancel = Arc::new(AtomicBool::new(false));
        let d = spaced(Duration::from_secs(30));
        d.fetch("https://fixture.example.invalid/stats/bulletin-2024.html", &cancel).unwrap();
        let flag = cancel.clone();
        let stopper = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            flag.store(true, Ordering::SeqCst);
        });
        let start = Instant::now();
        assert_eq!(d.fetch("https://fixture.example.invalid/news/daily-relay.html", &cancel).unwrap_err(), "已停止");
        assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
        stopper.join().unwrap();
    }

    #[test]
    fn mock_mode_and_local_files_use_the_same_pipeline() {
        let dir = temp_dir("research-download-mock");
        let d = Downloader::mock(&dir, 2);
        let f = d.fetch("https://fixture.example.invalid/stats/bulletin-2024.html", &quiet()).unwrap();
        assert!(f.text.unwrap().contains("12.6%（修订数）"));
        assert!(d.fetch("https://fixture.example.invalid/blog/blog-rumor.html", &quiet()).unwrap_err().contains("404"));
        // 用户手动加的本机文件
        let file = dir.join("我的表.csv");
        std::fs::write(&file, "年份,人数\n2024,\"1,234\"\n").unwrap();
        let f = d.fetch(&file.display().to_string(), &quiet()).unwrap();
        assert_eq!((f.kind.as_str(), f.title.as_deref(), f.text.clone().unwrap().as_str()), ("csv", Some("我的表.csv"), "年份\t人数\n2024\t1,234\n"));
        assert_eq!(f.final_url, file.display().to_string());
        assert!(d.fetch(&dir.join("没有这个.pdf").display().to_string(), &quiet()).unwrap_err().contains("读不了这个文件"));
        assert!(d.fetch(&dir.display().to_string(), &quiet()).unwrap_err().contains("不是一个文件"));
    }
}
