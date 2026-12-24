"""比同一平台的两轮：哪些段改了标记就没了，哪些改了还在，哪些没改标记却变了。只给数，不下结论。"""

import difflib
import os

from documents import AuditError
from rounds import PLATFORMS, SCHEMA, Round, blocks, load_json

ROW = "| {platform} | {method} | {tried} | {cleared} | {gone}／{marked} | {date} | {rounds} |"
LONG = 4000  # 太长的两段只比开头这么多字像不像
SLACK = 3


def add_command(commands, positive):
    p = commands.add_parser("compare", help="两轮对比", description="比同一平台的两轮，看改过的段标记还在不在")
    p.add_argument("before", metavar="前一轮", help="前一轮的文件夹（要有 marked.json）")
    p.add_argument("after", metavar="后一轮", help="后一轮的文件夹（要有 marked.json）")
    p.add_argument("--format", choices=("json", "md", "rows"), default="json",
                   help="json；md 是给人看的记录；rows 是《有效改法.md》的表格行")
    p.add_argument("--save", action="store_true", help="把 JSON 存成后一轮文件夹里的 compare.json")
    p.set_defaults(run=run)


class Paragraph:
    def __init__(self, here, doc, block):
        self.file, self.kind = doc.name, block.kind
        self.line, self.end_line = doc.line(block.start), doc.line(block.end - 1)
        self.text = doc.raw(block.start, block.end)
        # 占位符换了数，送检的字就变了
        shown = here.fill(doc.text[block.start:block.end])
        self.key = "\n".join(line.rstrip() for line in shown.split("\n"))
        self.marked = 0

    def place(self):
        return {"file": self.file, "line": self.line, "end_line": self.end_line, "text": self.text, "marked": self.marked}


class Side:
    """一轮：各段、每段标了几个字、报告的总数。"""

    def __init__(self, folder, notes, name):
        self.round = here = Round(folder)
        self.paragraphs = [Paragraph(here, doc, block) for doc in here.docs for block in blocks(doc)]
        path = here.path("marked.json")
        if not os.path.isfile(path):
            raise AuditError(f"{name}还没有 marked.json：先对它跑 locate --save（{folder}）。")
        marked = load_json(path, "标出的段")
        try:
            if marked["schema"] != SCHEMA or marked["chapters"] != here.chapters:
                raise AuditError(f"{name}的 marked.json 不是照现在的送检版做的，重跑一遍 locate --save。")
            for mark in marked["marks"]:
                found = self.at(mark["file"], mark["line"], mark["end_line"])
                if not found:
                    raise AuditError(f"{name}的 marked.json 里 {mark['file']} 第 {mark['line']} 行不是一段，重跑一遍 locate --save。")
                found[0].marked += mark["chars"]
            lost = len(marked.get("unlocated") or [])
        except (KeyError, TypeError):
            raise AuditError(f"{name}的 marked.json 缺了东西，重跑一遍 locate --save。")
        if lost:
            notes.append(f"{name}有 {lost} 处没对回段落，不在下面的数里。")
        self.report = None
        if os.path.isfile(here.path("report.json")):
            report = load_json(here.path("report.json"), "报告的解析结果")
            if isinstance(report, dict) and isinstance(report.get("totals"), dict) and isinstance(report.get("report"), dict):
                self.report = report
        if not self.report:
            notes.append(f"{name}没有能用的 report.json，总数空着：跑 report --save 补上。")

    def at(self, file, line, end_line=None):
        return [p for p in self.paragraphs if p.file == file and p.line <= (end_line or line) and line <= p.end_line]

    def describe(self):
        report = self.report["report"] if self.report else {}
        return {"round": self.round.name, "date": self.round.date, "version": self.round.version,
                "checked_at": report.get("date"), "number": report.get("number"),
                "totals": self.report["totals"] if self.report else None}


def pair(before, after):
    """两版的段一对一对上；多出来、少掉的另列。"""
    pairs = []
    a, b = [p.key for p in before], [p.key for p in after]
    for tag, i, j, k, m in difflib.SequenceMatcher(None, a, b, autojunk=False).get_opcodes():
        if tag == "equal":
            pairs += zip(before[i:j], after[k:m])
        elif tag == "replace":
            pairs += closest(before[i:j], after[k:m])
    used = {id(p) for both in pairs for p in both}
    return pairs, [p for p in before if id(p) not in used], [p for p in after if id(p) not in used]


