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
from documents import AuditError, squash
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
NESTED = re.compile(r"\s*(?:>|(?:[-*+]|\d{1,9}[.)]|\[\^[^\]\n]+\]:)\s)")
CONTEXT = 20  # 前后文各比几个单位
SAME, CLEAR = 0.5, 8  # 前后文对上一半算符合；至少有几个单位可比才能说不符
TIE = 4  # 前后文只多对上这么几个单位的，算分不出
CHARS, WORDS = 6, 4  # 一段里标出的够几个汉字、几个英文词才算
WHOLE = 0.9  # 表格里的短行，整行都标出才算
LISTED = 5  # 一处最多列几个候选

NUMBERING = re.compile(r"第[\d一二三四五六七八九十百]+(?:部分|[章节篇编])|[\W\d_]+")
# 前置、后置页，多半不在各章文件里。一行是一种，中英文的叫法算同一种
PAGES = [re.compile(names, re.IGNORECASE) for names in (
    "封面", "声明|授权书", "目录|contents(?![a-z])", "摘要|abstract(?![a-z])", "致谢|后记|acknowledge?ments?(?![a-z])",
    "附录|appendi(?:x|ces)(?![a-z])", "参考文献|references?(?![a-z])|bibliography", "攻读|简历|作者简介")]

MARKED = {"schema": int, "round": str, "platform": str, "chapters": dict,
          "report": {"number": (str, None), "sha256": str},
          "marks": [{"file": str, "line": int, "end_line": int, "paragraph": (int, None), "chars": int, "text": str}],
          "unlocated": [{"fragment": int, "text": str, "why": str, "outside": bool,
                         "candidates": [{"file": str, "line": int, "end_line": int}], "spots": [[(str, int)]]}],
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
    if not shaped(marked, MARKED) or not texts(marked["chapters"]) \
            or not all(shaped(spot[:1], [str]) and shaped(spot[1:], [int]) and len(spot) == 2 for u in marked["unlocated"] for spot in u["spots"]):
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

    def meets(self, other):
        return self.start < other.end and other.start < self.end

    def shares(self, other):
        """有没有一截是片段的同几个字对着稿子的同几个字。"""
        return any(d - f == d2 - f2 and d < d2 + n2 and d2 < d + n
                   for f, d, n in self.runs for f2, d2, n2 in other.runs)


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


def chains(fragment, index, low, high, reach):
    """稿子 [low, high) 里的几条，长的在前。互相搭着的只留一条，除非对法不同、落的段也不同（重复的句子挨着写）。"""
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
        if all(not chain.meets(c) or not chain.shares(c) and reach(chain) != reach(c) for c in out):
            out.append(chain)
    return out


def plain(title):
    """章名去掉编号、标点和知网加的「_第1部分」。"""
    return NUMBERING.sub("", title.replace("_", " ")).casefold()


def pages(title):
    """章名说的是哪几种前置、后置页；正文的章是空的。"""
    return {i for i, names in enumerate(PAGES) if names.search(title)}


def fitting(sides):
    """可比的前后文符不符合。"""
    return [same >= SAME * size for same, size in sides if size >= CLEAR]


class Entry:
    """一个片段找的结果。"""

    def __init__(self, fragment, units, options, at):
        self.fragment, self.units = fragment, units
        self.options = options  # 差不多一样好的几处
        self.good = []  # 其中和报告没有不符的：[(前后文对上几个单位, 一条)]
        self.why, self.outside = "", False
        self.places, self.none = at  # 人指定的
        # 知网那一处的起止认不准，字也就靠不住：只拿来列候选
        self.sure = bool(fragment["text"]) and fragment["exact"]
        self.pointed = False  # 整个照人指定的，不自动找
        self.chain = None  # 选定的一条
        self.taken = []  # 人指定的那几处对上的


class Locator:
    def __init__(self, here):
        self.here = here
        self.flat = Flat(here.docs, here.filled)
        self.words = {}
        self.draft = Units(self.flat.text, self.words)
        self.index = Index(self.draft.text)
        self.found = {}  # 片段的单位 → 几条；一样的片段只找一遍
        # 各级标题从第几格起、（连上级）叫什么、是哪几种前置后置页、上面的一级标题在第几份文件
        self.titles, above = [], []
        for i, (number, block) in enumerate(self.flat.blocks):
            level = self._level(i) if block.kind == "heading" else 0
            if not level:
                continue
            title = self.flat.text[slice(*self.bounds((i, 0)))]
            while above and above[-1][0] >= level:
                above.pop()
            above.append((level, plain(title), pages(title), number))
            self.titles.append((self.flat.first[i], {t[1] for t in above}, set().union(*(t[2] for t in above)),
                                above[0][3] if above[0][0] == 1 else None))
        self.title_starts = [t[0] for t in self.titles]
        self.known = set().union(*(t[1] for t in self.titles))
        # 摘要、致谢单独一份文件、里面不写标题的也算有
        self.pages = set().union(*(t[2] for t in self.titles), *(pages(doc.name) for doc in here.docs))

    def _level(self, i):
        """几级标题；引用、列表里的不分章节，算 0。"""
        number, block = self.flat.blocks[i]
        text = self.flat.docs[number].text
        line = text[text.rfind("\n", 0, block.start) + 1:block.end]
        if NESTED.match(line):
            return 0
        line = line.lstrip()
        # 没有 `#` 的看下一行画的是什么线
        return len(line) - len(line.lstrip("#")) or (1 if text[block.end:].lstrip().startswith("=") else 2)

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
            found = self.found[units.text] = self.chains(units.text, 0, len(self.draft.text))
        # 长片段可能只有一截在稿子里；但几个字的术语哪都有，不能算
        need = ENOUGH * size if size < 2 * PIECE else max(PIECE, 0.3 * size)
        return units, [c for c in found if c.same >= need and c.same >= ENOUGH * (c.high - c.low)]

    def chains(self, fragment, low, high):
        def reach(chain):
            """从哪一处到哪一处。"""
            return [self.place_of(self.draft.starts[unit]) for unit in (chain.start, chain.end - 1)]
        return chains(fragment, self.index, low, high, reach)

    def exact(self, text, low=0, high=None):
        """起不了头的短片段，一字不差才算。"""
        out, at = [], self.draft.text.find(text, low, high) if text else -1
        while at >= 0 and len(out) < PLACES:
            out.append(Chain([(0, at, len(text))]))
            at = self.draft.text.find(text, at + len(text), high)
        return out

    def chapter(self, unit):
        """在哪一章：连上级的各个标题、是哪几种前置后置页；`sure`：章名就在同一份文件里。"""
        at = self.draft.starts[unit]
        i = bisect.bisect_right(self.title_starts, at) - 1
        if i < 0:
            return set(), set(), False
        _, names, kinds, number = self.titles[i]
        return names, kinds, number == self.flat.blocks[self.flat.block_at(at)][0]

    def outside(self, title):
        """报告写明的这一章是前置、后置页，送检版里又没有。"""
        return bool(pages(title or "")) and plain(title) not in self.known and not pages(title) & self.pages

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
        title = fragment["chapter"] or ""
        if outside:
            return f"报告写着在「{title}」，不在送检版的各章里，正文里只是有一样的字"
        name, elsewhere = plain(title), f"报告写着在「{title}」，这些字在稿子的别的章里"
        here, kinds, sure = self.chapter(chain.start)
        # 摘要里的话正文常常照抄一遍，前后文也一样
        if pages(title) and sure and not kinds:
            return elsewhere
        fits = fitting(sides)
        # 两家分章和稿子不一定一样（知网把附录算在最后一章里）：前后文都符合的不看章名
        if len(fits) == 2 and all(fits):
            return ""
        if name in self.known:
            if sure and name not in here:
                return elsewhere
        elif name:
            return f"报告写着在「{title}」，稿子里没有这个章名，前后文也定不下来"
        return "" if any(fits) or not fits else "前后文和报告里的对不上"

    def settle(self, fragments, at):
        """每个片段落在哪一处。`at` 是人指定的，先落实，剩下的再分。"""
        entries = []
        for f in fragments:
            entry = Entry(f, *self.candidates(f), at.get(f["id"], ((), False)))
            entry.outside = self.outside(f["chapter"])
            for chain in entry.options:
                sides = self.sides(entry.units, chain, f)
                why = self.against(chain, f, sides, entry.outside)
                entry.why = entry.why or why
                if not why:
                    entry.good.append((sum(same for same, _ in sides), chain))
            entries.append(entry)
        self.assign(entries)
        for entry in entries:
            if not entry.places and not entry.none:
                continue
            text = entry.units.text
            missing = self.rest(entry.units, self.refine(text, entry.chain))[1] if entry.chain else ()
            # 自动对上了大半、只差一截的，指定的多半是那一截；对不上那一截就是整个改过来
            if missing and (not entry.places or any(self.matches(text[a:b], place) for a, b in missing for place in entry.places)):
                continue
            entry.pointed = True
            if entry.sure:
                entry.taken = [c for c in (self.matches(text, place) for place in entry.places) if c]
        if any(entry.pointed for entry in entries):
            self.assign(entries)
        for entry in entries:
            if entry.chain:
                entry.chain = self.refine(entry.units.text, entry.chain)
            elif entry.good:
                entry.why = f"这些字稿子里有 {len(entry.good)} 处，看章节、前后文和先后都分不出是哪一处"
                entry.options = [c for _, c in entry.good]
            if not entry.sure:
                entry.why = "报告里这一处的起止认不准，字不一定对，没有标：看着报告原件找"
        return entries

    def assign(self, entries):
        """同样的字有几处的，照前后文和先后分给各个片段。"""
        given = sorted((c.start, c.end) for entry in entries for c in entry.taken)
        taken = list(given)  # 选定的各条，按先后

        def free(chain, taken):
            i = bisect.bisect_left(taken, (chain.start, chain.end))
            return not any(t[0] < chain.end and chain.start < t[1] for t in taken[max(0, i - 1):i + 1])

        def choose(entry, chain):
            entry.chain = chain
            bisect.insort(taken, (chain.start, chain.end))

        waiting = []
        for i, entry in enumerate(entries):
            entry.chain = None
            if entry.pointed or not entry.sure or not entry.good:
                continue
            left = [g for g in entry.good if free(g[1], given)]
            if not left:
                entry.good, entry.why = [], "能对上的地方已经指定给别的片段了"
            elif len(left) == 1 == len(entry.good):
                choose(entry, left[0][1])
            else:
                entry.good = left
                waiting.append(i)
        changed = True
        while changed:
            changed = False
            # 报告照先后列：前面的片段定在哪、后面的定在哪，它就在中间
            lows, highs = [0], [len(self.draft.text)]
            for entry in entries:
                lows.append(max([lows[-1], *(c.end for c in entry.taken or [entry.chain] if c)]))
            for entry in reversed(entries):
                highs.append(min([highs[-1], *(c.start for c in entry.taken or [entry.chain] if c)]))
            highs.reverse()
            tied = {}
            for i in waiting:
                entry = entries[i]
                if entry.chain:
                    continue
                left = [g for g in entry.good if free(g[1], taken)] or entry.good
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
                # 一样的几处全都标了的，照先后一一对上；几处搭着的不行
                places = sorted(group[0][1], key=lambda c: c.start)
                if len(group) == len(places) and all(not entry.chain for entry, _ in group) \
                        and not any(c.meets(d) for c, d in zip(places, places[1:])):
                    for (entry, _), chain in zip(group, places):
                        choose(entry, chain)
                    changed = True

    def refine(self, fragment, chain):
        """在选定的那一处附近再对一遍：先前没拿来起头的常见词，在这里不多了。"""
        room = len(fragment) + GAP_UNITS
        near = self.chains(fragment, max(0, chain.start - room), min(len(self.draft.text), chain.end + room))
        return max([chain, *(c for c in near if c.start <= chain.start and chain.end <= c.end)], key=lambda c: c.same)

    def rest(self, units, chain):
        """主要的一条以外，片段头尾剩下的够长就在它前后接着找。交回（找到的几条, 没找到的几截）。"""
        out, missing = [chain], []
        for a, b, low, high in ((0, chain.low, max(0, chain.start - APART), chain.start),
                                (chain.high, len(units.text), chain.end, min(len(self.draft.text), chain.end + APART))):
            if b - a < PIECE:
                continue
            found = [c for c in self.chains(units.text[a:b], low, high) if c.same >= ENOUGH * (b - a)]
            if found:
                # 离得近的那一处
                near = max(found, key=lambda c: c.start) if a == 0 else min(found, key=lambda c: c.start)
                out.append(Chain([(f + a, d, n) for f, d, n in near.runs]))
            else:
                missing.append((a, b))
        return out, missing

    def pieces(self, chain):
        """按稿子的段切开：两份 {哪一处: 对上的单位}，够数的、不够数的。"""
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

        good = {place for place, units in found.items() if counts(place, units)}
        return ({place: units for place, units in found.items() if place in good},
                {place: units for place, units in found.items() if place not in good})

    def enough(self, units):
        latin = [u for u in units if ord(self.draft.text[u]) >= WORD]
        # 光是数字的不算词
        words = sum(any(map(str.isalpha, self.flat.text[self.draft.starts[u]:self.draft.ends[u]])) for u in latin)
        return len(units) - len(latin) >= CHARS or words >= WORDS

    def spots(self, options):
        """候选写成文件、行号、原文，只列头几处；另交回全部的位置，多得数不完的是空的。"""
        shown, everywhere = [], set()
        for chain in options:
            by_file = {}
            for unit in range(chain.start, chain.end):
                place = self.place_of(self.draft.starts[unit])
                by_file.setdefault(self.flat.blocks[place[0]][0], []).append(place)
                everywhere.add(place)
            places = max(by_file.values(), key=len)  # 跨到下一章的，列字多的那一份
            doc, line, _ = self.lines(places[0])
            _, _, end = self.lines(places[-1])
            spot = {"file": doc.name, "line": line, "end_line": end,
                    "text": doc.raw(doc.starts[line - 1], doc.starts[end] if end < len(doc.starts) else len(doc.text)).strip()}
            if len(shown) < LISTED and spot not in shown:
                shown.append(spot)
        listed = [(doc.name, line) for doc, line, _ in map(self.lines, sorted(everywhere))]
        return shown, [list(spot) for spot in dict.fromkeys(listed)] if len(options) < PLACES else []

    def matches(self, text, place):
        """片段的这一截（单位）在指定的那一处对上的一条；对不上是 None。"""
        low, high = self.units(place)
        if min(len(text), high - low) < SEED:
            here = self.draft.text[low:high]
            at = text.find(here)
            return Chain([(at, low, high - low)]) if at >= 0 else next(iter(self.exact(text, low, high)), None)
        best = next(iter(self.chains(text, low, high)), None)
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
    at = pointers(locator, found, args.at, notes)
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
        "unlocated": [{**{k: v for k, v in u.items() if k != "spots"}, "text": u["text"][:40],
                       "candidates": [{**c, "text": c["text"][:40]} for c in u["candidates"]]} for u in result["unlocated"]],
        "notes": notes,
    }


