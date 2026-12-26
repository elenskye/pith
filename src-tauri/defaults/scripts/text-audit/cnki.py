"""知网个人查重「全文对照」报告单（PDF）→ 总数、各章、每一处相似。

PDF 的字经本机的 `engine` 取。左栏是论文、右栏是来源，取出来的行互相串着，页眉也插在中间，单看文字分不开：
拿送检稿来认，在稿子里找得到、又前后相接的行就是左栏。
"""

import bisect
import itertools
import json
import os
import re
import shutil
import subprocess
import tempfile

from documents import IS_CJK, AuditError, squash
from rounds import BREAK, GAP, normalize

INTERFACE = 3

CONTEXT = 60  # 每一处前后各带的字数
SLACK = 4  # 前后文的字数差这么几个还算对得上
RETURN = 2  # 报告把一次换段算成两个字
SEED = 4  # 一行里至少几个字对得上，才拿它去稿子里找
PLACES = 12  # 一行最多跟稿子里的几处
ABSORB = 60  # 稿子里看不出写成什么的一处（引用、公式、自动编号），报告里最多占几个字
JUMP = 40  # 中间有一行没认出来时，最多跳过稿子里几个字

FURNITURE = re.compile(r"\s*(?:知网个人查重服务|官方网址\s*cx\.cnki\.net|-\s+\d{1,3}\s+-)\s*$")
HIT = re.compile(r"此处有\s*(\d+)\s*字相似")
ROW = re.compile(r"([\d.]+)%\((\d+)\)\s*([\d.]+)%\((\d+)\)\s*(.+?)（总(\d+)字）", re.DOTALL)
SHARE = re.compile(r"\s*[\d.]+%\s*[（(]\d+[）)]\s*$")
ORIGIN = re.compile(r"-\s*《([^《》]+)》\s*-\s*(\d{4}-\s*\d{2}-\s*\d{2})")
CITED = re.compile(r"是否引证：\s*([是否])")


# ---------- 取字 ----------

def engine():
    found = shutil.which("engine") or os.path.expanduser("~/.local/bin/engine")
    if not os.path.isfile(found):
        raise AuditError("读 PDF 要用本机的 engine 命令，这台机器上没装。"
                         "装好再跑；或者照技能里的退路，用 pdf_read 自己读报告。")
    return found


