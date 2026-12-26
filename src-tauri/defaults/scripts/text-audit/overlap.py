"""重合定位：稿件里哪几处和别的文件字面上相同或只差几个字。

归一成一串「单位」（一个汉字或一个词）→ 哈希找种子 → 连成片段 → 同一处只留最长的 → 对回原文。
每个单位编成一个字符，切片、比较、查表都在 C 里跑。
"""

import array
import bisect
import difflib
import heapq
import itertools
import json
import os
import re
import unicodedata

from documents import CJK, HIDDEN, AuditError, read_all

INTERFACE = 3

JOINT = "\ue003"
MARK = "\u0300-\u036f"  # 组合用的重音，跟着前面的字母
REST = f"(?:[^\\W_{CJK}]|{JOINT}|[{MARK}])*"
TOKEN = re.compile(f"[{CJK}]+|(?:[^\\W_{CJK}]|{JOINT}){REST}(?:['’][^\\W\\d_{CJK}]{REST})*")
# 行尾断开的英文词：接口换成 JOINT，算一个词
BROKEN = re.compile(f"(?<=[^\\W\\d_{CJK}])[-\u00ad\u2010\u2011][ \t]*\n[ \t]*(?=[^\\W\\d_{CJK}])")
IS_CHARACTER = re.compile(f"[{CJK}]")
QUOTED = re.compile("“[^“”]*”|「[^「」]*」|『[^『』]*』|\"[^\"\n]*\"")

WORD = 0x40000  # 词的编号从这里起，不和真字撞
UNKNOWN = "\ue000"  # 对方有、稿件没有的词
END_OF_SOURCE = "\ue001"
END_OF_DRAFT = "\ue002"

SHORT = 6  # 短种子的长度
MAX_GAP = 6  # 两段之间最多隔几个单位还算一处
KEEP = 8  # 一个短种子最多跟对方的几处
PLACES = 20  # 稿件里反复出现的，除第一处外最多列几处
STRIDE = 2000  # 短种子一次最多往前接多远：成片重复的字不会接成平方级


def add_command(commands, positive):
    p = commands.add_parser("overlap", help="重合定位", description="列出稿件和别的文件重合的地方")
    p.add_argument("paths", nargs="+", metavar="稿件", help="Markdown、txt 或报告文件夹")
    p.add_argument("--against", nargs="+", required=True, metavar="对方", help="拿来对的文件或文件夹（连子文件夹）")
    p.add_argument("--min", type=positive, default=13, metavar="字", help="中文至少连着几个字才算（默认 13，最小 5）")
    p.add_argument("--min-words", type=positive, default=8, metavar="词", help="英文至少连着几个词才算（默认 8，最小 4）")
    p.add_argument("--limit", type=positive, default=100, metavar="条", help="最多列几条，先留长的（默认 100）")
    p.set_defaults(run=run)


# ---------- 归一 ----------

def character_table():
    path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "t2s.json")
    try:
        with open(path, encoding="utf-8") as f:
            data = json.load(f)
        pairs = dict(zip(data["traditional"], data["simplified"]))
    except (OSError, ValueError, KeyError, TypeError):
        raise AuditError("简繁字表 t2s.json 不在或坏了。")
    # 兼容汉字、部首（PDF 里抄出来常有）和全角字母，都是一个换一个，位置不动
    for code in itertools.chain(range(0x2E80, 0x2FE0), range(0xF900, 0xFB00), range(0xFF01, 0xFF5F)):
        plain = unicodedata.normalize("NFKC", chr(code))
        if len(plain) == 1 and plain != chr(code):
            pairs[chr(code)] = pairs.get(plain, plain)
    return str.maketrans(pairs)


def fold_word(word):
    """连字、上标、重音、大小写。"""
    plain = unicodedata.normalize("NFKD", word.replace("’", "'"))
    return "".join(c for c in plain if not unicodedata.combining(c)).casefold()