def closest(left, right):
    """不一样的一截里按先后配对：越像越好，能配就配（整段重写的也还在原来的位置）。"""
    def alike(p, q):
        if (p.kind == "heading") != (q.kind == "heading"):
            return 0
        matcher = difflib.SequenceMatcher(None, p.key[:LONG], q.key[:LONG], autojunk=False)
        return 0.05 + (matcher.ratio() if matcher.quick_ratio() > 0.3 else 0)

    # 段落本来一一对应，只在错开几段以内找
    low, high = min(0, len(right) - len(left)) - SLACK, max(0, len(right) - len(left)) + SLACK
    best = [[0] * (len(right) + 1) for _ in range(len(left) + 1)]
    score = [[alike(p, q) if low <= j - i <= high else 0 for j, q in enumerate(right)] for i, p in enumerate(left)]
    for i in range(len(left) - 1, -1, -1):
        for j in range(len(right) - 1, -1, -1):
            best[i][j] = max(best[i + 1][j], best[i][j + 1], best[i + 1][j + 1] + score[i][j])
    out, i, j = [], 0, 0
    while i < len(left) and j < len(right):
        if score[i][j] and best[i][j] == best[i + 1][j + 1] + score[i][j]:
            out.append((left[i], right[j]))
            i, j = i + 1, j + 1
        elif best[i][j] == best[i + 1][j]:
            i += 1
        else:
            j += 1
    return out


def read_changes(side, notes):
    """前一轮的 changes.json：第几段 → (改法, 是不是站主自己改的)。"""
    path = side.round.path("changes.json")
    if not os.path.isfile(path):
        notes.append("前一轮没有 changes.json，不知道每段用了哪种改法。")
        return {}
    data = load_json(path, "改法记录")
    out = {}
    try:
        for entry in data["changes"]:
            file, line = entry["file"], entry["line"]
            methods, owner = entry.get("methods") or [], entry.get("owner") is True
            if not isinstance(line, int) or not all(isinstance(m, str) and m.strip() for m in methods):
                raise TypeError
            found = side.at(file, line)
            if not found:
                notes.append(f"changes.json 里 {file} 第 {line} 行在前一轮的送检版里不是一段，没算。")
                continue
            old, was = out.get(id(found[0]), ([], False))
            out[id(found[0])] = (old + [m.strip() for m in methods if m.strip() not in old], was or owner)
    except (KeyError, TypeError, AttributeError):
        raise AuditError(f"changes.json 写得不对：{path}。要写成 {{\"changes\": [{{\"file\", \"line\", \"methods\"}}]}}。")
    return out


def run(args):
    notes = []
    before, after = Side(args.before, notes, "前一轮"), Side(args.after, notes, "后一轮")
    if before.round.platform != after.round.platform:
        raise AuditError(f"两轮不是同一个平台（{before.round.platform}、{after.round.platform}），比不了。")
    if before.round.number >= after.round.number:
        raise AuditError(f"前一轮要写在前面：{before.round.name} 不比 {after.round.name} 早。")
    result = {"command": "compare", **compare(before, after, notes)}
    saved = after.round.save("compare.json", result) if args.save else None
    if args.format == "md":
        return markdown(result)
    if args.format == "rows":
        return rows(result)
    if not args.save:
        return result
    return {"saved": saved, **{k: result[k] for k in ("platform", "before", "after", "counts", "by_method", "control", "notes")}}


def compare(before, after, notes):
    changes = read_changes(before, notes)
    pairs, removed, added = pair(before.paragraphs, after.paragraphs)
    lists = {"cleared": [], "still": [], "raised": [], "drifted": []}
    methods, silent = {}, []
    control = {"marked": 0, "gone": 0, "unmarked": 0, "appeared": 0}
    counts = {"paragraphs": len(pairs), "changed": 0, "unchanged": 0}
    for old, new in pairs:
        how, owner = changes.get(id(old), ([], False))
        item = {"before": old.place(), "after": new.place(), "methods": how, "owner": owner}
        where = f"{old.file} 第 {old.line} 行"
        if old.key == new.key:
            counts["unchanged"] += 1
            control["marked" if old.marked else "unmarked"] += 1
            if bool(old.marked) != bool(new.marked):
                control["gone" if old.marked else "appeared"] += 1
                lists["drifted"].append({"change": "gone" if old.marked else "appeared", **item})
            elif 2 * abs(old.marked - new.marked) > max(old.marked, new.marked):
                lists["drifted"].append({"change": "resized", **item})
            if how or owner:
                notes.append(f"{where}在 changes.json 里写了改过，两版的字却一样，算没改的段。")
            continue
        counts["changed"] += 1
        if not how and not owner:
            silent.append(where)
        if old.marked:
            lists["still" if new.marked else "cleared"].append(item)
            for method in how:
                row = methods.setdefault(method, {"method": method, "tried": 0, "cleared": 0, "still": 0})
                row["tried"] += 1
                row["still" if new.marked else "cleared"] += 1
        elif new.marked:
            lists["raised"].append(item)
    if changes and silent:
        notes.append(f"改了、changes.json 里没写改法的有 {len(silent)} 段：{'、'.join(silent)}。")
    counts.update({k: len(v) for k, v in lists.items()}, removed=len(removed), added=len(added))
    return {
        "schema": SCHEMA,
        "platform": before.round.platform,
        "before": before.describe(),
        "after": after.describe(),
        "counts": counts,
        **lists,
        "removed": [p.place() for p in removed],
        "added": [p.place() for p in added],
        "by_method": list(methods.values()),
        "control": control,
        "notes": notes,
    }


