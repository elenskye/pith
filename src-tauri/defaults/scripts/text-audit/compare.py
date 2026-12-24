"""比同一平台的两轮：哪些段改了标记就没了，哪些改了还在，哪些没改标记却变了。只给数，不下结论。"""

import bisect
import collections
import os

from documents import AuditError
from fanyu import squash
from locate import load_marked, not_of
from report import load_report
from rounds import PLATFORMS, SCHEMA, Round, blocks, load_json, read_round, shaped

INTERFACE = 1

ROW = "| {report} | {platform} | {method} | {tried} | {cleared} | {gone}／{marked} | {date} | {rounds} |"
LONG = 4000  # 太长的段只比开头这么多字像不像
SLACK = 3  # 段落本来一一对应，只在错开几段以内找
CELLS = 600_000  # 对齐表最多几格
PAIRED = 0.05  # 一点不像的两段，位置对得上也比空着强这么多
TEXT = ("text", "list", "quote", "note")

CHANGES = [{"file": str, "line": int, "methods?": [str], "owner?": bool}]


def add_command(commands, positive):
    p = commands.add_parser("compare", help="两轮对比", description="比同一平台的两轮，看改过的段标记还在不在")
    p.add_argument("before", metavar="前一轮", help="前一轮的文件夹（要有 marked.json）")
    p.add_argument("after", metavar="后一轮", help="后一轮的文件夹（要有 marked.json）")
    p.add_argument("--format", choices=("json", "md", "rows"), default="json",
                   help="json；md 是给人看的对比；rows 是《有效改法.md》的表格行")
    p.add_argument("--save", action="store_true", help="存成后一轮文件夹里的 compare.json 和 compare.md")
    p.set_defaults(run=run)


class Paragraph:
    def __init__(self, here, doc, block):
        self.file, self.number = doc.name, block.paragraph
        self.kind = "text" if block.kind in TEXT else block.kind
        self.line, self.end_line = doc.line(block.start), doc.line(block.end - 1)
        self.text = doc.raw(block.start, block.end)
        # 占位符换了数，送检的字就变了
        shown = here.fill(doc.text[block.start:block.end])
        self.key = "\n".join(line.rstrip() for line in shown.split("\n"))
        self.marked = 0  # 报告的数法
        self.size = 0  # 标出的一共几个字，两轮的数法总是一样
        self.doubt = ""  # 标没标出说不准的原因
        self._pairs = None

    def place(self):
        return {"file": self.file, "line": self.line, "end_line": self.end_line, "text": self.text, "marked": self.marked}

    def pairs(self):
        """两个字一组的集合，比像不像用。"""
        if self._pairs is None:
            text = squash(self.key[:LONG])
            self._pairs = frozenset(map("".join, zip(text, text[1:]))) or frozenset(text)
        return self._pairs


