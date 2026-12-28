//! API 密钥放哪。
//!
//! - 正式版（「应用程序」里的 Pith，正式数据目录）：存 macOS 钥匙串，每把密钥一个条目（`ApiKey::account`）。
//!   钥匙串按 App 的签名认人，所以正式版用固定证书签名（`scripts/install-app.sh`）。
//! - 开发版、指定了数据目录的打包版、测试：不碰钥匙串。密钥只在内存里（退出就没了），
//!   或由 `PITH_API_KEY_FILE` 指向的文件给（真实验收用；一个文件可以放几把，按形状认）。
//!
//! 密钥不写进数据库、日志、报错和任何文件。

use std::sync::Mutex;

pub const KEY_FILE_ENV: &str = "PITH_API_KEY_FILE";

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Keychain,
    Memory,
    File,
}

/// 哪一把密钥。v0.2 只有 Anthropic；v0.3 事实调查加 DeepSeek（便宜的执行模型）；
/// v0.4 概念研究加 OpenAI（GPT-6.1 Sol）和 Mathpix（PDF 转文字，`app_id:app_key` 一对存在一个条目里）
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiKey {
    Anthropic,
    Deepseek,
    Openai,
    Mathpix,
    /// 1.1.0：Gemini 的 API Key
    Google,
    /// 1.3.4：Meta（api.meta.ai）、阿里云百炼（北京）
    Meta,
    Aliyun,
    /// 3.4.0 联网：Parallel（英文搜索、取页后备）、百度千帆（中文搜索后备）、OpenAlex（学术）。DeepSeek 的搜索用对话那一把
    Parallel,
    Qianfan,
    Openalex,
    Tavily,
}

