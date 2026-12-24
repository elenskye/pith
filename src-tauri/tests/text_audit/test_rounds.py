"""report、locate、compare 的测试。报告照真报告的结构现编：题目、文字、数字都是假的。

知网的 PDF 由 PATH 里一个假的 `engine` 交回，和真的一样左右两栏串着行、插着页眉。
"""

import hashlib
import html
import json
import os
import random
import re
import stat
import sys
import unittest

from test_text_audit import SOURCE, Case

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

    def call(self, *args, script=SOURCE):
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
            self.file(f"rounds/{name}/sent/{file}", text)
        data = {
            "schema": 1, "name": name, "at": f"{date}T0{number}:00:00.000Z", "date": date, "platform": platform,
            "number": int(number), "version": int(number), "word": f"walk-submission-v{number}.docx",
            "chapters": [{"file": f, "sha256": hashlib.sha256(t.encode()).hexdigest()} for f, t in chapters.items()],
            "filled": filled,
        }
        data.update(changes)
        self.file(f"rounds/{name}/round.json", json.dumps(data, ensure_ascii=False))
        return os.path.join(self.dir, "rounds", name)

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
        self.assertEqual([u["fragment"] for u in found["unlocated"]], [1])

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
        self.assertEqual([(m["line"], m["end_line"], m["paragraph"]) for m in out["marks"]], [(11, 11, None), (13, 16, 4), (18, 18, 5)])
        self.assertEqual(out["marks"][0]["text"], "各城区傍晚步行量的分布")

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
        self.file("rounds/2026-03-02-fanyu-1/sent/03-结论.md", END + "又改了一句。\n")
        self.assertIn("被改过", self.fails("locate", report, "--round", here))
        self.assertIn("第 2 版", self.fails("locate", report, "--round", self.round(schema=2)))
        here = self.round()
        data = self.load(here, "round.json")
        data["chapters"][0]["file"] = "../01-引言.md"
        self.file("rounds/2026-03-02-fanyu-1/round.json", json.dumps(data))
        self.assertIn("路径不对", self.fails("locate", report, "--round", here))
        self.file("rounds/2026-03-02-fanyu-1/round.json", "{")
        self.assertIn("JSON", self.fails("locate", report, "--round", here))

    def test_the_wrong_platform_or_day_is_said(self):
        report = self.aigc(self.sections({"03-结论.md": [BENCH]}))
        out = self.audit("locate", report, "--round", self.round("2026-03-05-cnki-1"))
        self.assertIn("放错了文件夹", out["notes"][0])
        self.assertIn("2026-03-02", out["notes"][1])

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
            self.file("rounds/2026-03-02-fanyu-1/changes.json", json.dumps({"changes": changes}, ensure_ascii=False))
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
        self.assertEqual(out["by_method"], [{"method": "改写转述", "tried": 2, "cleared": 1, "still": 1},
                                            {"method": "调整语序", "tried": 1, "cleared": 1, "still": 0}])
        self.assertEqual((out["control"]["marked"], out["control"]["gone"], out["control"]["appeared"]), (2, 2, 0))
        self.assertEqual(out["counts"]["changed"] + out["counts"]["unchanged"], out["counts"]["paragraphs"])
        self.assertEqual(out["before"]["checked_at"], "2026-03-02 10:00:00")
        self.assertGreater(out["before"]["totals"]["marked"], out["after"]["totals"]["marked"])
        self.assertEqual(out["notes"], [])

    def test_markdown_and_rows(self):
        first, second = self.sample()
        shown = self.call("compare", first, second, "--format", "md").stdout.decode()
        self.assertTrue(shown.startswith("# 2026-03-02-fanyu-1 → 2026-03-02-fanyu-2\n"))
        for text in ("学校 AIGC 系统（fanyu）", "## 改了，标记没了（1 段）", "标出 23 字 → 0 字；改法：改写转述、调整语序",
                     "> 夏天有没有树荫差别很大", "改法：站主改的", "| 改写转述 | 2 | 1 | 1 |", "原来标出的 2 段，自己没了的 2 段"):
            self.assertIn(text, shown)
        self.assertNotIn("有效", shown)
        rows = self.call("compare", first, second, "--format", "rows").stdout.decode().splitlines()
        self.assertEqual(rows, [
            "| 学校 AIGC 系统（fanyu） | 改写转述 | 2 | 1 | 2／2 | 2026-03-02 | 2026-03-02-fanyu-1 → 2026-03-02-fanyu-2 |",
            "| 学校 AIGC 系统（fanyu） | 调整语序 | 1 | 1 | 2／2 | 2026-03-02 | 2026-03-02-fanyu-1 → 2026-03-02-fanyu-2 |"])

    def test_two_rounds_on_one_day_stay_apart(self):
        first, second = self.sample()
        names = {f: {n: self.load(f, n) for n in ("round.json", "report.json", "marked.json")} for f in (first, second)}
        self.assertNotEqual(names[first]["marked.json"], names[second]["marked.json"])
        done = self.audit("compare", first, second, "--save")
        self.assertEqual(done["saved"], os.path.join(second, "compare.json"))
        self.assertFalse(os.path.exists(os.path.join(first, "compare.json")))
        saved = self.load(second, "compare.json")
        self.assertEqual(saved["counts"], done["counts"])
        self.assertEqual({f: {n: self.load(f, n) for n in names[f]} for f in names}, names)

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
        self.assertIn("没写改法的有 1 段：正文/02-结果.md 第 9 行", notes)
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
        self.file("rounds/2026-03-02-fanyu-1/changes.json", '{"changes": [{"line": 3}]}')
        self.assertIn("changes.json", self.fails("compare", first, second))
        marked = self.load(second, "marked.json")
        marked["chapters"]["03-结论.md"] = "0" * 64
        self.file(os.path.join(second, "marked.json"), json.dumps(marked))
        self.assertIn("重跑", self.fails("compare", first, second))
        os.remove(os.path.join(second, "marked.json"))
        self.assertIn("后一轮还没有 marked.json", self.fails("compare", first, second))

    def other(self, first):
        folder = self.round("2026-03-03-cnki-2")
        marked = self.load(first, "marked.json")
        self.file(os.path.join(folder, "marked.json"), json.dumps(marked))
        return folder


if __name__ == "__main__":
    unittest.main()
