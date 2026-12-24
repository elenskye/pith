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

from documents import CJK, HIDDEN, AuditError, collect, read

JOINT = "\ue003"
TOKEN = re.compile(f"[{CJK}]+|(?:[^\\W_{CJK}]|{JOINT})+(?:['’][^\\W\\d_{CJK}]+)*")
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
KEEP = 4  # 一个长种子最多跟几处
KEEP_SHORT = 8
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
        return self.docs[self.doc(a)].text[start:end]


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


def common_suffix(a, i, b, j, limit):
    """a[:i]、b[:j] 结尾相同的有多长。"""
    n, limit = 0, min(limit, i, j)
    while n < limit and a[i - n - 1] == b[j - n - 1]:
        n += 1
    return n


class Weights:
    """够不够长：汉字按 --min、词按 --min-words 各占一份，中英混排加起来满一份就算。"""

    def __init__(self, min_chars, min_words):
        self.char, self.word = min_words, min_chars
        self.enough = min_chars * min_words

    def sums(self, text):
        each = (self.word if c >= "\U00040000" or c == UNKNOWN else self.char for c in text)
        return array.array("Q", itertools.accumulate(each, initial=0))

    def windows(self, text, sums):
        """每个起点到刚好够长为止的那一截：（起点, 字）。"""
        end, last = 0, len(text)
        for at in range(last):
            target = sums[at] + self.enough
            while end <= last and sums[end] < target:
                end += 1
                if end > last:
                    return
            yield at, text[at:end]


def exact_runs(draft, source, weights, draft_sums, source_sums):
    """所有够长的逐字重合：稿件从左往右走，每次接到最远，再从接不下去的地方前面找下一段。"""
    seen = {gram: [] for _, gram in weights.windows(draft, draft_sums)}
    for at, gram in weights.windows(source, source_sums):
        places = seen.get(gram)
        if places is not None and len(places) < KEEP:
            places.append(at)
    reach = 0
    for at, gram in weights.windows(draft, draft_sums):
        if at + len(gram) <= reach or not seen[gram]:
            continue
        best = None
        for other in seen[gram]:
            size = common_prefix(draft, at, source, other, len(draft))
            back = common_suffix(draft, at, source, other, STRIDE)
            run = (at - back, other - back, size + back)
            if best is None or size > best[0]:
                best = (size, run)
            yield run
        reach = at + best[0]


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
        if places is not None and len(places) < KEEP_SHORT:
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