def pointers(locator, found, asked, notes):
    """人指定的：{片段编号: ([哪几处], 剩下的不在正文里)}。这次没提到的，沿用 marked.json 里还对得上的。"""
    known = {f["id"]: f for f in found["fragments"]}
    out = {}

    def fits(fragment, place):
        # 没认出字、起止认不准的没法核，照人说的
        return not fragment["text"] or not fragment["exact"] or \
            locator.matches(Units(locator.normal(fragment["text"]), locator.words).text, place)

    for number, file, line in asked:
        if number not in known:
            raise AuditError(f"--at 指定的第 {number} 个片段报告里没有（一共 {len(known)} 个）。")
        places, _ = out.setdefault(number, ([], []))
        if file is None:
            out[number][1].append(True)
            continue
        place = locator.find_place(file, line)
        if place is None:
            raise AuditError(f"--at {number}={file}:{line}：送检版的这一行不是一段文字（文件名照 round.json 的写）。")
        if not fits(known[number], place):
            raise AuditError(f"--at {number}={file}:{line}：第 {number} 个片段的字和这一段对不上。")
        if place not in places:
            places.append(place)
    path = locator.here.path("marked.json")
    if os.path.isfile(path):
        try:
            old = load_marked(path)
            why = not_of(old, locator.here) or ("" if old["report"]["sha256"] == found["report"]["sha256"] else "是照另一份报告做的")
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
                    place is None or not fits(fragment, place)):
                notes.append(f"原来指定过的第 {number} 个片段现在对不上了，没有沿用，再指定一次。")
                continue
            places, none = out.setdefault(number, ([], []))
            places.append(place) if place else none.append(True)
    return {number: (places, bool(none)) for number, (places, none) in out.items()}


