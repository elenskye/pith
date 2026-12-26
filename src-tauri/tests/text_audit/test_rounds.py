"""report、locate、compare 的测试。报告照真报告的结构现编：题目、文字、数字都是假的。

知网的 PDF 由 PATH 里一个假的 `engine` 交回，和真的一样左右两栏串着行、插着页眉。
"""

import hashlib
import html
import json
import os
import random
import re
import shutil
import stat
import subprocess
import sys
import time
import unittest

from test_text_audit import HERE, SOURCE, Case

FILLED = {"walk.b": "0.27", "walk.n": "1,386 人", "walk.n|值": "1,386"}

INTRO = """# 1 引言

城市公园的步道越修越长，走的人却没有跟着多起来。本文用三个城区的计步数据和入户问卷，看步道长度、路灯和树荫各起多大作用。

前人多从供给一侧解释步行量的差别[@lin2016; @he2018]，认为只要修得够多就会有人走。这种看法忽略了傍晚的照明条件，也没有区分通勤和散步两种用途。

本文的贡献有两点。第一，把计步数据和路段台账按日期对齐；第二，分开估计工作日和周末。
"""

RESULT = """# 2 分析结果

## 2.1 基本情况

样本一共{{m:walk.n}}，平均每天走七千步上下，周末比工作日少一成。各城区之间的差别不大，年龄之间的差别很明显。

路灯间距每缩短十米，傍晚的步行量增加{{m:walk.b}}个标准差[@guo2020]，这一结果在换成中位数回归以后仍然成立，方向和大小都没有变。

树荫的作用只在夏季看得出来，冬季两组几乎一样。

![各城区傍晚步行量的分布](images/a.png)

| 城区 | 步数 | 路灯间距 |
| --- | --- | --- |
| 东城区沿河一带 | 7120 | 三十五米 |
| 西城区老街一带 | 6480 | 五十米 |

- 沿河步道的使用集中在晚饭以后的一个半小时
- 老街步道的使用全天比较平均

步道旁的长椅数量和停留时间有关，和步行距离无关。

年龄越大的受访者越看重路面是否平整，年轻人更看重沿途有没有可以停下来的地方。
"""

END = """# 3 结论

步道旁的长椅数量和停留时间有关，和步行距离无关。

本文说明照明比长度更要紧。We asked every respondent to wear a step counter for two full weeks and to keep a short diary. 后续研究可以补上冬季傍晚的数据。
"""

CHAPTERS = {"01-引言.md": INTRO, "正文/02-结果.md": RESULT, "03-结论.md": END}


def word(markdown):
    """排成 Word 以后的字：一段一行。"""
    numbers = {}

    def cite(m):
        return "[" + ",".join(str(numbers.setdefault(k, len(numbers) + 11)) for k in re.findall(r"@(\w+)", m.group())) + "]"

    text = re.sub(r"\[@[^\]]+\]", cite, markdown)
    text = re.sub(r"\{\{m:([^}]+)\}\}", lambda m: FILLED[m.group(1)], text)
    out = []
    for line in text.split("\n"):
        image = re.match(r"!\[(.*)\]\(", line)
        if image:
            out.append(image.group(1))
        elif line.startswith("|"):
            out += [] if "---" in line else [c.strip() for c in line.strip("|").split("|")]
        elif line.strip():
            out.append(re.sub(r"^(?:#+|-) ", "", line))
    return "\n".join(out)