class Side:
    """一轮：各段、每段标了几个字、报告的总数。"""

    def __init__(self, folder, notes, name):
        self.round = here = Round(folder)
        self.paragraphs = [Paragraph(here, doc, block) for doc in here.docs for block in blocks(doc)]
        self.files = {}
        for p in self.paragraphs:
            self.files.setdefault(p.file, []).append(p)
        self.ends = {file: ([p.line for p in ps], [p.end_line for p in ps]) for file, ps in self.files.items()}
        path = here.path("marked.json")
        if not os.path.isfile(path):
            raise AuditError(f"{name}还没有 marked.json：先对它跑 locate --save（{folder}）。")
        marked = load_marked(path)
        why = not_of(marked, here)
        if why:
            raise AuditError(f"{name}的 marked.json {why}，重跑一遍 locate --save。")
        for mark in marked["marks"]:
            found = self.at(mark["file"], mark["line"], mark["end_line"])
            if not found:
                raise AuditError(f"{name}的 marked.json 里 {mark['file']} 第 {mark['line']} 行不是一段，重跑一遍 locate --save。")
            # 一行里夹着公式的，一行有几段
            paragraph = next((p for p in found if p.number == mark["paragraph"]), found[0])
            paragraph.marked += mark["chars"]
            paragraph.size += len(squash(mark["text"]))
        self.report = None
        if os.path.isfile(here.path("report.json")):
            self.report = load_report(here.path("report.json"))
            if self.report["report"]["sha256"] != marked["report"]["sha256"]:
                raise AuditError(f"{name}的 marked.json 和 report.json 不是同一份报告的，先重跑一遍 locate --save。")
        else:
            notes.append(f"{name}没有 report.json，总数空着：跑 report --save 补上。")
        # 摘要、致谢这些本来就不在稿子里的不算
        self.lost = [u for u in marked["unlocated"] if not u["outside"]]
        if self.lost:
            notes.append(f"{name}有 {len(self.lost)} 处没对回段落，不在下面的数里：第 "
                         f"{'、'.join(map(str, sorted({u['fragment'] for u in self.lost})))} 个片段。")

    def at(self, file, line, end_line=None):
        starts, ends = self.ends.get(file, ((), ()))
        return self.files.get(file, [])[bisect.bisect_left(ends, line):bisect.bisect_right(starts, end_line or line)]

    def doubts(self):
        """哪些段标没标出说不准，记在各段上；交回说不准到哪几段的原因。"""
        whole = []
        if not self.report:
            whole.append("后一轮没有 report.json，核不了报告的数：先跑 report --save")
        else:
            whole += [f"后一轮报告的「{c['what']}」和解析出来的对不上：先看报告原件" for c in self.report["checks"] if not c["ok"]]
        for lost in self.lost:
            why = f"后一轮第 {lost['fragment']} 个片段没对回段落"
            if not lost["candidates"]:
                whole.append(f"{why}，也没有候选：先用 locate --at {lost['fragment']}=<文件>:<行> 定下来，不在正文里的写 {lost['fragment']}=none")
            for spot in lost["candidates"]:
                for p in self.at(spot["file"], spot["line"], spot["end_line"]):
                    p.doubt = p.doubt or f"{why}，可能就是这一段"
        return whole

    def describe(self):
        report = self.report["report"] if self.report else {}
        return {"round": self.round.name, "date": self.round.date, "version": self.round.version,
                "checked_at": report.get("date"), "number": report.get("number"),
                "totals": self.report["totals"] if self.report else None}


# ---------- 两版的段对上 ----------

def pair(before, after):
    """两版的段一对一对上；多出来、少掉的另列。先按章，章里照先后。"""
    count = [collections.Counter((p.kind, p.key) for p in side.paragraphs) for side in (before, after)]
    there = {(p.kind, p.key): p for p in after.paragraphs}
    pairs, moved = [], set()
    for p in before.paragraphs:
        # 全书只有一处、换了章的
        key = p.kind, p.key
        if count[0][key] == count[1][key] == 1 and there[key].file != p.file:
            pairs.append((p, there[key]))
            moved |= {id(p), id(there[key])}

    def left(ps):
        return [p for p in ps if id(p) not in moved]

    shared = [file for file in before.files if file in after.files]
    for file in shared:
        pairs += chapter(left(before.files[file]), left(after.files[file]))
    # 改了名、拆了并了的章合起来当一章
    pairs += chapter(*(left(p for p in side.paragraphs if p.file not in shared) for side in (before, after)))
    order = {id(p): i for i, p in enumerate(before.paragraphs)}
    pairs.sort(key=lambda both: order[id(both[0])])
    used = {id(p) for both in pairs for p in both}
    return pairs, [p for p in before.paragraphs if id(p) not in used], [p for p in after.paragraphs if id(p) not in used]


def chapter(left, right):
    """一章里的：只出现一次又一字没变的先对上，剩下的夹在它们中间对。"""
    count = [collections.Counter((p.kind, p.key) for p in side) for side in (left, right)]
    there = {(p.kind, p.key): j for j, p in enumerate(right)}
    sure = [(i, there[p.kind, p.key]) for i, p in enumerate(left) if count[0][p.kind, p.key] == count[1][p.kind, p.key] == 1]
    kept = rising(sure)
    pairs = [(left[i], right[j]) for i, j in sure]
    crossed = set(sure) - set(kept)
    gone, come = {i for i, _ in crossed}, {j for _, j in crossed}
    a = b = 0
    for i, j in [*kept, (len(left), len(right))]:
        pairs += between([left[n] for n in range(a, i) if n not in gone], [right[n] for n in range(b, j) if n not in come])
        a, b = i + 1, j + 1
    unclear(left, right, pairs)
    return pairs