impl ApiKey {
    /// 钥匙串里的条目名（服务名都是 Pith）。Anthropic 的沿用 v0.2 的名字，已存的密钥不用重填
    pub fn account(self) -> &'static str {
        match self {
            ApiKey::Anthropic => "anthropic-api-key",
            ApiKey::Deepseek => "deepseek-api-key",
            ApiKey::Openai => "openai-api-key",
            ApiKey::Mathpix => "mathpix-api-key",
            ApiKey::Google => "google-api-key",
            ApiKey::Meta => "meta-api-key",
            ApiKey::Aliyun => "aliyun-api-key",
            ApiKey::Parallel => "parallel-api-key",
            ApiKey::Qianfan => "qianfan-api-key",
            ApiKey::Openalex => "openalex-api-key",
            ApiKey::Tavily => "tavily-api-key",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ApiKey::Anthropic => "Anthropic",
            ApiKey::Deepseek => "DeepSeek",
            ApiKey::Openai => "OpenAI",
            ApiKey::Mathpix => "Mathpix",
            ApiKey::Google => "Google",
            ApiKey::Meta => "Meta",
            ApiKey::Aliyun => "阿里云百炼",
            ApiKey::Parallel => "Parallel",
            ApiKey::Qianfan => "百度千帆",
            ApiKey::Openalex => "OpenAlex",
            ApiKey::Tavily => "Tavily",
        }
    }

    /// 密钥文件里「名字=密钥」的名字（不分大小写，含这个词就算：OPENAI_API_KEY=…、openai=…）
    fn names(self) -> &'static [&'static str] {
        match self {
            ApiKey::Anthropic => &["anthropic", "claude"],
            ApiKey::Deepseek => &["deepseek"],
            ApiKey::Openai => &["openai"],
            ApiKey::Mathpix => &["mathpix"],
            ApiKey::Google => &["google", "gemini"],
            ApiKey::Meta => &["meta", "muse"],
            ApiKey::Aliyun => &["aliyun", "dashscope", "bailian", "qwen"],
            ApiKey::Parallel => &["parallel"],
            ApiKey::Qianfan => &["qianfan", "baidu", "appbuilder"],
            ApiKey::Openalex => &["openalex"],
            ApiKey::Tavily => &["tavily"],
        }
    }

    pub const ALL: [ApiKey; 11] = [ApiKey::Anthropic, ApiKey::Deepseek, ApiKey::Openai, ApiKey::Mathpix, ApiKey::Google, ApiKey::Meta, ApiKey::Aliyun, ApiKey::Parallel, ApiKey::Qianfan, ApiKey::Openalex, ApiKey::Tavily];

    /// 联网用的四把（「设置 › API 接口」最下面一组，和 Mathpix 一样不属于哪个模型接口）
    pub const WEB: [ApiKey; 4] = [ApiKey::Parallel, ApiKey::Qianfan, ApiKey::Openalex, ApiKey::Tavily];

    /// 交给 engine-web 时的服务名（`Keys::get` 按它要）
    pub fn service(self) -> &'static str {
        match self {
            ApiKey::Parallel => "parallel",
            ApiKey::Qianfan => "qianfan",
            ApiKey::Openalex => "openalex",
            ApiKey::Tavily => "tavily",
            ApiKey::Deepseek => "deepseek",
            ApiKey::Mathpix => "mathpix",
            _ => self.account().trim_end_matches("-api-key"),
        }
    }

    /// 1.3.4 新加的四把：形状不固定（或和 DeepSeek 一样是 sk- 开头），密钥文件里必须写名字
    fn named_only(self) -> bool {
        matches!(self, ApiKey::Openai | ApiKey::Mathpix | ApiKey::Meta | ApiKey::Aliyun | ApiKey::Parallel | ApiKey::Qianfan | ApiKey::Openalex | ApiKey::Tavily)
    }

    /// 形状对不对（不联网）。DeepSeek 的也以 sk- 开头，所以要排除 Anthropic 的 sk-ant-；
    /// OpenAI 的也是 sk- 开头（sk-proj-…），和 DeepSeek 按形状分不开，密钥文件里要写名字
    fn shape_ok(self, k: &str) -> bool {
        if self == ApiKey::Mathpix {
            // app_id:app_key
            let Some((id, key)) = k.split_once(':') else { return false };
            let ok = |s: &str, min: usize, max: usize| (min..=max).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
            return ok(id, 3, 120) && ok(key, 16, 200);
        }
        let len = k.len();
        if self == ApiKey::Qianfan {
            // 百度千帆：bce-v3/ALTAK-…/…
            return k.starts_with("bce-v3/") && (16..=400).contains(&len) && k.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'));
        }
        if matches!(self, ApiKey::Parallel | ApiKey::Openalex | ApiKey::Tavily) {
            return (12..=400).contains(&len) && k.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
        }
        if self == ApiKey::Google {
            // Google 的 API Key 两种样子：旧的 AIza 开头、39 个字符；2026 年起新建的 AQ. 开头、50 多个字符（1.1.0 验收时发现，
            // 两种在 generativelanguage.googleapis.com 上都能用）
            let ok = |s: &str| s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
            return (k.starts_with("AIza") && (35..=60).contains(&len) && ok(k)) || (k.starts_with("AQ.") && (40..=200).contains(&len) && ok(&k[3..]));
        }
        // 1.3.4 的几家新密钥里有点号（阿里云百炼的新格式）
        let dots = matches!(self, ApiKey::Meta | ApiKey::Aliyun);
        let chars_ok = k.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || (dots && c == '.'));
        chars_ok
            && match self {
                ApiKey::Anthropic => k.starts_with("sk-ant-") && (40..=300).contains(&len),
                ApiKey::Deepseek => k.starts_with("sk-") && !k.starts_with("sk-ant-") && (20..=200).contains(&len),
                ApiKey::Openai => k.starts_with("sk-") && !k.starts_with("sk-ant-") && (20..=400).contains(&len),
                // 阿里云百炼是 sk- 开头；Meta 没有固定的开头
                ApiKey::Aliyun => k.starts_with("sk-") && !k.starts_with("sk-ant-") && !k.starts_with("sk-or-") && (20..=400).contains(&len),
                ApiKey::Meta => (16..=400).contains(&len),
                ApiKey::Google => false,
                ApiKey::Mathpix | ApiKey::Parallel | ApiKey::Qianfan | ApiKey::Openalex | ApiKey::Tavily => false,
            }
    }

    /// 只做形状检查（不联网）；报错里不带输入的内容
    pub fn check(self, key: &str) -> Result<String, String> {
        let k = key.trim();
        if self.shape_ok(k) {
            return Ok(k.to_string());
        }
        Err(match self {
            ApiKey::Anthropic => "这看起来不是 Anthropic 的 API 密钥（应以 sk-ant- 开头）。到 console.anthropic.com 的 API Keys 里复制完整的一串。",
            ApiKey::Deepseek => "这看起来不是 DeepSeek 的 API 密钥（应以 sk- 开头）。到 platform.deepseek.com 的 API keys 里复制完整的一串。",
            ApiKey::Openai => "这看起来不是 OpenAI 的 API 密钥（应以 sk- 开头）。到 platform.openai.com 的 API keys 里复制完整的一串。",
            ApiKey::Mathpix => "这看起来不是 Mathpix 的 app_id 和 app_key。到 console.mathpix.com 复制两项，分别填进两个框。",
            ApiKey::Google => "这看起来不是 Google 的 API Key（应以 AIza 或 AQ. 开头）。到 aistudio.google.com 的 API keys 里复制完整的一串。",
            ApiKey::Meta => "这看起来不是 Meta 的 API 密钥。到 dev.meta.ai 的 API keys 里复制完整的一串。",
            ApiKey::Aliyun => "这看起来不是阿里云百炼的 API Key（应以 sk- 开头）。到 bailian.console.aliyun.com（北京地域）的 API-KEY 里复制完整的一串。",
            ApiKey::Parallel => "这看起来不是 Parallel 的 API Key。到 platform.parallel.ai 的 API Keys 里复制完整的一串。",
            ApiKey::Qianfan => "这看起来不是百度千帆的 API Key（应以 bce-v3/ 开头）。到 console.bce.baidu.com/qianfan 的 API Key 里复制完整的一串。",
            ApiKey::Tavily => "这看起来不是 Tavily 的 API Key。请复制完整的一串。",
            ApiKey::Openalex => "这看起来不是 OpenAlex 的 API Key。到 openalex.org 的账户设置里复制完整的一串。",
        }
        .into())
    }

    /// 从密钥文件的文字里找这把密钥。每行写「名字=密钥」（`openai=sk-…`、`OPENAI_API_KEY="sk-…"`、`mathpix=app_id:app_key`）；
    /// 写了名字的只给那一把。旧写法（一行只有密钥，按形状认）照认，但 OpenAI 和 Mathpix 必须写名字：
    /// OpenAI 和 DeepSeek 都是 sk- 开头，分不开（没写名字的 sk- 照旧当成 DeepSeek 的）
    pub fn find_in(self, text: &str) -> Option<String> {
        // 不再接的几家：写着它们名字的行跳过，别因为也是 sk- 开头就当成 DeepSeek 的发出去
        const GONE: [&str; 4] = ["openrouter", "kimi", "moonshot", "stepfun"];
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let (name, value) = match line.split_once('=') {
                Some((n, v)) => (Some(n.trim().trim_start_matches("export ").trim().to_ascii_lowercase()), v.trim()),
                None => (None, line),
            };
            if name.as_ref().is_some_and(|n| GONE.iter().any(|w| n.contains(w))) {
                continue;
            }
            let value = value.trim_matches(['"', '\'']).trim();
            // 名字不是哪一家的（「KEY=…」）：当成没写名字，照旧按形状认
            let name = name.filter(|n| ApiKey::ALL.iter().any(|k| k.names().iter().any(|w| n.contains(w))));
            match name {
                Some(n) => {
                    let mine = self.names().iter().any(|w| n.contains(w));
                    if mine && self.shape_ok(value) {
                        return Some(value.to_string());
                    }
                }
                None if !self.named_only() => {
                    let k = value.rsplit([' ', '"', '\'']).find(|p| !p.is_empty()).unwrap_or("").trim();
                    if self.shape_ok(k) {
                        return Some(k.to_string());
                    }
                }
                None => {}
            }
        }
        None
    }
}

pub struct Secret {
    kind: ApiKey,
    place: Place,
    memory: Mutex<Option<String>>,
}

impl Secret {
    /// Anthropic 的密钥（v0.2 起的用法）
    pub fn new(official: bool) -> Self {
        Self::for_key(ApiKey::Anthropic, official)
    }

