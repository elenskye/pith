"""学校 AIGC 系统的「统计报告·通用版」（HTML）→ 总数、各章、每个疑似片段。"""

import re
from html.parser import HTMLParser

from documents import IS_CJK, AuditError

INTERFACE = 1

CONTEXT, LETTERS = 40, 150  # 片段前后各带几个字，给 locate 认位置；英文的按字母，要多带些
VOID = {"area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr"}
LINE = {"br", "div", "p", "table", "td", "tr"}
WORDS = re.compile(r"[^\W_]+(?:['’\-][^\W_]+)*")
SPACE = re.compile(r"\s+")


def squash(text):
    return SPACE.sub("", text)


class Page(HTMLParser):
    """只收要用的几处；`where` 是外面一层层的 class 和 id。"""

    def __init__(self):
        super().__init__()
        self.stack = []  # (标签, {class 和 id})
        self.number, self.date = "", ""
        self.info, self.counts = [], []  # 「题目：…」、「论文字符数：…」
        self.shares = []
        self.chapters, self.rows = [], []  # 两张表的行，一行是几格
        self.body, self.marked = [], []  # 全文，和每个字标没标
        self.seen = set()

    def handle_starttag(self, tag, attrs):
        if tag in LINE and "wzbz_content" in self.where():
            self.write("\n")
        if tag in VOID:
            return
        attrs = dict(attrs)
        names = set((attrs.get("class") or "").split())
        if attrs.get("id"):
            names.add("#" + attrs["id"])
            self.seen.add(attrs["id"])
        self.stack.append((tag, names))
        where = self.where()
        if "single_info_main" in names:
            self.info.append("")
        elif "info_nums_item_num" in names:
            self.counts.append("")
        elif "jcjg_chart_label_statistics" in names:
            self.shares.append("")
        elif "fake_table_tr" in names:
            self.table(where).append([])
        elif "single_table_item" in names and "fake_table_tr" in where:
            self.table(where)[-1].append("")

    def handle_startendtag(self, tag, attrs):
        if tag in VOID:
            self.handle_starttag(tag, attrs)

    def handle_endtag(self, tag):
        for i in range(len(self.stack) - 1, -1, -1):
            if self.stack[i][0] == tag:
                del self.stack[i:]
                break

    def handle_data(self, data):
        where = self.where()
        if "NO_code" in where:
            self.number += data
        elif "NO_Time" in where:
            self.date += data
        elif "single_info_main" in where:
            self.info[-1] += data
        elif "info_nums_item_num" in where:
            self.counts[-1] += data
        elif "jcjg_chart_label_statistics" in where:
            self.shares[-1] += data
        elif "wzbz_content" in where:
            if "catalogueItem" not in where:
                self.write(data, "cl3" in where)
        elif "single_table_item" in where and "fake_table_tr" in where:
            self.table(where)[-1][-1] += data

    def where(self):
        return set().union(*(names for _, names in self.stack))

    def table(self, where):
        return self.chapters if "#jgfb" in where else self.rows if "#ysaigcpdhz" in where else [[""]]

    def write(self, text, marked=False):
        self.body.append(text)
        self.marked.append(marked)


