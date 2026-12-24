"""把报告里的片段对回送检版的段落。

片段和稿子拆成单位（一个汉字或一个词）来比：标点、空白、引用标注、占位符写成什么样都不影响。
短的相同处连成一条，中间隔着引用编号、公式也接得上。标出的段才许改，所以拿不准的不标：
列出可能的几处，等人看过报告用 `--at` 指定。
"""

import argparse
import bisect
import difflib
import os
import re

import fanyu
from documents import IS_CJK, AuditError
from overlap import WORD, common_prefix
from report import against_round, load_report, read_report
from rounds import BREAK, GAP, SCHEMA, Flat, Round, Units, load_json, normalize, shaped, texts

INTERFACE = 1

SEED = 4  # 几个单位相同才当一截
COMMON = 30  # 出现得比这还多的是术语
STARTS = 20000  # 全是术语的片段，最多从这么多处起头
BACK = 400  # 接成一条时往回看几截
PLACES = 300  # 一样好的最多看几处
GAP_UNITS = 80  # 两截之间最多隔几个单位（一串引用有这么长）
PIECE = 13  # 剩下的够这么长才再找、才说没找到
APART = 300  # 片段剩下的那一截离主要的一条最多几个单位
ENOUGH = 0.6  # 对上的占到这么多才算找到
CONTEXT = 20  # 前后文各比几个单位
SAME, CLEAR = 0.5, 8  # 前后文对上一半算符合；至少有几个单位可比才能说不符
TIE = 4  # 前后文只多对上这么几个单位的，算分不出
CHARS, WORDS = 6, 4  # 一段里标出的够几个汉字、几个英文词才算
WHOLE = 0.9  # 表格里的短行，整行都标出才算
LISTED = 5  # 一处最多列几个候选

NUMBERING = re.compile(r"第[\d一二三四五六七八九十百]+(?:部分|[章节篇编])|[\W\d_]+")
# 不在各章文件里的
OUTSIDE = re.compile("封面|声明|目录|摘要|致谢|后记|abstract|acknowledge?ments?|contents", re.IGNORECASE)

MARKED = {"schema": int, "round": str, "platform": str, "chapters": dict,
          "report": {"number": (str, None), "sha256": str},
          "marks": [{"file": str, "line": int, "end_line": int, "paragraph": (int, None), "chars": int, "text": str}],
          "unlocated": [{"fragment": int, "text": str, "why": str, "outside": bool,
                         "candidates": [{"file": str, "line": int, "end_line": int}]}],
          "at": [{"fragment": int, "text": str, "file": (str, None), "line": (int, None)}]}


def add_command(commands, positive):
    p = commands.add_parser("locate", help="片段对回段落", description="把报告里的片段对回送检版的段落")
    p.add_argument("report", metavar="报告", help="报告原件，或 report 存下的 report.json")
    p.add_argument("--round", required=True, metavar="文件夹", help="轮次文件夹")
    p.add_argument("--at", action="append", default=[], type=pointed, metavar="编号=文件:行",
                   help="看过报告以后指定第几个片段在哪一段，能给几次；不在正文里的写 编号=none")
    p.add_argument("--save", action="store_true", help="存成轮次文件夹里的 marked.json，只打印摘要")
    p.set_defaults(run=run)


def pointed(text):
    """`3=01.md:12` → (3, "01.md", 12)；`3=none` → (3, None, None)。"""
    m = re.fullmatch(r"(\d{1,9})=(?:none|(.+):(\d{1,9}))", text)
    if not m:
        raise argparse.ArgumentTypeError(f"写成 编号=文件:行 或 编号=none：{text}")
    return int(m.group(1)), m.group(2), m.group(3) and int(m.group(3))


def load_marked(path):
    marked = load_json(path, "标出的段")
    if not shaped(marked, MARKED) or not texts(marked["chapters"]):
        raise AuditError(f"marked.json 缺了东西或写坏了，重跑一遍 locate --save：{path}")
    return marked


def not_of(marked, here):
    """标出的段是不是这一轮的；不是就说哪里不对。"""
    if marked["schema"] != SCHEMA:
        return f"是第 {marked['schema']} 版的格式"
    if (marked["round"], marked["platform"]) != (here.name, here.platform):
        return f"是 {marked['round']}（{marked['platform']}）的"
    if marked["chapters"] != here.chapters:
        return "不是照现在的送检版做的"
    return ""