class Stream:
    """几份文件接成一串单位，每个单位记着在哪份文件的哪几个字。"""

    def __init__(self, docs, table, words, learn, separator):
        self.docs = docs
        self.first = []  # 每份文件从第几个单位起
        starts, ends, parts = array.array("I"), array.array("I"), []
        size = 0
        for doc in docs:
            self.first.append(size)
            masked = BROKEN.sub(lambda m: JOINT * len(m.group()), whole(doc).translate(table))
            for m in TOKEN.finditer(masked):
                a, b = m.span()
                word = m.group()
                if IS_CHARACTER.match(word):
                    parts.append(word)
                    starts.extend(range(a, b))
                    ends.extend(range(a + 1, b + 1))
                    size += b - a
                    continue
                starts.append(a)
                ends.append(b)
                size += 1
                word = fold_word(word.replace(JOINT, ""))
                code = words.get(word)
                if code is None:
                    code = UNKNOWN
                    if learn and WORD + len(words) <= 0x10FFFF:
                        code = words[word] = chr(WORD + len(words))
                parts.append(code)
            parts.append(separator)
            starts.append(len(doc.text))
            ends.append(len(doc.text))
            size += 1
        self.text = "".join(parts)
        self.starts, self.ends = starts, ends

    def doc(self, at):
        return bisect.bisect_right(self.first, at) - 1

    def span(self, a, b):
        """第 a 到第 b 个单位在原文的起止。"""
        return self.starts[a], self.ends[b - 1]

    def raw(self, a, b):
        start, end = self.span(a, b)
        return self.docs[self.doc(a)].raw(start, end)


def whole(doc):
    """整份文件，不算正文的盖掉，长度不变。"""
    out, at = [], 0
    for block in doc.blocks:
        out.append(HIDDEN * (block.start - at))
        out.append(block.masked)
        at = block.end
    out.append(HIDDEN * (len(doc.text) - at))
    return "".join(out)


# ---------- 找片段 ----------

