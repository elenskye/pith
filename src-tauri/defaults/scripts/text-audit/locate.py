"""把报告里的片段对回送检版的段落。

片段和稿子拆成单位（一个汉字或一个词）来比：标点、空白、引用标注、占位符写成什么样都不影响。
短的相同处连成一条，中间隔着引用编号、公式也接得上；同样的字稿子里有几处的，看前后文、章节和先后。
"""

import bisect
import difflib
import re

from documents import AuditError
from overlap import common_prefix
from report import against_round, read_report
from rounds import BREAK, GAP, SCHEMA, Flat, Round, Units, load_json, normalize, visible

SEED = 4  # 几个单位相同才当一截
COMMON = 30  # 出现得比这还多的是术语
GAP_UNITS = 80  # 两截之间最多隔几个单位（一串引用有这么长）
PIECE = 13  # 剩下的够这么长才再找、才说没找到
ENOUGH = 0.6  # 对上的占到这么多才算找到
CONTEXT = 20  # 前后文各比几个单位
CHARS, WORDS = 6, 4  # 一段里标出的够几个汉字、几个英文词才算

NUMBERING = re.compile(r"[\W\d_]+|第\d+部分")


def add_command(commands, positive):
    p = commands.add_parser("locate", help="片段对回段落", description="把报告里的片段对回送检版的段落")
    p.add_argument("report", metavar="报告", help="报告原件，或 report 存下的 report.json")
    p.add_argument("--round", required=True, metavar="文件夹", help="轮次文件夹")
    p.add_argument("--save", action="store_true", help="存成轮次文件夹里的 marked.json，只打印摘要")
    p.set_defaults(run=run)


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
        grams = []
        for i in range(len(fragment) - SEED + 1):
            places = self.places.get(fragment[i:i + SEED], ())
            grams.append(places[bisect.bisect_left(places, low):bisect.bisect_right(places, high - SEED)])
        # 到处都是的词先不拿来起头；全是这种词的照样用
        most = COMMON if any(0 < len(g) <= COMMON for g in grams) else len(self.text)
        reach, out = {}, []  # 对角线 → 已经接到片段哪里
        for i, places in enumerate(grams):
            if len(places) > most:
                continue
            for at in places:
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
        for j in range(i - 1, -1, -1):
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
        if out and chain.same < 0.9 * out[0].same:
            break
        if all(chain.end <= c.start or c.end <= chain.start for c in out):
            out.append(chain)
    return out


def plain(title):
    """章名去掉编号、标点和知网加的「_第1部分」。"""
    return NUMBERING.sub("", title.replace("_", " ")).casefold()


