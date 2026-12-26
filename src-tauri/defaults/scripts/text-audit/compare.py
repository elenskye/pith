"""比同一平台的两轮：哪些段改了标记就没了，哪些改了还在，哪些没改标记却变了。只给数，不下结论。"""

import bisect
import collections
import itertools
import os

from documents import TABLE_RULE, AuditError, squash
from locate import load_marked, not_of
from report import load_report
from rounds import PLATFORMS, SCHEMA, Round, blocks, load_json, read_round, shaped

INTERFACE = 3

ROW = "| {report} | {platform} | {method} | {tried} | {cleared} | {gone}／{marked} | {date} | {rounds} |"
LONG = 4000  # 太长的段只比开头这么多字像不像
SLACK = 3  # 段落本来一一对应，只在错开几段以内找
CELLS = 600_000  # 对齐表最多几格
PAIRED = 0.05  # 一点不像的两段，位置对得上也比空着强这么多
LIKE = 0.2  # 段数变了、换了章的地方，比这还不像的两段不敢说是同一段改的
RENAMED = 0.5  # 过半一样的两章才当作只换了文件名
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
    """一段；表格一行算一段。"""

    def __init__(self, here, doc, number, block, start, end):
        self.file, self.number, self.block = doc.name, block.paragraph, (doc.name, number)
        self.kind = "text" if block.kind in TEXT else block.kind
        self.line, self.end_line = doc.line(start), doc.line(end - 1)
        self.text = doc.raw(start, end)
        # 占位符换了数，送检的字就变了
        shown = here.fill(doc.text[start:end])
        self.key = "\n".join(line.rstrip() for line in shown.split("\n"))
        self.marked = 0  # 标出的字数，报告的数法
        self.asked = []  # 没定下来的片段，可能是这一段的
        self.loose = ""  # 是不是和对上的那一段是同一段，说不准的原因
        self._pairs = None

    def place(self):
        return {"file": self.file, "line": self.line, "end_line": self.end_line, "text": self.text, "marked": self.marked}

    def pairs(self):
        """两个字一组的集合，比像不像用。"""
        if self._pairs is None:
            text = squash(self.key[:LONG])
            self._pairs = frozenset(map("".join, zip(text, text[1:]))) or frozenset(text)
        return self._pairs


def split(here, doc):
    """一份文件里的各段。"""
    for number, block in enumerate(blocks(doc)):
        if block.kind != "table":
            yield Paragraph(here, doc, number, block, block.start, block.end)
            continue
        first = doc.line(block.start)
        for line in range(first, doc.line(block.end - 1) + 1):
            start = max(block.start, doc.starts[line - 1])
            end = min(block.end, doc.starts[line] - 1 if line < len(doc.starts) else len(doc.text))
            if line != first + 1 or not TABLE_RULE.match(doc.text, start, end):
                yield Paragraph(here, doc, number, block, start, end)


class Side:
    """一轮：各段、每段标了几个字、报告的总数。"""

    def __init__(self, folder, notes, name):
        self.round, self.name = Round(folder), name
        here = self.round
        self.paragraphs = [p for doc in here.docs for p in split(here, doc)]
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
            found = [p for p in self.at(mark["file"], mark["line"], mark["end_line"])
                     if (p.line, p.end_line) == (mark["line"], mark["end_line"]) and p.kind not in ("formula", "code")]
            if not found:
                raise AuditError(f"{name}的 marked.json 里 {mark['file']} 第 {mark['line']}–{mark['end_line']} 行不是一段，重跑一遍 locate --save。")
            # 一行里夹着公式的，一行有几段
            next((p for p in found if p.number == mark["paragraph"]), found[0]).marked += mark["chars"]
        self.report = None
        if os.path.isfile(here.path("report.json")):
            self.report = load_report(here.path("report.json"))
            if self.report["report"]["sha256"] != marked["report"]["sha256"]:
                raise AuditError(f"{name}的 marked.json 和 report.json 不是同一份报告的，先重跑一遍 locate --save。")
        else:
            notes.append(f"{name}没有 report.json，总数空着：跑 report --save 补上。")
        # 报告核不了、核不上，标出的就靠不住
        self.broken = [f"{name} {here.name} 没有 report.json，核不了报告的数：先跑 report --save"] if not self.report else [
            f"{name} {here.name} 报告的「{c['what']}」和解析出来的对不上：先看报告原件" for c in self.report["checks"] if not c["ok"]]
        # 摘要、致谢这些本来就不在稿子里的不算
        self.lost = [u for u in marked["unlocated"] if not u["outside"]]
        self.nowhere = sorted({u["fragment"] for u in self.lost if not u["spots"]})  # 可能在哪一段都说不出来的片段
        for lost in self.lost:
            for file, line in lost["spots"]:
                found = self.at(file, line)
                if not found:
                    raise AuditError(f"{name}的 marked.json 里 {file} 第 {line} 行不是一段，重跑一遍 locate --save。")
                for p in found:
                    p.asked += [lost["fragment"]] * (lost["fragment"] not in p.asked)
        if self.lost:
            notes.append(f"{name}有 {len(self.lost)} 处没对回段落，不在下面的数里：第 "
                         f"{'、'.join(map(str, sorted({u['fragment'] for u in self.lost})))} 个片段。")

    def at(self, file, line, end_line=None):
        starts, ends = self.ends.get(file, ((), ()))
        return self.files.get(file, [])[bisect.bisect_left(ends, line):bisect.bisect_right(starts, end_line or line)]

    def undecided(self):
        """整轮的标记都说不准的原因。"""
        return self.broken + [
            f"{self.name} {self.round.name} 第 {n} 个片段没对回段落，在哪都有可能：先用 locate --at {n}=<文件>:<行> 定下来，不在正文里的写 {n}=none"
            for n in self.nowhere]

    def doubt(self, p):
        """这一轮标没标出这一段，说不准的原因。"""
        if self.broken:
            return f"{self.name}整轮都说不准"
        if p.marked or not (p.asked or self.nowhere):
            return ""
        if p.asked:
            return f"{self.name}第 {'、'.join(map(str, p.asked))} 个片段没对回段落，可能就是这一段"
        return f"{self.name}有片段没对回段落，在哪都有可能"

    def describe(self):
        report = self.report["report"] if self.report else {}
        return {"round": self.round.name, "date": self.round.date, "version": self.round.version,
                "checked_at": report.get("date"), "number": report.get("number"),
                "totals": self.report["totals"] if self.report else None}