    pub fn for_key(kind: ApiKey, official: bool) -> Self {
        let place = if official {
            Place::Keychain
        } else if std::env::var_os(KEY_FILE_ENV).is_some_and(|v| !v.is_empty()) {
            Place::File
        } else {
            Place::Memory
        };
        Secret { kind, place, memory: Mutex::new(None) }
    }


    pub fn place(&self) -> Place {
        self.place
    }

    pub fn save(&self, key: &str) -> Result<(), String> {
        let key = self.kind.check(key)?;
        match self.place {
            Place::Keychain => keychain::save(self.kind.account(), &key),
            Place::File => Err(format!("现在的密钥来自 {KEY_FILE_ENV} 指的文件，不在这里改。")),
            Place::Memory => {
                *self.memory.lock().map_err(|_| "内部错误".to_string())? = Some(key);
                Ok(())
            }
        }
    }

    pub fn clear(&self) -> Result<(), String> {
        match self.place {
            Place::Keychain => keychain::delete(self.kind.account()),
            Place::File => Err(format!("现在的密钥来自 {KEY_FILE_ENV} 指的文件，不在这里改。")),
            Place::Memory => {
                *self.memory.lock().map_err(|_| "内部错误".to_string())? = None;
                Ok(())
            }
        }
    }

    /// 取密钥（正式版会读钥匙串：新装的版本第一次读时系统会问一次密码）
    pub fn load(&self) -> Result<Option<String>, String> {
        match self.place {
            Place::Keychain => keychain::load(self.kind.account()),
            Place::Memory => Ok(self.memory.lock().map_err(|_| "内部错误".to_string())?.clone()),
            Place::File => {
                let path = std::env::var_os(KEY_FILE_ENV).unwrap_or_default();
                let text = std::fs::read_to_string(&path).map_err(|e| format!("读不了 {KEY_FILE_ENV} 指的文件：{e}"))?;
                match self.kind.find_in(&text) {
                    Some(k) => Ok(Some(k)),
                    None => Err(format!("{KEY_FILE_ENV} 指的文件里没有 {} 的密钥", self.kind.label())),
                }
            }
        }
    }

    /// 只读缓存或文件里的密钥（绝不碰钥匙串、不弹系统授权框；后台任务用）：
    /// - 钥匙串模式只读已经放进内存的缓存（没读过、正在读、被拒都返回 None）；
    /// - 内存模式读内存；
    /// - 文件模式实查 `PITH_API_KEY_FILE` 指的文件里有没有这一把（没有或读不了返回 None）。
    pub fn load_cached(&self) -> Option<String> {
        match self.place {
            Place::Keychain => keychain::cached(self.kind.account()),
            Place::Memory => self.memory.lock().ok().and_then(|m| m.clone()),
            Place::File => {
                let path = std::env::var_os(KEY_FILE_ENV)?;
                find_in_file(self.kind, &path)
            }
        }
    }

    /// 不读钥匙串地判断「填过没有」（设置页用：免得每次打开都弹系统提示）
    pub fn known_present(&self, saved_flag: bool) -> bool {
        match self.place {
            Place::Keychain => saved_flag,
            Place::Memory => self.memory.lock().map(|m| m.is_some()).unwrap_or(false),
            Place::File => true,
        }
    }
}

fn find_in_file(kind: ApiKey, path: &std::ffi::OsStr) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    kind.find_in(&text)
}

/// 正式版启动时（自己的线程里）读一次钥匙串：装了新版以后系统的授权框就在打开 App 时弹一次，不在回答到一半时弹
pub fn warm() {
    keychain::warm();
    if let Err(e) = keychain::forget(&RETIRED) {
        eprintln!("不用的密钥没清掉：{e}");
    }
}

/// 不再接的接口留下的密钥（3.7.2 拿掉的三家）：读到就从钥匙串里去掉
const RETIRED: [&str; 3] = ["stepfun-api-key", "kimi-api-key", "openrouter-api-key"];

/// 后台只读缓存（`load_cached`）的那份读完了没有：读成了、被拒了都算读完；还没读、正在读（系统授权框还开着）是没读完。
/// 开发版、测试的内存、文件模式一直算读完。没读完时后台别把「取不到」当成「没交密钥」
pub fn cache_ready() -> bool {
    !crate::agent::official() || keychain::ready()
}

/// 钥匙串（1.3.5，照 Pomelo）：所有密钥放在**一个**条目里（服务 Pith、账户 `api-keys`，内容是 JSON：条目名 → 密钥）。
/// 自签名的 App 每装一次新版，钥匙串就当它是新的 App、每个条目问一次；以前一把密钥一个条目，十一把要问十一次，
/// 现在一次。读一次放进内存，之后不再读；存、清掉时整条写回。
/// 找不到这一个条目、但有以前一把一个的条目时：各读一次（最后一次、各问一次），合进这一个条目，删掉读到的旧条目。
pub(crate) mod vault {
    use std::collections::HashMap;
    use std::sync::{Condvar, Mutex};

    /// 放所有密钥的那个条目
    pub const ITEM: &str = "api-keys";
    /// 条目里记「哪些旧条目已经搬过了」的那一项（逗号隔开）。旧条目不删：删别的版本写的条目钥匙串可能再问一次，
    /// 「每次打开只问一次」要紧；留着的旧条目不再读（用户可以在「钥匙串访问」里删）
    pub const MOVED: &str = "_moved";

    /// 钥匙串本身（同一个服务名下）：macOS 上是真的，测试里是内存里的假的
    pub trait Raw: Send + Sync {
        /// 条目的内容；没有这个条目是 Ok(None)；用户拒绝、读不了是 Err（可能弹系统的授权框）
        fn read(&self, account: &str) -> Result<Option<Vec<u8>>, String>;
        /// 这个服务名下有哪些条目（只读属性，不弹框）
        fn accounts(&self) -> Vec<String>;
        fn write(&self, account: &str, data: &[u8]) -> Result<(), String>;
    }

    enum Loaded {
        NotYet,
        Loading,
        Ok(HashMap<String, String>),
        /// 拒绝了、读不了：下次用到（用户的动作）再试
        Failed,
    }