def rising(points):
    """先后没有颠倒的最多几对。`points` 按第一个数排好。"""
    tails, last, back = [], [], {}
    for i, j in points:
        at = bisect.bisect_left(tails, j)
        back[i, j] = last[at - 1] if at else None
        tails[at:at + 1], last[at:at + 1] = [j], [(i, j)]
    out, point = [], last[-1] if last else None
    while point:
        out.append(point)
        point = back[point]
    return out[::-1]


def alike(p, q):
    if p.kind != q.kind:
        return 0
    if p.key == q.key:
        return PAIRED + 1
    a, b = p.pairs(), q.pairs()
    return PAIRED + (2 * len(a & b) / (len(a) + len(b)) if a and b else 0)


def between(left, right):
    """按先后配对：越像越好，能配就配（整段重写的、和旁边一字不差的，都还在原来的位置）。"""
    out = []
    while left and right and (left[0].kind, left[0].key) == (right[0].kind, right[0].key):
        out.append((left.pop(0), right.pop(0)))
    while left and right and (left[-1].kind, left[-1].key) == (right[-1].kind, right[-1].key):
        out.append((left.pop(), right.pop()))
    n, m = len(left), len(right)
    if not n or not m:
        return out
    # 段数差得多的整张表放不下，只看对角线附近
    reach = max(min(abs(n - m) + SLACK, CELLS // (2 * n)), m // n + 1, SLACK)
    best, steps = [], []  # 上一行的分；每行（从第几列起, 每格是怎么来的）
    before = 0
    for i in range(n + 1):
        middle = i * m // n
        low, high = max(0, middle - reach), min(m, middle + reach)
        row, step = [], bytearray()
        for j in range(low, high + 1):
            score, how = (0, 0) if i == 0 and j == 0 else (-1, 0)
            if j > low and row[-1] > score:
                score, how = row[-1], 1  # 右边空一段
            if i and before <= j < before + len(best) and best[j - before] >= score:
                score, how = best[j - before], 2  # 左边空一段
            if i and before < j <= before + len(best):
                same = alike(left[i - 1], right[j - 1])
                if same and best[j - 1 - before] >= 0 and best[j - 1 - before] + same >= score:
                    score, how = best[j - 1 - before] + same, 3
            row.append(score)
            step.append(how)
        steps.append((low, step))
        best, before = row, low
    i, j = n, m
    while i or j:
        how = steps[i][1][j - steps[i][0]]
        if how == 3:
            out.append((left[i - 1], right[j - 1]))
        i, j = i - (how != 1), j - (how != 2)
    return out


def unclear(left, right, pairs):
    """连着几段一字不差、段数又变了的：留下的是哪一段分不清，标记不一样就说不准。"""
    after, before = {id(p): q for p, q in pairs}, {id(q): p for p, q in pairs}
    for side, other in ((left, after), (right, before)):
        first = 0
        for i in range(1, len(side) + 1):
            if i < len(side) and side[i].key == side[first].key:
                continue
            run, first = side[first:i], i
            if len({bool(p.marked) for p in run}) < 2 or all(id(p) in other for p in run):
                continue
            for p in run:
                q = other.get(id(p))
                if q and q.key == p.key:
                    (q if side is left else p).doubt = "连着几段一字不差，段数变了，分不清留下的是哪一段"


# ---------- 改法 ----------

def read_changes(side, later, notes):
    """这一版的改法记录，送了同一份字的别的轮次里的也算。交回（段 → 改法、站主改的、来自哪几轮；用了哪几轮）。"""
    here, out, used = side.round, {}, []
    home = os.path.dirname(os.path.abspath(here.folder))
    folders = [here.folder]
    for name in sorted(os.listdir(home)):
        folder = os.path.join(home, name)
        if name in (here.name, later.name) or not os.path.isfile(os.path.join(folder, "changes.json")):
            continue
        try:
            data = read_round(folder)
        except AuditError as e:
            notes.append(f"{name} 的改法记录没算：{e}")
            continue
        # 后一轮开了以后才拿到的报告，照它改的不在后一轮送的字里
        if here.same_text(data) and data["at"] < later.at:
            folders.append(folder)
    for folder in folders:
        path = os.path.join(folder, "changes.json")
        name = here.name if folder == here.folder else os.path.basename(folder)
        if not os.path.isfile(path):
            continue
        used.append(name)
        for n, entry in enumerate(changes_in(path), 1):
            where = f"{entry['file']} 第 {entry['line']} 行"
            found = [p for p in side.at(entry["file"], entry["line"]) if p.kind not in ("formula", "code")]
            if not found:
                notes.append(f"{name} 的 changes.json 里 {where}在送检版里不是一段，没算。")
            for p in found:
                record = out.setdefault(id(p), {"methods": [], "owner": False, "from": []})
                record["methods"] += [m for m in dict.fromkeys(m.strip() for m in entry.get("methods", ())) if m not in record["methods"]]
                record["owner"] |= entry.get("owner", False)
                record["from"] += [name] * (name not in record["from"])
    if not used:
        notes.append("前一轮没有 changes.json，不知道每段用了哪种改法。")
    return out, used


def changes_in(path):
    data = load_json(path, "改法记录")
    sample = '{"changes": [{"file": "01.md", "line": 3, "methods": ["改写转述"]}]}'
    if not shaped(data, {"changes": list}):
        raise AuditError(f"改法记录写得不对：{path}。要写成 {sample}。")
    for n, entry in enumerate(data["changes"], 1):
        if not shaped([entry], CHANGES) or entry["line"] < 1 or not all(m.strip() for m in entry.get("methods", ())):
            raise AuditError(f"改法记录的第 {n} 条写得不对：{path}。`methods` 要是一列字串，像 {sample}。")
    return data["changes"]


# ---------- 对比 ----------

def run(args):
    notes = []
    before, after = Side(args.before, notes, "前一轮"), Side(args.after, notes, "后一轮")
    if before.round.platform != after.round.platform:
        raise AuditError(f"两轮不是同一个平台（{before.round.platform}、{after.round.platform}），比不了。")
    if before.round.number >= after.round.number:
        raise AuditError(f"前一轮要写在前面：{before.round.name} 不比 {after.round.name} 早。")
    result = {"command": "compare", **compare(before, after, notes)}
    saved = [after.round.save("compare.json", result), after.round.save("compare.md", markdown(result))] if args.save else []
    if args.format == "md":
        return markdown(result)
    if args.format == "rows":
        return rows(result)
    if not args.save:
        return result
    return {"saved": saved, **{k: result[k] for k in (
        "submission", "platform", "before", "after", "changes_from", "counts", "by_method", "control", "undecided", "notes")}}


def compare(before, after, notes):
    pairs, removed, added = pair(before, after)
    undecided = after.doubts()
    changes, used = read_changes(before, after.round, notes)
    lists = {key: [] for key in ("cleared", "still", "raised", "quiet", "drifted", "unsure")}
    methods, silent, idle = {}, {}, []
    control = {"marked": 0, "gone": 0, "unmarked": 0, "appeared": 0}
    counts = {"paragraphs": len(pairs), "changed": 0, "unchanged": 0}
    nothing = {"methods": [], "owner": False, "from": []}
    for old, new in pairs:
        record = changes.get(id(old), nothing)
        item = {"before": old.place(), "after": new.place(), **record}
        was, now, same = bool(old.marked), bool(new.marked), old.key == new.key
        counts["unchanged" if same else "changed"] += 1
        doubt = was and not now and (new.doubt or (undecided and "后一轮标出的没认全"))
        if doubt:
            lists["unsure"].append({"change": "gone" if same else "cleared", "why": doubt, **item})
        if same:
            if before.round.name in record["from"]:
                idle.append(old)
            if doubt:
                continue
            control["marked" if was else "unmarked"] += 1
            if was != now:
                control["gone" if was else "appeared"] += 1
                lists["drifted"].append({"change": "gone" if was else "appeared", **item})
            elif 2 * abs(old.size - new.size) > max(old.size, new.size):
                lists["drifted"].append({"change": "resized", **item})
            continue
        if not record["methods"] and not record["owner"]:
            silent.setdefault(old.file, []).append(old.line)
        if doubt:
            continue
        if not was:
            lists["raised" if now else "quiet"].append(item)
            continue
        lists["still" if now else "cleared"].append(item)
        if record["methods"]:
            # 用了几种的，分不出是哪一种起的作用
            row = methods.setdefault(frozenset(record["methods"]), {
                "method": "＋".join(record["methods"]), "tried": 0, "cleared": 0, "still": 0})
            row["tried"] += 1
            row["still" if now else "cleared"] += 1

    def listed(places):
        return "；".join(f"{file} 第 {'、'.join(map(str, lines))} 行" for file, lines in places.items())

    if silent:
        notes.append(f"改了、没记改法的有 {sum(map(len, silent.values()))} 段：{listed(silent)}。")
    for old in idle:
        notes.append(f"{old.file} 第 {old.line} 行在 changes.json 里写了改过，两版的字却一样，算没改的段。")
    counts.update({k: len(v) for k, v in lists.items()}, removed=len(removed), added=len(added))
    home = os.path.dirname(os.path.abspath(before.round.folder))
    return {
        "schema": SCHEMA,
        "submission": os.path.basename(os.path.dirname(home) if os.path.basename(home) == "rounds" else home),
        "platform": before.round.platform,
        "before": before.describe(),
        "after": after.describe(),
        "changes_from": used,
        "counts": counts,
        **lists,
        "removed": [p.place() for p in removed],
        "added": [p.place() for p in added],
        "by_method": list(methods.values()),
        "control": control,
        "undecided": undecided,
        "notes": notes,
    }


# ---------- 给人看的 ----------

def platform_name(key):
    return f"{PLATFORMS[key]}（{key}）" if key in PLATFORMS else key


def rows(result):
    if result["undecided"]:
        raise AuditError("说不准哪些段的标记真的没了，不出表格行。" + "；".join(result["undecided"]) + "。")
    before, after = result["before"], result["after"]
    if not result["by_method"]:
        raise AuditError("没有哪一段标出的写了改法（changes.json）、结果又说得准，写不出表格行。")

    def cell(text):
        return text.replace("|", "\\|").replace("\n", " ")

    return "".join(ROW.format(report=cell(result["submission"]), platform=platform_name(result["platform"]),
                              method=cell(r["method"]), tried=r["tried"], cleared=r["cleared"],
                              gone=result["control"]["gone"], marked=result["control"]["marked"], date=after["date"],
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
    if len(result["changes_from"]) > 1:
        out += ["", f"改法来自：{'、'.join(result['changes_from'])}（送的是同一份字）。"]
    for key, title in (("cleared", "改了，标记没了"), ("still", "改了，标记还在"), ("raised", "改了，原来没标、现在标了"),
                       ("quiet", "改了，前后都没标"), ("drifted", "没改，标记变了"), ("unsure", "说不准，不算进下面的数")):
        out += ["", f"## {title}（{counts[key]} 段）"]
        for item in result[key]:
            old, new = item["before"], item["after"]
            how = "＋".join(item["methods"]) or ("站主改的" if item["owner"] else "没写")
            same = key == "drifted" or item.get("change") == "gone"
            out += ["", f"### {old['file']} 第 {old['line']} 行 → {new['file']} 第 {new['line']} 行", "",
                    f"标出 {old['marked']} 字 → {new['marked']} 字" + ("" if same else f"；改法：{how}")
                    + (f"；{item['why']}" if key == "unsure" else ""), ""]
            if same:
                out += [quote(old["text"])]
            else:
                out += ["改前：", "", quote(old["text"]), "", "改后：", "", quote(new["text"])]
    out += ["", "## 每种改法", ""]
    if result["by_method"]:
        out += ["| 改法 | 试过 | 标记没了 | 标记还在 |", "| --- | --- | --- | --- |"]
        out += [f"| {r['method']} | {r['tried']} | {r['cleared']} | {r['still']} |" for r in result["by_method"]]
        out += ["", "只数原来标出的段；一段用了几种改法的，组合单独算一行。"]
    else:
        out += ["没有写了改法的段。"]
    out += ["", "## 对照：没改的段", "",
            f"原来标出的 {control['marked']} 段，自己没了的 {control['gone']} 段；"
            f"原来没标的 {control['unmarked']} 段，冒出来的 {control['appeared']} 段。"]
    if result["undecided"] or result["notes"]:
        out += ["", "## 说明", ""] + [f"- {note}" for note in [*(f"{why}。" for why in result["undecided"]), *result["notes"]]]
    return "\n".join(out) + "\n"


def quote(text):
    return "\n".join(f"> {line}".rstrip() for line in text.replace("\r\n", "\n").split("\n"))