# ---------- 两版的段对上 ----------

def pair(before, after):
    """两版的段一对一对上；多出来、少掉的另列。先按章，章里照先后。"""
    names = {file: file for file in before.files if file in after.files}
    names.update(renamed(before, after))
    # 对不上是哪一章的（拆了、并了、大改又换了名）合起来当一章，不照位置对
    rest = [p for p in before.paragraphs if p.file not in names], [p for p in after.paragraphs if p.file not in names.values()]
    pairs, loose = [], [rest]
    for left, right in ((before.files[old], after.files[new]) for old, new in names.items()):
        # 提交稿的段落一一对应：结构没变的章照位置对，不看像不像
        left_blocks, right_blocks = in_blocks(left), in_blocks(right)
        if [b[0].kind for b in left_blocks] != [b[0].kind for b in right_blocks]:
            loose.append((left, right))
            continue
        for one, other in zip(left_blocks, right_blocks):
            pairs += zip(one, other) if len(one) == len(other) else align(one, other)  # 表格加了行、少了行
    count = [collections.Counter((p.kind, p.key) for p in side.paragraphs) for side in (before, after)]
    there = {(p.kind, p.key): p for _, right in loose for p in right}
    moved = set()
    for p in (p for left, _ in loose for p in left):
        # 全书只有一处、换了章的
        key = p.kind, p.key
        if count[0][key] == count[1][key] == 1 and key in there and there[key].file != p.file:
            pairs.append((p, there[key]))
            moved |= {id(p), id(there[key])}
    for part in loose:
        pairs += align(*([p for p in side if id(p) not in moved] for side in part), part is rest)
    order = {id(p): i for i, p in enumerate(before.paragraphs)}
    pairs.sort(key=lambda both: order[id(both[0])])
    used = {id(p) for both in pairs for p in both}
    return pairs, [p for p in before.paragraphs if id(p) not in used], [p for p in after.paragraphs if id(p) not in used]


def renamed(before, after):
    """只换了文件名的章：{原来的名字: 现在的名字}。先认全文一样的，再认过半一样的；有两种对法的不认。"""
    def whole(a, b):
        return [p.key for p in a] == [p.key for p in b]

    def mostly(a, b):
        a, b = (frozenset().union(*(p.pairs() for p in side)) for side in (a, b))
        return dice(a, b) > RENAMED

    out = {}
    for same in (whole, mostly):
        old = [file for file in before.files if file not in after.files and file not in out]
        new = [file for file in after.files if file not in before.files and file not in out.values()]
        found = [(a, b) for a in old for b in new if same(before.files[a], after.files[b])]
        count = collections.Counter(file for both in found for file in set(both))
        out.update((a, b) for a, b in found if count[a] == count[b] == 1)
    return out


def in_blocks(paragraphs):
    """一块一组：表格的各行在一起，别的一段一组。"""
    return [list(group) for _, group in itertools.groupby(paragraphs, key=lambda p: p.block)]