def pages(path):
    """一批一批（引擎一批 5 页）交回每页的字。"""
    command, start = engine(), 1
    with tempfile.TemporaryDirectory(prefix="pith-text-audit-") as folder:
        while start:
            args = {"file": os.path.abspath(path), "images": False, "start_page": start}
            try:
                done = subprocess.run([command, "call", "--json", "--out", folder, "pdf_read", json.dumps(args)],
                                      stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
                answer = json.loads(done.stdout.decode("utf-8"))
            except OSError as e:
                raise AuditError(f"engine 跑不起来：{e.strerror}。")
            except ValueError:
                raise AuditError("engine 交回的不是 JSON，多半是版本太旧：更新 engine 再跑。")
            if "error" in answer:
                error = answer["error"]
                raise AuditError(f"engine 读不了这份 PDF：{error.get('message', '')}{error.get('hint', '')}")
            try:
                batch = [page_text(page, folder) for page in answer["data"]["pages"]]
                start = (answer.get("next") or {}).get("start_page")
            except (KeyError, TypeError, AttributeError):
                raise AuditError("engine 的 pdf_read 交回的格式认不出，多半是版本不对：更新 engine 再跑。")
            yield batch


def page_text(page, folder):
    if page["source"] == "failed":
        raise AuditError(f"报告的第 {page['index']} 页读不出来。")
    if page.get("text_attachment"):
        # 长页在结果里只有摘录，全文在附件
        with open(os.path.join(folder, os.path.basename(page["text_attachment"])), encoding="utf-8") as f:
            return f.read()
    return page.get("text", "")


def check_kind(first):
    kind = re.search(r"知网个人查重服务报告单\s*[（(](.+?)[）)]\s*(?:\n|$)", first)
    if kind and "全文对照" in kind.group(1):
        return
    if kind:
        raise AuditError(f"这是知网的「{kind.group(1)}」报告单，要的是「全文对照」那一份（同一次检测里一起下载的）。")
    if "AIGC" in first and re.search(r"(?:原文对照|简洁|统计)报告", first):
        raise AuditError("这是 AIGC 检测的 PDF，请给同一次检测的 HTML「统计报告」。")
    raise AuditError("认不出这份 PDF：只认知网个人查重的「全文对照」报告单。")


# ---------- 读报告 ----------

def parse(path, flat):
    """`flat` 是送检稿摊成的一串字，没有就是 None。"""
    texts = []
    for batch in pages(path):
        if not texts:
            check_kind(batch[0] if batch else "")
        texts += batch
    lines = []
    for line in "\n".join(texts).split("\n"):
        while FURNITURE.search(line):
            line = FURNITURE.sub("", line)
        if line.strip():
            lines.append(line.strip())
    head = head_of("\n".join(lines))
    notes = []
    chapters = head.pop("chapters")
    starts = chapter_starts(lines, chapters)
    finder = Finder(flat) if flat else None
    fragments, got = [], [0] * len(chapters)  # 各章解析出几个字；章名会重，照第几章记
    for number, chapter in enumerate(chapters):
        low = starts[number]
        high = next((s for s in starts[number + 1:] if s is not None), len(lines))
        if low is None:
            if chapter["marked"]:
                notes.append(f"报告里没找到「{chapter['name']}」的明细，这一章的相似处列不出来。")
            continue
        found = read_chapter(lines, low, high, finder, notes, len(fragments))
        for fragment in found:
            fragment["chapter"] = chapter["name"]
        settle_cited(chapter, "\n".join(lines[low:high]), found, notes)
        fragments += found
        got[number] = sum(f["chars"] for f in found)
    if not flat and fragments:
        notes.append("没给送检稿，分不开左右两栏，各处的文字空着；加 --round <轮次文件夹> 再跑。")
    totals = head["totals"]
    return {
        "platform": "cnki",
        "kind": "overlap",
        "report": head["report"],
        "totals": totals,
        "chapters": chapters,
        "fragments": fragments,
        "checks": checks(totals, chapters, fragments, got),
        "notes": notes,
    }


def percent(text, name):
    if not re.fullmatch(r"\d+(?:\.\d+)?", text):
        raise AuditError(f"报告单里「{name}」写着 {text}%，不是一个数，多半是 PDF 的字没取好或知网改了版式。")
    return float(text)


def head_of(text):
    def field(pattern, convert=str):
        m = re.search(pattern, text)
        return convert(m.group(1).strip()) if m else None

    def share(name):
        return field(rf"{name}：\s*([\d.]+)%", lambda number: percent(number, name))

    totals = {
        "share": share("总文字复制比"),
        "share_without_cited": share("去除引用文献复制比"),
        "share_without_own": share("去除本人文献复制比"),
        "marked": field(r"(?<!最大)重复字符数：\[(\d+)\]", int),
        "chars": field(r"总字符数：\[(\d+)\]", int),
    }
    if totals["marked"] is None or totals["chars"] is None:
        raise AuditError("这份报告单的第 1 页读不出总数，多半是知网改了版式，脚本要跟着改。")
    end = re.search(r"（注释：|\n1\. ", text)
    rows = ROW.findall(text[text.index("总字符数：["):end.start() if end else len(text)])
    chapters = []
    for _, _, part, marked, name, size in rows:
        name = " ".join(name.replace("\n", "").split())
        chapters.append({"name": name, "chars": int(size), "marked": int(marked), "marked_without_cited": None,
                         "share": percent(part, name)})
    return {
        "report": {
            "number": field(r"报告编号:\s*(\S+)"),
            "date": field(r"检测时间:\s*(\d{4}-\d{2}-\d{2}(?: \d{2}:\d{2}:\d{2})?)"),
            "title": field(r"篇名:\s*(.+)"),
            "type": field(r"检测类型:\s*(.+)"),
        },
        "totals": totals,
        "chapters": chapters,
    }


def chapter_starts(lines, chapters):
    """各章明细从第几行起；章名长的会折行。"""
    starts, at = [], 0
    for number, chapter in enumerate(chapters, 1):
        title = squash(f"{number}.{chapter['name']}")
        found = None
        for i in range(at, len(lines)):
            text, j = squash(lines[i]), i + 1
            while len(text) < len(title) and title.startswith(text) and j < len(lines):
                text += squash(lines[j])
                j += 1
            if text.startswith(title) and not text[len(title):].startswith("（总"):
                found = i
                at = i + 1
                break
        starts.append(found)
    return starts


def read_chapter(lines, low, high, finder, notes, before):
    heads = [i for i in range(low, high) if HIT.search(lines[i])]
    listed = listed_sources(lines[low:heads[0] + 1]) if heads else []
    out = []
    for n, head in enumerate(heads):
        end = heads[n + 1] if n + 1 < len(heads) else high
        number, size = before + n + 1, int(HIT.search(lines[head]).group(1))
        rest = list(range(head + 1, end))
        found = None
        if finder:
            # 分栏的行上下会差一两行：这一处的头尾可能落在相邻的那一处里
            near = [i for i in range(max(low, head - 3), min(high, end + 3)) if not HIT.search(lines[i])]
            found = finder.find([(i, lines[i]) for i in near], size)
            if not found:
                notes.append(f"第 {number} 处（{size} 字）在送检稿里找不到，文字空着。")
            else:
                rest = [i for i in rest if i not in found["lines"]]
                if not found["exact"]:
                    notes.append(f"第 {number} 处（{size} 字）起止定不准，给的是最可能的一段。")
        sources = here(lines, rest, listed)
        if sources is None:
            sources = listed
            notes.append(f"第 {number} 处的来源认不准，列的是这一章的全部来源。")
        out.append({
            "id": number,
            "chapter": None,
            "chars": size,
            "text": found["text"] if found else "",
            "kind": "copied",
            "cited": False,
            "sources": sources,
            "exact": bool(found and found["exact"]),
            "before": found["before"] if found else "",
            "after": found["after"] if found else "",
        })
    return out


def listed_sources(lines):
    """本章的相似文献列表。这一块的行也会串，只有题名和先后靠得住。"""
    titles, wanted = [], 1
    for line in lines:
        line = HIT.sub("", line).replace("原文内容", "").strip()
        m = re.match(rf"{wanted}\s+(\S.*)", line)
        if m:
            titles.append(m.group(1))
            wanted += 1
        elif titles and not re.search(r"[《》]|是否引证|复制比|字符数|相似文献列表", line) and not SHARE.search(titles[-1]) \
                and not ORIGIN.search(titles[-1]) and not re.fullmatch(r"[\d.]+%[（(]\d+[）)]", line):
            titles[-1] += line  # 折行的题名
    flags = CITED.findall("\n".join(lines))
    out = []
    for i, title in enumerate(titles):
        origin = ORIGIN.search(title)
        title = SHARE.sub("", title[:origin.start()].rstrip() if origin else title)
        if origin and " " in title:
            title = title.rsplit(" ", 1)[0]  # 作者和题名在同一行
        out.append({
            "title": title.strip(),
            "where": where(origin) if origin else None,
            "cited": flags[i] == "是" if len(flags) == len(titles) else None,
        })
    return out


def where(origin):
    return f"《{origin.group(1).strip()}》{squash(origin.group(2))}"


def here(lines, rest, listed):
    """这一处列了哪几个来源；认不准交回 None。`rest` 是去掉左栏以后的行。"""
    parts = [lines[i] for i in rest]
    text = "".join(parts)
    ends = list(itertools.accumulate(map(len, parts)))
    origins = list(ORIGIN.finditer(text))
    out, first = [], 0
    for n, origin in enumerate(origins):
        flag = CITED.search(text, origin.end(), origins[n + 1].start() if n + 1 < len(origins) else len(text))
        if not flag:
            continue  # 来源的正文里自己带的出处
        last = bisect.bisect_right(ends, origin.start())
        ahead = [squash(p) for p in parts[first:last + 1]]
        found = max(((spelled(squash(s["title"]), ahead), i) for i, s in enumerate(listed)), default=(-1, 0))
        if found[0] < 0:
            return None
        out.append({"title": listed[found[1]]["title"], "where": where(origin), "cited": flag.group(1) == "是"})
        first = bisect.bisect_right(ends, flag.end() - 1)
    return out or None


def spelled(title, lines):
    """题名从第几行起；折行中间可能串进来一两行左栏的字。找不到是 -1，有几处取最后的。"""
    for start in range(len(lines) - 1, -1, -1):
        at = skipped = 0
        for line in lines[start:]:
            if line.startswith(title[at:]):
                return start
            if title.startswith(line, at):
                at += len(line)
            elif at and skipped < 3:
                skipped += 1
            else:
                break
    return -1


def settle_cited(chapter, text, fragments, notes):
    """一处算不算「已引证」，照报告自己的数：「去除引用文献复制比」少算的就是它。"""
    counts = re.findall(r"去除引用文献复制比：\s*[\d.]+%\((\d+)\)", text)
    left = chapter["marked_without_cited"] = int(counts[0]) if len(counts) == 1 else None
    for fragment in fragments:
        fragment["cited"] = any(s["cited"] for s in fragment["sources"])
    if left in (0, chapter["marked"]):
        for fragment in fragments:
            fragment["cited"] = left < chapter["marked"]
    elif left is None or chapter["marked"] - left != sum(f["chars"] for f in fragments if f["cited"]):
        notes.append(f"「{chapter['name']}」里哪几处算已引证，和报告的数对不上，cited 是照来源猜的，改之前看一眼报告。")
    for fragment in fragments:
        fragment["kind"] = "cited" if fragment["cited"] else "copied"


def checks(totals, chapters, fragments, got):
    def check(what, said, got):
        return {"what": what, "said": said, "got": got, "ok": said == got}

    def share(marked):
        # 报告四舍五入到一位；浮点的 0.05 会往下掉
        return int(marked * 1000 / totals["chars"] + 0.5) / 10 if totals["chars"] else 0.0

    marked = sum(f["chars"] for f in fragments)
    out = [
        check("各章总字数之和", totals["chars"], sum(c["chars"] for c in chapters)),
        check("各章相似字数之和", totals["marked"], sum(c["marked"] for c in chapters)),
        check("各处相似字数之和", totals["marked"], marked),
    ]
    out += [check(f"「{c['name']}」各处相似字数之和", c["marked"], size) for c, size in zip(chapters, got) if c["marked"]]
    out.append(check("总文字复制比", totals["share"], share(marked)))
    if totals["share_without_cited"] is not None:
        out.append(check("去除引用文献复制比", totals["share_without_cited"],
                         share(sum(f["chars"] for f in fragments if not f["cited"]))))
    return out


# ---------- 认左栏 ----------

class Node:
    """报告的一行落在稿子的哪里：稿子的 [a, b)，`same` 是逐字对上的字数。"""

    __slots__ = ("line", "a", "b", "same", "score", "last", "used")

    def __init__(self, line, a, b, same):
        self.line, self.a, self.b, self.same = line, a, b, same
        self.score, self.last, self.used = same, None, frozenset((line,))


class Finder:
    def __init__(self, flat):
        self.flat = flat
        # 报告里字间的空格靠不住，比的时候都不要
        self.at = [i for i, c in enumerate(flat.text) if c != " "]
        self.text = "".join(flat.text[i] for i in self.at)
        # 从每一格往后、往前跳过 GAP、BREAK，到第几格
        self.solid = list(range(len(self.text) + 1))
        self.back = list(range(len(self.text) + 1))
        for i in range(1, len(self.text) + 1):
            if self.text[i - 1] in (GAP, BREAK):
                self.back[i] = self.back[i - 1]
        for i in range(len(self.text) - 1, -1, -1):
            if self.text[i] in (GAP, BREAK):
                self.solid[i] = self.solid[i + 1]

    def find(self, lines, size):
        """`lines` 是 [(行号, 字)]。交回这一处的字、前后文、用了哪几行。"""
        shown = dict(lines)
        text = {i: squash(normalize(line, self.flat.table)) for i, line in lines}
        nodes = self.place(text)
        path = self.longest(nodes)
        if not path:
            return None
        options = []
        for i in range(len(path)):
            for j in range(i + 1, len(path) + 1):
                low, high = self.length(path[i:j], shown)
                # 刚好从段首起、到段尾止的，那次换段有时算进这一处，有时算在前后文里
                ahead = RETURN * (i > 0 and BREAK in self.text[path[i - 1].b:path[i].a + 1])
                behind = RETURN * (self.text[path[j - 1].b:path[j - 1].b + 1] == BREAK)
                off = min(distance(size, (low + n, high + n)) for n in {0, ahead, behind, ahead + behind})
                low, high = self.length(self.together(path[:i][::-1])[::-1], shown)
                before = distance(CONTEXT, (low, high + ahead))
                low, high = self.length(self.together(path[j:]), shown)
                after = distance(CONTEXT, (low, high + behind))
                sure = min(before, after) <= SLACK
                options.append((4 * off + (0 if sure else 30) + min(before, 30) + min(after, 30), i, j, off, sure))
        options.sort()
        cost, i, j, off, sure = options[0]
        rival = any(o[3] == 0 and o[4] and o[0] < cost + 10 for o in options[1:])
        hit = path[i:j]
        if sum(n.same for n in hit) < 0.6 * min(size, sum(len(text[n.line]) for n in hit)) or off > 0.4 * size:
            return None
        whole = len(self.together(hit)) == len(hit)
        a, b = hit[0].a, hit[-1].b
        # 没连上、但就在附近的（表格的格子）也是左栏
        nearby = self.text[max(0, path[0].a - 2 * CONTEXT):path[-1].b + 2 * CONTEXT]
        return {
            "text": self.join(hit, shown),
            "before": self.join(path[:i], shown) or self.around(a - 30, a),
            "after": self.join(path[j:], shown) or self.around(b, b + 30),
            "exact": whole and off == 0 and sure and not rival,
            "lines": {n.line for n in path} | {i for i, chars in text.items() if chars in nearby},
        }

    def together(self, nodes):
        """从头起一行接一行的那几行；断开的地方往后多半是另一处的了。"""
        for n, (p, q) in enumerate(zip(nodes, nodes[1:]), 1):
            p, q = sorted((p, q), key=lambda node: node.a)
            if self.solid[p.b] < q.a:
                return nodes[:n]
        return nodes

    def around(self, a, b):
        return "".join(c for c in self.text[max(0, a):max(0, b)] if c not in (GAP, BREAK))

    def join(self, nodes, shown):
        out = ""
        for last, node in zip([None, *nodes], nodes):
            line = shown[node.line]
            if last and BREAK in self.text[last.b:node.a + 1]:
                out += "\n"
            elif last and self.spaced(last):
                out += " "  # 折行吃掉的空格
            out += line
        return out

    def spaced(self, node):
        """稿子里这一行后面是不是空格。"""
        after = self.at[node.b - 1] + 1
        return self.flat.text[after:after + 1] == " "

    def length(self, nodes, shown):
        """这几行在报告里算多少字：空格也算，换段算两个。交回一个范围：换段落在一行中间时可能显示成空格，也可能什么都没有。"""
        if not nodes:
            return 0, 0
        start = nodes[0].a
        while start < nodes[-1].b and self.text[start] in (GAP, BREAK):
            start += 1  # 从段首起的，前面那次换段不算它的
        high = sum(len(shown[n.line]) for n in nodes) + RETURN * self.text.count(BREAK, start, nodes[-1].b)
        high += sum(map(self.spaced, nodes[:-1])) + sum(max(0, q.a - self.solid[p.b]) for p, q in zip(nodes, nodes[1:]))
        spaces = sum(len(shown[n.line]) - len(squash(shown[n.line])) for n in nodes)
        return high - min(spaces, sum(self.text.count(BREAK, max(start, n.a), n.b) for n in nodes)), high

    def place(self, text):
        nodes = {}

        def add(line, a, b, same):
            old = nodes.get((line, a, b))
            if old is None:
                nodes[line, a, b] = Node(line, a, b, same)

        short = []
        for line, chars in text.items():
            if len(chars) < SEED:
                short.append(line)
                continue
            places = list(self.every(chars))
            for a in places:
                add(line, a, a + len(chars), len(chars))
            if not places:
                for a, b, same in self.around_gaps(chars):
                    add(line, a, b, same)
        # 只有几个字的行到处都对得上：只认接在别的行前后的
        for _ in range(2):
            ends = {self.solid[n.b] for n in nodes.values()}
            starts = {self.back[n.a] for n in nodes.values()}
            for line in short:
                chars = text[line]
                for a in ends:
                    if self.text.startswith(chars, a):
                        add(line, a, a + len(chars), len(chars))
                for b in starts:
                    if self.text.endswith(chars, 0, b):
                        add(line, b - len(chars), b, len(chars))
        return list(nodes.values())

    def every(self, chars):
        at = self.text.find(chars)
        for _ in range(PLACES):
            if at < 0:
                return
            yield at
            at = self.text.find(chars, at + 1)

    def around_gaps(self, chars):
        """整行找不到的：里面夹着引用编号这类稿子里写成别的样子的字。"""
        low, high = 0, len(chars)
        while low < high:  # 开头最多几个字在稿子里连着
            middle = (low + high + 1) // 2
            low, high = (middle, high) if chars[:middle] in self.text else (low, middle - 1)
        if low >= SEED:
            for a in self.every(chars[:low]):
                done = self.walk(chars, 0, a)
                if done and done[1] >= SEED:
                    yield (a, *done)
        for i in range(1, min(ABSORB, len(chars) - SEED) + 1):
            if chars[i:] not in self.text:
                continue
            for mark in (GAP, BREAK):  # 开头是引用的后半截，或者引用前面只有几个字
                for b in self.every(mark + chars[i:]):
                    ahead = next((k for k in range(i, 0, -1) if self.text.endswith(chars[:k], 0, b)), 0)
                    if not plausible(chars[ahead:i], mark):
                        continue
                    yield b - ahead, b + 1 + len(chars) - i, len(chars) - i + ahead
            break

    def walk(self, chars, i, at):
        """从稿子的 `at` 起逐字往后对，GAP、BREAK 可以吃掉几个字。交回（到哪为止, 对上几个字）。"""
        same = 0
        while i < len(chars):
            if at >= len(self.text):
                return None
            here = self.text[at]
            if here in (GAP, BREAK):
                past = self.solid[at]
                mark = GAP if GAP in self.text[at:past] else BREAK
                probe = re.match(f"[^{GAP}{BREAK}]*", self.text[past:past + 3]).group()
                for skip in range(min(ABSORB, len(chars) - i) + 1):
                    if not plausible(chars[i:i + skip], mark):
                        break
                    if i + skip == len(chars):
                        return at, same  # 行尾断在引用中间
                    if chars.startswith(probe[:len(chars) - i - skip], i + skip):
                        rest = self.walk(chars, i + skip, past)
                        if rest:
                            return rest[0], same + rest[1]
                return None
            if here != chars[i]:
                return None
            i, at, same = i + 1, at + 1, same + 1
        return at, same

    def longest(self, nodes):
        """稿子里前后相接的行连成的最长一条。行在报告里的先后会串，只看稿子里的先后。"""
        nodes.sort(key=lambda n: (n.a, n.b))
        best = None
        for i, node in enumerate(nodes):
            for last in nodes[:i]:
                jump = max(0, node.a - self.solid[last.b])
                if last.b > node.a or jump > JUMP or node.line in last.used:
                    continue
                score = last.score + node.same - (2 * jump + SEED if jump else 0)
                if score > node.score:
                    node.score, node.last = score, last
            if node.last:
                node.used = node.last.used | {node.line}
            if best is None or node.score > best.score:
                best = node
        path = []
        while best:
            path.append(best)
            best = best.last
        return path[::-1]


def plausible(extra, mark):
    """稿子里没有、报告里多出来的这几个字像不像引用或编号。右栏的行也会碰巧接着同样的字，不能什么都吃。"""
    return len(IS_CJK.findall(re.sub(r"[^\w]", "", extra))) <= (12 if mark == GAP else 4)


def distance(value, span):
    low, high = span
    return max(0, low - value, value - high)