class Rounds(Case):
    def setUp(self):
        super().setUp()
        self.bin = os.path.join(self.dir, "bin")
        self.home = os.path.join(self.dir, "home")
        os.makedirs(self.bin)
        os.makedirs(self.home)

    def call(self, *args, script=None):
        old = {k: os.environ.get(k) for k in ("PATH", "HOME")}
        os.environ.update(PATH=self.bin + os.pathsep + "/usr/bin:/bin", HOME=self.home)
        try:
            return super().call(*args, script=script)
        finally:
            os.environ.update(old)

    def round(self, name="2026-03-02-fanyu-1", chapters=None, filled=FILLED, **changes):
        date, platform, number = re.match(r"(\d+-\d+-\d+)-(.+)-(\d+)$", name).groups()
        chapters = chapters or CHAPTERS
        for file, text in chapters.items():
            self.file(f"walk-submission/rounds/{name}/sent/{file}", text)
        data = {
            "schema": 1, "name": name, "at": f"{date}T0{number}:00:00.000Z", "date": date, "platform": platform,
            "number": int(number), "version": int(number), "word": f"walk-submission-v{number}.docx",
            "chapters": [{"file": f, "sha256": hashlib.sha256(t.encode()).hexdigest()} for f, t in chapters.items()],
            "filled": filled,
        }
        data.update(changes)
        self.file(f"walk-submission/rounds/{name}/round.json", json.dumps(data, ensure_ascii=False))
        return os.path.join(self.dir, "walk-submission", "rounds", name)

    def load(self, folder, name):
        with open(os.path.join(folder, name), encoding="utf-8") as f:
            return json.load(f)

    # ---------- 知网 ----------

    def cnki(self, sections, kind="全文对照", long_page=False, seed=3):
        """`sections` 是 [(章名, 正文, [(命中的字, 已引证的来源有没有)])]。交回报告的路径，摆好假的 engine。"""
        rng = random.Random(seed)
        rows, body, everything, marked_all, left_all = [], [], 0, 0, 0
        for number, (name, text, hits) in enumerate(sections, 1):
            size = len(text) + text.count("\n")
            marked = sum(len(h) + h.count("\n") for h, _ in hits)
            left = sum(len(h) + h.count("\n") for h, cited in hits if not cited)
            everything, marked_all, left_all = everything + size, marked_all + marked, left_all + left
            share = f"{marked * 100 / size:.1f}%({marked})"
            rows.append(f"{share} {share} {name}（总{size}字）")
            body += [f"{number}. {name} 总字符数：{size}", "相似文献列表",
                     f"去除本人文献复制比：{share} 去除引用文献复制比：{left * 100 / size:.1f}%({left}) 文字复制比：{share}"]
            if not hits:
                body.append("对照报告单展示的是系统识别到的相似内容与来源文献的对照情况，该部分未识别到相似内容。")
                continue
            sources = []
            for n, (_, cited) in enumerate(hits, 1):
                flags = [("是" if cited else "否")] + (["否"] if cited else [])
                sources += [(f"虚构的来源题名第{number}章第{n}之{k}篇关于城市步行环境的调查", flag) for k, flag in enumerate(flags, 1)]
            for n, (title, flag) in enumerate(sources, 1):
                body += [f"{n} {title} 0.6%（{30 + n}）", f"某甲;某乙; - 《虚构学报》- 2019-04-1{n % 10} 是否引证：{flag}"]
            body[-1] += " 原文内容 "  # 这几个字会和列表的最后一行挤在一起
            taken = 0
            for n, (hit, cited) in enumerate(hits):
                size = len(hit) + hit.count("\n")
                count = 2 if cited else 1
                mine = sources[taken:taken + count]
                taken += count
                head = f"此处有 {size} 字相似"
                if n == 0:
                    body[-1] += head
                else:
                    body.append(head)
                body += self.columns(text, hit, mine, rng)
        share = lambda n: f"{n * 100 / everything:.1f}%"
        first = [
            "知网个人查重官方网址：https://cx.cnki.net", f"知网个人查重服务报告单({kind})",
            "报告编号:BC0000 检测时间:2026-03-02 09:10:11", "篇名: 步道、路灯和树荫", "作者: 某某", "检测类型: 毕业论文/设计",
            "比对截止日期: 2026-03-02", "检测结果",
            f"去除本人文献复制比： {share(marked_all)} 去除引用文献复制比： {share(left_all)} 总文字复制比： {share(marked_all)}",
            "单篇最大文字复制比：0.6% (虚构的来源题名)",
            f"重复字符数：[{marked_all}] 单篇最大重复字符数：[31] 总字符数：[{everything}]",
            *rows, "（注释： 无问题部分 文字复制部分 引用部分）",
        ]
        lines = first + body + ["说明：1.总文字复制比:被检测文献总重复字符数在总字符数中所占的比例"]
        pages = []
        while lines:
            page, lines = lines[:34], lines[34:]
            page.insert(len(page) // 2, "知网个人查重服务")
            page[-3 if len(page) > 3 else -1] += " 官方网址 cx.cnki.net"
            pages.append("\n".join(page + [f"- {len(pages) + 1} -"]))
        self.engine(pages, long_page)
        return self.file("report.pdf", "%PDF-1.6 假的")

    def columns(self, text, hit, sources, rng):
        """左栏：前后各 60 字，颜色变的地方断行，满 24 字折行；右栏串在中间。"""
        at = text.index(hit)

        def around(chars):
            out, room = "", 60
            for c in chars:
                room -= 2 if c == "\n" else 1
                if room < 0:
                    break
                out += c
            return out

        before = around(text[:at][::-1])[::-1]
        after = around(text[at + len(hit):])
        left = [line[i:i + 24].strip() for part in (before, hit, after) for line in part.split("\n") if line
                for i in range(0, len(line), 24)]
        right = []
        for n, (title, flag) in enumerate(sources, 1):
            head = f"{title} 某甲;某乙; -《虚构学报》- 2019-04-1{n}（是否引证：{flag}）"
            quoted = "1.别人的文章里也写过相近的话，" + hit.replace("\n", "")[3:-3] + "，后面接着讲别的事情。"
            right += [str(n)] + [s[i:i + 26] for s in (head, quoted) for i in range(0, len(s), 26)]
        out = ["相似内容来源"]
        while left or right:
            side = left if left and (not right or rng.random() < 0.5) else right
            out.append(side.pop(0))
        return out

    def engine(self, pages, long_page=False, answer=None):
        """假的 engine：一批 5 页，长页只给摘录、全文放附件。"""
        data = self.file("bin/pages.json", json.dumps({"pages": pages, "long": long_page, "answer": answer}))
        path = self.file("bin/engine", f"""#!{sys.executable}
import json, os, sys
data = json.load(open({data!r}, encoding="utf-8"))
assert sys.argv[1:4] == ["call", "--json", "--out"] and sys.argv[5] == "pdf_read", sys.argv
folder, args = sys.argv[4], json.loads(sys.argv[6])
assert args["images"] is False and os.path.isabs(args["file"])
if data["answer"] is not None:
    sys.stdout.write(data["answer"])
    sys.exit(1)
first, out = args["start_page"], []
for index in range(first, min(first + 5, len(data["pages"]) + 1)):
    page = {{"index": index, "source": "text", "text": data["pages"][index - 1]}}
    if data["long"] and index == 2:
        with open(os.path.join(folder, "page-2.txt"), "w", encoding="utf-8") as f:
            f.write(page["text"])
        page.update(text=page["text"][:40], text_attachment="page-2.txt")
    out.append(page)
more = first + 5 <= len(data["pages"])
sys.stdout.buffer.write(json.dumps({{"data": {{"pages": out}}, "next": {{"start_page": first + 5}} if more else None}}, ensure_ascii=False).encode())
""")
        os.chmod(path, os.stat(path).st_mode | stat.S_IXUSR)

    # ---------- AIGC ----------

    def aigc(self, sections, name="report.html", date="2026-03-02 10:00:00"):
        """`sections` 是 [(章名, 正文, [疑似片段])]。标出的按句分成几个 `<a>`，和真的一样。"""
        def count(text):
            return len(re.sub(r"\s", "", text)) if re.search("[\u4e00-\u9fff]", text) else len(text.split())

        rows, table, body, marked, total = [], [], ["虚构大学学生论文", "作者：某某"], 0, 0
        body += [f"<div class='catalogueItem'><span class='catalogueName'>{n}</span><span class='pageNum'>1</span></div>"
                 for n, _, _ in sections]
        for number, (title, text, found) in enumerate(sections, 1):
            here = sum(count(f) for f in found)
            marked, total = marked + here, total + count(text)
            rows.append((number, title, f"{here}/{count(text)}", f"{here * 100 // count(text)}.0%"))
            table += found
            shown = html.escape(text)
            for f in found:
                f = html.escape(f)
                assert f in shown
                parts = [f"<a class=\"cl3\"><span class='a_span' id=\"a_detail_{number}\"></span>{s}</a>"
                         for s in re.findall(r"[^。\n]+。?", f)]
                rest = iter(parts)
                shown = shown.replace(f, re.sub(r"[^。\n]+。?", lambda _: next(rest), f), 1)
            body += ["　　" + line for line in shown.split("\n")]

        def cell(text, inner="{}"):
            return f"<div class=\"single_table_item w60\">{inner.format(text)}</div>"

        def share(n):
            return f"{n * 100 / total:.2f}%"

        chapters = "".join("<div class=\"fake_table_tr clear\">" + cell(n) + cell(t, "<div class=\"hide_1\">{}</div>")
                           + cell(c, "<span>{}</span>") + cell(p, "<span>{}</span>") + cell("—") + "</div>"
                           for n, t, c, p in rows)
        summary = "".join("<div class=\"fake_table_tr clear\">" + cell(n) + cell(html.escape(f), "<div><span class=\"hide_3\">{}</span></div>")
                          + cell(count(f)) + cell(share(count(f))) + "</div>" for n, f in enumerate(table, 1))
        return self.file(name, f"""<!DOCTYPE html><html><head><style>.NO_code {{ color: red }}</style></head><body>
<span>统计报告</span><span>·</span><span>通用版</span>
<div id="jcxx"><span class="NO_code">0f0f0f</span><span class="NO_Time">{date}</span>
<div class="single_info_main"><div>题目：</div><div>步道、路灯和树荫</div></div>
<div class="single_info_main"><div>作者：</div><div>不该出现的作者</div></div>
<span class="info_nums_item_num"> 论文字符数：<span>4321</span></span><img src=""></div>
<div id="jcjg"><div class="jcjg_chart_label_statistics"><span>{share(marked)}</span><span>疑似<span>AIGC</span>生成占比</span></div>
<div class="jcjg_chart_label_statistics"><span>0%</span><span>人工撰写占比</span></div></div>
<div id="jgfb"><div class="fake_table_head"><div class="single_table_item">章节</div></div>{chapters}</div>
<div id="ysaigcpdhz"><div class="fake_table_head"><div class="single_table_item">片段</div></div>{summary}</div>
<div id="wzbz"><div class="wzbz_title">步道</div><div class="wzbz_content">{"<br/>".join(body)}</div></div>
</body></html>""")

    def sections(self, found, chapters=None):
        """各章排成 Word 的字，加上每章标出的。"""
        chapters = chapters or CHAPTERS
        return [(word(text).split("\n")[0], word(text), found.get(name, [])) for name, text in chapters.items()]


LAMP = "路灯间距每缩短十米，傍晚的步行量增加0.27个标准差[13]，这一结果在换成中位数回归以后仍然成立"
CROSS = "也没有区分通勤和散步两种用途。\n本文的贡献有两点。第一，把计步数据"
BENCH = "步道旁的长椅数量和停留时间有关，和步行距离无关。"
ENGLISH = "We asked every respondent to wear a step counter for two full weeks and to keep a short diary."


class Cnki(Rounds):
    def sample(self):
        lamp = next(line for line in word(INTRO + RESULT).split("\n") if line.startswith("路灯间距"))
        lamp = lamp[:lamp.index("，方向")]
        intro, result = word(INTRO + "\x00" + RESULT).split("\x00")
        self.lamp = lamp
        return [
            ("中英文摘要等", "摘要\n步道的长度不是关键。", []),
            ("1 引言", intro.strip(), [(CROSS, False)]),
            ("2 分析结果_第1部分", result.strip(), [("平均每天走七千步上下，周末比工作日少一成", False), (lamp, False)]),
            ("3 结论", word(END), [("本文说明照明比长度更要紧。", True)]),
        ]

    def test_every_hit_is_cut_out_of_the_two_columns(self):
        for seed in range(6):
            report = self.cnki(self.sample(), seed=seed)
            out = self.audit("report", report, "--round", self.round("2026-03-02-cnki-1"))
            self.assertEqual([c for c in out["checks"] if not c["ok"]], [], seed)
            self.assertEqual((out["platform"], out["kind"], out["report"]["date"]), ("cnki", "overlap", "2026-03-02 09:10:11"))
            self.assertEqual(out["notes"], [])
            self.assertEqual([f["exact"] for f in out["fragments"]], [True] * 4)
            self.assertEqual([f["text"] for f in out["fragments"]],
                             [CROSS, "平均每天走七千步上下，周末比工作日少一成", self.lamp, "本文说明照明比长度更要紧。"])
            self.assertEqual(out["fragments"][0]["chars"], len(CROSS) + 1, "换段算两个字")
            self.assertEqual(out["totals"]["marked"], sum(f["chars"] for f in out["fragments"]))
            self.assertNotIn("某某", json.dumps(out, ensure_ascii=False))
            self.assertNotIn("某甲", json.dumps(out, ensure_ascii=False))

    def test_cited_follows_the_report_and_keeps_each_source(self):
        out = self.audit("report", self.cnki(self.sample()), "--round", self.round("2026-03-02-cnki-1"))
        self.assertEqual([(f["cited"], f["kind"]) for f in out["fragments"]], [(False, "copied")] * 3 + [(True, "cited")])
        # 一处有两个来源、只有一个引证过：报告照样把它从「去除引用文献」里减掉
        self.assertEqual([s["cited"] for s in out["fragments"][3]["sources"]], [True, False])
        self.assertEqual(out["fragments"][0]["sources"][0]["where"], "《虚构学报》2019-04-11")
        self.assertIn("第2章第1之1篇", out["fragments"][0]["sources"][0]["title"])

    def test_two_chapters_with_the_same_name(self):
        hit = "平均每天走七千步上下，周末比工作日少一成"
        text = word(RESULT)
        report = self.cnki([("1 引言", word(INTRO), [(CROSS, False)]), ("1 引言", text[text.index("2.1"):], [(hit, False)])])
        out = self.audit("report", report, "--round", self.round("2026-03-02-cnki-1"))
        self.assertEqual([c for c in out["checks"] if not c["ok"]], [])
        self.assertEqual([c["got"] for c in out["checks"] if "「1 引言」" in c["what"]], [len(CROSS) + 1, len(hit)])

    def test_a_number_that_is_not_one(self):
        report = self.cnki(self.sample())
        with open(os.path.join(self.bin, "pages.json"), encoding="utf-8") as f:
            first, *rest = json.load(f)["pages"]
        for pattern, name in ((r"(总文字复制比： [\d.]+)%", "总文字复制比"), (r"([\d.]+)%(?=\(\d+\) 1 引言)", "1 引言")):
            self.engine([re.sub(pattern, r"\1..2%", first), *rest])
            self.assertIn(f"「{name}」", self.fails("report", report))

    def test_locate_goes_back_to_lines(self):
        here = self.round("2026-03-02-cnki-1")
        self.audit("report", self.cnki(self.sample()), "--round", here, "--save")
        done = self.audit("locate", os.path.join(here, "report.json"), "--round", here, "--save")
        self.assertEqual((done["marks"], done["unlocated"], done["cited"]), (5, [], 1))
        saved = self.load(here, "marked.json")
        self.assertEqual([(m["file"], m["line"], m["end_line"], m["fragments"]) for m in saved["marks"]],
                         [("01-引言.md", 5, 5, [1]), ("01-引言.md", 7, 7, [1]), ("正文/02-结果.md", 5, 5, [2]),
                          ("正文/02-结果.md", 7, 7, [3]), ("03-结论.md", 5, 5, [4])])
        self.assertEqual([m["paragraph"] for m in saved["marks"]], [2, 3, 1, 2, 2])
        lamp = saved["marks"][3]
        self.assertTrue(lamp["text"].startswith("路灯间距") and "{{m:walk.b}}" in lamp["text"] and lamp["text"].endswith("仍然成立"))
        self.assertLess(lamp["chars"], lamp["total"])
        self.assertEqual(saved["chapters"]["01-引言.md"], hashlib.sha256(INTRO.encode()).hexdigest())
        # 直接给报告原件也一样
        again = self.audit("locate", os.path.join(self.dir, "report.pdf"), "--round", here)
        self.assertEqual(again["marks"], saved["marks"])

    def test_a_hit_outside_the_chapters_is_left_empty(self):
        sections = self.sample()
        sections[0] = ("中英文摘要等", "摘要\n这一段只写在封面后面的前置页里，各章的文件里没有它。", [("只写在封面后面的前置页里，各章的文件", False)])
        here = self.round("2026-03-02-cnki-1")
        out = self.audit("report", self.cnki(sections), "--round", here)
        first = out["fragments"][0]
        self.assertEqual((first["text"], first["exact"], first["chars"]), ("", False, 18))
        self.assertTrue(any("第 1 处" in n for n in out["notes"]), out["notes"])
        self.assertEqual([f["exact"] for f in out["fragments"][1:]], [True] * 4)
        found = self.audit("locate", os.path.join(self.dir, "report.pdf"), "--round", here)
        self.assertEqual([(u["fragment"], u["spots"]) for u in found["unlocated"]], [(1, [])])
        # 没有字可核对，看过原件的人说在哪就在哪，说几段就几段
        found = self.audit("locate", os.path.join(self.dir, "report.pdf"), "--round", here, "--at", "1=01-引言.md:3", "--at", "1=03-结论.md:3")
        self.assertEqual([(m["file"], m["line"], m["chars"] == m["total"]) for m in found["marks"] if m.get("by_hand")],
                         [("01-引言.md", 3, True), ("03-结论.md", 3, True)])
        self.assertEqual(found["unlocated"], [])
        self.assertIn("整段都记成标出：01-引言.md 第 3 行、03-结论.md 第 3 行", found["notes"][-1])

    def test_a_hit_without_sure_ends_is_not_marked(self):
        """PDF 漏了一行字，认出来的那一截不一定对。"""
        here = self.round("2026-03-02-cnki-1")
        self.audit("report", self.cnki(self.sample()), "--round", here, "--save")
        path = os.path.join(here, "report.json")
        report = self.load(here, "report.json")
        report["fragments"][0].update(text="这种看法忽略了傍晚的照明条件，也没有区分通勤和散步两种用途。", exact=False)
        self.file(path, json.dumps(report))
        out = self.audit("locate", path, "--round", here)
        self.assertNotIn("01-引言.md", [m["file"] for m in out["marks"]])
        lost, = out["unlocated"]
        self.assertEqual((lost["fragment"], [c["line"] for c in lost["candidates"]], lost["spots"]), (1, [5], []))
        self.assertIn("起止认不准", lost["why"])
        out = self.audit("locate", path, "--round", here, "--at", "1=01-引言.md:5", "--at", "1=01-引言.md:7")
        self.assertEqual([(m["line"], m["by_hand"]) for m in out["marks"] if m["file"] == "01-引言.md"], [(5, True), (7, True)])
        self.assertEqual(out["unlocated"], [])

    def test_without_the_draft_only_the_numbers(self):
        out = self.audit("report", self.cnki(self.sample(), long_page=True))
        self.assertEqual([f["text"] for f in out["fragments"]], [""] * 4)
        self.assertEqual([c for c in out["checks"] if not c["ok"]], [])
        self.assertIn("--round", out["notes"][-1])

    def test_a_plain_draft_works_too(self):
        draft = self.file("稿.txt", "\n".join(text for _, text, _ in self.sample()))
        out = self.audit("report", self.cnki(self.sample()), "--draft", draft)
        self.assertEqual([f["exact"] for f in out["fragments"]], [True] * 4)

    def test_numbers_that_do_not_add_up_are_shown(self):
        report = self.cnki(self.sample())
        path = os.path.join(self.bin, "pages.json")
        with open(path, encoding="utf-8") as f:
            data = f.read()
        self.file("bin/pages.json", re.sub(r"(?<!\\u6700\\u5927)(\\u91cd\\u590d\\u5b57\\u7b26\\u6570\\uff1a\[)\d+", r"\g<1>999", data))
        out = self.audit("report", report, "--round", self.round("2026-03-02-cnki-1"))
        bad = [c for c in out["checks"] if not c["ok"]]
        self.assertTrue(bad and all(c["said"] == 999 for c in bad), bad)

    def test_wrong_reports(self):
        self.assertIn("全文对照", self.fails("report", self.cnki(self.sample(), kind="简洁")))
        self.engine(["原文对照报告（PDF）· 通用版\n疑似 生成占比AIGC"])
        self.assertIn("HTML", self.fails("report", os.path.join(self.dir, "report.pdf")))
        self.engine(["一篇普通的论文"])
        self.assertIn("认不出", self.fails("report", os.path.join(self.dir, "report.pdf")))
        self.engine([], answer=json.dumps({"error": {"kind": "locked", "message": "这份 PDF 加了密码，打不开。", "hint": "请给密码。"}}))
        self.assertIn("加了密码", self.fails("report", os.path.join(self.dir, "report.pdf")))
        self.engine([], answer="usage: engine")
        self.assertIn("更新 engine", self.fails("report", os.path.join(self.dir, "report.pdf")))
        os.remove(os.path.join(self.bin, "engine"))
        self.assertIn("没装", self.fails("report", os.path.join(self.dir, "report.pdf")))


class Aigc(Rounds):
    LONG = "样本一共1,386 人，平均每天走七千步上下，周末比工作日少一成。各城区之间的差别不大，年龄之间的差别很明显。"

    def sample(self, chapters=None):
        return self.sections({"01-引言.md": [CROSS], "正文/02-结果.md": [self.LONG], "03-结论.md": [BENCH, ENGLISH]}, chapters)

    def test_numbers_match_the_head(self):
        out = self.audit("report", self.aigc(self.sample()))
        self.assertEqual([c for c in out["checks"] if not c["ok"]], [])
        self.assertEqual(out["report"]["number"], "0f0f0f")
        self.assertEqual((out["report"]["title"], out["totals"]["characters"]), ("步道、路灯和树荫", 4321))
        self.assertEqual([f["chapter"] for f in out["fragments"]], ["1 引言", "2 分析结果", "3 结论", "3 结论"])
        self.assertEqual(out["fragments"][3]["chars"], 19, "英文按词数")
        self.assertEqual(out["fragments"][0]["text"], CROSS)
        self.assertTrue(out["fragments"][0]["before"].endswith("照明条件，"))
        self.assertNotIn("不该出现的作者", json.dumps(out, ensure_ascii=False))

    def test_the_same_words_twice_go_to_the_right_chapter(self):
        here = self.round()
        out = self.audit("locate", self.aigc(self.sample()), "--round", here)
        # BENCH 在第 2、3 章各有一段一模一样的
        self.assertEqual([(m["file"], m["line"], m["fragments"]) for m in out["marks"]],
                         [("01-引言.md", 5, [1]), ("01-引言.md", 7, [1]), ("正文/02-结果.md", 5, [2]),
                          ("03-结论.md", 3, [3]), ("03-结论.md", 5, [4])])
        self.assertEqual((out["marks"][3]["chars"], out["marks"][3]["total"]), (len(BENCH), len(BENCH)))
        self.assertEqual(out["marks"][4]["text"], ENGLISH)
        self.assertEqual((out["unlocated"], out["notes"]), ([], []))

    def test_headings_captions_tables_and_lists_can_be_marked(self):
        found = {"正文/02-结果.md": ["各城区傍晚步行量的分布", "东城区沿河一带\n7120\n三十五米\n西城区老街一带\n6480\n五十米",
                                 "沿河步道的使用集中在晚饭以后的一个半小时"]}
        out = self.audit("locate", self.aigc(self.sections(found)), "--round", self.round())
        self.assertEqual([(m["line"], m["end_line"], m["paragraph"]) for m in out["marks"]], [(11, 11, None), (15, 15, 4), (16, 16, 4), (18, 18, 5)])
        self.assertEqual(out["marks"][0]["text"], "各城区傍晚步行量的分布")
        self.assertEqual((out["marks"][1]["text"], out["marks"][1]["chars"], out["marks"][1]["total"]), ("东城区沿河一带 | 7120 | 三十五米", 15, 15))

    def test_two_fragments_in_one_paragraph_are_one_mark(self):
        found = {"正文/02-结果.md": ["平均每天走七千步上下", "年龄之间的差别很明显"]}
        mark, = self.audit("locate", self.aigc(self.sections(found)), "--round", self.round())["marks"]
        self.assertEqual((mark["fragments"], mark["chars"]), ([1, 2], 20))
        self.assertEqual(mark["text"], "平均每天走七千步上下 …… 年龄之间的差别很明显")

    def test_what_is_not_in_the_chapters_is_listed(self):
        abstract = "本研究讨论城市步道的使用，结论写在摘要里，正文各章没有这句话。"
        sections = [("摘要", abstract, [abstract])] + self.sample()
        out = self.audit("locate", self.aigc(sections), "--round", self.round())
        self.assertEqual([(u["fragment"], u["chars"], u["text"]) for u in out["unlocated"]], [(1, len(abstract), abstract)])
        self.assertEqual(len(out["marks"]), 5)

    def test_half_a_fragment_outside_the_chapters(self):
        tail = "致谢里另外写的一长段话，感谢参加计步的每一位受访者。"
        text = word(END) + "\n" + tail
        sections = self.sections({})[:2] + [("3 结论", text, ["后续研究可以补上冬季傍晚的数据。\n" + tail])]
        out = self.audit("locate", self.aigc(sections), "--round", self.round())
        self.assertEqual([m["line"] for m in out["marks"]], [5])
        self.assertIn("感谢参加计步的每一位受访者", out["unlocated"][0]["text"])

    def test_wrong_files(self):
        self.assertIn("认不出", self.fails("report", self.file("a.html", "<html><body>别的网页</body></html>")))
        self.assertIn("只收", self.fails("report", self.file("a.txt", "字")))
        self.assertIn("找不到", self.fails("report", os.path.join(self.dir, "没有.html")))
        broken = self.aigc(self.sample())
        with open(broken, encoding="utf-8") as f:
            text = f.read()
        self.file("report.html", re.sub(r"<span>\d+/\d+</span>", "<span>—</span>", text))
        self.assertIn("版式", self.fails("report", broken))


class Folder(Rounds):
    def test_a_folder_that_cannot_be_trusted(self):
        report = self.aigc(self.sections({"03-结论.md": [BENCH]}))
        self.assertIn("round.json", self.fails("locate", report, "--round", self.bin))
        self.assertIn("找不到", self.fails("locate", report, "--round", os.path.join(self.dir, "没有")))
        here = self.round()
        self.file("walk-submission/rounds/2026-03-02-fanyu-1/sent/03-结论.md", END + "又改了一句。\n")
        self.assertIn("被改过", self.fails("locate", report, "--round", here))
        self.assertIn("第 2 版", self.fails("locate", report, "--round", self.round(schema=2)))
        here = self.round()
        data = self.load(here, "round.json")
        data["chapters"][0]["file"] = "../01-引言.md"
        self.file("walk-submission/rounds/2026-03-02-fanyu-1/round.json", json.dumps(data))
        self.assertIn("路径不对", self.fails("locate", report, "--round", here))
        self.file("walk-submission/rounds/2026-03-02-fanyu-1/round.json", "{")
        self.assertIn("JSON", self.fails("locate", report, "--round", here))

    def test_the_wrong_platform_or_day_is_said(self):
        report = self.aigc(self.sections({"03-结论.md": [BENCH]}))
        for command in ("report", "locate"):
            self.assertIn("放错了文件夹", self.fails(command, report, "--round", self.round("2026-03-05-cnki-1")))
        out = self.audit("locate", report, "--round", self.round("2026-03-05-fanyu-1"))
        self.assertIn("2026-03-02", out["notes"][0])

    def test_a_report_with_another_title_is_said(self):
        here = self.round()
        reports = self.aigc(self.sections({"03-结论.md": [BENCH]})), self.cnki(self.sections({}))

        def said(head, report=reports[0], folder=here, command="report"):
            self.file("walk-submission/大纲.md", head)
            notes = self.audit(command, report, "--round", folder)["notes"]
            self.assertNotIn("某某", "".join(notes))
            return [n for n in notes if "题目" in n]

        wrong = "---\n题目: 家访次数与初中生成绩\n作者: 某某\n---\n\n- [引言](01-引言.md)\n"
        self.assertIn("「家访次数与初中生成绩」", said(wrong)[0])
        self.assertEqual(len(said("\ufeff" + wrong.replace("\n", "\r\n"), command="locate")), 1)
        self.assertEqual(len(said(wrong, reports[1], self.round("2026-03-02-cnki-1"))), 1)
        # 写法不一样、多一个副标题、报告上是英文题目：都算一样。大纲没写、写成别的样子：不说
        for title in ("题目: 步道、路灯和树荫", "'题目': \"步道，路燈和樹蔭\"", "题目: 步道、路灯和树荫——三个城区的证据  # 定稿", "title: 步道 路灯 和树荫",
                      "题目: 家访\n英文题目: 步道、路灯和树荫", "题目:", "题目: |\n  家访次数", "作者: 某某"):
            self.assertEqual(said(f"---\n{title}\n---\n"), [], title)
        self.assertEqual(said("题目: 家访次数\n"), [])
        os.remove(os.path.join(self.dir, "walk-submission", "大纲.md"))
        self.assertEqual(self.audit("report", reports[0], "--round", here)["notes"], [])

    def test_saving_is_all_or_nothing(self):
        report = self.aigc(self.sections({"03-结论.md": [BENCH]}))
        self.assertIn("--round", self.fails("report", report, "--save"))
        here = self.round()
        before = sorted(os.listdir(here))
        out = self.audit("locate", report, "--round", here)
        self.assertEqual(sorted(os.listdir(here)), before, "不带 --save 不写文件")
        os.chmod(here, 0o500)
        try:
            self.assertIn("存不进", self.fails("locate", report, "--round", here, "--save"))
        finally:
            os.chmod(here, 0o700)
        os.mkdir(os.path.join(here, "marked.json"))  # 换不上去：临时文件也要收走
        self.assertIn("存不进", self.fails("locate", report, "--round", here, "--save"))
        self.assertEqual(sorted(os.listdir(here)), sorted(before + ["marked.json"]))
        os.rmdir(os.path.join(here, "marked.json"))
        done = self.audit("locate", report, "--round", here, "--save")
        self.assertEqual(done["saved"], os.path.join(here, "marked.json"))
        self.assertEqual(self.load(here, "marked.json")["marks"], out["marks"])
        self.assertEqual(sorted(os.listdir(here)), sorted(before + ["marked.json"]))


class Compare(Rounds):
    SHADE = "树荫的作用只在夏季看得出来，冬季两组几乎一样。"
    OLD = "年龄越大的受访者越看重路面是否平整"

    def two(self, second_found, changes=None, edits=(), second="2026-03-02-fanyu-2"):
        first = self.round()
        later = dict(CHAPTERS)
        for file, old, new in edits:
            assert old in later[file]
            later[file] = later[file].replace(old, new)
        second = self.round(second, chapters=later)
        found = {"01-引言.md": [CROSS], "正文/02-结果.md": [self.SHADE], "03-结论.md": [BENCH]}
        for folder, chapters, marked, date in ((first, CHAPTERS, found, "2026-03-02 10:00:00"), (second, later, second_found, "2026-03-02 15:00:00")):
            report = self.aigc(self.sections(marked, chapters), name=f"{os.path.basename(folder)}.html", date=date)
            self.audit("report", report, "--round", folder, "--save")
            self.audit("locate", os.path.join(folder, "report.json"), "--round", folder, "--save")
        if changes is not None:
            self.file("walk-submission/rounds/2026-03-02-fanyu-1/changes.json", json.dumps({"changes": changes}, ensure_ascii=False))
        return first, second

    EDITS = (
        ("正文/02-结果.md", "树荫的作用只在夏季看得出来，冬季两组几乎一样。", "夏天有没有树荫差别很大，到了冬天就看不出了。"),
        ("01-引言.md", "这种看法忽略了傍晚的照明条件，也没有区分通勤和散步两种用途。", "它没有考虑天黑以后亮不亮，也没有区分通勤和散步两种用途。"),
        ("正文/02-结果.md", "年龄越大的受访者越看重路面是否平整，年轻人", "老人更在意路面平不平，年轻人"),
    )
    CHANGES = [
        {"file": "正文/02-结果.md", "line": 9, "methods": ["改写转述", "调整语序"]},
        {"file": "01-引言.md", "line": 5, "methods": ["改写转述"]},
        {"file": "正文/02-结果.md", "line": 23, "owner": True},
    ]

    def sample(self):
        later = {"01-引言.md": ["也没有区分通勤和散步两种用途。"], "正文/02-结果.md": ["老人更在意路面平不平，年轻人更看重"]}
        return self.two(later, self.CHANGES, self.EDITS)

    def test_the_three_cases_and_the_control(self):
        first, second = self.sample()
        out = self.audit("compare", first, second)

        def lines(key):
            return [(i["before"]["file"], i["before"]["line"], i["after"]["line"]) for i in out[key]]

        self.assertEqual(lines("cleared"), [("正文/02-结果.md", 9, 9)])
        self.assertEqual(lines("still"), [("01-引言.md", 5, 5)])
        self.assertEqual(lines("raised"), [("正文/02-结果.md", 23, 23)])
        self.assertEqual([(i["change"], i["before"]["file"], i["before"]["line"]) for i in out["drifted"]],
                         [("gone", "01-引言.md", 7), ("gone", "03-结论.md", 3)])
        still = out["still"][0]
        self.assertEqual((still["before"]["marked"], still["after"]["marked"]), (15, 15))
        self.assertIn("忽略了傍晚", still["before"]["text"])
        self.assertIn("天黑以后", still["after"]["text"])
        self.assertTrue(out["raised"][0]["owner"])
        # 用了两种的单独一行，不分到两种名下
        self.assertEqual(out["by_method"], [{"method": "改写转述", "tried": 1, "cleared": 0, "still": 1},
                                            {"method": "改写转述＋调整语序", "tried": 1, "cleared": 1, "still": 0}])
        self.assertEqual((out["control"]["marked"], out["control"]["gone"], out["control"]["appeared"]), (2, 2, 0))
        self.assertEqual(out["counts"]["changed"] + out["counts"]["unchanged"], out["counts"]["paragraphs"])
        self.assertEqual(out["before"]["checked_at"], "2026-03-02 10:00:00")
        self.assertGreater(out["before"]["totals"]["marked"], out["after"]["totals"]["marked"])
        self.assertEqual(out["notes"], [])

    def test_markdown_and_rows(self):
        first, second = self.sample()
        shown = self.call("compare", first, second, "--format", "md").stdout.decode()
        self.assertTrue(shown.startswith("# 2026-03-02-fanyu-1 → 2026-03-02-fanyu-2\n"))
        for text in ("学校 AIGC 系统（fanyu）", "## 改了，标记没了（1 段）", "标出 23 字 → 0 字；改法：改写转述＋调整语序",
                     "> 夏天有没有树荫差别很大", "改法：站主改的", "| 改写转述＋调整语序 | 1 | 1 | 0 |", "原来标出的 2 段，自己没了的 2 段"):
            self.assertIn(text, shown)
        self.assertNotIn("有效", shown)
        rows = self.call("compare", first, second, "--format", "rows").stdout.decode().splitlines()
        self.assertEqual(rows, [
            "| walk-submission | 学校 AIGC 系统（fanyu） | 改写转述 | 1 | 0 | 2／2 | 2026-03-02 | 2026-03-02-fanyu-1 → 2026-03-02-fanyu-2 |",
            "| walk-submission | 学校 AIGC 系统（fanyu） | 改写转述＋调整语序 | 1 | 1 | 2／2 | 2026-03-02 | 2026-03-02-fanyu-1 → 2026-03-02-fanyu-2 |"])

    def test_two_rounds_on_one_day_stay_apart(self):
        first, second = self.sample()
        names = {f: {n: self.load(f, n) for n in ("round.json", "report.json", "marked.json")} for f in (first, second)}
        self.assertNotEqual(names[first]["marked.json"], names[second]["marked.json"])
        record = self.file(os.path.join(second, "record.md"), "站主写的。\n")
        done = self.audit("compare", first, second, "--save")
        self.assertEqual(done["saved"], [os.path.join(second, n) for n in ("compare.json", "compare.md")])
        with open(done["saved"][1], encoding="utf-8") as f:
            self.assertEqual(f.read(), self.call("compare", first, second, "--format", "md").stdout.decode())
        with open(record, encoding="utf-8") as f:
            self.assertEqual(f.read(), "站主写的。\n", "人写的记录不碰")
        self.assertFalse(os.path.exists(os.path.join(first, "compare.json")))
        saved = self.load(second, "compare.json")
        self.assertEqual(saved["counts"], done["counts"])
        self.assertEqual({f: {n: self.load(f, n) for n in names[f]} for f in names}, names)

    def test_the_whole_way_in_its_own_process(self):
        """别的测试都在一个进程里跑；这里照真用的样子，环境里也没有 UTF-8。"""
        first, second = self.sample()
        self.audit("report", os.path.join(self.dir, "2026-03-02-fanyu-2.html"), "--round", second, "--save", script=SOURCE)
        self.audit("locate", os.path.join(second, "report.json"), "--round", second, "--save", script=SOURCE)
        for form in ("json", "md", "rows"):
            args = ("compare", first, second, "--format", form)
            own, here = self.call(*args, script=SOURCE), self.call(*args)
            self.assertEqual((own.returncode, own.stdout.decode()), (0, here.stdout.decode()))

    def test_an_extra_paragraph_does_not_shift_the_rest(self):
        extra = "树荫的作用只在夏季看得出来，冬季两组几乎一样。"
        edits = [("正文/02-结果.md", extra, "这里新加了一段，讲讲数据从哪来。\n\n夏天的树荫有用，到了冬季两组几乎一样。")]
        first, second = self.two({"01-引言.md": [CROSS], "03-结论.md": [BENCH]}, [{"file": "正文/02-结果.md", "line": 9, "methods": ["改写转述"]}], edits)
        out = self.audit("compare", first, second)
        self.assertEqual([p["line"] for p in out["added"]], [9])
        self.assertEqual([(i["before"]["line"], i["after"]["line"]) for i in out["cleared"]], [(9, 11)])
        self.assertEqual((out["counts"]["drifted"], out["control"]["gone"]), (0, 0))

    def test_undeclared_changes_are_listed(self):
        first, second = self.two({"01-引言.md": [CROSS]}, [
            {"file": "正文/02-结果.md", "line": 5, "methods": ["改写转述"]}, {"file": "正文/02-结果.md", "line": 999, "methods": ["改写转述"]}], self.EDITS[:1])
        notes = "\n".join(self.audit("compare", first, second)["notes"])
        self.assertIn("没记改法的有 1 段：正文/02-结果.md 第 9 行", notes)
        self.assertIn("第 999 行", notes)
        self.assertIn("第 5 行在 changes.json 里写了改过", notes)

    def test_a_new_number_counts_as_a_change(self):
        first, second = self.two({"01-引言.md": [CROSS], "正文/02-结果.md": [self.SHADE], "03-结论.md": [BENCH]})
        path = os.path.join(second, "round.json")
        data = self.load(second, "round.json")
        data["filled"] = {**FILLED, "walk.b": "0.31"}
        self.file(path, json.dumps(data))
        self.assertEqual(self.audit("compare", first, second)["counts"]["changed"], 1)

    def test_what_cannot_be_compared(self):
        first, second = self.two({"03-结论.md": [BENCH]})
        self.assertIn("写在前面", self.fails("compare", second, first))
        self.assertIn("写了改法", self.fails("compare", first, second, "--format", "rows"))
        self.assertIn("不是同一个平台", self.fails("compare", first, self.other(first)))
        self.assertIn("fanyu）的", self.fails("compare", first, self.other(first, platform="fanyu")))
        self.file("walk-submission/rounds/2026-03-02-fanyu-1/changes.json", '{"changes": [{"line": 3}]}')
        self.assertIn("changes.json", self.fails("compare", first, second))
        marked = self.load(second, "marked.json")
        marked["chapters"]["03-结论.md"] = "0" * 64
        self.file(os.path.join(second, "marked.json"), json.dumps(marked))
        self.assertIn("重跑", self.fails("compare", first, second))
        os.remove(os.path.join(second, "marked.json"))
        self.assertIn("后一轮还没有 marked.json", self.fails("compare", first, second))

    def other(self, first, **changes):
        folder = self.round("2026-03-03-cnki-2")
        marked = {**self.load(first, "marked.json"), "round": "2026-03-03-cnki-2", "platform": "cnki", **changes}
        self.file(os.path.join(folder, "marked.json"), json.dumps(marked))
        return folder


class Boundaries(Rounds):
    """块的边界和 Rust 核对时用的一样：两边读同一份 blocks.json。"""

    def test_blocks_match_the_shared_cases(self):
        with open(os.path.join(HERE, "blocks.json"), encoding="utf-8") as f:
            cases = json.load(f)
        self.assertGreater(len(cases), 10)
        self.file("read.py", f"""
import json, sys
sys.path.insert(0, {SOURCE!r})
sys.dont_write_bytecode = True
import documents, rounds
out = []
for case in json.load(open(sys.argv[1], encoding="utf-8")):
    doc = documents.Document("a.md", case["markdown"], True)
    out.append([[doc.line(b.start), doc.line(b.end - 1), "text" if b.kind == "note" else b.kind] for b in rounds.blocks(doc)])
print(json.dumps(out))
""")
        got = json.loads(subprocess.run([sys.executable, os.path.join(self.dir, "read.py"), os.path.join(HERE, "blocks.json")],
                                        stdout=subprocess.PIPE, check=True).stdout)
        for case, blocks in zip(cases, got):
            # Rust 那边 HTML 块也算一块，这里跳过
            self.assertEqual(blocks, [b for b in case["blocks"] if b[2] != "html"], case["name"])

    def lines(self, text, hit, rows=None):
        out = self.audit("locate", self.aigc([("1 设计", rows or word(text), [hit])]), "--round", self.round(chapters={"01.md": text}))
        return [(m["line"], m["end_line"]) for m in out["marks"]]

    def test_the_paragraph_next_to_a_formula_is_not_marked(self):
        text = "# 1 设计\n\n下面给出本文的估计结果。\n$$x=1$$\n受访的人平均年龄比较低。\n"
        self.assertEqual(self.lines(text, "下面给出本文的估计结果。", "1 设计\n下面给出本文的估计结果。\n受访的人平均年龄比较低。"), [(3, 3)])

    def test_the_next_paragraph_of_a_quote_is_not_marked(self):
        text = "# 1 设计\n\n> 引来的第一段说的是步道。\n>\n> 引来的第二段说的是路灯。\n"
        self.assertEqual(self.lines(text, "引来的第一段说的是步道。", "1 设计\n引来的第一段说的是步道。\n引来的第二段说的是路灯。"), [(3, 3)])

    def test_only_the_marked_row_of_a_table(self):
        text = "# 1 设计\r\n\r\n| 组别 | 说法 |\r\n| --- | --- |\r\n| 甲组 | 走路的人明显变多了 |\r\n| 乙组 | 别的内容都没有变化 |\r\n"
        rows = "1 设计\n组别\n说法\n甲组\n走路的人明显变多了\n乙组\n别的内容都没有变化"
        self.assertEqual(self.lines(text, "走路的人明显变多了", rows), [(5, 5)])


    def test_an_underlined_title_of_two_lines_is_a_chapter(self):
        text = "第一章 城市步道\n和它的路灯\n===\n\n受访的人平均年龄比较低。\n"
        hit = "受访的人平均年龄比较低。"
        shown = f"第一章 城市步道和它的路灯\n{hit}"
        out = self.audit("locate", self.aigc([("第一章 城市步道和它的路灯", shown, [hit])]), "--round", self.round(chapters={"01.md": text}))
        self.assertEqual([m["line"] for m in out["marks"]], [5])

    def test_a_title_in_a_quote_starts_no_chapter(self):
        said = "受访的人平均年龄比较低。"
        text = f"# 1 引言\n\n先说几句别的话。\n\n# 2 设计\n\n> # 1 引言\n\n{said}\n"
        sections = [("1 引言", "1 引言\n先说几句别的话。", []), ("2 设计", f"2 设计\n1 引言\n{said}", [said])]
        out = self.audit("locate", self.aigc(sections), "--round", self.round(chapters={"01.md": text}))
        self.assertEqual([m["line"] for m in out["marks"]], [9], out["unlocated"])

    def test_a_title_further_down_a_list_item_or_a_note_starts_no_chapter(self):
        said = "受访的人平均年龄比较低。"
        for inside in ("- 列表里的话。\n\n  # 1 引言", "- 列表里的话。\n\n  1 引言\n  ===", "注[^1]。\n\n[^1]: 注里的话。\n\n    # 1 引言"):
            text = f"# 1 引言\n\n先说几句别的话。\n\n# 2 设计\n\n{inside}\n\n{said}\n"
            sections = [("1 引言", "1 引言\n先说几句别的话。", []), ("2 设计", f"2 设计\n1 引言\n{said}", [said])]
            out = self.audit("locate", self.aigc(sections), "--round", self.round(chapters={"01.md": text}))
            self.assertEqual([m["line"] for m in out["marks"]], [text.count("\n")], (inside, out["unlocated"]))

    def test_the_rule_of_a_quoted_table_is_not_a_paragraph(self):
        self.file("split.py", f"""
import sys
sys.path.insert(0, {SOURCE!r})
sys.dont_write_bytecode = True
import documents, rounds
text = "> | 甲 | 乙 |\\n> | --- | --- |\\n> | 一 | 二 |\\n"
doc = documents.Document("a.md", text, True)
print([doc.line(b.start) for b in rounds.blocks(doc)], [bool(documents.TABLE_RULE.match(line)) for line in text.split("\\n")[:3]])
""")
        out = subprocess.run([sys.executable, os.path.join(self.dir, "split.py")], stdout=subprocess.PIPE, check=True, universal_newlines=True).stdout
        self.assertEqual(out.strip(), "[1] [False, True, False]")


class Doubt(Rounds):
    """定位拿不准的不标。"""

    TWICE = "# 1 引言\n\n同样的一段话写在这里。\n\n同样的一段话写在这里。\n"

    def locate(self, chapters, sections, *more, blind=False):
        """`blind`：报告里没有前后文。"""
        here = self.round(chapters=chapters)
        self.audit("report", self.aigc(sections), "--round", here, "--save")
        if blind:
            report = self.load(here, "report.json")
            for fragment in report["fragments"]:
                fragment.update(before="", after="")
            self.file(os.path.join(here, "report.json"), json.dumps(report))
        self.audit("locate", os.path.join(here, "report.json"), "--round", here, "--save", *more)
        return here, self.load(here, "marked.json")

    def test_words_the_report_puts_in_the_abstract(self):
        line = "样本来自三个城市的走访资料。"
        body = {"01.md": f"# 1 引言\n\n先说为什么要做这件事情，再说怎么做。\n\n{line}\n\n后面几章依次写数据和结果两个部分。\n"}
        abstract = f"摘要\n这篇文章看的是步道修好以后有没有人走。\n{line}\n结论是路灯比长度要紧得多。"
        _, out = self.locate(body, [("摘要", abstract, [line]), ("1 引言", word(body["01.md"]), [])])
        self.assertEqual(out["marks"], [])
        lost, = out["unlocated"]
        self.assertEqual((lost["fragment"], lost["chapter"], lost["outside"]), (1, "摘要", True))
        self.assertEqual(lost["candidates"], [{"file": "01.md", "line": 5, "end_line": 5, "text": line}])
        self.assertIn("摘要", lost["why"])

    def test_the_abstract_and_the_body_say_the_same_three_sentences(self):
        """前后文一样也不能把正文标成摘要里的那一句。"""
        lines = ["修好的步道有没有人走，要看晚上亮不亮。", "三个城区的计步数据都指着同一个方向。", "树荫只在最热的几个月里才有用处。"]
        body = "\n\n".join(["# 1 引言", *lines]) + "\n"
        sections = lambda title: [(title, "\n".join([title, *lines]), [lines[1]]), ("1 引言", word(body), [])]
        for title in ("摘要", "中英文摘要等", "致谢", "附录 A"):
            _, out = self.locate({"01.md": body}, sections(title))
            self.assertEqual(out["marks"], [], title)
            self.assertEqual([u["outside"] for u in out["unlocated"]], [True], title)
        # 稿子里有摘要的：标在摘要里，不标在正文里
        _, out = self.locate({"00.md": "\n\n".join(["# 摘要", *lines]) + "\n", "01.md": body}, sections("中英文摘要等"))
        self.assertEqual([(m["file"], m["line"]) for m in out["marks"]], [("00.md", 5)])

    def test_a_section_the_report_counts_as_a_chapter(self):
        """报告把小节也列成一章：标题在稿子里，就不是稿外的。"""
        body = "# 引言\n\n先说为什么做这件事。\n\n## 样本\n\n样本来自三个城市的走访资料。\n\n## 附录说明\n\n问卷一共二十四道题目。\n"
        hits = ["样本来自三个城市的走访资料。", "问卷一共二十四道题目。"]
        sections = [("引言", "引言\n先说为什么做这件事。", []), ("样本", f"样本\n{hits[0]}", hits[:1]), ("附录说明", f"附录说明\n{hits[1]}", hits[1:])]
        _, out = self.locate({"01.md": body}, sections)
        self.assertEqual(([m["line"] for m in out["marks"]], out["unlocated"]), ([7, 11], []))
        sections[2] = ("附录说明", "附录说明\n报告里的字和稿子全都对不上，一句也没有。", ["报告里的字和稿子全都对不上，一句也没有。"])
        _, out = self.locate({"01.md": body}, sections)
        self.assertEqual([(u["fragment"], u["outside"]) for u in out["unlocated"]], [(2, False)])

    def test_every_place_is_kept_and_five_are_shown(self):
        line = "同样的一段话写在这里。"
        text = "\n\n".join(["# 1 引言", *[line] * 7]) + "\n"
        _, out = self.locate({"01.md": text}, [("1 引言", f"1 引言\n{line}", [line])], blind=True)
        lost, = out["unlocated"]
        self.assertEqual((len(lost["candidates"]), lost["spots"]), (5, [["01.md", n] for n in range(3, 17, 2)]))

    def test_the_rest_is_told_apart_after_a_pointer(self):
        text = "同样的一段话写在这里。"
        sections = [("1 引言", f"1 引言\n{text}\n{text}", [text, text])]
        for at, lines, lost in ((["1=01.md:5"], [3, 5], []), (["1=none"], [], [2]), (["1=01.md:3", "--at", "2=none"], [3], [])):
            _, out = self.locate({"01.md": self.TWICE}, sections, "--at", *at, blind=True)
            self.assertEqual(([m["line"] for m in out["marks"]], [u["fragment"] for u in out["unlocated"]]), (lines, lost), at)
        # 只有一处，已经给了别的片段
        _, out = self.locate({"01.md": f"# 1 引言\n\n{text}\n"}, sections, "--at", "2=01.md:3", blind=True)
        self.assertEqual(([m["fragments"] for m in out["marks"]], [u["fragment"] for u in out["unlocated"]]), ([[2]], [1]))

    def test_numbers_are_not_words(self):
        for found, marked in (("10 20 30 40", 0), ("ten 20 thirty 40", 0), ("ten twenty thirty forty", 1)):
            text = f"# 1 引言\n\n依次是 {found} 这几个\n"
            _, out = self.locate({"01.md": text}, [("1 引言", word(text), [found])])
            self.assertEqual((len(out["marks"]), len(out["unlocated"])), (marked, 1 - marked), found)

    def test_a_short_tail_in_the_next_paragraph_is_said(self):
        text = "# 1 引言\n\n研究结果显示明显变化\n\n研究方法\n\n下面分开来说。\n"
        _, out = self.locate({"01.md": text}, [("1 引言", word(text), ["研究结果显示明显变化\n研究方法"])])
        self.assertEqual(([m["line"] for m in out["marks"]], out["unlocated"]), ([3], []))
        self.assertIn("第 1 个片段的「研究方法」（01.md 第 5 行）", out["notes"][-1])

    def test_each_paragraph_is_counted_its_own_way(self):
        """一个片段跨着中文段和英文段：切开以后各数各的。"""
        text = "# 1 引言\n\n第一份研究报告\n\nThis is an English paragraph here.\n"
        _, out = self.locate({"01.md": text}, [("1 引言", word(text), ["第一份研究报告\nThis is an English paragraph here."])])
        self.assertEqual([(m["line"], m["chars"], m["total"]) for m in out["marks"]], [(3, 7, 7), (5, 6, 6)])

    def test_pointers_do_not_outlive_the_report(self):
        text = "同样的一段话写在这里。"
        here, _ = self.locate({"01.md": self.TWICE}, [("1 引言", f"1 引言\n{text}", [text])], "--at", "1=none", blind=True)
        report = self.load(here, "report.json")
        report["report"].update(number="另一份", sha256="0" * 64)
        self.file(os.path.join(here, "report.json"), json.dumps(report))
        out = self.audit("locate", os.path.join(here, "report.json"), "--round", here)
        self.assertEqual((out["at"], [u["fragment"] for u in out["unlocated"]]), ([], [1]))
        self.assertIn("照另一份报告做的", out["notes"][-1])

    def test_one_candidate_in_the_wrong_place(self):
        """章名对得上，前后文完全不是那回事。"""
        line = "样本来自三个城市的走访资料。"
        body = {"01.md": f"# 1 引言\n\n先说为什么要做这件事情，再说怎么做。\n\n{line}\n\n后面几章依次写数据和结果两个部分。\n"}
        other = f"1 引言\n稿子里早就删掉的一段旧话还留在报告里面。\n{line}\n这里跟着的也是另外一段早就不要了的旧话。"
        _, out = self.locate(body, [("1 引言", other, [line])])
        self.assertEqual((out["marks"], len(out["unlocated"][0]["candidates"]), out["unlocated"][0]["outside"]), ([], 1, False))
        self.assertIn("前后文", out["unlocated"][0]["why"])

    def test_an_appendix_the_report_counts_into_the_last_chapter(self):
        """报告的分章和稿子不一样，前后文都符合的照样认得。"""
        appendix = "# 附录\n\n问卷一共有二十四道题目，分成三组。\n\n每道题都请受访的人当面回答。\n\n没有回答的题目按照缺失处理，不补。\n"
        body = {"01.md": "# 1 结论\n\n照明比长度更要紧一些。\n", "02.md": appendix}
        _, out = self.locate(body, [("1 结论", word(body["01.md"]) + "\n" + word(appendix), ["每道题都请受访的人当面回答。"])])
        self.assertEqual([(m["file"], m["line"]) for m in out["marks"]], [("02.md", 5)])

    def test_an_english_abstract_without_its_heading(self):
        """英文的前后文按词比。"""
        lines = ["We followed the walkers of three districts for two weeks.", "Street lamps mattered more than the length of the path.",
                 "Shade was only useful in the hottest months of the year."]
        chinese = "这项研究看的是步道修好以后有没有人走。"
        _, out = self.locate({"01.md": "\n\n".join(["# 摘要", chinese, *lines]) + "\n"},
                             [("摘要", f"摘要\n{chinese}", []), ("Abstract", "\n".join(["Abstract", *lines]), [lines[1]])])
        self.assertEqual([m["line"] for m in out["marks"]], [7])

    def test_two_places_that_cannot_be_told_apart(self):
        _, out = self.locate({"01.md": self.TWICE}, [("1 引言", "1 引言\n同样的一段话写在这里。", ["同样的一段话写在这里。"])], blind=True)
        self.assertEqual(out["marks"], [])
        self.assertEqual([(c["file"], c["line"], c["end_line"]) for c in out["unlocated"][0]["candidates"]], [("01.md", 3, 3), ("01.md", 5, 5)])
        self.assertIn("分不出", out["unlocated"][0]["why"])

    def test_both_of_two_places_marked(self):
        _, out = self.locate({"01.md": self.TWICE}, [("1 引言", word(self.TWICE), ["同样的一段话写在这里。\n同样的一段话写在这里。"])])
        self.assertEqual([m["line"] for m in out["marks"]], [3, 5])

    def test_a_fragment_over_two_of_three_repeated_sentences(self):
        """标的是后两遍：头两遍也对得上，搭着中间那一遍。"""
        line = "各项指标采用相同方法计算。"
        chapters = {"01.md": f"# 1 引言\n\n{line}\n\n{line}\n\n{line}\n"}
        report = self.aigc([("1 引言", word(chapters["01.md"]), [f"{line}\n{line}"])])
        with open(report, encoding="utf-8") as f:
            page = f.read()
        # 报告里标的是头两遍，挪到后两遍
        shown = re.search(r"　　(<a.*?</a>)<br/>　　(<a.*?</a>)<br/>　　(.*?)(?=</div>|<br/>)", page)
        moved = f"　　{shown.group(3)}<br/>　　{shown.group(1)}<br/>　　{shown.group(2)}"
        self.file("report.html", page.replace(shown.group(), moved))
        here = self.round(chapters=chapters)
        out = self.audit("locate", report, "--round", here)
        self.assertEqual(([m["line"] for m in out["marks"]], out["unlocated"]), ([5, 7], []))
        # 没有前后文就分不清：列出来等人指定
        _, out = self.locate(chapters, [("1 引言", word(chapters["01.md"]), [f"{line}\n{line}"])], blind=True)
        self.assertEqual(out["marks"], [])
        self.assertEqual([u["spots"] for u in out["unlocated"]], [[["01.md", 3], ["01.md", 5], ["01.md", 7]]])
        _, out = self.locate(chapters, [("1 引言", word(chapters["01.md"]), [f"{line}\n{line}"])], "--at", "1=01.md:5", "--at", "1=01.md:7", blind=True)
        self.assertEqual(([m["line"] for m in out["marks"]], out["unlocated"]), ([5, 7], []))

    def test_no_paragraph_has_enough(self):
        for found, text in (("研究方法", "# 1 引言\n\n### 研究方法\n\n下面分开来说。\n"),
                            ("结果表明\n差异显著", "# 1 引言\n\n研究结果表明\n\n差异显著可见\n"),
                            ("four plain", "# 1 引言\n\nOnly four plain words\n")):
            _, out = self.locate({"01.md": text}, [("1 引言", word(text), [found])])
            self.assertEqual((out["marks"], len(out["unlocated"])), ([], 1), found)
            self.assertEqual(out["unlocated"][0]["candidates"][0]["file"], "01.md")
        text = "# 1 引言\n\n这一段的后半句落在了标记里面。\n\n接着一段只沾到两个字而已。\n"
        _, out = self.locate({"01.md": text}, [("1 引言", word(text), ["后半句落在了标记里面。\n接着"])])
        self.assertEqual([m["line"] for m in out["marks"]], [3])

    def test_pointing_at_a_place(self):
        sections = [("1 引言", "1 引言\n同样的一段话写在这里。", ["同样的一段话写在这里。"])]
        here, out = self.locate({"01.md": self.TWICE}, sections, "--at", "1=01.md:5", blind=True)
        self.assertEqual([(m["line"], m["by_hand"], m["fragments"]) for m in out["marks"]], [(5, True, [1])])
        self.assertEqual(out["unlocated"], [])
        # 再跑一遍还在，换一处就跟着换
        report = os.path.join(here, "report.json")
        self.audit("locate", report, "--round", here, "--save")
        self.assertEqual(self.load(here, "marked.json")["marks"], out["marks"])
        self.audit("locate", report, "--round", here, "--save", "--at", "1=01.md:3")
        self.assertEqual([m["line"] for m in self.load(here, "marked.json")["marks"]], [3])
        self.audit("locate", report, "--round", here, "--save", "--at", "1=none")
        for _ in range(2):
            again = self.load(here, "marked.json")
            self.assertEqual((again["marks"], again["unlocated"]), ([], []))
            self.audit("locate", report, "--round", here, "--save")

    def test_pointing_at_the_wrong_place(self):
        text = "# 1 引言\n\n同样的一段话写在这里。\n\n同样的一段话写在这里。\n\n完全是别的事情，和它没有关系。\n\n$$\ny = a\n$$\n"
        here, _ = self.locate({"01.md": text}, [("1 引言", "1 引言\n同样的一段话写在这里。", ["同样的一段话写在这里。"])])
        report = os.path.join(here, "report.json")
        for at, said in (("1=01.md:7", "对不上"), ("2=01.md:3", "没有"), ("1=01.md:4", "不是一段文字"), ("1=01.md:10", "不是一段文字"),
                         ("1=02.md:3", "不是一段文字"), ("1:3", "编号=文件:行")):
            done = self.call("locate", report, "--round", here, "--at", at)
            self.assertEqual(done.returncode, 2, at)
            self.assertIn(said, done.stderr.decode(), at)

    def test_a_pointer_that_no_longer_fits_is_dropped(self):
        here, _ = self.locate({"01.md": self.TWICE}, [("1 引言", "1 引言\n同样的一段话写在这里。", ["同样的一段话写在这里。"])], "--at", "1=01.md:5", blind=True)
        marked = self.load(here, "marked.json")
        marked["at"][0]["text"] = "报告换过，这个编号以前是别的字。"
        self.file(os.path.join(here, "marked.json"), json.dumps(marked))
        out = self.audit("locate", os.path.join(here, "report.json"), "--round", here)
        self.assertEqual((out["marks"], len(out["unlocated"])), ([], 1))
        self.assertIn("第 1 个片段现在对不上了", out["notes"][-1])

    def test_the_rest_of_a_fragment_is_said_to_be_elsewhere(self):
        tail = "致谢里另外写的一长段话，感谢参加计步的每一位受访者。"
        sections = self.sections({})[:2] + [("3 结论", word(END) + "\n" + tail, ["后续研究可以补上冬季傍晚的数据。\n" + tail])]
        _, out = self.locate(None, sections, "--at", "1=none")
        self.assertEqual(([m["line"] for m in out["marks"]], out["unlocated"]), ([5], []))

    def test_english_is_counted_in_words(self):
        """和报告一个数法，加起来对得上。"""
        text = "# 1 Setting\n\nEvery respondent wore a step-counter for two full weeks.\n\nThe diary was short.\n"
        _, out = self.locate({"01.md": text}, [("1 Setting", word(text), ["Every respondent wore a step-counter for two full weeks."])])
        self.assertEqual([(m["chars"], m["total"]) for m in out["marks"]], [(9, 9)])
        _, out = self.locate(None, self.sections({"03-结论.md": [ENGLISH]}))
        self.assertEqual(out["marks"][0]["chars"], 19)
        self.assertGreater(out["marks"][0]["total"], 40, "段里有汉字的，整段按字")

    def test_broken_json(self):
        here, _ = self.locate({"01.md": self.TWICE}, [("1 引言", word(self.TWICE), [])])
        report = os.path.join(here, "report.json")
        good = self.load(here, "report.json")
        fragment = {"id": 1, "chapter": None, "chars": 3, "text": "字", "cited": False, "exact": True}
        for bad in ("null", "[]", '"字"', "[" * 100000, *(json.dumps({**good, **change}) for change in (
                {"fragments": [None]}, {"fragments": None}, {"fragments": "字"}, {"fragments": [{}]}, {"schema": "1"},
                {"fragments": [{**fragment, "id": "1"}]}, {"fragments": [{**fragment, "text": None}]}, {"fragments": [fragment, fragment]},
                {"chapters": [None]}, {"report": None}, {"checks": [1]}, {"totals": []}))):
            self.file(report, bad)
            done = self.call("locate", report, "--round", here)
            self.assertEqual((done.returncode, b"Traceback" in done.stderr), (2, False), bad[:80])
        for change in ({"filled": {"a": 1}}, {"filled": None}, {"version": None}, {"number": "1"}, {"number": True}, {"at": None}):
            self.assertIn("写坏了", self.fails("locate", report, "--round", self.round(chapters={"01.md": self.TWICE}, **change)))
        for name in ("0\0.md", "\ud800.md"):
            here = self.round(chapters={"01.md": self.TWICE})
            data = self.load(here, "round.json")
            data["chapters"][0]["file"] = name
            self.file(os.path.join(here, "round.json"), json.dumps(data))
            self.assertIn("路径不对", self.fails("locate", report, "--round", here))

    def test_repeats_do_not_blow_up(self):
        text = "甲" * 6000
        begun = time.time()
        _, out = self.locate({"01.md": f"# 1 引言\n\n{text}\n"}, [("1 引言", "1 引言\n" + text, ["甲" * 100, "甲" * 100, "甲" * 100])])
        self.assertEqual(out["marks"], [])
        self.assertLessEqual(len(out["unlocated"][0]["candidates"]), 5)
        self.assertLess(time.time() - begun, 20)

    def test_a_file_from_another_version(self):
        script = os.path.join(self.dir, "script")
        shutil.copytree(SOURCE, script, ignore=shutil.ignore_patterns("__pycache__"))
        draft = self.file("稿.md", INTRO)
        with open(os.path.join(script, "documents.py"), encoding="utf-8") as f:
            text = f.read()
        self.file("script/documents.py", text.replace("INTERFACE = 3\n", "").replace("self.others", "self.pictures"))
        for args in (("locate", "x.json", "--round", self.bin), ("compare", self.bin, self.bin), ("report", "x.html")):
            done = self.call(*args, script=script)
            self.assertEqual((done.returncode, b"Traceback" in done.stderr), (2, False))
            self.assertIn(os.path.join(script, "documents.py"), done.stderr.decode())
        self.assertEqual(self.call("style", draft, script=script).returncode, 0, "改过的老命令照样能用")
        os.remove(os.path.join(script, "documents.py"))
        self.file("script/documents.py", text)
        os.remove(os.path.join(script, "cnki.py"))
        self.assertIn("cnki.py", self.call("report", "x.html", script=script).stderr.decode())

    def test_the_new_version_beside_a_changed_file_is_named(self):
        script = os.path.join(self.dir, "script")
        shutil.copytree(SOURCE, script, ignore=shutil.ignore_patterns("__pycache__"))
        with open(os.path.join(script, "documents.py"), encoding="utf-8") as f:
            text = f.read()
        said = lambda: self.call("report", "x.html", script=script).stderr.decode()
        self.file("script/documents.py", text.replace("INTERFACE = 3\n", "INTERFACE = 0\n"))
        self.assertNotIn(".new", said())
        self.file("script/documents.py.new", text)
        self.assertIn("旁边的 documents.py.new", said())
        # 旁边那份也不配套：不叫人换上
        self.file("script/documents.py.new", text.replace("INTERFACE = 3\n", "INTERFACE = 4\n"))
        self.assertNotIn(".new", said())
        # 别的都换了新版，旧的是 text_audit.py 自己
        for name in os.listdir(script):
            path = os.path.join(script, name)
            if name.endswith(".py"):
                with open(path, encoding="utf-8") as f:
                    code = f.read()
                newer = code.replace("INTERFACE = 3", "INTERFACE = 4").replace("INTERFACE = 0", "INTERFACE = 4")
                self.file(path + ".new" if name == "text_audit.py" else path, newer)
        self.assertIn("旁边的 text_audit.py.new", said())


class Pairs(Rounds):
    """两轮的段怎么对上、哪些数说不准。"""

    def make(self, first, second, found, later, changes=None, names=("2026-03-02-fanyu-1", "2026-03-02-fanyu-2")):
        """`found`、`later`：文件 → 标出的字。"""
        folders = []
        for name, chapters, marked in zip(names, (first, second), (found, later)):
            here = self.round(name, chapters=chapters)
            report = self.aigc(self.sections(marked, chapters), name=f"{name}.html")
            self.audit("report", report, "--round", here, "--save")
            self.audit("locate", os.path.join(here, "report.json"), "--round", here, "--save")
            folders.append(here)
        if changes is not None:
            self.changes(folders[0], changes)
        return folders

    def changes(self, folder, changes):
        self.file(os.path.join(folder, "changes.json"), json.dumps({"changes": changes}, ensure_ascii=False))

    SAME = "两处一样的说明文字放在这里。"
    NEW = "头一处改成了另外一种说法。"
    HOW = [{"file": "01.md", "line": 3, "methods": ["改写转述"]}]

    def chapter(self, *paragraphs, title="1 引言"):
        return "\n\n".join([f"# {title}", *paragraphs]) + "\n"

    def first_marked(self, folder, lines):
        """把标出的改成这几行（可以带字数）：重复的段落报告分不清是哪一处。"""
        path = os.path.join(folder, "marked.json")
        marked = self.load(folder, "marked.json")
        marked["unlocated"] = []
        marked["marks"] = [{"file": f, "line": n, "end_line": n, "paragraph": None, "chars": chars[0] if chars else 13, "total": 13,
                            "fragments": [1], "text": self.SAME, "cited": False} for f, n, *chars in lines]
        self.file(path, json.dumps(marked, ensure_ascii=False))

    def test_the_first_of_two_alike_is_the_one_that_changed(self):
        first, second = self.make({"01.md": self.chapter(self.SAME, self.SAME)}, {"01.md": self.chapter(self.NEW, self.SAME)}, {}, {}, self.HOW)
        self.first_marked(first, [("01.md", 3)])
        out = self.audit("compare", first, second)
        self.assertEqual([(i["before"]["line"], i["after"]["line"]) for i in out["cleared"]], [(3, 3)])
        self.assertEqual((out["counts"]["changed"], out["counts"]["removed"], out["counts"]["added"]), (1, 0, 0))
        self.assertEqual(out["by_method"], [{"method": "改写转述", "tried": 1, "cleared": 1, "still": 0}])
        self.assertEqual((out["control"]["marked"], out["control"]["gone"]), (0, 0))

    def test_the_same_paragraph_in_two_chapters(self):
        one, two = self.chapter("第一章的开头说的是背景。", self.SAME), self.chapter(self.SAME, "第二章的结尾说的是数据。", title="2 数据")
        first, second = self.make({"01.md": one, "02.md": two}, {"01.md": one.replace(self.SAME, self.NEW), "02.md": two}, {}, {}, [
            {"file": "01.md", "line": 5, "methods": ["改写转述"]}])
        self.first_marked(first, [("01.md", 5)])
        out = self.audit("compare", first, second)
        self.assertEqual([(i["before"]["file"], i["after"]["file"]) for i in out["cleared"]], [("01.md", "01.md")])
        self.assertEqual((out["counts"]["removed"], out["counts"]["added"], out["control"]["gone"]), (0, 0, 0))

    def test_repeats_with_paragraphs_added_and_removed(self):
        a, b, c = "头一段讲城市里的步道。", "中间一段讲晚上的路灯。", "最后一段讲夏天的树荫。"
        first, second = self.make(
            {"01.md": self.chapter(self.SAME, a, self.SAME, b, self.SAME, c)},
            {"01.md": self.chapter("开头新添了一段别的话。", "又新添了一段。", self.SAME, a, self.NEW, b, c)}, {}, {})
        out = self.audit("compare", first, second)
        self.assertEqual([p["line"] for p in out["added"]], [3, 5])
        self.assertEqual([p["line"] for p in out["removed"]], [11])
        self.assertEqual([(i["before"]["line"], i["after"]["line"]) for i in out["quiet"]], [(7, 11)])

    def test_the_same_structure_is_paired_by_position(self):
        """第二段改完恰好和原来的第一段一样，也不当成挪了位置。"""
        a, b = "数据来源见附录。", "数据取自附录。"
        first, second = self.make({"01.md": self.chapter(a, b, a)}, {"01.md": self.chapter("所有访谈详见附件。", a, a)}, {}, {}, [
            {"file": "01.md", "line": 3, "methods": ["改写转述"]}, {"file": "01.md", "line": 5, "methods": ["改写转述"]}])
        self.first_marked(first, [("01.md", 3), ("01.md", 5)])
        out = self.audit("compare", first, second)
        self.assertEqual([(i["before"]["line"], i["after"]["line"]) for i in out["cleared"]], [(3, 3), (5, 5)])
        self.assertEqual((out["counts"]["changed"], out["counts"]["added"], out["counts"]["removed"], out["control"]["gone"]), (2, 0, 0, 0))

    def test_a_rewritten_paragraph_among_new_ones_is_not_guessed(self):
        first, second = self.make({"01.md": self.chapter(self.A, self.B, self.C)},
                                  {"01.md": self.chapter(self.A, "问卷由两位访员当面填写。", "所有数字都四舍五入。", self.C)}, {"01.md": [self.B]}, {},
                                  [{"file": "01.md", "line": 5, "methods": ["改写转述"]}])
        out = self.audit("compare", first, second)
        self.assertEqual(([i["change"] for i in out["unsure"]], out["by_method"], out["waiting"]), (["cleared"], [], []))
        self.assertIn("段数变了", out["unsure"][0]["why"])

    TABLE = "| 组别 | 说法 |\n| --- | --- |\n| 甲组 | {} |\n| 乙组 | {} |"
    ROWS = ("走路的人明显变多了", "别的内容都没有变化")

    def table(self, *rows):
        return {"01.md": self.chapter(self.TABLE.format(*rows))}

    def test_rows_of_a_table_are_compared_one_by_one(self):
        first, second = self.make(self.table(*self.ROWS), self.table("出门散步的人多了起来", self.ROWS[1]), {}, {},
                                  [{"file": "01.md", "line": 5, "methods": ["改写转述"]}])
        self.first_marked(first, [("01.md", 5)])
        self.first_marked(second, [("01.md", 6)])
        out = self.audit("compare", first, second)
        self.assertEqual([(i["before"]["line"], i["after"]["line"]) for i in out["cleared"]], [(5, 5)])
        self.assertEqual([(i["change"], i["before"]["line"]) for i in out["drifted"]], [("appeared", 6)])
        self.assertEqual((out["counts"]["paragraphs"], out["counts"]["still"]), (4, 0))
        # 只改了没标的乙行：甲行是自己没了的
        first, second = self.make(self.table(*self.ROWS), self.table(self.ROWS[0], "其余各项和原来一样"), {}, {},
                                  [{"file": "01.md", "line": 6, "methods": ["拆长句"]}])
        self.first_marked(first, [("01.md", 5)])
        out = self.audit("compare", first, second)
        self.assertEqual((out["by_method"], out["control"]["gone"], out["counts"]["quiet"]), ([], 1, 1))

    def test_a_row_more_in_a_table(self):
        more = {"01.md": self.table(*self.ROWS)["01.md"].replace("| 甲组", "| 丙组 | 后来又添上的一行 |\n| 甲组")}
        first, second = self.make(self.table(*self.ROWS), more, {}, {})
        self.first_marked(first, [("01.md", 6)])
        out = self.audit("compare", first, second)
        self.assertEqual(([p["line"] for p in out["added"]], [(i["before"]["line"], i["after"]["line"]) for i in out["drifted"]]), ([5], [(6, 7)]))

    def test_a_mark_that_is_not_a_paragraph(self):
        first, second = self.sample()
        good = self.load(second, "marked.json")
        mark = {"file": "01.md", "line": 7, "end_line": 7, "paragraph": 3, "chars": 9, "total": 9, "fragments": [1], "text": "字", "cited": False}
        for change in ({"end_line": 999}, {"line": 6}, {"line": 99, "end_line": 99}, {"file": "02.md"}):
            self.file(os.path.join(second, "marked.json"), json.dumps({**good, "marks": [{**mark, **change}]}))
            self.assertIn("不是一段", self.fails("compare", first, second))
        self.file(os.path.join(second, "marked.json"), json.dumps(good))
        self.lost(second, [99])
        self.assertIn("第 99 行不是一段", self.fails("compare", first, second))

    def test_a_change_of_size_follows_the_report(self):
        first, second = self.make({"01.md": self.chapter(self.A)}, {"01.md": self.chapter(self.A)}, {}, {})
        for chars, resized in ((4, 0), (13, 1)):
            self.first_marked(first, [("01.md", 3, 4)])
            self.first_marked(second, [("01.md", 3, chars)])
            marked = self.load(second, "marked.json")
            marked["marks"][0]["text"] = "字"
            self.file(os.path.join(second, "marked.json"), json.dumps(marked))
            self.assertEqual(self.audit("compare", first, second)["counts"]["drifted"], resized)

    def test_a_chapter_with_a_new_name_and_a_moved_paragraph(self):
        moved = "这一段后来挪到了另外一章里。"
        first, second = self.make({"01.md": self.chapter("引言里原来的一段话。", moved), "02.md": self.chapter("数据来自三个城区的计步。", title="2 数据")},
                                  {"01.md": self.chapter("引言里原来的一段话。"), "02-数据.md": self.chapter("数据来自三个城区的计步。", moved, title="2 数据")}, {}, {})
        out = self.audit("compare", first, second)
        self.assertEqual((out["counts"]["unchanged"], out["counts"]["changed"], out["counts"]["removed"], out["counts"]["added"]), (5, 0, 0, 0))

    def test_two_chapters_that_swap_places_under_new_names(self):
        """字一个没动，只换了文件名和先后：不能按位置把甲章对到乙章。"""
        one, two = self.chapter(self.A, title="结果"), self.chapter(self.B, title="结果")
        how = [{"file": "甲.md", "line": 3, "methods": ["改写转述"]}]
        first, second = self.make({"甲.md": one, "乙.md": two}, {"乙新.md": two, "甲新.md": one}, {"甲.md": [self.A]}, {"甲新.md": [self.A]}, how)
        out = self.audit("compare", first, second)
        self.assertEqual((out["counts"]["changed"], out["by_method"], out["control"]),
                         (0, [], {"marked": 1, "gone": 0, "unmarked": 3, "appeared": 0}))
        # 甲章还改了几个字，照样认得出
        first, second = self.make({"甲.md": self.chapter(self.A, self.C), "乙.md": two},
                                  {"乙新.md": two, "甲新.md": self.chapter(self.NEW, self.C)}, {"甲.md": [self.A]}, {}, how)
        out = self.audit("compare", first, second)
        self.assertEqual([(i["before"]["file"], i["after"]["file"]) for i in out["cleared"]], [("甲.md", "甲新.md")])

    def test_chapters_nobody_can_tell_apart(self):
        """两章都换了名又整章重写：哪一段是哪一段改的说不准。"""
        how = [{"file": "甲.md", "line": 3, "methods": ["改写转述"]}]
        first, second = self.make({"甲.md": self.chapter(self.A, title="结果"), "乙.md": self.chapter(self.B, title="数据")},
                                  {"丙.md": self.chapter("问卷由两位访员当面填写。", title="结果"), "丁.md": self.chapter("所有数字都四舍五入。", title="数据")},
                                  {"甲.md": [self.A]}, {}, how)
        out = self.audit("compare", first, second)
        self.assertEqual(([i["change"] for i in out["unsure"]], out["by_method"], out["waiting"]), (["cleared"], [], []))
        self.assertIn("哪一章", out["unsure"][0]["why"])

    def test_one_of_two_alike_is_gone(self):
        first, second = self.make({"01.md": self.chapter(self.SAME, self.SAME)}, {"01.md": self.chapter(self.SAME)}, {}, {})
        self.first_marked(first, [("01.md", 3)])
        out = self.audit("compare", first, second)
        self.assertEqual((out["counts"]["drifted"], out["counts"]["unsure"], out["control"]["marked"]), (0, 1, 0))
        self.assertIn("分不清", out["unsure"][0]["why"])
        # 原来标出的是哪一段、现在标没标，都不改变分不清这件事
        nothing = {"marked": 0, "gone": 0, "unmarked": 1, "appeared": 0}  # 只有标题
        for was, now, change in ((3, [3], "kept"), (3, [], "gone"), (5, [3], "appeared"), (5, [], "unmarked")):
            self.first_marked(first, [("01.md", was)])
            self.first_marked(second, [("01.md", n) for n in now])
            out = self.audit("compare", first, second)
            self.assertEqual((out["control"], out["drifted"], [i["change"] for i in out["unsure"]]), (nothing, [], [change]))
        # 反过来，后一轮多出一段一样的
        first, second = self.make({"01.md": self.chapter(self.SAME)}, {"01.md": self.chapter(self.SAME, self.SAME)}, {}, {})
        for now in (3, 5):
            self.first_marked(second, [("01.md", now)])
            out = self.audit("compare", first, second)
            self.assertEqual((out["control"], out["drifted"], out["counts"]["unsure"]), (nothing, [], 1))

    A, B, C = "头一段讲的是城市里的步道有多长。", "中间一段讲的是晚上的路灯有多亮。", "最后一段讲的是夏天的树荫有多大。"

    def lost(self, folder, candidates, outside=False, shown=5):
        marked = self.load(folder, "marked.json")
        marked["unlocated"] = [{"fragment": 7, "chapter": None, "chars": 9, "text": "没找到的字", "why": "找不到", "outside": outside,
                                "candidates": [{"file": "01.md", "line": n, "end_line": n, "text": "…"} for n in candidates[:shown]],
                                "spots": [["01.md", n] for n in candidates]}]
        self.file(os.path.join(folder, "marked.json"), json.dumps(marked, ensure_ascii=False))

    def sample(self):
        """甲、乙都标出、都改了，丙标出没改；后一轮三段都没标出。"""
        return self.make({"01.md": self.chapter(self.A, self.B, self.C)},
                         {"01.md": self.chapter("步道有多长，放在头一段来讲清楚。", "路灯有多亮，放在中间一段讲清楚。", self.C)},
                         {"01.md": [self.A, self.B, self.C]}, {},
                         [{"file": "01.md", "line": 3, "methods": ["改写转述"]}, {"file": "01.md", "line": 5, "methods": ["调整语序"]}])

    def test_a_lost_fragment_only_doubts_its_candidates(self):
        first, second = self.sample()
        self.lost(second, [3, 7])
        out = self.audit("compare", first, second)
        self.assertEqual([(i["change"], i["before"]["line"]) for i in out["unsure"]], [("cleared", 3), ("gone", 7)])
        self.assertIn("第 7 个片段", out["unsure"][0]["why"])
        self.assertEqual([i["before"]["line"] for i in out["cleared"]], [5])
        self.assertEqual([r["method"] for r in out["by_method"]], ["调整语序"])
        self.assertEqual((out["control"]["marked"], out["control"]["gone"], out["undecided"]), (0, 0, []))
        # 定下来以后「试过」会变，先不写进只加不改的表
        self.assertEqual(out["waiting"], [{"round": "2026-03-02-fanyu-2", "fragments": [7]}])
        self.assertIn("2026-03-02-fanyu-2 第 7 个", self.fails("compare", first, second, "--format", "rows"))

    def test_a_lost_fragment_doubts_the_places_not_shown_too(self):
        first, second = self.sample()
        self.lost(second, [3, 5], shown=1)
        out = self.audit("compare", first, second)
        self.assertEqual(([i["before"]["line"] for i in out["unsure"]], out["counts"]["cleared"]), ([3, 5], 0))

    def test_a_fragment_lost_in_the_first_round(self):
        """前一轮没定下来的那一段，改没改过、算不算试过，都还会变。"""
        first, second = self.sample()
        self.first_marked(first, [("01.md", 3)])
        self.lost(first, [5])
        self.assertIn("2026-03-02-fanyu-1 第 7 个", self.fails("compare", first, second, "--format", "rows"))
        out = self.audit("compare", first, second)
        self.assertEqual([(i["change"], i["before"]["line"]) for i in out["unsure"]], [("quiet", 5)])
        self.assertIn("前一轮第 7 个片段", out["unsure"][0]["why"])
        self.lost(first, [3])  # 本来就标了的，定不定都一样
        self.assertEqual(self.call("compare", first, second, "--format", "rows").returncode, 0)

    def test_a_lost_fragment_in_a_paragraph_nobody_touched(self):
        """原来没标、也没改的段，后一轮也许标了：定下来之前不算「没冒出来」。"""
        first, second = self.sample()
        self.first_marked(first, [("01.md", 3)])
        self.lost(second, [7])
        out = self.audit("compare", first, second)
        self.assertEqual([(i["change"], i["before"]["line"]) for i in out["unsure"]], [("unmarked", 7)])
        self.assertEqual((out["control"]["unmarked"], out["waiting"]), (1, [{"round": "2026-03-02-fanyu-2", "fragments": [7]}]))
        self.assertIn("2026-03-02-fanyu-2 第 7 个", self.fails("compare", first, second, "--format", "rows"))
        # 改了、原来也没标的，标没标出都不进改法和对照
        self.lost(second, [5])
        self.changes(first, self.HOW)
        self.assertEqual(self.call("compare", first, second, "--format", "rows").returncode, 0)

    def test_a_lost_fragment_that_could_be_anywhere(self):
        first, second = self.sample()
        self.lost(second, [])
        out = self.audit("compare", first, second)
        self.assertEqual((out["counts"]["unsure"], out["counts"]["cleared"], out["by_method"], out["control"]["gone"]), (3, 0, [], 0))
        done = self.call("compare", first, second, "--format", "rows")
        self.assertEqual((done.returncode, done.stdout), (2, b""))
        self.assertIn("--at 7=", done.stderr.decode())
        self.assertIn("## 说不准，不算进下面的数（3 段）", self.call("compare", first, second, "--format", "md").stdout.decode())
        self.lost(second, [], outside=True)  # 摘要里的
        out = self.audit("compare", first, second)
        self.assertEqual((out["counts"]["unsure"], out["counts"]["cleared"], out["control"]["gone"]), (0, 2, 1))

    def test_a_report_that_does_not_add_up(self):
        first, second = self.sample()
        report = self.load(second, "report.json")
        report["checks"][0]["ok"] = False
        self.file(os.path.join(second, "report.json"), json.dumps(report))
        self.assertEqual(self.audit("compare", first, second)["counts"]["cleared"], 0)
        self.assertIn(report["checks"][0]["what"], self.fails("compare", first, second, "--format", "rows"))
        os.remove(os.path.join(second, "report.json"))
        self.assertIn("report --save", self.fails("compare", first, second, "--format", "rows"))

    def test_a_first_report_that_does_not_add_up(self):
        """前一轮的数核不上，照它改的、没改的都不能数。"""
        first, second = self.sample()
        report = self.load(first, "report.json")
        report["checks"][0]["ok"] = False
        self.file(os.path.join(first, "report.json"), json.dumps(report))
        out = self.audit("compare", first, second)
        self.assertEqual((out["counts"]["cleared"], out["by_method"], out["control"]["marked"], out["control"]["unmarked"]), (0, [], 0, 0))
        self.assertEqual([i["before"]["line"] for i in out["unsure"]], [3, 5, 7])
        why = self.fails("compare", first, second, "--format", "rows")
        self.assertIn(f"前一轮 2026-03-02-fanyu-1 报告的「{report['checks'][0]['what']}」", why)
        self.assertNotIn("后一轮", why)
        os.remove(os.path.join(first, "report.json"))
        self.assertIn("前一轮 2026-03-02-fanyu-1 没有 report.json", self.fails("compare", first, second, "--format", "rows"))

    def test_rounds_of_two_submissions(self):
        first, second = self.sample()
        other = os.path.join(self.dir, "other-submission", "rounds", os.path.basename(second))
        shutil.copytree(second, other)
        why = self.fails("compare", first, other, "--save")
        self.assertIn("other-submission", why)
        self.assertIn("walk-submission", why)
        self.assertFalse(os.path.exists(os.path.join(other, "compare.json")))

    def test_methods_must_be_a_list(self):
        first, second = self.sample()
        good = {"file": "01.md", "line": 3, "methods": ["改写转述"]}
        for bad in ({"methods": "改写转述"}, {"methods": None}, {"methods": [1]}, {"methods": [" "]}, {"line": "3"}, {"line": True},
                    {"line": 0}, {"file": None}, {"owner": "是"}):
            self.changes(first, [good, {**good, **bad}])
            done = self.call("compare", first, second)
            self.assertEqual(done.returncode, 2, bad)
            self.assertIn("第 2 条", done.stderr.decode(), bad)
        for bad in ("[]", "{}", '{"changes": {}}', "null"):
            self.file(os.path.join(first, "changes.json"), bad)
            self.assertIn("改法记录", self.fails("compare", first, second))

    def test_a_repeated_method_counts_once(self):
        first, second = self.sample()
        self.changes(first, [{"file": "01.md", "line": 3, "methods": ["写具体", " 写具体"]}, {"file": "01.md", "line": 3, "methods": ["写具体"]},
                             {"file": "01.md", "line": 5, "methods": ["拆长句", "写具体", "拆长句"]}])
        self.assertEqual([(r["method"], r["tried"]) for r in self.audit("compare", first, second)["by_method"]], [("写具体", 1), ("拆长句＋写具体", 1)])

    def test_every_change_without_a_method_is_listed(self):
        first, second = self.sample()
        self.changes(first, [])
        self.assertIn("没记改法的有 2 段：01.md 第 3、5 行", "\n".join(self.audit("compare", first, second)["notes"]))
        os.remove(os.path.join(first, "changes.json"))
        self.assertIn("没记改法的有 2 段：01.md 第 3、5 行", "\n".join(self.audit("compare", first, second)["notes"]))

    def test_methods_of_the_other_platform_on_the_same_text(self):
        first, second = self.sample()
        text = {"01.md": self.chapter(self.A, self.B, self.C)}
        other = self.round("2026-03-02-cnki-1", chapters=text, at="2026-03-02T01:30:00.000Z")
        self.changes(other, [{"file": "01.md", "line": 3, "methods": ["拆长句"]}])
        out = self.audit("compare", first, second)
        self.assertEqual([(r["method"], r["tried"]) for r in out["by_method"]], [("改写转述＋拆长句", 1), ("调整语序", 1)])
        self.assertEqual(out["changes_from"], ["2026-03-02-fanyu-1", "2026-03-02-cnki-1"])
        self.assertEqual([i["from"] for i in out["cleared"]], [out["changes_from"], ["2026-03-02-fanyu-1"]])
        # 同一家先前送过同一份字、照它改过又改回来的，不算
        again = self.round("2026-03-01-fanyu-1", chapters=text)
        self.changes(again, [{"file": "01.md", "line": 5, "methods": ["写具体"]}])
        again = self.round("2026-03-01-cnki-0", chapters=text)
        self.changes(again, [{"file": "01.md", "line": 5, "methods": ["写具体"]}])
        self.assertEqual(self.audit("compare", first, second)["by_method"], out["by_method"])
        shutil.rmtree(again)
        # 送的字不一样的、后一轮开了以后才开的，都不是这一回改的
        for change in ({"at": "2026-03-04T00:00:00.000Z"}, {"at": "2026-03-02T01:30:00.000Z", "filled": {"walk.b": "0.5"}}):
            self.round("2026-03-02-cnki-1", chapters=text, **change)
            self.assertEqual(self.audit("compare", first, second)["changes_from"], ["2026-03-02-fanyu-1"])
        self.file(os.path.join(other, "round.json"), "{")
        self.assertIn("2026-03-02-cnki-1", "\n".join(self.audit("compare", first, second)["notes"]))

    def test_a_change_nobody_marked_is_kept(self):
        new = self.C.replace("有多大", "到底有多大")
        first, second = self.make({"01.md": self.chapter(self.A, self.C)}, {"01.md": self.chapter(self.A, new)}, {}, {},
                                  [{"file": "01.md", "line": 5, "owner": True}])
        out = self.audit("compare", first, second)
        self.assertEqual([(i["before"]["text"], i["after"]["text"], i["owner"]) for i in out["quiet"]], [(self.C, new, True)])
        self.assertEqual((out["counts"]["quiet"], out["by_method"]), (1, []))
        shown = self.call("compare", first, second, "--format", "md").stdout.decode()
        self.assertIn("## 改了，前后都没标（1 段）", shown)
        self.assertIn(f"> {new}", shown)

    def test_marks_must_belong_to_the_round_and_the_report(self):
        first, second = self.sample()
        good = self.load(second, "marked.json")
        for change in ({"round": "2026-03-02-fanyu-1"}, {"platform": "cnki"}, {"chapters": {}}, {"schema": 2}, {"marks": [None]}, {"marks": None},
                       {"unlocated": [{}]}, {"report": None}, {"report": {**good["report"], "sha256": "0" * 64}}):
            self.file(os.path.join(second, "marked.json"), json.dumps({**good, **change}))
            done = self.call("compare", first, second)
            self.assertEqual((done.returncode, b"Traceback" in done.stderr), (2, False), change)
            self.assertIn("locate --save", done.stderr.decode(), change)
        self.assertEqual(good["report"]["number"], "0f0f0f")

    def test_five_thousand_paragraphs(self):
        rng = random.Random(5)
        old = ["".join(rng.choice("步道路灯树荫行人傍晚城区计步问卷长椅周末") for _ in range(40)) for _ in range(5000)]
        new = [p[:30] + "".join(rng.sample(p[30:], 10)) + "改" for p in old]
        first, second = self.make({"01.md": self.chapter(*old)}, {"01.md": self.chapter(*new, "多出来的一段。")}, {}, {})
        begun = time.time()
        out = self.audit("compare", first, second)
        self.assertLess(time.time() - begun, 20)
        self.assertEqual((out["counts"]["changed"], out["counts"]["added"]), (5000, 1))
        self.assertTrue(all(i["before"]["line"] == i["after"]["line"] for i in out["quiet"]))


if __name__ == "__main__":
    unittest.main()