def align(left, right, strangers=False):
    """结构变了的一章：只出现一次又一字没变的先对上，剩下的夹在它们中间对。`strangers`：两边是不是同一章都不知道。"""
    count = [collections.Counter((p.kind, p.key) for p in side) for side in (left, right)]
    there = {(p.kind, p.key): j for j, p in enumerate(right)}
    sure = [(i, there[p.kind, p.key]) for i, p in enumerate(left) if count[0][p.kind, p.key] == count[1][p.kind, p.key] == 1]
    kept = rising(sure)
    pairs = [(left[i], right[j]) for i, j in sure]
    crossed = set(sure) - set(kept)
    gone, come = {i for i, _ in crossed}, {j for _, j in crossed}
    a = b = 0
    for i, j in [*kept, (len(left), len(right))]:
        old, new = [left[n] for n in range(a, i) if n not in gone], [right[n] for n in range(b, j) if n not in come]
        uneven = len(old) != len(new)
        for p, q in between(old, new):
            if (uneven or strangers) and alike(p, q) < PAIRED + LIKE:
                q.loose = f"{'这一章对不上是原来的哪一章' if strangers else '这里的段数变了'}，分不清它是不是这一段改的"
            pairs.append((p, q))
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
    return PAIRED + dice(p.pairs(), q.pairs())


def dice(a, b):
    """两个集合有多像，1 是一样。"""
    return 2 * len(a & b) / (len(a) + len(b)) if a and b else 0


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
                    (q if side is left else p).loose = "连着几段一字不差，段数变了，分不清留下的是哪一段"


# ---------- 改法 ----------

def read_changes(side, later, notes):
    """这一版的改法记录，送了同一份字的别家轮次里的也算。交回（段 → 改法、站主改的、来自哪几轮；用了哪几轮）。"""
    here, out, used = side.round, {}, []
    home = os.path.dirname(os.path.abspath(here.folder))
    others = {}  # 平台 → (第几轮, 文件夹)
    for name in sorted(os.listdir(home)):
        folder = os.path.join(home, name)
        if name in (here.name, later.name) or not os.path.isfile(os.path.join(folder, "changes.json")):
            continue
        try:
            data = read_round(folder)
        except AuditError as e:
            notes.append(f"{name} 的改法记录没算：{e}")
            continue
        # 后一轮开了以后才拿到的报告，照它改的不在后一轮送的字里。
        # 同一家先后送了同一份字，说明前一回改的又改回去了，只算后一回的
        if data["platform"] != here.platform and here.same_text(data) and data["at"] < later.at:
            others[data["platform"]] = max(others.get(data["platform"], (0, "")), (data["number"], folder))
    folders = [here.folder, *sorted(folder for _, folder in others.values())]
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
    homes = [os.path.dirname(os.path.realpath(side.round.folder)) for side in (before, after)]
    if homes[0] != homes[1]:
        raise AuditError(f"两轮不是同一份提交稿的，比不了：{homes[0]}；{homes[1]}。")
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
        "submission", "platform", "before", "after", "changes_from", "counts", "by_method", "control", "undecided", "waiting", "notes")}}


def compare(before, after, notes):
    pairs, removed, added = pair(before, after)
    undecided = before.undecided() + after.undecided()
    waiting = {before: set(), after: set()}  # 定下来以后会改变改法、对照的数的片段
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
        # 标没标出还不知道的；定下来也不改变改法、对照的数的，不管
        early = before.doubt(old) if before.broken or same or record["methods"] else ""
        late = after.doubt(new) if after.broken or same or was or early else ""
        # 改过、原来又没标的，对错了也不改变那两样数；一字没改的，留下的可能是标出的那一段
        doubt = new.loose if was or early or same else ""
        if not doubt and (early or late):
            doubt = "；".join(filter(None, (early, late)))
            for side, why, p in ((before, early, old), (after, late, new)):
                if why and not side.broken:
                    waiting[side].update(p.asked)
        # 只因为整轮说不准、两轮都没标也没改的不列：几乎每一段都是
        if doubt and (was or now or old.asked or new.asked or new.loose or not same):
            change = (("kept" if now else "gone") if was else "appeared" if now else "unmarked") if same else \
                (("still" if now else "cleared") if was else "raised" if now else "quiet")
            lists["unsure"].append({"change": change, "why": doubt, **item})
        if same:
            if before.round.name in record["from"]:
                idle.append(old)
            if doubt:
                continue
            control["marked" if was else "unmarked"] += 1
            if was != now:
                control["gone" if was else "appeared"] += 1
                lists["drifted"].append({"change": "gone" if was else "appeared", **item})
            elif 2 * abs(old.marked - new.marked) > max(old.marked, new.marked):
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
        "waiting": [{"round": side.round.name, "fragments": sorted(numbers)} for side, numbers in waiting.items() if numbers],
        "notes": notes,
    }


# ---------- 给人看的 ----------

def platform_name(key):
    return f"{PLATFORMS[key]}（{key}）" if key in PLATFORMS else key


def rows(result):
    if result["undecided"]:
        raise AuditError("说不准哪些段的标记真的没了，不出表格行。" + "；".join(result["undecided"]) + "。")
    if result["waiting"]:
        # 表格只加不改：现在写进去，定下来以后数就不对了
        raise AuditError("还有片段没定下来，先不出表格行：" + "；".join(
            f"{w['round']} 第 {'、'.join(map(str, w['fragments']))} 个" for w in result["waiting"])
            + "。用 locate --at 编号=文件:行 定下来，不在正文里的写 编号=none，再比一遍。")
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
            same = key == "drifted" or item.get("change") in ("gone", "kept", "appeared", "unmarked")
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
