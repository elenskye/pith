//! 这次连接的实情：认作哪一家、凭什么认的、哪些工具没给它开。写进 `initialize` 的 `instructions` 和 `_meta`；
//! 调没开的工具时照同样的说法退回。

use engine_core::tool::ToolSpec;
use serde_json::{Value, json};

use super::{By, Client, Family, Origin, access, engine, manifest};
use crate::AppState;

/// `_meta` 里的键（MCP 要求自定义的带反写域名前缀）
pub(crate) const META: &str = "com.elenskye.pith/connection";
const NAME_CHARS: usize = 60;
const PITH_PAGE: &str = "设置 › 工具 › Pith 工具";
const ENGINE_PAGE: &str = "设置 › 工具 › 引擎工具";

/// 这一家没开、站主打得开的一件
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Off {
    pub(super) name: String,
    pub(super) paid: bool,
    /// 引擎工具（在另一页开）
    pub(super) engine: bool,
}

impl Off {
    fn page(&self) -> &'static str {
        if self.engine { ENGINE_PAGE } else { PITH_PAGE }
    }
}

/// 报来的名字是外面给的：去掉控制字符、看不见的字符和反引号，空白并成一个，截短
pub(super) fn clean(name: &str) -> String {
    let hidden = |c: char| {
        c.is_control() || matches!(c, '`' | '\u{00AD}' | '\u{061C}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}' | '\u{E0000}'..='\u{E007F}')
    };
    let plain: String = name.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !hidden(*c)).collect();
    let plain = plain.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    crate::text::short(&plain, NAME_CHARS)
}

fn basis(client: &Client, origin: Origin) -> &'static str {
    match (client.by, origin) {
        (Some(By::Name), _) => "照报来的名字认的",
        (Some(By::Parent), _) => "名字认不出，照启动它的程序认的",
        (Some(By::Callback), _) => "照授权时的回调地址认的",
        (None, Origin::Local) => "报来的名字和启动它的程序都认不出",
        (None, Origin::Cloud) => "授权时的回调地址认不出",
    }
}

/// 没认出来的本机客户端怎么归对。云端照授权认，改名字没用
fn rename(client: &Client, origin: Origin) -> &'static str {
    if client.family == Family::Other && origin == Origin::Local {
        "把自己的产品名照实写进 `clientInfo.name`（如 chatgpt、codex、claude）重新连接，就会归对。"
    } else {
        ""
    }
}

pub(crate) struct Connection {
    client: Client,
    origin: Origin,
    off: Vec<Off>,
}

impl Connection {
    pub(super) fn of(state: &AppState, catalogs: &engine::Catalogs, client: &Client, origin: Origin) -> Result<Self, String> {
        let on = state.with_db(|c| access::enabled_tools(c, client.family))?;
        let mut off: Vec<Off> = manifest().iter().filter(|s| !on.iter().any(|o| o.name == s.name))
            .map(|s| Off { name: s.name.clone(), paid: access::paid(s), engine: false }).collect();
        if let Some(catalog) = catalogs.get(client.family) {
            off.extend(catalog.off.iter().cloned());
        }
        Ok(Self { client: client.clone(), origin, off })
    }

    fn place(&self) -> &'static str {
        match self.origin {
            Origin::Local => "本机",
            Origin::Cloud => "云端",
        }
    }

    /// 接在 `instructions` 后面的几行
    pub(super) fn text(&self) -> String {
        let name = clean(&self.client.name);
        let name = if name.is_empty() { "没报名字".into() } else { format!("名字 `{name}`") };
        let mut out = format!(
            "这次连接：认作「{}」（{}），{name}，{}，Pith {}。{}",
            self.client.family.label(), basis(&self.client, self.origin), self.place(), env!("CARGO_PKG_VERSION"), rename(&self.client, self.origin),
        );
        for (engine, title) in [(false, "Pith 工具"), (true, "引擎工具")] {
            let names: Vec<String> = self.off.iter().filter(|o| o.engine == engine)
                .map(|o| if o.paid { format!("{}（计费）", o.name) } else { o.name.clone() }).collect();
            if !names.is_empty() {
                out.push_str(&format!("\n没给「{}」开的{title}：{}。", self.client.family.label(), names.join("、")));
            }
        }
        if !self.off.is_empty() {
            out.push_str("\n要用没开的，请站主在 Pith「设置 › 工具」里给这一家打开。");
        }
        out
    }

    /// 同样的内容，给程序读
    pub(super) fn meta(&self) -> Value {
        json!({
            "family": self.client.family.slug(),
            "label": self.client.family.label(),
            "by": self.client.by.map(By::slug),
            "reported": clean(&self.client.name),
            "from": self.origin.slug(),
            "version": env!("CARGO_PKG_VERSION"),
            "disabled": self.off.iter().map(|o| json!({ "name": o.name, "paid": o.paid, "settings": o.page() })).collect::<Vec<_>>(),
        })
    }
}

/// 有这件工具、没给这一家开
pub(super) fn not_enabled(off: &Off, client: &Client, origin: Origin) -> String {
    let label = client.family.label();
    format!(
        "{}{} 没给「{label}」开。这次连接认作「{label}」（{}）。要用请站主在 Pith「{}」里给「{label}」打开。{}",
        off.name, if off.paid { "（计费）" } else { "" }, basis(client, origin), off.page(), rename(client, origin),
    )
}

pub(super) fn pith_off(spec: &ToolSpec) -> Off {
    Off { name: spec.name.clone(), paid: access::paid(spec), engine: false }
}

/// 名字写错了，不是没开
pub(super) fn unknown(name: &str) -> String {
    format!("没有「{}」这件工具，不是没开。照工具清单核对名字。", clean(name))
}