class Chain:
    """片段和稿子对上的一条：几截（片段起点, 稿子起点, 长度），按先后排。"""

    def __init__(self, runs):
        self.runs = runs
        self.same = sum(n for _, _, n in runs)
        self.start, self.end = runs[0][1], runs[-1][1] + runs[-1][2]
        self.low, self.high = runs[0][0], runs[-1][0] + runs[-1][2]


class Index:
    """稿子里每几个单位出现在哪。"""

    def __init__(self, text):
        self.text, self.places = text, {}
        for at in range(len(text) - SEED + 1):
            self.places.setdefault(text[at:at + SEED], []).append(at)

    def runs(self, fragment, low, high):
        """片段和稿子 [low, high) 逐字相同的每一截（稿子起点, 片段起点, 长度），两头都接到最长。"""
        grams = []  # (几处, 片段起点, 位置表, 从第几个起)
        for i in range(len(fragment) - SEED + 1):
            places = self.places.get(fragment[i:i + SEED], ())
            first = bisect.bisect_left(places, low)
            count = bisect.bisect_right(places, high - SEED) - first
            if count > 0:
                grams.append((count, i, places, first))
        # 到处都是的词先不拿来起头；全是这种词的挑少见的用
        rare = [g for g in grams if g[0] <= COMMON]
        if not rare:
            room = STARTS
            for gram in sorted(grams, key=lambda g: g[:2]):
                rare.append(gram)
                room -= gram[0]
                if room <= 0:
                    break
            rare.sort(key=lambda g: g[1])
        reach, out = {}, []  # 对角线 → 已经接到片段哪里
        for count, i, places, first in rare:
            for at in places[first:first + min(count, STARTS)]:
                if reach.get(at - i, 0) > i:
                    continue
                back = 0
                while back < min(i, at - low) and fragment[i - back - 1] == self.text[at - back - 1]:
                    back += 1
                size = common_prefix(fragment, i, self.text, at, high - at)
                reach[at - i] = i + size
                out.append((at - back, i - back, back + size))
        return sorted(out)


def chains(fragment, index, low, high):
    """稿子 [low, high) 里的几条，长的在前，互相不重叠。"""
    runs = index.runs(fragment, low, high)
    longest = max((n for _, _, n in runs), default=0)
    best = []  # (分, 上一截, 这一截去掉重叠的头几个)
    for i, (d, f, n) in enumerate(runs):
        top = (n, None, 0)
        for j in range(i - 1, max(-1, i - 1 - BACK), -1):
            d2, f2, n2 = runs[j]
            if d - d2 > GAP_UNITS + longest:
                break
            cut = max(0, d2 + n2 - d, f2 + n2 - f)
            if d <= d2 or f <= f2 or cut >= n:
                continue
            across, along = d + cut - d2 - n2, f + cut - f2 - n2
            if across > GAP_UNITS or along > GAP_UNITS:
                continue
            score = best[j][0] + n - cut - 0.02 * (across + along)
            if score > top[0]:
                top = (score, j, cut)
        best.append(top)
    out = []
    for i in sorted(range(len(runs)), key=lambda i: -best[i][0]):
        found, at = [], i
        while at is not None:
            (d, f, n), (_, last, cut) = runs[at], best[at]
            found.append((f + cut, d + cut, n - cut))
            at = last
        chain = Chain(found[::-1])
        if out and chain.same < 0.9 * out[0].same or len(out) >= PLACES:
            break
        if all(chain.end <= c.start or c.end <= chain.start for c in out):
            out.append(chain)
    return out


def plain(title):
    """章名去掉编号、标点和知网加的「_第1部分」。"""
    return NUMBERING.sub("", title.replace("_", " ")).casefold()


def fitting(sides):
    """可比的前后文符不符合。"""
    return [same >= SAME * size for same, size in sides if size >= CLEAR]


