---
name: pith-empirical
description: "站主做实证研究、跑数据分析、要把算出来的数字写进论文或报告时用。从研究设计到 metrics.json、稿子里的占位符、核对。"
title: 做实证研究
icon: chart
---

# 做实证研究

论文里的每个数字都从脚本来：脚本算出来写进 `outputs/metrics.json`，稿子里只写占位符，排版时填。数据变了重跑、重排，不逐处改。

脚本由 Claude Code、Codex 这类能跑命令的 Agent 在项目文件夹里跑。Pith 的对话跑不了脚本：在那里可以写设计、写稿、核对、排版，要重算就告诉站主去哪边跑哪条命令，不自己估数。

## 先写设计

动手分析前，把研究问题、数据来源、样本怎么取舍、变量怎么定义、用什么方法、怎样算支持或不支持假设，写进 `docs/decisions/NNNN-<题目>.md`。看过结果以后再改设计的，另写一篇说明改了什么、为什么。

## 数据和脚本

- `data/` 是原始数据，只读；清洗后的另存到 `outputs/`。每份的来历写进 `data/README.md`。
- 清洗和分析的脚本放 `scripts/`，从原始数据起能整套重跑；随机种子写死。运行顺序和命令写进 `scripts/README.md`，脚本一个一个跑。
- 删了多少样本、为什么删，也算成指标写出来。

## 写进 metrics.json

存成 `scripts/metrics.py`，各脚本都用它写，不手改 `metrics.json`：

```python
"""把指标写进 outputs/metrics.json。先逐个 metric()，脚本最后 save()。"""
import fcntl
import json
import math
import os
import re
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PATH = ROOT / "outputs" / "metrics.json"
KEY = re.compile(r"[a-z0-9][a-z0-9_]*(\.[a-z0-9][a-z0-9_]*)*")
FIELDS = {"format": str, "decimals": int, "unit": str, "label": str, "aliases": list, "kind": str, "simulated": bool}
_new = {}


def metric(key, value, **fields):
    """fields 见 FIELDS"""
    if not KEY.fullmatch(key):
        raise ValueError(f"键的写法不对：{key}")
    if key in _new:
        raise ValueError(f"键重复：{key}")
    value = value.item() if hasattr(value, "item") else value
    if isinstance(value, bool) or not isinstance(value, (int, float)) or not math.isfinite(value):
        raise ValueError(f"{key} 不是有限的数：{value!r}")
    for name, field in fields.items():
        if name not in FIELDS or type(field) is not FIELDS[name]:
            raise ValueError(f"{key} 的 {name} 写法不对：{field!r}")
    if fields.get("format", "number") not in ("number", "grouped", "percent", "p"):
        raise ValueError(f"{key} 的 format 只有 number、grouped、percent、p")
    is_p = fields.get("format") == "p"
    if not (1 if is_p else 0) <= fields.get("decimals", 1) <= 12:
        raise ValueError(f"{key} 的 decimals 要在 0 到 12 之间，p 值至少 1")
    if is_p and not 0 <= value <= 1:
        raise ValueError(f"{key} 是 p 值，要在 0 到 1 之间：{value!r}")
    if any(type(alias) is not str for alias in fields.get("aliases", [])):
        raise ValueError(f"{key} 的 aliases 里只能是文字")
    if not fields.get("unit", "").isprintable():
        raise ValueError(f"{key} 的 unit 要是一行文字")
    _new[key] = {"value": value, **fields}


def _script():
    """这个脚本相对 scripts/ 的路径：不同文件夹里的 run.py 分得开"""
    path = Path(sys.argv[0]).resolve()
    folder = ROOT / "scripts"
    return path.relative_to(folder).as_posix() if folder in path.parents else path.name


def save(path=PATH, was=None):
    """换掉这个脚本上次写的键，别的脚本写的不动。脚本改过名：第一次写 save(was="旧名.py")，跑完去掉。"""
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    folder = os.open(path.parent, os.O_RDONLY)
    try:
        # 几个脚本同时写：排队，不互相盖
        fcntl.flock(folder, fcntl.LOCK_EX)
        _merge(path, _script(), was)
    finally:
        os.close(folder)
    _new.clear()


def _merge(path, source, was):
    data = json.loads(path.read_text("utf-8-sig")) if path.exists() else {"schema": 1, "metrics": {}}
    sources = {v.get("source") for v in data["metrics"].values()}
    if was and {source, was} <= sources:
        raise ValueError(f"{source} 和 {was} 都写过指标：去掉 was，或先跑占着旧名字的那个脚本")
    kept = {k: v for k, v in data["metrics"].items() if v.get("source") not in (source, was or source)}
    taken = sorted(kept.keys() & _new.keys())
    if taken:
        raise ValueError(f"别的脚本写过这些键（脚本改了名用 save(was=...)）：{', '.join(taken)}")
    kept.update((k, {**v, "source": source}) for k, v in _new.items())
    data["metrics"] = dict(sorted(kept.items()))
    handle, temp = tempfile.mkstemp(dir=path.parent, prefix=".metrics-")
    try:
        with os.fdopen(handle, "w", encoding="utf-8") as file:
            json.dump(data, file, ensure_ascii=False, indent=2, allow_nan=False)
            file.write("\n")
            file.flush()
            os.fsync(file.fileno())
        os.chmod(temp, 0o644)
        os.replace(temp, path)
    except BaseException:
        os.unlink(temp)
        raise
```