def locate(locator, found, at, notes):
    fragments, platform = found["fragments"], found["platform"]
    spans, unlocated = {}, []  # 哪一处 → [(从第几格, 到第几格, 哪个片段, 是不是人指定的)]
    short = []  # 跨段的片段带到的、不够数的几个字：(哪个片段, 哪一处, 单位)

    def lost(entry, text, why, options=()):
        candidates, spots = locator.spots(options)
        unlocated.append({
            "fragment": entry.fragment["id"], "chapter": entry.fragment["chapter"],
            "chars": entry.fragment["chars"] if text == entry.fragment["text"] else size(text, platform),
            "text": text, "why": why, "outside": entry.outside, "candidates": candidates,
            # 字靠不住的，候选以外的地方也有可能
            "spots": spots if entry.sure else [],
        })

    def mark(fragment, chain, pieces, by_hand=False):
        for place, units in pieces.items():
            a, b = locator.draft.starts[units[0]], locator.draft.ends[units[-1]]
            if units[-1] == chain.end - 1 and re.search(r"[^\w\s]\s*\Z", fragment["text"]) or place != max(pieces):
                text, end = locator.flat.text, locator.bounds(place)[1]
                while b < end and re.match(r"[^\w\s]", text[b]) and text[b] not in (GAP, BREAK):
                    b += 1  # 跟着的标点也是标出的
            spans.setdefault(place, []).append((a, b, fragment["id"], by_hand))

    def by_hand(entry, a, b, place):
        """人指定的一处，和片段的第 a 到第 b 个单位对。交回对上的一条。"""
        match = locator.matches(entry.units.text[a:b], place)
        if match:
            mark(entry.fragment, match, {place: [u for _, start, n in match.runs for u in range(start, start + n)]}, True)
        return match

    for entry in locator.settle(fragments, at):
        fragment, units, chain = entry.fragment, entry.units, entry.chain
        text, number = fragment["text"], fragment["id"]
        if not entry.sure:
            whole = [place for place in entry.places if not text or not by_hand(entry, 0, len(units.text), place)]
            for place in whole:
                spans.setdefault(place, []).append((*locator.bounds(place), number, True))
            if whole:
                where = "、".join(f"{doc.name} 第 {line} 行" for doc, line, _ in map(locator.lines, whole))
                notes.append(f"第 {number} 个片段没有靠得住的文字可核对，照指定的把整段都记成标出：{where}。")
            if not entry.places and not entry.none:
                lost(entry, text, entry.why if text else "解析报告时没认出这一处的文字，看着报告原件找", entry.options)
            continue
        parts, missing = locator.rest(units, chain) if chain else ([], [(0, len(units.text))])
        for part in parts:
            pieces, few = locator.pieces(part)
            if pieces:
                mark(fragment, part, pieces)
                short += [(number, place, few[place]) for place in few]
            else:
                lost(entry, text if part is chain else text[units.starts[part.low]:units.ends[part.high - 1]],
                     f"每一段都不到 {CHARS} 个汉字或 {WORDS} 个英文词，没有标", [part])
        options, why = entry.options, entry.why
        if entry.places:
            left = []
            for a, b in missing:
                covered = [False] * (b - a)
                for place in entry.places:
                    match = by_hand(entry, a, b, place)
                    if match:
                        covered[match.low:match.high] = [True] * (match.high - match.low)
                edges = [0, *(i for i in range(1, b - a) if covered[i] != covered[i - 1]), b - a]
                left += [(a + i, a + j) for i, j in zip(edges, edges[1:]) if not covered[i] and j - i >= PIECE]
            missing, options, why = left, (), "指定的几段以外，片段还有这一截没说在哪"
        if entry.none:
            continue
        for a, b in missing:
            if parts:
                lost(entry, text[units.starts[a]:units.ends[b - 1]], "片段的这一截在附近找不到，别的已经对上")
            elif entry.places:
                lost(entry, text[units.starts[a]:units.ends[b - 1]], why)
            elif options:
                lost(entry, text, why, options)
            else:
                lost(entry, text, "送检版的各章里找不到这些字，多半在封面、摘要、致谢这些不在章节里的地方")
    few = []
    for number, place, units in short:
        if place not in spans:
            doc, line, _ = locator.lines(place)
            few.append(f"第 {number} 个片段的「{locator.flat.raw(locator.draft.starts[units[0]], locator.draft.ends[units[-1]])}」（{doc.name} 第 {line} 行）")
    if few:
        notes.append(f"跨段的片段还带到别的段几个字，不够数，没有标：{'；'.join(few)}。")
    cited = {f["id"]: f["cited"] for f in fragments}
    known = {f["id"]: f["text"] for f in fragments}
    return {
        "marks": [describe(locator, place, spans[place], platform, cited) for place in sorted(spans)],
        "unlocated": unlocated,
        "at": [{"fragment": number, "text": known[number], "file": file, "line": line}
               for number, (places, none) in sorted(at.items())
               for file, line in [*((doc.name, line) for doc, line, _ in map(locator.lines, places)), *[(None, None)] * none]],
    }


def size(text, platform):
    """平台的数法：AIGC 报告里没有汉字的按词，别的按字。跨段的片段切开以后各数各的。"""
    return fanyu.count(text) if platform == "fanyu" else len(squash(text))


def describe(locator, place, spans, platform, cited):
    flat = locator.flat
    doc, line, end_line = locator.lines(place)
    joined = []
    for a, b, _, _ in sorted(spans):
        if joined and a <= joined[-1][1]:
            joined[-1][1] = max(joined[-1][1], b)
        else:
            joined.append([a, b])
    ids = sorted({number for _, _, number, _ in spans})
    out = {
        "file": doc.name,
        "line": line,
        "end_line": end_line,
        "paragraph": flat.blocks[place[0]][1].paragraph,
        "chars": sum(size(flat.shown(a, b), platform) for a, b in joined),
        "total": size(flat.shown(*locator.bounds(place)), platform),
        "fragments": ids,
        "text": " …… ".join(flat.raw(a, b) for a, b in joined),
        "cited": all(cited[i] for i in ids),
    }
    if any(by_hand for _, _, _, by_hand in spans):
        out["by_hand"] = True
    return out