class Locator:
    def __init__(self, here):
        self.here = here
        self.flat = Flat(here.docs, here.filled)
        self.words = {}
        self.draft = Units(self.flat.text, self.words)
        self.index = Index(self.draft.text)
        self.found = {}  # 片段的单位 → 几条；一样的片段只找一遍
        # 一级标题各从第几格起、叫什么、在第几份文件
        self.titles = []
        for i, (number, block) in enumerate(self.flat.blocks):
            if block.kind == "heading" and self._level(i) == 1:
                self.titles.append((self.flat.first[i], plain(self.flat.text[slice(*self.bounds((i, 0)))]), number))
        self.title_starts = [t[0] for t in self.titles]
        self.known = {t[1] for t in self.titles}

    def _level(self, i):
        number, block = self.flat.blocks[i]
        raw = self.flat.docs[number].text[block.start:block.end].lstrip()
        return len(raw) - len(raw.lstrip("#")) or (1 if raw.rstrip()[-1] == "=" else 2)

    # ---------- 段 ----------
    # 一处是（第几段, 表格的第几行）；不是表格的行写 0

    def place_of(self, cell):
        i = self.flat.block_at(cell)
        number, block = self.flat.blocks[i]
        return i, self.flat.docs[number].line(self.flat.starts[cell]) if block.kind == "table" else 0

    def bounds(self, place):
        """从第几格到第几格。"""
        i, row = place
        first = self.flat.first
        low, high = first[i], first[i + 1] - 1 if i + 1 < len(first) else len(self.flat.text)
        if row:
            starts, lines = self.flat.starts, self.flat.docs[self.flat.blocks[i][0]].starts
            low, high = (bisect.bisect_left(starts, at, low, high) for at in (
                lines[row - 1], lines[row] if row < len(lines) else starts[high - 1] + 1))
        return low, high

    def units(self, place):
        """第几个单位到第几个单位。"""
        low, high = self.bounds(place)
        return bisect.bisect_left(self.draft.starts, low), bisect.bisect_left(self.draft.starts, high)

    def lines(self, place):
        i, row = place
        number, block = self.flat.blocks[i]
        doc = self.flat.docs[number]
        return doc, row or doc.line(block.start), row or doc.line(block.end - 1)

    def find_place(self, file, line):
        """站主指定的那一行在哪一处；公式、代码、空行不是。"""
        for i, (number, block) in enumerate(self.flat.blocks):
            doc = self.flat.docs[number]
            if doc.name == file and doc.line(block.start) <= line <= doc.line(block.end - 1):
                place = (i, line if block.kind == "table" else 0)
                low, high = self.units(place)
                if low < high:
                    return place
        return None

    # ---------- 找 ----------

    def normal(self, text):
        return normalize(text, self.flat.table)

    def candidates(self, fragment):
        """交回（片段的单位, 几处差不多一样好的）。"""
        units = Units(self.normal(fragment["text"]), self.words)
        size = len(units.text)
        if size < SEED:
            return units, self.exact(units.text)
        found = self.found.get(units.text)
        if found is None:
            found = self.found[units.text] = chains(units.text, self.index, 0, len(self.draft.text))
        # 长片段可能只有一截在稿子里；但几个字的术语哪都有，不能算
        need = ENOUGH * size if size < 2 * PIECE else max(PIECE, 0.3 * size)
        return units, [c for c in found if c.same >= need and c.same >= ENOUGH * (c.high - c.low)]

    def exact(self, text, low=0, high=None):
        """起不了头的短片段，一字不差才算。"""
        out, at = [], self.draft.text.find(text, low, high) if text else -1
        while at >= 0 and len(out) < PLACES:
            out.append(Chain([(0, at, len(text))]))
            at = self.draft.text.find(text, at + len(text), high)
        return out

    def chapter(self, unit):
        """在哪一章；`sure`：章名就在同一份文件里。"""
        at = self.draft.starts[unit]
        i = bisect.bisect_right(self.title_starts, at) - 1
        if i < 0:
            return "", False
        return self.titles[i][1], self.titles[i][2] == self.flat.blocks[self.flat.block_at(at)][0]

    def outside(self, title, names):
        """报告写明的这一章确实不在送检版里。`names` 是报告的全部章名。"""
        name = plain(title or "")
        if not name or name in self.known:
            return False
        # 稿子的每一章报告里都有同名的，剩下的那几章就一定不是稿子的
        filed = {t[2] for t in self.titles}
        return bool(OUTSIDE.search(title)) or len(filed) == len(self.flat.docs) and self.known <= {plain(n) for n in names}

    def sides(self, units, chain, fragment):
        """前文、后文各对上几个单位、有几个可比。"""
        before = Units(self.normal(fragment.get("before") or ""), self.words).text[-CONTEXT:]
        after = Units(self.normal(fragment.get("after") or ""), self.words).text[:CONTEXT]
        text = self.draft.text
        out = []
        # 片段的头、尾没对上的，那一边的前后文挨不着，不比
        for said, there, close in ((before, text[max(0, chain.start - CONTEXT):chain.start], chain.low < PIECE),
                                   (after, text[chain.end:chain.end + CONTEXT], len(units.text) - chain.high < PIECE)):
            same = difflib.SequenceMatcher(None, said, there, autojunk=False).get_matching_blocks() if close else ()
            out.append((sum(m.size for m in same if m.size > 1), min(len(said), len(there)) if close else 0))
        return out

    def against(self, chain, fragment, sides, outside):
        """这一处和报告明显不符的，说哪里不符。"""
        fits = fitting(sides)
        # 两家分章和稿子不一定一样（知网把附录算在最后一章里）：前后文都符合的不看章名
        if len(fits) == 2 and all(fits):
            return ""
        name = plain(fragment["chapter"] or "")
        if name in self.known:
            here, sure = self.chapter(chain.start)
            if sure and here != name:
                return f"报告写着在「{fragment['chapter']}」，这些字在稿子的别的章里"
        elif name:
            return f"报告写着在「{fragment['chapter']}」，" + (
                "不在送检版的各章里，正文里只是有一样的字" if outside else "稿子里没有这个章名，前后文也定不下来")
        return "" if any(fits) or not fits else "前后文和报告里的对不上"

    def settle(self, fragments, names):
        """每个片段落在哪一处：[(片段的单位, 选定的一条或 None, 都有哪几条, 为什么没选, 确实不在稿子里)]。"""
        found = []
        for f in fragments:
            units, options = self.candidates(f)
            outside = self.outside(f["chapter"], names)
            sides = [self.sides(units, c, f) for c in options]
            bad = [self.against(c, f, s, outside) for c, s in zip(options, sides)]
            good = [(sum(same for same, _ in s), c) for c, s, why in zip(options, sides, bad) if not why]
            # 有一边前后文符合的，说不定是稿子少写了章名
            outside = outside and not any(any(fitting(s)) for s in sides)
            found.append([units, None, options, good, bad[0] if bad else "", outside])
        taken = []  # 选定的各条，按先后

        def free(chain):
            i = bisect.bisect_left(taken, (chain.start, chain.end))
            return not any(t[0] < chain.end and chain.start < t[1] for t in taken[max(0, i - 1):i + 1])

        def choose(entry, chain):
            entry[1] = chain
            bisect.insort(taken, (chain.start, chain.end))

        for entry in found:
            if len(entry[3]) == 1:
                choose(entry, entry[3][0][1])
        changed = True
        while changed:
            changed = False
            # 报告照先后列：前面的片段定在哪、后面的定在哪，它就在中间
            lows, highs = [0], [len(self.draft.text)]
            for entry in found:
                lows.append(max(lows[-1], entry[1].end if entry[1] else 0))
            for entry in reversed(found):
                highs.append(min(highs[-1], entry[1].start if entry[1] else highs[-1]))
            highs.reverse()
            tied = {}
            for i, entry in enumerate(found):
                if entry[1] or not entry[3]:
                    continue
                left = [g for g in entry[3] if free(g[1])] or entry[3]
                near = max(same for same, _ in left)
                left = [c for same, c in left if same >= near - TIE]
                if len(left) > 1:
                    left = [c for c in left if lows[i] <= c.start and c.end <= highs[i + 1]] or left
                if len(left) == 1:
                    choose(entry, left[0])
                    changed = True
                else:
                    tied.setdefault(tuple((c.start, c.end) for c in left), []).append((entry, left))
            for group in tied.values():
                # 一样的几处全都标了的，照先后一一对上
                if len(group) == len(group[0][1]) and all(not entry[1] for entry, _ in group):
                    for (entry, _), chain in zip(group, sorted(group[0][1], key=lambda c: c.start)):
                        choose(entry, chain)
                    changed = True
        out = []
        for units, chain, options, good, bad, outside in found:
            why = f"这些字稿子里有 {len(good)} 处，看章节、前后文和先后都分不出是哪一处" if good else bad
            out.append((units, chain and self.refine(units.text, chain), [c for _, c in good] or options, why, outside))
        return out

    def refine(self, fragment, chain):
        """在选定的那一处附近再对一遍：先前没拿来起头的常见词，在这里不多了。"""
        room = len(fragment) + GAP_UNITS
        near = chains(fragment, self.index, max(0, chain.start - room), min(len(self.draft.text), chain.end + room))
        return max([chain, *(c for c in near if c.start <= chain.start and chain.end <= c.end)], key=lambda c: c.same)

    def rest(self, units, chain):
        """主要的一条以外，片段头尾剩下的够长就在它前后接着找。交回（找到的几条, 没找到的几截）。"""
        out, missing = [chain], []
        for a, b, low, high in ((0, chain.low, max(0, chain.start - APART), chain.start),
                                (chain.high, len(units.text), chain.end, min(len(self.draft.text), chain.end + APART))):
            if b - a < PIECE:
                continue
            found = [c for c in chains(units.text[a:b], self.index, low, high) if c.same >= ENOUGH * (b - a)]
            if found:
                # 离得近的那一处
                near = max(found, key=lambda c: c.start) if a == 0 else min(found, key=lambda c: c.start)
                out.append(Chain([(f + a, d, n) for f, d, n in near.runs]))
            else:
                missing.append((a, b))
        return out, missing

    def pieces(self, chain):
        """按稿子的段切开：{哪一处: 对上的单位}，只留够数的；都不够是空的。"""
        found = {}
        for _, at, size in chain.runs:
            for unit in range(at, at + size):
                found.setdefault(self.place_of(self.draft.starts[unit]), []).append(unit)
        tables = {}
        for (i, row), units in found.items():
            if row:
                tables.setdefault(i, []).extend(units)

        def counts(place, units):
            if self.enough(units):
                return True
            low, high = self.units(place)
            return bool(place[1]) and self.enough(tables[place[0]]) and len(units) >= WHOLE * (high - low)

        return {place: units for place, units in found.items() if counts(place, units)}

    def enough(self, units):
        words = sum(ord(self.draft.text[u]) >= WORD for u in units)
        return len(units) - words >= CHARS or words >= WORDS

    def spots(self, options):
        """候选写成文件、行号、原文。"""
        out = []
        for chain in options:
            by_file = {}
            for unit in range(chain.start, chain.end):
                place = self.place_of(self.draft.starts[unit])
                by_file.setdefault(self.flat.blocks[place[0]][0], []).append(place)
            places = max(by_file.values(), key=len)  # 跨到下一章的，列字多的那一份
            doc, line, _ = self.lines(places[0])
            _, _, end = self.lines(places[-1])
            spot = {"file": doc.name, "line": line, "end_line": end,
                    "text": doc.raw(doc.starts[line - 1], doc.starts[end] if end < len(doc.starts) else len(doc.text)).strip()}
            if spot not in out:
                out.append(spot)
            if len(out) == LISTED:
                break
        return out

    def matches(self, text, place):
        """片段的这一截（单位）在指定的那一处对上的一条；对不上是 None。"""
        low, high = self.units(place)
        if min(len(text), high - low) < SEED:
            here = self.draft.text[low:high]
            at = text.find(here)
            return Chain([(at, low, high - low)]) if at >= 0 else next(iter(self.exact(text, low, high)), None)
        best = next(iter(chains(text, self.index, low, high)), None)
        if not best or best.same < ENOUGH * (best.high - best.low):
            return None
        # 跨段的片段只沾到这一段的头或尾
        across = best.start == low and best.low or best.end == high and best.high < len(text)
        runs = [u for _, at, size in best.runs for u in range(at, at + size)]
        good = best.same >= min(PIECE, ENOUGH * min(len(text), high - low)) or across and self.enough(runs)
        return best if good else None