def select(chains, weight, enough, length):
    """稿件的同一处只留重合最多的那一份，别处也有的记在它名下。

    每次取没报过的部分最长的；取出来时算的已经旧了就按新的放回去再排。
    """
    covered = bytearray(length)
    owner = array.array("i", bytes(4 * length))
    picked = []

    def rest(runs):
        """没报过、又够长的那几截。"""
        low, high = runs[0][0], runs[-1][0] + runs[-1][2]
        if not covered.count(1, low, high):
            return [runs]
        pieces = [clip(runs, *m.span()) for m in re.compile(b"\0+").finditer(covered, low, high)]
        return [p for p in pieces if p and weight(p) >= enough]

    queue = [(-weight(runs), runs[0][0], runs) for runs in chains]
    queue = [item for item in queue if -item[0] >= enough]
    heapq.heapify(queue)
    while queue:
        total, low, runs = heapq.heappop(queue)
        pieces = rest(runs)
        fresh = sum(map(weight, pieces))
        if not pieces:
            at, _, size = max(runs, key=lambda r: r[2])
            who = owner[at + size // 2]
            # 只碰上一小截的不算「别处也有」
            if who and len(picked[who - 1][1]) < 50 and 2 * -total >= weight(picked[who - 1][0]):
                picked[who - 1][1].append(runs[0][1])
        elif fresh < -total:
            heapq.heappush(queue, (-fresh, low, runs))
        else:
            for piece in pieces:
                a, b = piece[0][0], piece[-1][0] + piece[-1][2]
                picked.append((piece, []))
                covered[a:b] = b"\1" * (b - a)
                owner[a:b] = array.array("i", [len(picked)]) * (b - a)
    return picked


# ---------- 写成结果 ----------

def by_paragraph(runs, draft, blocks, weight, enough):
    """跨了几段的按稿件的段切开；切出来不够长的并进前面那截。"""
    starts = blocks[draft.doc(runs[0][0])]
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
    """归一后一模一样的逐字重合（多半是稿件自己的术语）并到第一处。交回（片段, 对方别处, 稿件里别的几处）。"""
    out, first = [], {}
    for runs, also in sorted(pieces, key=lambda x: x[0][0]):
        low, high = runs[0][0], runs[-1][0] + runs[-1][2]
        same = sum(n for _, _, n in runs)
        if same == high - low == runs[-1][1] + runs[-1][2] - runs[0][1]:
            text = draft.text[low:high]
            if text in first:
                _, others, repeats = first[text]
                others += [runs[0][1], *also]
                repeats.append((low, high))
                continue
            first[text] = (runs, list(also), [])
            out.append(first[text])
        else:
            out.append((runs, also, []))
    return out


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
    return {"file": doc.name, "line": doc.line(start), "end_line": doc.line(end - 1), "text": doc.text[start:end]}


def describe(runs, others, repeats, draft, source, marks):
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
    block = doc.blocks[bisect.bisect_right([b.start for b in doc.blocks], draft.starts[low]) - 1]
    here["paragraph"] = block.paragraph
    there = place(source, other, other_end)
    also, seen = [], {(there["file"], there["line"])}
    for at in others:
        where = source.docs[source.doc(at)]
        key = (where.name, where.line(source.starts[at]))
        if key not in seen and len(also) < 3:
            seen.add(key)
            also.append({"file": key[0], "line": key[1]})
    return {
        "manuscript": here,
        "source": there,
        "chars": len(same) - words,
        "words": words,
        "similarity": 1.0 if not changes else min(0.999, round(ratio, 3)),
        "verbatim": not changes,
        "quoted": quoted(low, high),
        "differences": changes,
        "also": also,
        "repeats": {"total": len(repeats), "places": [spot(a, b) for a, b in repeats[:PLACES]]},
    }


def run(args):
    if args.min < 5:
        raise AuditError("--min 最小是 5：再短哪都对得上。")
    if args.min_words < 4:
        raise AuditError("--min-words 最小是 4：再短哪都对得上。")
    drafts = [read(p) for p in collect(args.paths, deep=False)]
    mine = {os.path.realpath(d.name) for d in drafts}
    skipped = [s for d in drafts for s in d.skipped]
    others = []
    for path in collect(args.against, deep=True):
        if os.path.realpath(path) in mine:
            skipped.append({"file": path, "why": "就是稿件"})
            continue
        doc = read(path)
        others.append(doc)
        skipped += doc.skipped
    if not others:
        raise AuditError("--against 里除了稿件没有别的文件。")

    table, words = character_table(), {}
    draft = Stream(drafts, table, words, True, END_OF_DRAFT)
    source = Stream(others, table, words, False, END_OF_SOURCE)
    weights = Weights(args.min, args.min_words)
    draft_sums, source_sums = weights.sums(draft.text), weights.sums(source.text)

    def weight(runs):
        return sum(draft_sums[a + n] - draft_sums[a] for a, _, n in runs)

    size = min(SHORT, args.min, args.min_words)
    runs = merge_runs(itertools.chain(
        exact_runs(draft.text, source.text, weights, draft_sums, source_sums),
        short_runs(draft.text, source.text, size),
    ))
    picked = select(chain(runs, draft, source, size), weight, weights.enough, len(draft.text))
    blocks = [[b.start for b in d.blocks] for d in drafts]
    pieces = [(piece, also) for runs, also in picked for piece in by_paragraph(runs, draft, blocks, weight, weights.enough)]
    pieces = fold_repeats(pieces, draft)
    total = len(pieces)
    pieces.sort(key=lambda x: (-weight(x[0]), x[0][0]))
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
        "matches": [describe(piece, also, repeats, draft, source, marks) for piece, also, repeats in pieces],
    }
