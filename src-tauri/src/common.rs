//! 各模块共用的小工具：嵌套事务、对外稳定 ID（ULID）、错误转换、只取一列整数的查询。

use rusqlite::Connection;

pub fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// 拿着 `flock` 的文件，丢掉时明确解锁。只关文件不够：别的线程正起着子进程（git）时，子进程在 `exec` 之前
/// 还有一份描述符，锁没真放开，紧接着「拿不到就不等」的那一方会误以为有人在写
pub(crate) struct Flocked(pub(crate) std::fs::File);

impl Drop for Flocked {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// 只取一列整数的查询（不带参数）
pub fn ids(c: &Connection, sql: &str) -> Result<Vec<i64>, String> {
    let mut st = c.prepare(sql).map_err(err)?;
    st.query_map([], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

/// 可嵌套的事务（SAVEPOINT）：模块函数互相调用、在导入的大事务里运行时，普通 BEGIN 会失败。
/// 没有 commit 就在离开作用域时回滚。
pub struct Tx<'c> {
    conn: &'c Connection,
    outermost: bool,
    open: bool,
}

impl<'c> Tx<'c> {
    pub fn begin(conn: &'c Connection) -> Result<Self, String> {
        let outermost = conn.is_autocommit();
        conn.execute_batch("SAVEPOINT rl_tx").map_err(err)?;
        Ok(Tx { conn, outermost, open: true })
    }

    pub fn commit(mut self) -> Result<(), String> {
        self.conn.execute_batch("RELEASE rl_tx").map_err(err)?;
        self.open = false;
        Ok(())
    }
}

impl std::ops::Deref for Tx<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        self.conn
    }
}

impl Drop for Tx<'_> {
    fn drop(&mut self) {
        if self.open {
            let sql = if self.outermost { "ROLLBACK" } else { "ROLLBACK TO rl_tx; RELEASE rl_tx" };
            let _ = self.conn.execute_batch(sql);
        }
    }
}

const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// ULID：48 位毫秒时间戳 + 80 位随机数，Crockford Base32 共 26 位。按时间可排序。
/// 用作 items / collections / attachments / notes / annotations 的 `uid`（Word 引文、整库导出只认它）。
pub fn new_uid() -> Result<String, String> {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(err)?.as_millis() as u64;
    let mut rand = [0u8; 10];
    getrandom::fill(&mut rand).map_err(|e| format!("无法生成随机 ID：{e}"))?;
    Ok(encode_ulid(ms, rand))
}

/// 像不像一个 uid：26 位、都在 Crockford 的字母表里（外面读进来的，比如文件夹里的 `.pith/project.json`，先过这一道）
pub fn is_uid(s: &str) -> bool {
    s.len() == 26 && s.bytes().all(|b| CROCKFORD.contains(&b))
}

pub(crate) fn uid_millis(s: &str) -> Option<u64> {
    if !is_uid(s) || s.as_bytes()[0] > b'7' {
        return None;
    }
    s.bytes().take(10).try_fold(0u64, |n, b| Some(n * 32 + CROCKFORD.iter().position(|&x| x == b)? as u64))
}

fn encode_ulid(ms: u64, rand: [u8; 10]) -> String {
    let mut v: u128 = (ms as u128 & ((1 << 48) - 1)) << 80;
    for (i, b) in rand.iter().enumerate() {
        v |= (*b as u128) << (8 * (9 - i));
    }
    (0..26).rev().map(|i| CROCKFORD[((v >> (5 * i)) & 31) as usize] as char).collect()
}

/// 标准 base64（也认 URL 安全的 `-`、`_`）；忽略空白
pub(crate) fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        } as u32)
    };
    let clean: Vec<u8> = s.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let body = clean.strip_suffix(b"==").or_else(|| clean.strip_suffix(b"=")).unwrap_or(&clean);
    let mut out = Vec::with_capacity(body.len() * 3 / 4);
    for chunk in body.chunks(4) {
        let mut n = 0u32;
        for (i, b) in chunk.iter().enumerate() {
            n |= val(*b)? << (18 - 6 * i);
        }
        let bytes = n.to_be_bytes();
        out.extend_from_slice(&bytes[1..chunk.len()]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trips() {
        for sample in [&b""[..], b"a", b"ab", b"abc", b"\x00\xff\x10PDF-1.7 \xe4\xb8\xad"] {
            assert_eq!(base64_decode(&crate::gateway::images::encode(sample)).unwrap(), sample);
        }
        assert!(base64_decode("not*base64").is_none());
    }

    #[test]
    fn ulid_shape_and_order() {
        assert_eq!(encode_ulid(0, [0; 10]), "00000000000000000000000000");
        assert_eq!(encode_ulid((1 << 48) - 1, [255; 10]), "7ZZZZZZZZZZZZZZZZZZZZZZZZZ");
        let a = encode_ulid(1_794_000_000_000, [9; 10]);
        let b = encode_ulid(1_794_000_000_001, [0; 10]);
        assert!(a < b, "时间靠后的 ID 排序靠后");
        let u = new_uid().unwrap();
        assert_eq!(u.len(), 26);
        assert!(u.bytes().all(|c| CROCKFORD.contains(&c)));
        assert_ne!(new_uid().unwrap(), u);
    }

    #[test]
    fn tx_rolls_back_unless_committed() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE t (x INTEGER) STRICT").unwrap();
        {
            let tx = Tx::begin(&c).unwrap();
            tx.execute("INSERT INTO t VALUES (1)", []).unwrap();
        }
        {
            let outer = Tx::begin(&c).unwrap();
            outer.execute("INSERT INTO t VALUES (2)", []).unwrap();
            {
                let inner = Tx::begin(&outer).unwrap();
                inner.execute("INSERT INTO t VALUES (3)", []).unwrap();
                inner.commit().unwrap();
            }
            outer.commit().unwrap();
        }
        let n: i64 = c.query_row("SELECT COUNT(*) FROM t", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 2);
    }
}