class Locator:
    def __init__(self, here):
        self.flat = Flat(here.docs, here.filled)
        self.words = {}
        self.draft = Units(self.flat.text, self.words)
        self.index = Index(self.draft.text)
        # 一级标题各从第几格起、叫什么
        self.titles = []
        for i, (_, block) in enumerate(self.flat.blocks):
            if block.kind == "heading" and self._level(i) == 1:
                end = self.flat.first[i + 1] if i + 1 < len(self.flat.first) else len(self.flat.text)
                self.titles.append((self.flat.first[i], plain(self.flat.text[self.flat.first[i]:end])))
        self.title_starts = [t[0] for t in self.titles]

    def _level(self, i):
        number, block = self.flat.blocks[i]
        raw = self.flat.docs[number].text[block.start:block.end].lstrip()
        return len(raw) - len(raw.lstrip("#")) or (1 if raw.rstrip()[-1] == "=" else 2)

    def chapter(self, unit):
        i = bisect.bisect_right(self.title_starts, self.draft.starts[unit]) - 1
        return self.titles[i][1] if i >= 0 else ""

    def candidates(self, fragment):
        """交回（片段的单位, 几处差不多一样好的）。"""
        units = Units(self.normal(fragment["text"]), self.words)
        size = len(units.text)
        if not size:
            return units, []
        found = chains(units.text, self.index, 0, len(self.draft.text))
        # 长片段可能只有一截在稿子里；但几个字的术语哪都有，不能算
        need = ENOUGH * size if size < 2 * PIECE else max(PIECE, 0.3 * size)
        return units, [c for c in found if c.same >= need and c.same >= ENOUGH * (c.high - c.low)]

    def normal(self, text):
        return normalize(text, self.flat.table)

    def around(self, chain, fragment):
        """前后文对上几个单位。"""
        before = Units(self.normal(fragment.get("before") or ""), self.words).text[-CONTEXT:]
        after = Units(self.normal(fragment.get("after") or ""), self.words).text[:CONTEXT]
        text = self.draft.text
        pairs = ((before, text[max(0, chain.start - CONTEXT):chain.start]), (after, text[chain.end:chain.end + CONTEXT]))
        return sum(m.size for a, b in pairs
                   for m in difflib.SequenceMatcher(None, a, b, autojunk=False).get_matching_blocks() if m.size > 1)

    def settle(self, fragments, notes):
        """每个片段落在哪一处。只有一处的先定，剩下的夹在它们中间选。"""
        found = [self.candidates(f) for f in fragments]
        chosen = [c[0] if len(c) == 1 else None for _, c in found]
        for i, (_, options) in enumerate(found):
            if len(options) < 2:
                continue
            low = max((c.end for c in chosen[:i] if c), default=0)
            high = min((c.start for c in chosen[i + 1:] if c), default=len(self.draft.text))
            taken = [c for c in chosen if c]
            near = [self.around(c, fragments[i]) for c in options]
            title = plain(fragments[i]["chapter"] or "")

            def rank(n):
                c = options[n]
                return (all(c.end <= t.start or t.end <= c.start for t in taken), near[n] >= max(near) - 2,
                        bool(title) and self.chapter(c.start) == title, low <= c.start and c.end <= high)

            order = sorted(range(len(options)), key=lambda n: (rank(n), -options[n].start), reverse=True)
            chosen[i] = options[order[0]]
            if rank(order[0]) == rank(order[1]):
                notes.append(f"第 {fragments[i]['id']} 个片段的字在稿子里有几处一样的，分不出是哪一处，取了前面的。")
        return [(units, chain and self.refine(units.text, chain)) for (units, _), chain in zip(found, chosen)]

    def refine(self, fragment, chain):
        """在选定的那一处附近再对一遍：先前没拿来起头的常见词，在这里不多了。"""
        room = len(fragment) + GAP_UNITS
        near = chains(fragment, self.index, max(0, chain.start - room), min(len(self.draft.text), chain.end + room))
        return max([chain, *(c for c in near if c.start <= chain.start and chain.end <= c.end)], key=lambda c: c.same)

    def rest(self, units, chain):
        """主要的一条以外，片段头尾剩下的够长就在它前后接着找。交回（找到的几条, 没找到的几截）。"""
        out, missing = [chain], []
        for a, b, low, high in ((0, chain.low, 0, chain.start),
                                (chain.high, len(units.text), chain.end, len(self.draft.text))):
            if b - a < PIECE:
                continue
            found = [c for c in chains(units.text[a:b], self.index, low, high) if c.same >= ENOUGH * (b - a)]
            if found:
                # 离得近的那一处
                near = max(found, key=lambda c: c.start) if a == 0 else min(found, key=lambda c: c.start)
                out.append(near)
            else:
                missing.append((a, b))
        return out, missing