def common_prefix(a, i, b, j, limit):
    """a[i:]、b[j:] 开头相同的有多长。"""
    limit = min(limit, len(a) - i, len(b) - j)
    low, step = 0, 16
    while low < limit:
        step = min(step, limit - low)
        if a[i + low:i + low + step] == b[j + low:j + low + step]:
            low += step
            step *= 2
        elif step == 1:
            break
        else:
            step = max(1, step // 4)
    return low


class Weights:
    """够不够长：汉字按 --min、词按 --min-words 各占一份，中英混排加起来满一份就算。"""

    def __init__(self, min_chars, min_words):
        self.char, self.word = min_words, min_chars
        self.enough = min_chars * min_words

    def sums(self, text):
        each = (self.word if c >= "\U00040000" or c == UNKNOWN else self.char for c in text)
        return array.array("Q", itertools.accumulate(each, initial=0))


class Automaton:
    """稿件的后缀自动机：拿对方从头走一遍，就知道稿件每个字往前最长能逐字对上多少、在对方哪里。"""

    def __init__(self, text):
        self.next, self.link, self.size = [{}], array.array("i", [-1]), array.array("I", [0])
        self.ends = array.array("I", [0])  # 稿件的每个前缀落在哪个状态
        last = 0
        for char in text:
            state, at = self._add({}, self.size[last] + 1), last
            while at >= 0 and char not in self.next[at]:
                self.next[at][char] = state
                at = self.link[at]
            if at < 0:
                self.link[state] = 0
            else:
                old = self.next[at][char]
                if self.size[old] != self.size[at] + 1:
                    copy = self._add(dict(self.next[old]), self.size[at] + 1)
                    self.link[copy] = self.link[old]
                    self.link[old] = copy
                    while at >= 0 and self.next[at].get(char) == old:
                        self.next[at][char] = copy
                        at = self.link[at]
                    old = copy
                self.link[state] = old
            last = state
            self.ends.append(state)

    def _add(self, following, size):
        self.next.append(following)
        self.link.append(0)
        self.size.append(size)
        return len(self.next) - 1

    def longest(self, source):
        """交回（长度, 对方里到哪为止），一个状态一格。一样长的取对方最先出现的。"""
        following, link, size = self.next, self.link, self.size
        best, where = array.array("I", bytes(4 * len(size))), array.array("I", bytes(4 * len(size)))
        state = length = 0
        for end, char in enumerate(source, 1):
            while state > 0 and char not in following[state]:
                state = link[state]
                length = size[state]
            state = following[state].get(char, 0)
            length = length + 1 if state else 0
            if length > best[state]:
                best[state], where[state] = length, end
        order = sorted(range(1, len(size)), key=size.__getitem__)
        # 长的对上了，它的后缀也都对上了
        for state in reversed(order):
            up = link[state]
            if best[state] and up and (best[up] < size[up] or where[state] < where[up]):
                best[up], where[up] = size[up], where[state]
        for state in order:
            if not best[state]:
                best[state], where[state] = best[link[state]], where[link[state]]
        return best, where


def exact_runs(draft, source, enough, sums):
    """所有够长的逐字重合，每处都接到最长；互相不包含，可以相交。"""
    automaton = Automaton(draft)
    best, where = automaton.longest(source)
    ends = automaton.ends
    for end in range(1, len(draft) + 1):
        size = best[ends[end]]
        if sums[end] - sums[end - size] >= enough and (end == len(draft) or best[ends[end + 1]] <= size):
            yield end - size, where[ends[end]] - size, size


def short_runs(draft, source, size):
    """短种子：找被改动打断的那几截。"""
    seen = {}
    for at in range(len(draft) - size + 1):
        gram = draft[at:at + size]
        # 「的的的」「哈哈哈」这种哪都对得上，不当种子
        if gram not in seen and len(set(gram)) > 2:
            seen[gram] = []
    for at in range(len(source) - size + 1):
        places = seen.get(source[at:at + size])
        if places is not None and len(places) < KEEP:
            places.append(at)
    reach = {}  # 对角线 → 已经接到稿件哪里
    for at in range(len(draft) - size + 1):
        for other in seen.get(draft[at:at + size], ()):
            line = other - at
            if reach.get(line, 0) >= at + size:
                continue
            run = common_prefix(draft, at, source, other, STRIDE)
            reach[line] = at + run
            yield at, other, run


def merge_runs(runs):
    """同一条对角线上挨着、叠着的并成一段，按稿件里的先后排。"""
    out = []
    for line, at, size in sorted((other - at, at, size) for at, other, size in runs):
        if out and out[-1][0] == line and at <= out[-1][1] + out[-1][2]:
            out[-1][2] = max(out[-1][2], at + size - out[-1][1])
        else:
            out.append([line, at, size])
    return sorted((at, at + line, size) for line, at, size in out)


def chain(runs, draft, source, size):
    """隔得近的前后几段连成一处。交回一组组（稿件起点, 对方起点, 长度）。"""
    chains = []
    tail = {}  # 对角线 → 最近一处以它收尾的
    for at, other, length in runs:
        best = None
        for line in range(other - at - MAX_GAP, other - at + MAX_GAP + 1):
            found = tail.get(line)
            if found is None:
                continue
            a, o, n = chains[found][-1]
            gap, gap_other = at - (a + n), other - (o + n)
            # 多出或少了重复的字时两段会叠几个：叠的归前一段
            cut = max(0, -gap, -gap_other)
            if max(gap, gap_other) + cut > MAX_GAP or length - cut < size or a >= at or o >= other:
                continue
            if draft.doc(a) != draft.doc(at) or source.doc(o) != source.doc(other):
                continue
            cost = (cut + max(gap, gap_other), -found)
            if best is None or cost < best[0]:
                best = (cost, found, cut)
        if best:
            _, found, cut = best
            chains[found].append((at + cut, other + cut, length - cut))
        else:
            found = len(chains)
            chains.append([(at, other, length)])
        tail[other - at] = found
    return chains


def clip(runs, low, high):
    """只留稿件 [low, high) 里的。"""
    out = []
    for at, other, size in runs:
        a, b = max(at, low), min(at + size, high)
        if a < b:
            out.append((a, other + a - at, b - a))
    return out


def select(candidates, weight, enough, length):
    """稿件的同一处只留重合最多的那一份；两处可以搭着几个字，一多半已经报过的才不再报。

    每次取没报过的部分最长的；取出来时算的已经旧了就按新的放回去再排。
    """
    covered = bytearray(length)
    picked = []

    def rest(runs):
        """还该报的几截，和其中没报过的有多少。"""
        low, high = runs[0][0], runs[-1][0] + runs[-1][2]
        if not covered.count(1, low, high):
            return [runs], weight(runs)
        fresh = [clip(runs, *m.span()) for m in re.compile(b"\0+").finditer(covered, low, high)]
        pieces = [p for p in fresh if weight(p) >= enough]
        if pieces:
            return pieces, sum(map(weight, pieces))
        left = sum(map(weight, fresh))
        return ([runs], left) if 2 * left >= weight(runs) else ([], 0)

    queue = [(-weight(runs), runs[0][0], runs) for runs in candidates]
    queue = [item for item in queue if -item[0] >= enough]
    heapq.heapify(queue)
    while queue:
        total, low, runs = heapq.heappop(queue)
        pieces, left = rest(runs)
        if pieces and left < -total:
            heapq.heappush(queue, (-left, low, runs))
            continue
        for piece in pieces:
            a, b = piece[0][0], piece[-1][0] + piece[-1][2]
            picked.append(piece)
            covered[a:b] = b"\1" * (b - a)
    return picked


# ---------- 写成结果 ----------

def by_paragraph(runs, draft, weight, enough):
    """跨了几段的按稿件的段切开；切出来不够长的并进前面那截。"""
    starts = draft.docs[draft.doc(runs[0][0])].block_starts
    low, high = runs[0][0], runs[-1][0] + runs[-1][2]
    pieces = []
    at = low
    while at < high:
        block = bisect.bisect_right(starts, draft.starts[at]) - 1
        stop = high
        if block + 1 < len(starts):
            stop = min(high, bisect.bisect_left(draft.starts, starts[block + 1], at, high))
        if weight(clip(runs, low, stop)) >= enough:
            pieces.append([low, stop])
            low = stop
        elif stop == high:
            if pieces:
                pieces[-1][1] = high
            else:
                pieces.append([low, high])
        at = stop
    return [piece for a, b in pieces for piece in [clip(runs, a, b)] if piece]


def differences(runs, draft, source):
    """两段逐字的中间那几个字各是什么；交回（不同的几处, 相同的字）。"""
    out, same = [], [draft.text[a:a + n] for a, _, n in runs]
    for (a, o, n), (a2, o2, _) in zip(runs, runs[1:]):
        left, right = draft.text[a + n:a2], source.text[o + n:o2]
        for tag, i, j, k, m in difflib.SequenceMatcher(None, left, right, autojunk=False).get_opcodes():
            if tag == "equal":
                same.append(left[i:j])
            else:
                out.append({
                    "manuscript": draft.raw(a + n + i, a + n + j) if i < j else "",
                    "source": source.raw(o + n + k, o + n + m) if k < m else "",
                })
    return out, "".join(same)


def fold_repeats(pieces, draft):
    """归一后一模一样的逐字重合（多半是稿件自己的术语）并到第一处。交回（片段, 稿件里别的几处）。"""
    out, first = [], {}
    for runs in sorted(pieces, key=lambda runs: runs[0][0]):
        low, high = runs[0][0], runs[-1][0] + runs[-1][2]
        if sum(n for _, _, n in runs) == high - low == runs[-1][1] + runs[-1][2] - runs[0][1]:
            text = draft.text[low:high]
            if text in first:
                first[text].append((low, high))
                continue
            first[text] = []
            out.append((runs, first[text]))
        else:
            out.append((runs, []))
    return out


def elsewhere(source, low, high):
    """对方里同样的这一段还在哪几行出现，最多 3 处。"""
    def spot(at):
        doc = source.docs[source.doc(at)]
        return doc.name, doc.line(source.starts[at])

    text, here, out = source.text[low:high], spot(low), []
    at = source.text.find(text)
    for _ in range(100):
        if at < 0 or len(out) == 3:
            break
        if spot(at) != here and spot(at) not in out:
            out.append(spot(at))
        at = source.text.find(text, at + 1)
    return [{"file": name, "line": line} for name, line in out]


def quote_marks(draft):
    """稿件里每个单位在不在引号或引用块里。"""
    marks = bytearray(len(draft.text))
    for number, doc in enumerate(draft.docs):
        low = draft.first[number]
        high = draft.first[number + 1] if number + 1 < len(draft.docs) else len(draft.text)
        for block in doc.blocks:
            spans = [(0, len(block.masked))] if block.kind == "quote" else [m.span() for m in QUOTED.finditer(block.masked)]
            for a, b in spans:
                i = bisect.bisect_left(draft.starts, block.start + a, low, high)
                j = bisect.bisect_left(draft.starts, block.start + b, low, high)
                marks[i:j] = b"\1" * (j - i)
    return marks


def place(stream, a, b):
    doc = stream.docs[stream.doc(a)]
    start, end = stream.span(a, b)
    return {"file": doc.name, "line": doc.line(start), "end_line": doc.line(end - 1), "text": doc.raw(start, end)}


def describe(runs, repeats, draft, source, marks):
    def quoted(a, b):
        return marks.count(1, a, b) >= 0.9 * (b - a)

    def spot(a, b):
        doc = draft.docs[draft.doc(a)]
        return {"file": doc.name, "line": doc.line(draft.starts[a]), "quoted": quoted(a, b)}

    low, high = runs[0][0], runs[-1][0] + runs[-1][2]
    other, other_end = runs[0][1], runs[-1][1] + runs[-1][2]
    changes, same = differences(runs, draft, source)
    words = sum(c >= "\U00040000" for c in same)
    ratio = 2 * len(same) / (high - low + other_end - other)
    here = place(draft, low, high)
    doc = draft.docs[draft.doc(low)]
    block = doc.blocks[bisect.bisect_right(doc.block_starts, draft.starts[low]) - 1]
    here["paragraph"] = block.paragraph
    there = place(source, other, other_end)
    return {
        "manuscript": here,
        "source": there,
        "chars": len(same) - words,
        "words": words,
        "similarity": 1.0 if not changes else min(0.999, round(ratio, 3)),
        "verbatim": not changes,
        "quoted": quoted(low, high),
        "differences": changes,
        "also": elsewhere(source, other, other_end),
        "repeats": {"total": len(repeats), "places": [spot(a, b) for a, b in repeats[:PLACES]]},
    }


def run(args):
    if args.min < 5:
        raise AuditError("--min 最小是 5：再短哪都对得上。")
    if args.min_words < 4:
        raise AuditError("--min-words 最小是 4：再短哪都对得上。")
    skipped = []
    drafts = read_all(args.paths, False, skipped)
    if not drafts:
        raise AuditError("稿件都读不了：" + skipped[0]["why"])
    others = read_all(args.against, True, skipped, {os.path.realpath(d.name) for d in drafts})
    if not others:
        raise AuditError("--against 里除了稿件没有别的能读的文件。")

    table, words = character_table(), {}
    draft = Stream(drafts, table, words, True, END_OF_DRAFT)
    source = Stream(others, table, words, False, END_OF_SOURCE)
    weights = Weights(args.min, args.min_words)
    sums = weights.sums(draft.text)

    def weight(runs):
        return sum(sums[a + n] - sums[a] for a, _, n in runs)

    size = min(SHORT, args.min, args.min_words)
    exact = list(exact_runs(draft.text, source.text, weights.enough, sums))
    chains = chain(merge_runs(itertools.chain(exact, short_runs(draft.text, source.text, size))), draft, source, size)
    picked = select(chains + [[run] for run in exact], weight, weights.enough, len(draft.text))
    pieces = fold_repeats([p for runs in picked for p in by_paragraph(runs, draft, weight, weights.enough)], draft)
    total = len(pieces)
    pieces.sort(key=lambda x: (-weight(x[0]), x[0][0][0]))
    pieces = sorted(pieces[:args.limit], key=lambda x: x[0][0])
    marks = quote_marks(draft)
    return {
        "manuscripts": [d.name for d in drafts],
        "against": [d.name for d in others],
        "skipped": skipped,
        "min_chars": args.min,
        "min_words": args.min_words,
        "total": total,
        "listed": len(pieces),
        "matches": [describe(piece, repeats, draft, source, marks) for piece, repeats in pieces],
    }