    pub struct Vault<R: Raw> {
        raw: R,
        state: Mutex<Loaded>,
        done: Condvar,
        /// 改密钥从读到写回一次只许一个：启动时清旧密钥和用户存新密钥撞上时，后写的别盖掉先写的
        writing: Mutex<()>,
    }

    const DENIED: &str = "钥匙串没让读密钥：系统询问时输入登录密码、点「始终允许」";

    impl<R: Raw> Vault<R> {
        pub const fn new(raw: R) -> Self {
            Vault { raw, state: Mutex::new(Loaded::NotYet), done: Condvar::new(), writing: Mutex::new(()) }
        }

        /// 全部密钥：没读过（或上次没读成）就读；别的线程正在读就等它
        fn all(&self) -> Result<HashMap<String, String>, String> {
            let mut s = self.state.lock().map_err(|_| "内部错误".to_string())?;
            loop {
                match &*s {
                    Loaded::Ok(m) => return Ok(m.clone()),
                    Loaded::Loading => s = self.done.wait(s).map_err(|_| "内部错误".to_string())?,
                    Loaded::NotYet | Loaded::Failed => break,
                }
            }
            *s = Loaded::Loading;
            drop(s);
            let read = self.read_all();
            let mut s = self.state.lock().map_err(|_| "内部错误".to_string())?;
            *s = match &read {
                Ok(m) => Loaded::Ok(m.clone()),
                Err(_) => Loaded::Failed,
            };
            self.done.notify_all();
            read
        }

        fn read_all(&self) -> Result<HashMap<String, String>, String> {
            let mut keys: HashMap<String, String> = match self.raw.read(ITEM)? {
                Some(raw) => serde_json::from_slice(&raw).map_err(|_| "钥匙串里的密钥读不出来，到「设置 › API 接口」重新填".to_string())?,
                None => HashMap::new(),
            };
            // 还没搬进来的旧条目（第一次搬时被拒了的，下次打开再试；搬过的、清掉过的不再读、不再问）
            let mut moved: std::collections::BTreeSet<String> = keys.get(MOVED).map(|m| m.split(',').filter(|x| !x.is_empty()).map(String::from).collect()).unwrap_or_default();
            let old: Vec<String> = self.raw.accounts().into_iter().filter(|a| a != ITEM && !keys.contains_key(a) && !moved.contains(a)).collect();
            if old.is_empty() {
                return Ok(keys);
            }
            let before = moved.len();
            for account in &old {
                if let Ok(Some(raw)) = self.raw.read(account)
                    && let Ok(k) = String::from_utf8(raw)
                {
                    let k = k.trim();
                    if !k.is_empty() {
                        keys.insert(account.clone(), k.to_string());
                        moved.insert(account.clone());
                    }
                }
            }
            if moved.len() > before {
                keys.insert(MOVED.to_string(), moved.into_iter().collect::<Vec<_>>().join(","));
                self.write_all(&keys)?;
            }
            Ok(keys)
        }

        fn write_all(&self, keys: &HashMap<String, String>) -> Result<(), String> {
            let raw = zeroize::Zeroizing::new(serde_json::to_vec(keys).map_err(|_| "内部错误".to_string())?);
            self.raw.write(ITEM, &raw).map_err(|e| format!("存不进钥匙串：{e}"))
        }

        fn change(&self, f: impl FnOnce(&mut HashMap<String, String>)) -> Result<(), String> {
            let _one = self.writing.lock().map_err(|_| "内部错误".to_string())?;
            let mut keys = self.all().map_err(|_| DENIED.to_string())?;
            f(&mut keys);
            self.write_all(&keys)?;
            *self.state.lock().map_err(|_| "内部错误".to_string())? = Loaded::Ok(keys);
            Ok(())
        }

        pub fn warm(&self) {
            let _ = self.all();
        }

        #[cfg(test)]
        pub fn raw_for_test(&self) -> &R {
            &self.raw
        }

        /// 读完了没有（读成、被拒都算；没读过、正在读不算）：`cached` 交回的 None 这时才当真
        pub fn ready(&self) -> bool {
            self.state.lock().is_ok_and(|s| matches!(&*s, Loaded::Ok(_) | Loaded::Failed))
        }

        /// 只读已经放进内存的密钥（绝不碰钥匙串、不弹系统授权框）：没读过、正在读、曾被拒都返回 None
        pub fn cached(&self, account: &str) -> Option<String> {
            if account == MOVED {
                return None;
            }
            let s = self.state.lock().ok()?;
            match &*s {
                Loaded::Ok(m) => m.get(account).cloned(),
                Loaded::NotYet | Loaded::Loading | Loaded::Failed => None,
            }
        }

        pub fn load(&self, account: &str) -> Result<Option<String>, String> {
            if account == MOVED {
                return Ok(None);
            }
            Ok(self.all().map_err(|_| DENIED.to_string())?.get(account).cloned())
        }

        pub fn save(&self, account: &str, key: &str) -> Result<(), String> {
            self.change(|m| {
                m.insert(account.to_string(), key.to_string());
            })
        }

        pub fn delete(&self, account: &str) -> Result<(), String> {
            self.change(|m| {
                m.remove(account);
            })
        }

        /// 去掉这几把；只看已经读到的，一把都没有就不写钥匙串
        pub fn forget(&self, accounts: &[&str]) -> Result<(), String> {
            if accounts.iter().all(|a| self.cached(a).is_none()) {
                return Ok(());
            }
            self.change(|m| m.retain(|k, _| !accounts.contains(&k.as_str())))
        }
    }
}

#[cfg(all(not(test), target_os = "macos"))]
mod keychain {
    use security_framework::item::{ItemClass, ItemSearchOptions, Limit, SearchResult};
    use security_framework::passwords::{get_generic_password, set_generic_password};

    use super::vault::{Raw, Vault};

    const SERVICE: &str = "Pith";
    /// errSecItemNotFound
    const NOT_FOUND: i32 = -25300;

    struct Mac;