def run(args):
    here = Round(args.round)
    locator = Locator(here)
    found = load_report(args.report) if args.report.lower().endswith(".json") else read_report(args.report, locator.flat)
    notes = against_round(found, here)
    at = pointers(locator, found["fragments"], args.at, notes)
    result = {
        "schema": SCHEMA,
        "round": here.name,
        "platform": here.platform,
        "report": {k: found["report"][k] for k in ("number", "sha256")},
        "chapters": here.chapters,
        **locate(locator, found, at, notes),
        "notes": notes,
    }
    if not args.save:
        return result
    return {
        "saved": here.save("marked.json", result),
        "round": here.name,
        "fragments": len(found["fragments"]),
        "marks": len(result["marks"]),
        "cited": sum(m["cited"] for m in result["marks"]),
        "by_hand": sum(m.get("by_hand", False) for m in result["marks"]),
        "places": [{k: m[k] for k in ("file", "line", "end_line", "chars", "total", "cited")} for m in result["marks"]],
        "unlocated": [{**u, "text": u["text"][:40], "candidates": [{**c, "text": c["text"][:40]} for c in u["candidates"]]}
                      for u in result["unlocated"]],
        "notes": notes,
    }


def pointers(locator, fragments, asked, notes):
    """人指定的：{片段编号: ([哪几处], 剩下的不在正文里)}。这次没提到的，沿用 marked.json 里还对得上的。"""
    known = {f["id"]: f for f in fragments}
    out = {}
    for number, file, line in asked:
        if number not in known:
            raise AuditError(f"--at 指定的第 {number} 个片段报告里没有（一共 {len(fragments)} 个）。")
        places, _ = out.setdefault(number, ([], []))
        if file is None:
            out[number][1].append(True)
            continue
        place = locator.find_place(file, line)
        if place is None:
            raise AuditError(f"--at {number}={file}:{line}：送检版的这一行不是一段文字（文件名照 round.json 的写）。")
        if known[number]["text"] and not touching(locator, known[number], place):
            raise AuditError(f"--at {number}={file}:{line}：第 {number} 个片段的字和这一段对不上。")
        places.append(place)
    path = locator.here.path("marked.json")
    if os.path.isfile(path):
        try:
            old = load_marked(path)
            why = not_of(old, locator.here)
        except AuditError:
            old, why = None, "读不懂"
        if why:
            notes.append(f"原来那份 marked.json {why}，里面人指定的没有沿用。")
        for entry in [] if why else old["at"]:
            number, fragment = entry["fragment"], known.get(entry["fragment"])
            if number in {n for n, _, _ in asked}:
                continue
            place = entry["file"] and locator.find_place(entry["file"], entry["line"] or 0)
            if not fragment or fragment["text"] != entry["text"] or entry["file"] and (
                    place is None or fragment["text"] and not touching(locator, fragment, place)):
                notes.append(f"原来指定过的第 {number} 个片段现在对不上了，没有沿用，再指定一次。")
                continue
            places, none = out.setdefault(number, ([], []))
            places.append(place) if place else none.append(True)
    return {number: (places, bool(none)) for number, (places, none) in out.items()}