# ---------- 给人看的 ----------

def platform_name(key):
    return f"{PLATFORMS[key]}（{key}）" if key in PLATFORMS else key


def rows(result):
    before, after = result["before"], result["after"]
    if not result["by_method"]:
        raise AuditError("没有哪一段标出的写了改法（前一轮的 changes.json），写不出表格行。")
    return "".join(ROW.format(platform=platform_name(result["platform"]), method=r["method"].replace("|", "\\|").replace("\n", " "),
                              tried=r["tried"], cleared=r["cleared"], gone=result["control"]["gone"],
                              marked=result["control"]["marked"], date=after["date"],
                              rounds=f"{before['round']} → {after['round']}") + "\n" for r in result["by_method"])


def markdown(result):
    before, after = result["before"], result["after"]

    def total(side, key, unit=""):
        value = (side["totals"] or {}).get(key)
        return "—" if value is None else f"{value}{unit}"

    out = [f"# {before['round']} → {after['round']}", "",
           f"平台：{platform_name(result['platform'])}", "",
           "| | 前一轮 | 后一轮 |", "| --- | --- | --- |"]
    out += [f"| {name} | {a} | {b} |" for name, a, b in (
        ("检测时间", before["checked_at"] or before["date"], after["checked_at"] or after["date"]),
        ("报告编号", before["number"] or "—", after["number"] or "—"),
        ("送检版", f"v{before['version']}", f"v{after['version']}"),
        ("总占比", total(before, "share", "%"), total(after, "share", "%")),
        *([("去除引用文献", total(before, "share_without_cited", "%"), total(after, "share_without_cited", "%"))]
          if result["platform"] == "cnki" else []),
        ("标出的字数", total(before, "marked"), total(after, "marked")),
    )]
    counts, control = result["counts"], result["control"]
    out += ["", f"对上 {counts['paragraphs']} 段，改了 {counts['changed']} 段，没改 {counts['unchanged']} 段；"
                f"后一轮多出 {counts['added']} 段（有标记的 {sum(p['marked'] > 0 for p in result['added'])} 段），"
                f"少了 {counts['removed']} 段（原来标出的 {sum(p['marked'] > 0 for p in result['removed'])} 段）。"]
    for key, title in (("cleared", "改了，标记没了"), ("still", "改了，标记还在"),
                       ("raised", "改了，原来没标、现在标了"), ("drifted", "没改，标记变了")):
        out += ["", f"## {title}（{counts[key]} 段）"]
        for item in result[key]:
            old, new = item["before"], item["after"]
            how = "、".join(item["methods"]) or ("站主改的" if item["owner"] else "没写")
            out += ["", f"### {old['file']} 第 {old['line']} 行 → {new['file']} 第 {new['line']} 行", "",
                    f"标出 {old['marked']} 字 → {new['marked']} 字" + ("" if key == "drifted" else f"；改法：{how}"), ""]
            if key == "drifted":
                out += [quote(old["text"])]
            else:
                out += ["改前：", "", quote(old["text"]), "", "改后：", "", quote(new["text"])]
    out += ["", "## 每种改法", ""]
    if result["by_method"]:
        out += ["| 改法 | 试过 | 标记没了 | 标记还在 |", "| --- | --- | --- | --- |"]
        out += [f"| {r['method']} | {r['tried']} | {r['cleared']} | {r['still']} |" for r in result["by_method"]]
        out += ["", "只数原来标出的段；一段用了几种改法的，每种各算一次。"]
    else:
        out += ["没有写了改法的段。"]
    out += ["", "## 对照：没改的段", "",
            f"原来标出的 {control['marked']} 段，自己没了的 {control['gone']} 段；"
            f"原来没标的 {control['unmarked']} 段，冒出来的 {control['appeared']} 段。"]
    if result["notes"]:
        out += ["", "## 说明", ""] + [f"- {note}" for note in result["notes"]]
    return "\n".join(out) + "\n"


def quote(text):
    return "\n".join(f"> {line}".rstrip() for line in text.replace("\r\n", "\n").split("\n"))