    impl Raw for Mac {
        fn read(&self, account: &str) -> Result<Option<Vec<u8>>, String> {
            match get_generic_password(SERVICE, account) {
                Ok(b) => Ok(Some(b)),
                Err(e) if e.code() == NOT_FOUND => Ok(None),
                Err(e) => Err(e.to_string()),
            }
        }
        fn accounts(&self) -> Vec<String> {
            let found = ItemSearchOptions::new().class(ItemClass::generic_password()).service(SERVICE).load_attributes(true).limit(Limit::All).search().unwrap_or_default();
            found
                .into_iter()
                .filter_map(|r| match r {
                    SearchResult::Dict(_) => r.simplify_dict().and_then(|d| d.get("acct").cloned()),
                    _ => None,
                })
                .collect()
        }
        fn write(&self, account: &str, data: &[u8]) -> Result<(), String> {
            let put = || set_generic_password(SERVICE, account, data);
            if put().is_ok() {
                return Ok(());
            }
            // 旧版本写的条目先要让这个版本读得到（系统弹一次授权），再写
            let _ = get_generic_password(SERVICE, account);
            put().map_err(|e| e.to_string())
        }
    }

    static VAULT: Vault<Mac> = Vault::new(Mac);

    pub fn warm() {
        VAULT.warm();
    }
    pub fn ready() -> bool {
        VAULT.ready()
    }
    pub fn save(account: &str, key: &str) -> Result<(), String> {
        VAULT.save(account, key)
    }
    pub fn load(account: &str) -> Result<Option<String>, String> {
        VAULT.load(account)
    }
    pub fn cached(account: &str) -> Option<String> {
        VAULT.cached(account)
    }
    pub fn delete(account: &str) -> Result<(), String> {
        VAULT.delete(account)
    }
    pub fn forget(accounts: &[&str]) -> Result<(), String> {
        VAULT.forget(accounts)
    }
}

/// 钥匙串只在 macOS 上有。其他系统（云端 Linux 开发环境）只为编得过，正式版不会走到这里
#[cfg(all(not(test), not(target_os = "macos")))]
mod keychain {
    const UNSUPPORTED: &str = "钥匙串只在 macOS 上可用";
    pub fn warm() {}
    pub fn ready() -> bool {
        true
    }
    pub fn save(_: &str, _: &str) -> Result<(), String> {
        Err(UNSUPPORTED.into())
    }
    pub fn load(_: &str) -> Result<Option<String>, String> {
        Err(UNSUPPORTED.into())
    }
    pub fn cached(_: &str) -> Option<String> {
        None
    }
    pub fn delete(_: &str) -> Result<(), String> {
        Err(UNSUPPORTED.into())
    }
    pub fn forget(_: &[&str]) -> Result<(), String> {
        Ok(())
    }
}