def touching(locator, fragment, place):
    return locator.matches(Units(locator.normal(fragment["text"]), locator.words).text, place)


def locate(locator, found, at, notes):
    fragments = found["fragments"]
    words = {f["id"]: found["platform"] == "fanyu" and not IS_CJK.search(f["text"]) for f in fragments}
    names = [c["name"] for c in found["chapters"]]
    spans, unlocated = {}, []  # 哪一处 → [(从第几格, 到第几格, 哪个片段, 是不是人指定的)]

    def lost(fragment, text, why, options=(), outside=False):
        unlocated.append({
            "fragment": fragment["id"], "chapter": fragment["chapter"],
            "chars": fragment["chars"] if text == fragment["text"] else size(text, words[fragment["id"]]),
            "text": text, "why": why, "outside": outside,
            "candidates": locator.spots(options),
        })

    def mark(fragment, chain, pieces, by_hand=False):
        for place, units in pieces.items():
            a, b = locator.draft.starts[units[0]], locator.draft.ends[units[-1]]
            if units[-1] == chain.end - 1 and re.search(r"[^\w\s]\s*\Z", fragment["text"]) or place != max(pieces):
                text, end = locator.flat.text, locator.bounds(place)[1]
                while b < end and re.match(r"[^\w\s]", text[b]) and text[b] not in (GAP, BREAK):
                    b += 1  # 跟着的标点也是标出的
            spans.setdefault(place, []).append((a, b, fragment["id"], by_hand))

    for fragment, (units, chain, options, why, outside) in zip(fragments, locator.settle(fragments, names)):
        text = fragment["text"]
        places, none = at.get(fragment["id"], ((), False))
        parts, missing = locator.rest(units, chain) if chain else ([], [(0, len(units.text))])
        # 自动对上了大半、只差一截的，指定的多半是那一截；对不上那一截就是整个改过来
        joins = bool(parts and missing) and (none and not places or any(
            locator.matches(units.text[a:b], place) for a, b in missing for place in places))
        if (places or none) and not joins:
            parts, missing = [], [(0, len(units.text))]
        for part in parts:
            pieces = locator.pieces(part)
            if pieces:
                mark(fragment, part, pieces)
            else:
                lost(fragment, text if part is chain else text[units.starts[part.low]:units.ends[part.high - 1]],
                     f"每一段都不到 {CHARS} 个汉字或 {WORDS} 个英文词，没有标", [part])
        if places:
            left = []
            for a, b in missing:
                covered = [False] * (b - a)
                for place in places:
                    match = locator.matches(units.text[a:b], place)
                    if match:
                        runs = [u for _, start, n in match.runs for u in range(start, start + n)]
                        mark(fragment, match, {place: runs}, True)
                        covered[match.low:match.high] = [True] * (match.high - match.low)
                    elif not text:
                        spans.setdefault(place, []).append((*locator.bounds(place), fragment["id"], True))
                        notes.append(f"第 {fragment['id']} 个片段没有文字可核对，照指定的把整段都记成标出。")
                edges = [0, *(i for i in range(1, b - a) if covered[i] != covered[i - 1]), b - a]
                left += [(a + i, a + j) for i, j in zip(edges, edges[1:]) if not covered[i] and j - i >= PIECE]
            missing, options, why = left, (), "指定的几段以外，片段还有这一截没说在哪"
        if none:
            continue
        for a, b in missing:
            if not text:
                if not places:
                    lost(fragment, "", "解析报告时没认出这一处的文字，看着报告原件找", outside=outside)
            elif parts:
                lost(fragment, text[units.starts[a]:units.ends[b - 1]], "片段的这一截在附近找不到，别的已经对上")
            elif places:
                lost(fragment, text[units.starts[a]:units.ends[b - 1]], why)
            elif options:
                lost(fragment, text, why, options, outside)
            else:
                lost(fragment, text, "送检版的各章里找不到这些字，多半在封面、摘要、致谢这些不在章节里的地方", outside=outside)
    cited = {f["id"]: f["cited"] for f in fragments}
    known = {f["id"]: f["text"] for f in fragments}
    return {
        "marks": [describe(locator, place, spans[place], words, cited) for place in sorted(spans)],
        "unlocated": unlocated,
        "at": [{"fragment": number, "text": known[number], "file": file, "line": line}
               for number, (places, none) in sorted(at.items())
               for file, line in [*((doc.name, line) for doc, line, _ in map(locator.lines, places)), *[(None, None)] * none]],
    }