用的时候：

```python
from metrics import metric, save

metric("jobs.rate", rate, format="percent", decimals=1, label="失业率", aliases=["失业人口占比"])
metric("reg.edu.p", p, format="p", label="教育年限的 p 值")
save()
```

| 字段 | 写什么 |
| --- | --- |
| 键 | 小写英文、数字、下划线，点分，如 `reg.edu.se` |
| `value` | 算出来的原值，不先舍入；百分数写比例（0.053） |
| `format` | `number`（默认）、`grouped`（千分位）、`percent`（乘 100 加 `%`）、`p`（p 值） |
| `decimals` | 留几位小数；不写就照原值，p 值默认 3 位 |
| `unit` | 接在数后面，要空格自己写，如 `" 元"` |
| `label`、`aliases` | 稿子里怎么叫它。核对靠这个认，写全、写得和别的指标分得开 |
| `simulated` | 模拟数据写 `true` |

要「5.23 万元」这种写法，就在脚本里除以一万，`unit` 写 `"万元"`。舍入、单位都在这里定，占位符里改不了。

## 写进稿子

`大纲.md` 的 YAML 头写 `数据`：项目在 Studio 里写 Studio 相对路径（`数据: Projects/youth-jobs/outputs/metrics.json`）；在别处的，先在 Pith 里加成项目，再写完整路径或 `~/…`。

- `{{m:键}}`：带单位。`失业率为 {{m:jobs.rate}}` 排成「失业率为 5.3%」。
- `{{m:键|值}}`：只要数，给表头写了单位的表格用。
- p 值写 `p {{m:reg.edu.p}}`，排成「p = 0.023」或「p < 0.001」。

```markdown
| 变量 | 系数 | 标准误 | p |
| --- | --- | --- | --- |
| 教育年限 | {{m:reg.edu.b|值}} | {{m:reg.edu.se|值}} | {{m:reg.edu.p|值}} |
```

正文、标题、表格、图题里都填；代码、公式、网址里不填。文献里别人的数字照抄原文、带引用，不写占位符。

## 核对

写完和每次重跑以后调 `pith_report_check`：

- 该绑没绑：换成它给的占位符。没给的看它说的原因：单位差了数量级（数据是元、表头是亿元）先改脚本里的单位，正负号反着的改写句子。
- 抄错、张冠李戴：先看脚本和数据谁对，再改稿子。
- 旧数据：重新排版。
- 验收后变过：数据不是站主验收过的那份了，重新核对，请站主重新验收。

第一句说的是核得怎么样：「没核」「没核全」都不算通过，把没核的几个数告诉站主。

站主看过这份数据、认可了，把结果里的 `sha256` 写进 `大纲.md` 的 YAML 头：`验收: <64 位>`。以后数据一变就会报。没有站主点头不写、不改这一行。

它宁可少报，没报不等于都对。数字不对就改数据或脚本再重跑，不改 Word、不在正文里手改。数字变了，正文里的「上升」「显著」这些话也要重看。

## 模拟数据

真数据没到手时可以用模拟的把流程跑通：文件名写明是模拟的，指标写 `simulated=True`。带这个标记的键排不进报告，真数据来了重跑再写结论。模拟数据不能当实证结果写，也不为了凑结论改数据。方法本身就是模拟（如蒙特卡洛）的结果不标，正文写明是模拟得到的。

成稿、引文、排版照 `pith-thesis` 或 `pith-survey`。