def run(args):
    here = Round(args.round)
    locator = Locator(here)
    if args.report.lower().endswith(".json"):
        found = load_json(args.report, "报告的解析结果")
        if not isinstance(found, dict) or found.get("command") != "report" or found.get("schema") != SCHEMA:
            raise AuditError(f"不是 report 存下的结果：{args.report}")
        if not all({"id", "chapter", "chars", "text", "cited"} <= f.keys() for f in found.get("fragments", [{}])):
            raise AuditError(f"report 的结果缺了东西，重跑一遍 report --save：{args.report}")
    else:
        found = read_report(args.report, locator.flat)
    notes = against_round(found, here)
    result = {
        "schema": SCHEMA,
        "round": here.name,
        "platform": here.platform,
        "chapters": here.chapters,
        **locate(locator, found["fragments"], notes),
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
        "places": [{k: m[k] for k in ("file", "line", "end_line", "chars", "total", "cited")} for m in result["marks"]],
        "unlocated": [{**u, "text": u["text"][:40]} for u in result["unlocated"]],
        "notes": notes,
    }


def locate(locator, fragments, notes):
    spans, unlocated = {}, []  # 第几段 → [(从第几格, 到第几格, 哪个片段)]

    def lost(fragment, text, why):
        unlocated.append({"fragment": fragment["id"], "chars": fragment["chars"] if text == fragment["text"] else visible(text),
                          "text": text, "why": why})

    for fragment, (units, chain) in zip(fragments, locator.settle(fragments, notes)):
        if not fragment["text"]:
            lost(fragment, "", "解析报告时没认出这一处的文字，看着报告原件找。")
            continue
        if not chain:
            lost(fragment, fragment["text"], "送检版的各章里找不到这些字，多半在封面、摘要、致谢这些不在章节里的地方。")
            continue
        parts, missing = locator.rest(units, chain)
        for a, b in missing:
            lost(fragment, fragment["text"][units.starts[a]:units.ends[b - 1]], "片段的这一截在送检版的各章里找不到，别的已经对上。")
        for part in parts:
            for block, a, b in by_block(locator, part, fragment["text"]):
                spans.setdefault(block, []).append((a, b, fragment["id"]))
    cited = {f["id"]: f["cited"] for f in fragments}
    marks = []
    for block in sorted(spans):
        marks.append(describe(locator.flat, block, spans[block], cited))
    return {"marks": marks, "unlocated": unlocated}


def by_block(locator, chain, text):
    """按稿子的段切开，每段标出的从哪格到哪格；太少的不算。"""
    flat, draft = locator.flat, locator.draft
    pieces = {}
    for _, at, size in chain.runs:
        for unit in range(at, at + size):
            pieces.setdefault(flat.block_at(draft.starts[unit]), []).append(unit)
    def weight(units):
        words = sum(draft.text[u] >= "\U00040000" for u in units)
        return (len(units) - words) / CHARS + words / WORDS

    # 每段都只沾到几个字的，算在最多的那段
    enough = min(1, max(map(weight, pieces.values())))
    out = []
    for block, units in pieces.items():
        if weight(units) < enough:
            continue
        a, b = draft.starts[units[0]], draft.ends[units[-1]]
        if units[-1] == chain.end - 1 and re.search(r"[^\w\s]\s*\Z", text) or block != max(pieces):
            while b < len(flat.text) and re.match(r"[^\w\s]", flat.text[b]) and flat.text[b] not in (GAP, BREAK):
                b += 1  # 跟着的标点也是标出的
        out.append((block, a, b))
    return out


def describe(flat, block, spans, cited):
    number, piece = flat.blocks[block]
    doc = flat.docs[number]
    joined = []
    for a, b, _ in sorted(spans):
        if joined and a <= joined[-1][1]:
            joined[-1][1] = max(joined[-1][1], b)
        else:
            joined.append([a, b])
    end = flat.first[block + 1] - 1 if block + 1 < len(flat.first) else len(flat.text)
    ids = sorted({i for _, _, i in spans})
    return {
        "file": doc.name,
        "line": doc.line(piece.start),
        "end_line": doc.line(piece.end - 1),
        "paragraph": piece.paragraph,
        "chars": sum(visible(flat.text[a:b]) for a, b in joined),
        "total": visible(flat.text[flat.first[block]:end]),
        "fragments": ids,
        "text": " …… ".join(flat.raw(a, b) for a, b in joined),
        "cited": all(cited[i] for i in ids),
    }