def parse(text):
    page = Page()
    page.feed(text)
    page.close()
    if not {"ysaigcpdhz", "wzbz", "jgfb"} <= page.seen:
        raise AuditError("认不出这份 HTML：只认学校 AIGC 系统的「统计报告」（里面有「疑似AIGC片段汇总」和「文字标注」）。")
    try:
        chapters = [chapter(row) for row in page.chapters]
        rows = [(row[1].strip(), int(row[2]), percent(row[3])) for row in page.rows]
        share = next(percent(s.split("%")[0]) for s in page.shares if "AIGC" in s)
        characters = next((int(squash(c).split("：")[1]) for c in page.counts if "论文字符数" in c), None)
    except (IndexError, ValueError, StopIteration):
        raise AuditError("这份统计报告里的表读不出来，多半是系统改了版式，脚本要跟着改。")
    notes = []
    fragments = [{
        "id": i, "chapter": None, "chars": chars, "share": part, "text": body, "kind": "aigc", "cited": False,
        "sources": [], "exact": True, "before": "", "after": "",
    } for i, (body, chars, part) in enumerate(rows, 1)]
    into_chapters(chapters, fragments, notes)
    around(page, fragments, notes)
    title = next((s.split("：", 1)[1].strip() for s in page.info if s.strip().startswith("题目：")), None)
    total = sum(c["chars"] for c in chapters)
    return {
        "platform": "fanyu",
        "kind": "aigc",
        "report": {"number": page.number.strip() or None, "date": page.date.strip() or None, "title": title,
                   "type": "统计报告·通用版" if "通用版" in text else "统计报告"},
        "totals": {"share": share, "marked": sum(c["marked"] for c in chapters), "chars": total,
                   "characters": characters},
        "chapters": chapters,
        "fragments": fragments,
        "checks": checks(page, share, total, chapters, fragments),
        "notes": notes,
    }


def percent(text):
    return float(text.strip().rstrip("%"))


def chapter(row):
    marked, chars = row[2].split("/")
    return {"name": SPACE.sub(" ", row[1]).strip(), "chars": int(chars), "marked": int(marked), "share": percent(row[3])}


def into_chapters(chapters, fragments, notes):
    """报告没写片段在哪一章；两边的先后一样，照各章的字数往下数就分得出。"""
    left = list(fragments)
    for c in chapters:
        want = c["marked"]
        while want > 0 and left and left[0]["chars"] <= want:
            want -= left[0]["chars"]
            left.pop(0)["chapter"] = c["name"]
        if want:
            break
    if left or any(f["chapter"] is None for f in fragments):
        for f in fragments:
            f["chapter"] = None
        notes.append("片段的字数和各章的对不齐，分不出片段在哪一章。")


def around(page, fragments, notes):
    """从「文字标注」的全文里找每个片段前后的字。"""
    whole = "".join(page.body)
    flags = "".join("1" * len(t) if on else "0" * len(t) for t, on in zip(page.body, page.marked))
    places = [i for i, c in enumerate(whole) if not c.isspace()]  # 去掉空白以后的第几个字在哪
    body, marked = "".join(whole[i] for i in places), "".join(flags[i] for i in places)
    at = 0

    def cut(a, b):
        return whole[places[a]:places[b - 1] + 1].strip() if a < b else ""

    for f in fragments:
        text = squash(f["text"])
        found = body.find(text, at)
        while found >= 0 and "0" in marked[found:found + len(text)]:
            found = body.find(text, found + 1)  # 一样的字，没标的那一处
        if found < 0:
            notes.append(f"第 {f['id']} 个片段在报告的「文字标注」里没找到一样的字，前后文空着。")
            continue
        at = found + len(text)
        size = CONTEXT if IS_CJK.search(text) else LETTERS
        f["before"], f["after"] = cut(max(0, found - size), found), cut(at, min(len(body), at + size))


def count(text):
    """报告的数法：有汉字的按字（标点也算），全是英文的按词。"""
    return len(squash(text)) if IS_CJK.search(text) else len(WORDS.findall(text))


def checks(page, share, total, chapters, fragments):
    def check(what, said, got):
        return {"what": what, "said": said, "got": got, "ok": said == got}

    marked = sum(f["chars"] for f in fragments)
    highlighted = "".join(squash(t) for t, on in zip(page.body, page.marked) if on)
    return [
        check("各章疑似字数之和", sum(c["marked"] for c in chapters), marked),
        check("疑似占比", share, int(marked * 10000 / total + 0.5) / 100 if total else 0.0),
        check("各片段的字数", marked, sum(count(f["text"]) for f in fragments)),
        check("「文字标注」里标出的字和片段汇总一样多", len(highlighted), sum(len(squash(f["text"])) for f in fragments)),
    ]