/// 测试从不碰钥匙串（`vault` 的逻辑用内存里的假钥匙串测，见下面的 tests）
#[cfg(test)]
mod keychain {
    pub fn warm() {}
    pub fn ready() -> bool {
        true
    }
    pub fn save(_: &str, _: &str) -> Result<(), String> {
        Err("测试不碰钥匙串".into())
    }
    pub fn load(_: &str) -> Result<Option<String>, String> {
        Err("测试不碰钥匙串".into())
    }
    pub fn cached(_: &str) -> Option<String> {
        None
    }
    pub fn forget(_: &[&str]) -> Result<(), String> {
        Ok(())
    }
    pub fn delete(_: &str) -> Result<(), String> {
        Err("测试不碰钥匙串".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAKE: &str = "sk-ant-api03-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

    #[test]
    fn key_shape() {
        assert_eq!(ApiKey::Anthropic.check(&format!("  {FAKE}\n")).unwrap(), FAKE);
        assert!(ApiKey::Anthropic.check("sk-proj-abc").is_err());
        assert!(ApiKey::Anthropic.check("sk-ant-short").is_err());
        assert!(ApiKey::Anthropic.check(&format!("{FAKE} extra")).is_err());
        // 报错里不带输入的内容
        assert!(!ApiKey::Anthropic.check("sk-ant-secret value").unwrap_err().contains("secret"));
    }

    #[test]
    fn memory_place_keeps_the_key_only_in_memory() {
        let s = Secret { kind: ApiKey::Anthropic, place: Place::Memory, memory: Mutex::new(None) };
        assert_eq!(s.load().unwrap(), None);
        assert!(!s.known_present(true));
        s.save(FAKE).unwrap();
        assert_eq!(s.load().unwrap().as_deref(), Some(FAKE));
        assert!(s.known_present(false));
        s.clear().unwrap();
        assert_eq!(s.load().unwrap(), None);
        assert!(s.save("不是密钥").is_err());
    }

    const DEEPSEEK: &str = "sk-0123456789abcdef0123456789abcdef";

    #[test]
    fn each_key_has_its_own_shape_and_entry() {
        assert_eq!(ApiKey::Deepseek.check(&format!(" {DEEPSEEK} ")).unwrap(), DEEPSEEK);
        // 互相认不错：Anthropic 的 sk-ant- 不当成 DeepSeek 的
        assert!(ApiKey::Deepseek.check(FAKE).is_err());
        assert!(ApiKey::Anthropic.check(DEEPSEEK).is_err());
        assert!(!ApiKey::Deepseek.check("sk-secret value").unwrap_err().contains("secret"));
        // 钥匙串条目各不相同；Anthropic 的沿用 v0.2 的名字
        assert_eq!(ApiKey::Anthropic.account(), "anthropic-api-key");
        let all = [ApiKey::Anthropic, ApiKey::Deepseek];
        let accounts: std::collections::HashSet<_> = all.iter().map(|k| k.account()).collect();
        assert_eq!(accounts.len(), all.len());
    }

    #[test]
    fn one_key_file_can_hold_several_keys() {
        let text = format!("ANTHROPIC_API_KEY={FAKE}\nDEEPSEEK_API_KEY=\"{DEEPSEEK}\"\n");
        assert_eq!(ApiKey::Anthropic.find_in(&text).as_deref(), Some(FAKE));
        assert_eq!(ApiKey::Deepseek.find_in(&text).as_deref(), Some(DEEPSEEK));
        assert_eq!(ApiKey::Deepseek.find_in(&format!("x={FAKE}")), None);
    }

    const OPENAI: &str = "sk-proj-0123456789abcdefABCDEF0123456789";
    const MATHPIX: &str = "pith_test_app:0123456789abcdef0123456789abcdef";

    #[test]
    fn named_lines_tell_openai_and_deepseek_apart() {
        // 新写法：每行「名字=密钥」
        let text = format!("anthropic={FAKE}\nopenai={OPENAI}\ndeepseek={DEEPSEEK}\nmathpix={MATHPIX}\n");
        assert_eq!(ApiKey::Openai.find_in(&text).as_deref(), Some(OPENAI));
        assert_eq!(ApiKey::Deepseek.find_in(&text).as_deref(), Some(DEEPSEEK));
        assert_eq!(ApiKey::Anthropic.find_in(&text).as_deref(), Some(FAKE));
        assert_eq!(ApiKey::Mathpix.find_in(&text).as_deref(), Some(MATHPIX));
        // 名字是 openai 的那一行不会被当成 DeepSeek 的
        let only_openai = format!("OPENAI_API_KEY={OPENAI}\n");
        assert_eq!(ApiKey::Deepseek.find_in(&only_openai), None);
        // 旧写法照认；没写名字的 sk- 不当成 OpenAI 的
        let old = format!("{FAKE}\n{DEEPSEEK}\n");
        assert_eq!(ApiKey::Deepseek.find_in(&old).as_deref(), Some(DEEPSEEK));
        assert_eq!(ApiKey::Openai.find_in(&old), None);
        assert_eq!(ApiKey::Openai.find_in(&format!("export OPENAI_API_KEY='{OPENAI}'")).as_deref(), Some(OPENAI));
        assert_eq!(ApiKey::Anthropic.find_in(&format!("MY_KEY={FAKE}")).as_deref(), Some(FAKE));
    }

    #[test]
    fn new_keys_have_their_own_shape_and_entry() {
        assert_eq!(ApiKey::Openai.check(&format!(" {OPENAI} ")).unwrap(), OPENAI);
        assert!(ApiKey::Openai.check(FAKE).is_err());
        assert_eq!(ApiKey::Mathpix.check(MATHPIX).unwrap(), MATHPIX);
        assert!(ApiKey::Mathpix.check("no-colon-here-0123456789").is_err());
        assert!(ApiKey::Mathpix.check("ab:short").is_err());
        assert!(!ApiKey::Mathpix.check("app:secret value!").unwrap_err().contains("secret"));
        let accounts: std::collections::HashSet<_> = ApiKey::ALL.iter().map(|k| k.account()).collect();
        assert_eq!(accounts.len(), ApiKey::ALL.len());
        assert_eq!((ApiKey::Openai.account(), ApiKey::Mathpix.account()), ("openai-api-key", "mathpix-api-key"));
    }

    #[test]
    fn google_key_has_its_own_shape() {
        const GOOGLE: &str = "AIzaSyA0123456789abcdefABCDEF012345678";
        assert_eq!(ApiKey::Google.check(&format!(" {GOOGLE} ")).unwrap(), GOOGLE);
        assert!(ApiKey::Google.check(OPENAI).is_err());
        assert!(ApiKey::Deepseek.check(GOOGLE).is_err());
        assert_eq!(ApiKey::Google.find_in(&format!("GEMINI_API_KEY={GOOGLE}\nopenai={OPENAI}\n")).as_deref(), Some(GOOGLE));
        assert_eq!(ApiKey::Google.find_in(&format!("{GOOGLE}\n")).as_deref(), Some(GOOGLE));
        // 2026 年起新建的 Key 是 AQ. 开头
        const NEW: &str = "AQ.Ab8RN6Kq0123456789abcdefABCDEF0123456789abcdefgh";
        assert_eq!(ApiKey::Google.check(NEW).unwrap(), NEW);
        assert_eq!(ApiKey::Google.find_in(&format!("google={NEW}\n")).as_deref(), Some(NEW));
        assert!(ApiKey::Google.check("AQ.short").is_err() && ApiKey::Google.check("AQ.Ab8RN6Kq0123456789abcdef ABCDEF0123456789abcdefgh").is_err());
    }

    #[test]
    fn memory_place_per_key() {
        let s = Secret { kind: ApiKey::Mathpix, place: Place::Memory, memory: Mutex::new(None) };
        assert!(s.save(FAKE).is_err());
        s.save(MATHPIX).unwrap();
        assert_eq!(s.load().unwrap().as_deref(), Some(MATHPIX));
    }

    use vault::Raw as _;

    /// 内存里的假钥匙串：每个条目各自能设成「拒绝」，记下读了几次（每读一次 = 真钥匙串上可能弹一次框）
    #[derive(Default)]
    struct Fake {
        items: Mutex<Vec<(String, Vec<u8>)>>,
        denied: Mutex<Vec<String>>,
        reads: Mutex<usize>,
    }
    impl vault::Raw for Fake {
        fn read(&self, account: &str) -> Result<Option<Vec<u8>>, String> {
            *self.reads.lock().unwrap() += 1;
            if self.denied.lock().unwrap().iter().any(|a| a == account) {
                return Err("denied".into());
            }
            Ok(self.items.lock().unwrap().iter().find(|(a, _)| a == account).map(|(_, d)| d.clone()))
        }
        fn accounts(&self) -> Vec<String> {
            self.items.lock().unwrap().iter().map(|(a, _)| a.clone()).collect()
        }
        fn write(&self, account: &str, data: &[u8]) -> Result<(), String> {
            let mut items = self.items.lock().unwrap();
            items.retain(|(a, _)| a != account);
            items.push((account.to_string(), data.to_vec()));
            Ok(())
        }
    }

    #[test]
    fn old_items_move_into_one_and_later_reads_are_one() {
        let fake = Fake::default();
        fake.write("anthropic-api-key", FAKE.as_bytes()).unwrap();
        fake.write("deepseek-api-key", format!(" {DEEPSEEK}\n").as_bytes()).unwrap();
        fake.write("mathpix-api-key", MATHPIX.as_bytes()).unwrap();
        // Mathpix 那一条这次被拒：留着旧条目，下次再搬
        fake.denied.lock().unwrap().push("mathpix-api-key".into());
        let v = vault::Vault::new(fake);
        v.warm();
        assert_eq!(v.load("anthropic-api-key").unwrap().as_deref(), Some(FAKE));
        assert_eq!(v.load("deepseek-api-key").unwrap().as_deref(), Some(DEEPSEEK));
        assert_eq!(v.load("mathpix-api-key").unwrap(), None);
        // 读过一次就放在内存里：再取、再取都不再碰钥匙串
        let reads = *v_reads(&v);
        assert_eq!(v.load("anthropic-api-key").unwrap().as_deref(), Some(FAKE));
        assert_eq!(*v_reads(&v), reads);
        // 下次打开（新的 Vault，同一个钥匙串）：上次拒了的那条这次允许了，补搬进来；搬过的旧条目不再读（每读一次可能问一次）
        let fake = std::mem::take(&mut *v.raw_for_test().items.lock().unwrap());
        let again = vault::Vault::new(Fake { items: Mutex::new(fake), ..Fake::default() });
        assert_eq!(again.load("mathpix-api-key").unwrap().as_deref(), Some(MATHPIX));
        assert_eq!(again.load("anthropic-api-key").unwrap().as_deref(), Some(FAKE));
        assert_eq!(*again.raw_for_test().reads.lock().unwrap(), 2, "只读了新条目和上次没搬成的那一条");
        // 再下次：只读新条目一次
        let fake = std::mem::take(&mut *again.raw_for_test().items.lock().unwrap());
        let third = vault::Vault::new(Fake { items: Mutex::new(fake), ..Fake::default() });
        third.warm();
        assert_eq!(third.load("deepseek-api-key").unwrap().as_deref(), Some(DEEPSEEK));
        assert_eq!(*third.raw_for_test().reads.lock().unwrap(), 1, "每次打开只读一次");
        // 清掉的密钥不会从旧条目里又搬回来
        third.delete("deepseek-api-key").unwrap();
        let fake = std::mem::take(&mut *third.raw_for_test().items.lock().unwrap());
        let fourth = vault::Vault::new(Fake { items: Mutex::new(fake), ..Fake::default() });
        assert_eq!(fourth.load("deepseek-api-key").unwrap(), None);
        assert_eq!(fourth.load(vault::MOVED).unwrap(), None);
    }

    fn v_reads(v: &vault::Vault<Fake>) -> std::sync::MutexGuard<'_, usize> {
        v.raw_for_test().reads.lock().unwrap()
    }

    #[test]
    fn the_cache_is_ready_once_read_and_always_outside_the_keychain() {
        let fake = Fake::default();
        fake.write(vault::ITEM, br#"{"openalex-api-key":"oa"}"#).unwrap();
        let v = vault::Vault::new(fake);
        assert!(!v.ready());
        v.warm();
        assert!(v.ready());
        assert_eq!(v.cached("openalex-api-key").as_deref(), Some("oa"));
        // 测试、开发版不是钥匙串模式：一直算读完
        assert!(cache_ready());
    }

    #[test]
    fn one_item_holds_every_key_and_saves_rewrite_it() {
        let v = vault::Vault::new(Fake::default());
        assert_eq!(v.load("openai-api-key").unwrap(), None);
        v.save("openai-api-key", "sk-proj-x").unwrap();
        v.save("aliyun-api-key", "sk-aliyun").unwrap();
        v.delete("openai-api-key").unwrap();
        let items = v.raw_for_test().items.lock().unwrap().clone();
        assert_eq!(items.len(), 1, "只有一个条目");
        assert_eq!(items[0].0, vault::ITEM);
        let m: std::collections::HashMap<String, String> = serde_json::from_slice(&items[0].1).unwrap();
        assert_eq!(m.get("aliyun-api-key").map(String::as_str), Some("sk-aliyun"));
        assert!(!m.contains_key("openai-api-key"));
    }

    #[test]
    fn retired_keys_leave_the_item_once_and_never_come_back() {
        let fake = Fake::default();
        // 1.3.5 以前一把一个的旧条目也在：搬过来的去掉以后不再搬回来
        fake.write("kimi-api-key", b"old").unwrap();
        fake.write(vault::ITEM, br#"{"aliyun-api-key":"a","openrouter-api-key":"o"}"#).unwrap();
        let v = vault::Vault::new(fake);
        v.forget(&RETIRED).unwrap();
        assert!(!v.ready(), "还没读过就不碰钥匙串");
        v.warm();
        v.forget(&RETIRED).unwrap();
        let item = || v.raw_for_test().items.lock().unwrap().iter().find(|x| x.0 == vault::ITEM).unwrap().1.clone();
        let m: std::collections::HashMap<String, String> = serde_json::from_slice(&item()).unwrap();
        assert_eq!(m.get("aliyun-api-key").map(String::as_str), Some("a"));
        assert!(RETIRED.iter().all(|a| !m.contains_key(*a)));
        let again = vault::Vault::new(Fake::default());
        again.raw_for_test().write("kimi-api-key", b"old").unwrap();
        again.raw_for_test().write(vault::ITEM, &item()).unwrap();
        assert_eq!(again.load("kimi-api-key").unwrap(), None);
    }

    #[test]
    fn keys_of_retired_services_in_the_file_are_never_taken_for_another() {
        let sk = "sk-0123456789abcdef0123456789abcdef";
        for name in ["OPENROUTER_API_KEY", "kimi", "MOONSHOT_API_KEY", "stepfun"] {
            assert_eq!(ApiKey::Deepseek.find_in(&format!("{name}={sk}")), None, "{name}");
            assert_eq!(ApiKey::Deepseek.find_in(&format!("{name}={sk}\ndeepseek={sk}x")).as_deref(), Some(format!("{sk}x").as_str()));
        }
        assert_eq!(ApiKey::Deepseek.find_in(&format!("KEY={sk}")).as_deref(), Some(sk));
    }

    #[test]
    fn saving_while_retired_keys_are_cleared_loses_nothing() {
        for _ in 0..20 {
            let fake = Fake::default();
            fake.write(vault::ITEM, br#"{"kimi-api-key":"old"}"#).unwrap();
            let v = vault::Vault::new(fake);
            v.warm();
            std::thread::scope(|s| {
                s.spawn(|| v.forget(&RETIRED).unwrap());
                for i in 0..8 {
                    let v = &v;
                    s.spawn(move || v.save(&format!("k{i}"), "x").unwrap());
                }
            });
            assert!((0..8).all(|i| v.cached(&format!("k{i}")).is_some()) && v.cached("kimi-api-key").is_none());
        }
    }

    #[test]
    fn a_refused_read_is_retried_and_saving_refuses_to_overwrite() {
        let fake = Fake::default();
        fake.write(vault::ITEM, br#"{"anthropic-api-key":"k"}"#).unwrap();
        fake.denied.lock().unwrap().push(vault::ITEM.into());
        let v = vault::Vault::new(fake);
        v.warm();
        assert!(v.load("anthropic-api-key").is_err());
        // 拒了：不能拿空的一份盖掉钥匙串里的
        assert!(v.save("aliyun-api-key", "x").is_err());
        v.raw_for_test().denied.lock().unwrap().clear();
        assert_eq!(v.load("anthropic-api-key").unwrap().as_deref(), Some("k"));
    }

    #[test]
    fn vault_cached_never_touches_keychain_before_load_or_after_denial() {
        let fake = Fake::default();
        fake.write(vault::ITEM, br#"{"openalex-api-key":"oa-secret-123456"}"#).unwrap();
        fake.denied.lock().unwrap().push(vault::ITEM.into());
        let v = vault::Vault::new(fake);
        // 没读过之前：cached 返回 None 且绝不读钥匙串；这时还算「没读完」（后台别当没交密钥）
        assert_eq!(v.cached("openalex-api-key"), None);
        assert!(!v.ready());
        assert_eq!(*v_reads(&v), 0, "NotYet 时 cached 不能碰钥匙串");
        // 启动 warm 被拒后：状态为 Failed，cached 仍返回 None 且绝不再读钥匙串
        v.warm();
        let reads_after_warm = *v_reads(&v);
        assert_eq!(reads_after_warm, 1);
        assert!(v.ready(), "被拒也算读完：取不到就是取不到");
        assert_eq!(v.cached("openalex-api-key"), None);
        assert_eq!(v.cached("openalex-api-key"), None);
        assert_eq!(*v_reads(&v), reads_after_warm, "Failed 后 cached 不能重试读钥匙串");
        // 用户主动允许后：cached 直接读内存，不再碰钥匙串
        v.raw_for_test().denied.lock().unwrap().clear();
        assert_eq!(v.load("openalex-api-key").unwrap().as_deref(), Some("oa-secret-123456"));
        let reads_after_ok = *v_reads(&v);
        assert_eq!(v.cached("openalex-api-key").as_deref(), Some("oa-secret-123456"));
        assert_eq!(v.cached(vault::MOVED), None);
        assert_eq!(*v_reads(&v), reads_after_ok);
    }

    #[test]
    fn web_keys_check_and_find_in() {
        const PARALLEL: &str = "par_0123456789abcdefABCDEF";
        const QIANFAN: &str = "bce-v3/ALTAK-0123456789abcdef/0123456789abcdef";
        const OPENALEX: &str = "oa_0123456789abcdefABCDEF";

        assert_eq!(ApiKey::Parallel.check(&format!(" {PARALLEL}\n")).unwrap(), PARALLEL);
        assert!(ApiKey::Parallel.check("too-short").is_err());
        assert!(ApiKey::Parallel.check("par/slash-not-allowed-1234").is_err());
        assert!(!ApiKey::Parallel.check("par secret value!").unwrap_err().contains("secret"));

        assert_eq!(ApiKey::Qianfan.check(&format!(" {QIANFAN} ")).unwrap(), QIANFAN);
        assert!(ApiKey::Qianfan.check("ALTAK-missing-prefix-0123456789").is_err(), "千帆必须以 bce-v3/ 开头");
        assert!(ApiKey::Qianfan.check("bce-v3/short").is_err());
        assert!(!ApiKey::Qianfan.check("bce-v3/secret value!").unwrap_err().contains("secret"));

        assert_eq!(ApiKey::Openalex.check(&format!(" {OPENALEX} ")).unwrap(), OPENALEX);
        assert!(ApiKey::Openalex.check("short").is_err());
        assert!(!ApiKey::Openalex.check("oa secret value!").unwrap_err().contains("secret"));

        let text = format!(
            "PARALLEL_API_KEY={PARALLEL}\nQIANFAN_API_KEY=\"{QIANFAN}\"\nopenalex='{OPENALEX}'\n"
        );
        assert_eq!(ApiKey::Parallel.find_in(&text).as_deref(), Some(PARALLEL));
        assert_eq!(ApiKey::Qianfan.find_in(&text).as_deref(), Some(QIANFAN));
        assert_eq!(ApiKey::Openalex.find_in(&text).as_deref(), Some(OPENALEX));
        // 别名也认（baidu / appbuilder）
        assert_eq!(ApiKey::Qianfan.find_in(&format!("BAIDU_API_KEY={QIANFAN}\n")).as_deref(), Some(QIANFAN));
        // 必须写名字，不写名字的行不认
        assert_eq!(ApiKey::Parallel.find_in(PARALLEL), None);
        assert_eq!(ApiKey::Qianfan.find_in(QIANFAN), None);
        assert_eq!(ApiKey::Openalex.find_in(OPENALEX), None);

        // Secret::load_cached：内存模式读内存、钥匙串模式不碰钥匙串、文件模式实查文件里有没有这一把
        let mem = Secret { kind: ApiKey::Openalex, place: Place::Memory, memory: Mutex::new(None) };
        assert_eq!(mem.load_cached(), None);
        mem.save(OPENALEX).unwrap();
        assert_eq!(mem.load_cached().as_deref(), Some(OPENALEX));

        let kc = Secret { kind: ApiKey::Openalex, place: Place::Keychain, memory: Mutex::new(None) };
        assert_eq!(kc.load_cached(), None);

        let dir = crate::db::tests::temp_dir("secret-key-file");
        let file = dir.join("keys.env");
        std::fs::write(&file, format!("DEEPSEEK_API_KEY={DEEPSEEK}\n")).unwrap();
        assert_eq!(find_in_file(ApiKey::Openalex, file.as_os_str()), None, "文件里没有 OpenAlex 密钥时应返回 None");
        std::fs::write(&file, format!("DEEPSEEK_API_KEY={DEEPSEEK}\nOPENALEX_API_KEY={OPENALEX}\n")).unwrap();
        assert_eq!(find_in_file(ApiKey::Openalex, file.as_os_str()).as_deref(), Some(OPENALEX));
    }
}

