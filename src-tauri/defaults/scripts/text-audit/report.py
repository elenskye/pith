"""把一份检测报告解析成统一的结构。各家的版式在 cnki.py（知网 PDF）、fanyu.py（学校 AIGC 系统 HTML）。"""

import os
import re

import cnki
import fanyu
from documents import AuditError, read, read_all
from overlap import character_table
from rounds import DAY, PLATFORMS, SCHEMA, Flat, Round, load_json, normalize, sha256, shaped

INTERFACE = 1

REPORT = {
    "command": str, "schema": int, "platform": str,
    "report": {"number": (str, None), "date": (str, None), "title?": (str, None), "sha256": str},
    "totals": dict,
    "chapters": [{"name": str}],
    "fragments": [{"id": int, "chapter": (str, None), "chars": int, "text": str, "cited": bool, "exact": bool,
                   "before?": (str, None), "after?": (str, None)}],
    "checks": [{"what": str, "ok": bool}],
}

HEAD = re.compile(r"---[ \t]*\n(.*?)^(?:---|\.\.\.)[ \t]*$", re.DOTALL | re.MULTILINE)
# 只认写在一行里的
TITLE = re.compile(r"""^["']?(题目|title|英文题目)["']?[ \t]*:[ \t]+(?:"([^"\n]+)"|'([^'\n]+)'|([^\s"'|>\[{&*!#].*?))[ \t]*(?:[ \t]#.*)?$""", re.MULTILINE)


def add_command(commands, positive):
    p = commands.add_parser("report", help="解析检测报告", description="把检测报告解析成统一的结构")
    p.add_argument("report", metavar="报告", help="知网「全文对照」PDF，或学校 AIGC 系统的 HTML 统计报告")
    draft = p.add_mutually_exclusive_group()
    draft.add_argument("--round", metavar="文件夹", help="轮次文件夹，拿里面的送检版认原文")
    draft.add_argument("--draft", nargs="+", metavar="稿件", help="没开过轮次的：送检稿的 Markdown 或 txt")
    p.add_argument("--save", action="store_true", help="存成轮次文件夹里的 report.json，只打印摘要")
    p.set_defaults(run=run)


def read_report(path, flat):
    if not os.path.isfile(path):
        raise AuditError(f"找不到报告：{path}")
    try:
        with open(path, "rb") as f:
            start = f.read(1024)
            data = start if start.startswith(b"%PDF") else start + f.read()
    except OSError as e:
        raise AuditError(f"读不了 {path}：{e.strerror}。")
    if start.startswith(b"%PDF"):
        found = cnki.parse(path, flat)
    elif path.lower().endswith((".html", ".htm")):
        for encoding in ("utf-8-sig", "gb18030"):
            try:
                found = fanyu.parse(data.decode(encoding))
                break
            except UnicodeDecodeError:
                continue
        else:
            raise AuditError(f"认不出 {path} 的文字编码。")
    else:
        raise AuditError(f"报告只收知网「全文对照」PDF 和学校 AIGC 系统的 HTML 统计报告：{path}")
    found["report"] = {"file": os.path.basename(path), "sha256": sha256(path), **found["report"]}
    return {"command": "report", "schema": SCHEMA, **found}


def load_report(path):
    """report 存下的结果，样子核过。"""
    found = load_json(path, "报告的解析结果")
    if not shaped(found, {"command": str, "schema": int}) or (found["command"], found["schema"]) != ("report", SCHEMA):
        raise AuditError(f"不是 report 存下的结果：{path}")
    if not shaped(found, REPORT) or not all(shaped(v, (int, float, None)) for v in found["totals"].values()) \
            or len({f["id"] for f in found["fragments"]}) < len(found["fragments"]):
        raise AuditError(f"report 的结果缺了东西或写坏了，重跑一遍 report --save：{path}")
    return found


def against_round(found, here):
    """报告不是这个平台的不收；检测日期、题目对不上的说一声。"""
    if found["platform"] != here.platform:
        name = PLATFORMS.get(found["platform"], found["platform"])
        raise AuditError(f"报告是{name}（{found['platform']}）的，这一轮开的是 {here.platform}，放错了文件夹。")
    notes = []
    day = (found["report"].get("date") or "")[:10]
    if DAY.match(day) and day != here.date:
        notes.append(f"报告的检测日期是 {day}，这一轮写的是 {here.date}。")
    mine = titles(here)
    if mine and found["report"].get("title"):
        table = character_table()
        said, *ours = (re.sub(r"[\W_]+", "", normalize(t, table)) for t in (found["report"]["title"], *mine))
        # 送检时常不填副标题，长题目在报告里会折行：一个是另一个的一截就算一样
        if said and all(ours) and not any(said in t or t in said for t in ours):
            notes.append(f"报告上的题目和稿子的「{mine[0]}」不一样，先看看是不是拿错了报告。")
    return notes


def titles(here):
    """提交稿的大纲里写的题目，中文的在前；没有大纲、没写的是空的。"""
    home = os.path.dirname(os.path.abspath(here.folder))
    path = os.path.join(os.path.dirname(home), "大纲.md")
    if os.path.basename(home) != "rounds" or not os.path.isfile(path):
        return []
    try:
        head = HEAD.match(read(path).text)
    except AuditError:
        return []
    found = {m[1]: m[2] or m[3] or m[4] for m in TITLE.finditer(head[1])} if head else {}
    return [found[key] for key in ("题目", "title", "英文题目") if key in found]


def run(args):
    if args.save and not args.round:
        raise AuditError("--save 存进轮次文件夹，要一起给 --round。")
    here = flat = None
    if args.round:
        here = Round(args.round)
        flat = Flat(here.docs, here.filled)
    elif args.draft:
        flat = Flat(read_all(args.draft, False, []))
    result = read_report(args.report, flat)
    if here:
        result["notes"] = against_round(result, here) + result["notes"]
    if not args.save:
        return result
    return {
        "saved": here.save("report.json", result),
        "platform": result["platform"],
        "totals": result["totals"],
        "fragments": len(result["fragments"]),
        "exact": sum(f["exact"] for f in result["fragments"]),
        "cited": sum(f["cited"] for f in result["fragments"]),
        "failed_checks": [c for c in result["checks"] if not c["ok"]],
        "notes": result["notes"],
    }
