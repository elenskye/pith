//! 紧凑写回 JSON，保留键顺序、重复键和原始字面量。

use std::fmt::Write as _;

#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    decoded: Option<String>,
    raw: Option<String>,
}

impl From<String> for Text {
    fn from(decoded: String) -> Self {
        Self {
            decoded: Some(decoded),
            raw: None,
        }
    }
}

impl From<&str> for Text {
    fn from(decoded: &str) -> Self {
        decoded.to_string().into()
    }
}

impl Text {
    pub(super) fn as_str(&self) -> Option<&str> {
        self.decoded.as_deref()
    }

    fn write(&self, out: &mut String) {
        if let Some(raw) = &self.raw {
            out.push_str(raw);
        } else if let Some(text) = self.as_str() {
            out.push_str(&serde_json::to_string(text).expect("字符串可写成 JSON"));
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(String),
    Str(Text),
    Arr(Vec<Json>),
    Obj(Vec<(Text, Json)>),
}

impl Json {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut p = Parser { rest: text };
        p.value(0)
            .filter(|_| p.trim().is_empty())
            .ok_or_else(|| "导图的 JSON 无效或嵌套太深。".into())
    }

    pub fn dump(&self) -> String {
        let mut out = String::new();
        self.write(&mut out);
        out
    }

    fn write(&self, out: &mut String) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(b) => write!(out, "{b}").expect("写入字符串"),
            Self::Num(n) => out.push_str(n),
            Self::Str(s) => s.write(out),
            Self::Arr(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    item.write(out);
                }
                out.push(']');
            }
            Self::Obj(items) => {
                out.push('{');
                for (i, (key, item)) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    key.write(out);
                    out.push(':');
                    item.write(out);
                }
                out.push('}');
            }
        }
    }

    pub fn obj() -> Self {
        Self::Obj(Vec::new())
    }

    pub fn str(s: impl Into<String>) -> Self {
        Self::Str(s.into().into())
    }

    /// 读写最后一个同名键，和前端 JSON.parse 一致。
    pub fn get(&self, key: &str) -> Option<&Self> {
        self.as_obj()?
            .iter()
            .rev()
            .find(|(k, _)| k.as_str() == Some(key))
            .map(|(_, v)| v)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Self> {
        let Self::Obj(items) = self else { return None };
        items
            .iter_mut()
            .rev()
            .find(|(k, _)| k.as_str() == Some(key))
            .map(|(_, v)| v)
    }

    pub fn set(&mut self, key: &str, value: Self) {
        if let Some(old) = self.get_mut(key) {
            if value.as_str().is_none() || old.as_str() != value.as_str() {
                *old = value;
            }
        } else if let Self::Obj(items) = self {
            items.push((key.into(), value));
        }
    }

    pub fn remove(&mut self, key: &str) -> Option<Self> {
        let Self::Obj(items) = self else { return None };
        let i = items.iter().rposition(|(k, _)| k.as_str() == Some(key))?;
        let value = items.remove(i).1;
        items.retain(|(k, _)| k.as_str() != Some(key));
        Some(value)
    }

    pub fn entry_obj(&mut self, key: &str) -> &mut Self {
        if !matches!(self.get(key), Some(Self::Obj(_))) {
            self.set(key, Self::obj());
        }
        self.get_mut(key).expect("刚放进去")
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => s.as_str(),
            _ => None,
        }
    }

    pub fn as_obj(&self) -> Option<&[(Text, Self)]> {
        match self {
            Self::Obj(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_arr(&self) -> Option<&Vec<Self>> {
        match self {
            Self::Arr(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_arr_mut(&mut self) -> Option<&mut Vec<Self>> {
        match self {
            Self::Arr(items) => Some(items),
            _ => None,
        }
    }

    pub fn is_empty_obj(&self) -> bool {
        self.as_obj().is_some_and(<[_]>::is_empty)
    }

    pub fn from_value(v: &serde_json::Value) -> Self {
        use serde_json::Value;
        match v {
            Value::Null => Self::Null,
            Value::Bool(b) => Self::Bool(*b),
            Value::Number(n) => Self::Num(n.to_string()),
            Value::String(s) => Self::str(s),
            Value::Array(a) => Self::Arr(a.iter().map(Self::from_value).collect()),
            Value::Object(o) => Self::Obj(
                o.iter()
                    .map(|(k, v)| (k.as_str().into(), Self::from_value(v)))
                    .collect(),
            ),
        }
    }

    /// 顶层字段或顶层对象的右括号位置，供 manifest 原位补项。
    pub fn object_end(text: &str, key: &str) -> Option<usize> {
        let mut p = Parser { rest: text };
        p.eat('{').then_some(())?;
        let mut inner = None;
        while !p.trim().starts_with('}') {
            let k = p.string()?;
            p.eat(':').then_some(())?;
            let v = p.value(1)?;
            if k.as_str() == Some(key) {
                inner = Some(v.as_obj().map(|_| text.len() - p.rest.len() - 1));
            }
            if !p.eat(',') {
                break;
            }
        }
        inner.unwrap_or_else(|| Some(text.len() - p.trim().len()))
    }
}

struct Parser<'a> {
    rest: &'a str,
}

impl<'a> Parser<'a> {
    fn trim(&mut self) -> &'a str {
        self.rest = self.rest.trim_start_matches([' ', '\t', '\n', '\r']);
        self.rest
    }

    fn eat(&mut self, c: char) -> bool {
        if let Some(rest) = self.trim().strip_prefix(c) {
            self.rest = rest;
            true
        } else {
            false
        }
    }

    fn string(&mut self) -> Option<Text> {
        let raw = self.trim();
        let mut bytes = raw.strip_prefix('"')?.bytes();
        let mut end = 1;
        while let Some(b) = bytes.next() {
            end += 1;
            match b {
                b'"' => {
                    self.rest = &raw[end..];
                    let token = &raw[..end];
                    return Some(if token.contains('\\') {
                        Text {
                            decoded: serde_json::from_str(token).ok(),
                            raw: Some(token.to_string()),
                        }
                    } else {
                        token[1..token.len() - 1].into()
                    });
                }
                b'\\' => {
                    end += 1;
                    match bytes.next()? {
                        b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => {}
                        b'u' => {
                            for _ in 0..4 {
                                if !bytes.next()?.is_ascii_hexdigit() {
                                    return None;
                                }
                            }
                            end += 4;
                        }
                        _ => return None,
                    }
                }
                0..=31 => return None,
                _ => {}
            }
        }
        None
    }

    fn number(&mut self) -> Option<Json> {
        let raw = self.rest;
        let mut s = raw.strip_prefix('-').unwrap_or(raw);
        if let Some(rest) = s.strip_prefix('0') {
            s = rest;
        } else {
            s = Self::digits(s)?;
        }
        if let Some(rest) = s.strip_prefix('.') {
            s = Self::digits(rest)?;
        }
        if let Some(rest) = s.strip_prefix(['e', 'E']) {
            s = Self::digits(rest.strip_prefix(['+', '-']).unwrap_or(rest))?;
        }
        self.rest = s;
        Some(Json::Num(raw[..raw.len() - s.len()].to_string()))
    }

    fn digits(s: &'a str) -> Option<&'a str> {
        let rest = s.trim_start_matches(|c: char| c.is_ascii_digit());
        (rest.len() < s.len()).then_some(rest)
    }

    fn value(&mut self, depth: usize) -> Option<Json> {
        // 一个主题层级最多占三层 JSON 容器。
        if depth > 640 {
            return None;
        }
        match *self.trim().as_bytes().first()? {
            b'"' => self.string().map(Json::Str),
            b'[' => {
                self.rest = &self.rest[1..];
                let mut items = Vec::new();
                if !self.eat(']') {
                    loop {
                        items.push(self.value(depth + 1)?);
                        if !self.eat(',') {
                            self.eat(']').then_some(())?;
                            break;
                        }
                    }
                }
                Some(Json::Arr(items))
            }
            b'{' => {
                self.rest = &self.rest[1..];
                let mut items = Vec::new();
                if !self.eat('}') {
                    loop {
                        let key = self.string()?;
                        self.eat(':').then_some(())?;
                        items.push((key, self.value(depth + 1)?));
                        if !self.eat(',') {
                            self.eat('}').then_some(())?;
                            break;
                        }
                    }
                }
                Some(Json::Obj(items))
            }
            b'-' | b'0'..=b'9' => self.number(),
            _ => {
                for (token, value) in [
                    ("null", Json::Null),
                    ("true", Json::Bool(true)),
                    ("false", Json::Bool(false)),
                ] {
                    if let Some(rest) = self.rest.strip_prefix(token) {
                        self.rest = rest;
                        return Some(value);
                    }
                }
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_keeps_key_order_and_numbers() {
        let raw =
            r#"[{"z":1,"a":[1.5,-2,112.74167444535209,1e-7,"x\"y\n"],"m":{"b":null,"a":true}}]"#;
        let j = Json::parse(raw).unwrap();
        assert_eq!(
            j.dump(),
            r#"[{"z":1,"a":[1.5,-2,112.74167444535209,1e-7,"x\"y\n"],"m":{"b":null,"a":true}}]"#
        );
        let mut o = Json::parse(r#"{"b":1,"a":2}"#).unwrap();
        o.set("a", Json::str("x"));
        o.set("c", Json::Bool(false));
        assert_eq!(o.dump(), r#"{"b":1,"a":"x","c":false}"#);
        assert_eq!(o.remove("b"), Some(Json::Num("1".into())));
        assert_eq!(o.dump(), r#"{"a":"x","c":false}"#);
    }
}

#[cfg(test)]
#[test]
fn preserves_tokens_duplicates_and_huge_numbers() {
    let raw = r#" {"x":-0,"\u0078":1E+009,"s":"\uD834\uDD1E\/","huge":184467440737095516160000,"n":1e9999} "#;
    let mut parsed = Json::parse(raw).unwrap();
    assert_eq!(parsed.dump(), raw.trim());
    assert_eq!(parsed.get("x").unwrap().dump(), "1E+009");
    parsed.set("x", Json::str("新"));
    assert_eq!(parsed.dump(), raw.trim().replace("1E+009", "\"新\""));
}
