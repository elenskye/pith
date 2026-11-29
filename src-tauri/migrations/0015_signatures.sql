-- 1.2.0 第 5 期：签名存在 Pith 里能再用（decisions/0042）。一个签名一行：
-- kind = text（打的字：{"text","fontFamily"}）/ draw（手写：{"strokes":[[{x,y}…]…],"width","height","thickness"}）/
-- image（图片：{"dataUrl":"data:image/png;base64,…"}）。放进 PDF 时交给 engine-pdf 套件的 insertSignature。
-- 只建表（transfer/tests.rs 的 migrations_only_add）。

CREATE TABLE signatures (
  id         INTEGER PRIMARY KEY,
  kind       TEXT NOT NULL CHECK (kind IN ('text', 'draw', 'image')),
  data       TEXT NOT NULL,
  created_at TEXT NOT NULL,
  used_at    TEXT
) STRICT;
