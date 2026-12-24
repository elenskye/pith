"""把一份检测报告解析成统一的结构。各家的版式在 cnki.py（知网 PDF）、fanyu.py（学校 AIGC 系统 HTML）。"""

import os

import cnki
import fanyu
from documents import AuditError, read_all
from rounds import DAY, PLATFORMS, SCHEMA, Flat, Round, sha256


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


def against_round(found, here):
    """报告和这一轮的说明对不上的地方。"""
    notes = []
    if found["platform"] != here.platform:
        notes.append(f"报告是{PLATFORMS[found['platform']]}（{found['platform']}）的，这一轮开的是 {here.platform}，多半放错了文件夹。")
    day = (found["report"].get("date") or "")[:10]
    if DAY.match(day) and day != here.date:
        notes.append(f"报告的检测日期是 {day}，这一轮写的是 {here.date}。")
    return notes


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