def size(text, words):
    """平台的数法：AIGC 报告里全是英文的片段按词，别的按字。"""
    return len(fanyu.WORDS.findall(text)) if words else len(fanyu.squash(text))


def describe(locator, place, spans, words, cited):
    flat = locator.flat
    doc, line, end_line = locator.lines(place)
    joined = []
    for a, b, number, _ in sorted(spans):
        if joined and a <= joined[-1][1]:
            joined[-1][1] = max(joined[-1][1], b)
            joined[-1][2] &= words[number]
        else:
            joined.append([a, b, words[number]])
    ids = sorted({number for _, _, number, _ in spans})
    whole = flat.shown(*locator.bounds(place))
    out = {
        "file": doc.name,
        "line": line,
        "end_line": end_line,
        "paragraph": flat.blocks[place[0]][1].paragraph,
        "chars": sum(size(flat.shown(a, b), by_word) for a, b, by_word in joined),
        # 段里有汉字的，整段还是按字
        "total": size(whole, all(by_word for _, _, by_word in joined) and not IS_CJK.search(whole)),
        "fragments": ids,
        "text": " …… ".join(flat.raw(a, b) for a, b, _ in joined),
        "cited": all(cited[i] for i in ids),
    }
    if any(by_hand for _, _, _, by_hand in spans):
        out["by_hand"] = True
    return out
