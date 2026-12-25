"""text-audit 的测试。走命令行的入口，和 Agent 用的一样；稿件都是现编的。

python3 -B -m unittest discover -s src-tauri/tests/text_audit
"""

import contextlib
import io
import json
import os
import random
import shutil
import subprocess
import sys
import tempfile
import time
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
SOURCE = os.path.join(HERE, "..", "..", "defaults", "scripts", "text-audit")
sys.path.insert(0, SOURCE)

import text_audit

# 一段平常的学术文字：六类都不该报
PLAIN = """# 第2章 研究方法

本研究在三所中学发放问卷，回收有效问卷412份[@chen2021]。样本的年级、性别和家庭所在地与当地统计年鉴接近，抽样误差在可接受范围内。
为检验假设，我们先做描述统计，再估计两组模型：第一组只放控制变量，第二组加入课外阅读时间。

课外阅读时间每增加一小时，语文成绩平均高出{{m:reg.beta}}分。这一差距在控制了父母受教育年限以后缩小，但仍然显著。
一种解释是，阅读多的学生词汇量更大；另一种解释是，成绩好的学生本来就愿意读书。横截面数据分不开这两种情况，第5章用两年的追踪数据再看。

样本来自北京、上海、广州三地，访谈由张明、李华、王芳、赵强完成。结果分三点：样本量、测量方式和模型设定。

We recruited 40 participants from two schools. Each session lasted about an hour. The interviews were recorded and transcribed.
"""


class Case(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="pith-text-audit-")
        self.addCleanup(shutil.rmtree, self.dir)

    def file(self, name, text, encoding="utf-8"):
        path = os.path.join(self.dir, name)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w", encoding=encoding, newline="") as f:
            f.write(text)
        return path

    def call(self, *args, script=None):
        """在这个进程里跑一条命令；给了 `script`（哪个文件夹里的）就另起一个进程，和真用的时候一样。"""
        if script is None:
            streams = [io.TextIOWrapper(io.BytesIO(), encoding="ascii") for _ in range(2)]
            with contextlib.redirect_stdout(streams[0]), contextlib.redirect_stderr(streams[1]):
                code = text_audit.main([str(a) for a in args])
            for stream in streams:
                stream.flush()
            return subprocess.CompletedProcess(args, code, *(stream.buffer.getvalue() for stream in streams))
        # 不给 -B：脚本得自己做到不留 __pycache__
        env = {k: v for k, v in os.environ.items() if k != "PYTHONDONTWRITEBYTECODE"}
        env.update(LC_ALL="C", PYTHONUTF8="0")
        return subprocess.run([sys.executable, os.path.join(script, "text_audit.py"), *args],
                              stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env)

    def audit(self, *args, **kw):
        done = self.call(*args, **kw)
        self.assertEqual(done.returncode, 0, done.stderr.decode())
        return json.loads(done.stdout.decode("utf-8"))

    def fails(self, *args):
        done = self.call(*args)
        self.assertNotEqual(done.returncode, 0)
        self.assertEqual(done.stdout, b"")
        message = done.stderr.decode("utf-8")
        self.assertEqual(message.count("\n"), 1, message)
        return message


class Style(Case):
    def of(self, text, kind, name="稿.md"):
        out = self.audit("style", self.file(name, text))
        return [f for f in out["findings"] if f["type"] == kind]

    def one(self, text, kind):
        found = self.of(text, kind)
        self.assertEqual(len(found), 1, found)
        return found[0]

    def test_plain_writing_is_left_alone(self):
        out = self.audit("style", self.file("稿.md", PLAIN))
        self.assertEqual(out["findings"], [])

    def test_cliche(self):
        self.assertEqual(self.one("综上所述，两组没有差别。", "cliche")["match"], "综上所述")
        self.assertEqual(self.one("在人工智能快速普及的背景下，学校改了课表。", "cliche")["match"], "在人工智能快速普及的背景下")
        self.assertEqual(self.one("这一结果具有重要的理论意义。", "cliche")["match"], "具有重要的理论意义")
        self.assertEqual(self.one("Reading plays a crucial role in school.", "cliche")["match"], "plays a crucial role")
        self.assertEqual(self.of("问卷的背景信息见附录，意义不大的题目删去。It is raining.", "cliche"), [])

    def test_not_but(self):
        self.assertEqual(self.one("差距不是来自天赋，而是来自时间。", "not_but")["match"], "不是来自天赋，而是")
        self.one("The gap is not about talent, it is about time.", "not_but")
        self.assertEqual(self.of("差距不是来自天赋。而是否来自时间，还要再看。", "not_but"), [])
        self.assertEqual(self.of("结果还不是定论，而是否采纳仍待讨论。", "not_but"), [])
        self.assertEqual(self.of("The rate is not zero; it is unchanged.", "not_but"), [])

    def test_parallel_openings_and_frames(self):
        found = self.one("先说背景。学生通过阅读积累词汇。学生通过写作练习表达。学生通过讨论学会倾听。", "parallel")
        self.assertEqual((found["match"], found["sentences"]), ("学生…", 3))
        self.assertTrue(found["text"].startswith("学生通过阅读") and found["text"].endswith("倾听。"))
        found = self.one("教师是课堂的组织者和引导者。家长是习惯的培养者和监督者。社区是资源的提供者和联络者。", "parallel")
        self.assertEqual(found["match"], "是…的…和")
        self.assertEqual(self.of("学生通过阅读积累词汇。学生也写日记。教师每周批改一次。学生再改。", "parallel"), [])
        # 列表各条本来就写得齐
        self.assertEqual(self.of("- 学生填问卷。\n- 学生做访谈。\n- 学生交日记。\n", "parallel"), [])

    def test_enumeration(self):
        found = self.one("改革涉及课程、教材、师资、评价、经费、场地、技术等方面。", "enumeration")
        self.assertEqual(found["match"], "顿号 6 个")
        self.one("既要提升理论、方法，又要推动教育、科技，还要兼顾公平、质量。", "enumeration")
        self.assertEqual(self.of("调查覆盖北京、上海、广州、深圳四地。", "enumeration"), [])
        self.assertEqual(self.of("前人做过不少（张一、李二、王三、赵四、钱五、孙六、周七，2020）。", "enumeration"), [])

    def test_lead_colon(self):
        text = "需要指出的是：样本只有三所学校。"
        self.assertEqual(self.one(text, "lead_colon")["match"], "需要指出的是：")
        self.assertEqual(self.of(text, "cliche"), [], "同一处不报两遍")
        self.one("**一言以蔽之：** 样本太小。", "lead_colon")
        self.assertEqual(self.of("样本分三组：对照组、阅读组和写作组。", "lead_colon"), [])
        self.one("样本太小，原因很简单：没有经费。", "lead_colon")
        self.assertEqual(self.of("数据出现缺失的原因很简单：传感器掉电。改革的关键在于：先定课表。", "lead_colon"), [])

    def test_long_modifier(self):
        text = "基于多源异构社交媒体数据与图神经网络表征学习框架的情感识别仍有困难。"
        self.assertTrue(self.one(text, "long_modifier")["match"].endswith("学习框架的"))
        self.one("学校的教师的办公室的钥匙的去向没人知道。", "long_modifier")
        self.assertEqual(self.of("研究者利用大规模问卷调查数据分析居民消费结构变化的影响因素。", "long_modifier"), [])

    def test_positions_and_skipped_parts(self):
        text = "\r\n".join([
            "---", "title: 综上所述", "---", "", "# 综上所述", "",  # 6
            "```", "综上所述", "", "```", "",  # 11
            "$$", "综上所述", "$$", "",  # 15
            "> 综上所述，这是别人写的。", "",  # 17
            "第一段，见 `综上所述` 和 [说明](https://a.cn/综上所述)。", "",  # 19
            "<!-- 综上所述 -->", "", "- 列表一条", "",  # 23
            "第二段的头一行，", "**综上**所述[@a; @b]，在这里。", "",
            "# 参考文献", "", "综上所述的文献。", "", "# 附录", "", "综上所述，附录也算。"])
        found = self.of(text, "cliche")
        self.assertEqual([(f["line"], f["paragraph"]) for f in found], [(25, 4), (33, 5)])
        self.assertEqual(found[0]["match"], "综上所述")
        self.assertIn("**综上**所述[@a; @b]，在这里。", found[0]["text"])

    def test_code_in_lists_and_indented_fences(self):
        for text, line in [
            ("- ```\n  综上所述。\n  ```\n\n综上所述。", 5),
            ("1. 步骤\n\n   ~~~\n   综上所述。\n   ~~~\n\n综上所述。", 7),
            ("- ```\n  综上所述。\n综上所述。", 3),  # 没收尾：列表到头，代码也到头
            ("第一段。\n\n    ```\n\n综上所述。", 5),  # 缩进四格的是代码，不是围栏
            ("- 甲\n  - 乙\n\n综上所述。", 4),
        ]:
            self.assertEqual([f["line"] for f in self.of(text, "cliche")], [line], text)

    def test_paragraphs_indented_by_four_spaces(self):
        """中文稿常拿空格缩进段首：照样是正文，Word 里会不会变成代码由排版管。"""
        self.assertEqual([f["line"] for f in self.of("第一段。\n\n    综上所述，步道要修。\n\n    # 综上所述，路灯要亮。\n", "cliche")], [3, 5])

    def test_a_comment_line_splits_a_paragraph(self):
        found = self.of("第一行，\n<!-- 综上所述 -->\n综上所述，接着写。", "cliche")
        self.assertEqual([(f["line"], f["paragraph"]) for f in found], [(3, 2)])

    def test_tables_without_outer_pipes(self):
        text = "甲 | 乙\n--- | ---\n综上所述 | 丙\n\n综上所述。"
        self.assertEqual([(f["line"], f["paragraph"]) for f in self.of(text, "cliche")], [(5, 2)])
        # 分隔线、带竖线的平常句子不是表格
        self.one("综上所述，取 a | b。\n\n---\n", "cliche")

    def test_long_lines_stay_linear(self):
        for text, kind, total in [
            ("综上所述。" * 20000, "cliche", 20000),
            ("需要指出的是：" * 20000, "lead_colon", None),
            ("的" * 40000, "long_modifier", 1),
            ("正文" + "<!--" * 40000, "cliche", 0),
            ("正文" + "\\(" * 40000 + "{{" * 40000 + "![" * 40000 + "[^" * 40000, "cliche", 0),
            ("# 题" + " " * 40000 + "目", "cliche", 0),
            ("第一行\n" * 40000, "cliche", 0),
        ]:
            began = time.monotonic()
            out = self.audit("style", "--limit", "1", self.file("稿.md", text))
            self.assertLess(time.monotonic() - began, 5, text[:20])
            if total is not None:
                self.assertEqual(out["counts"][kind]["total"], total, text[:20])

    def test_txt_counts_a_line_as_a_paragraph(self):
        found = self.of("第一行。\n\n第二行，综上所述。\n参考文献\n综上所述\n", "cliche", "稿.txt")
        self.assertEqual([(f["line"], f["paragraph"]) for f in found], [(3, 2)])

    def test_report_folder(self):
        for name in ("01-绪论.md", "02-方法.md", "大纲.md", "参考文献.md", ".pith/旧.md", "rounds/一/旧.md"):
            self.file("报告/" + name, "综上所述。")
        out = self.audit("style", os.path.join(self.dir, "报告"))
        self.assertEqual([os.path.basename(f) for f in out["files"]], ["01-绪论.md", "02-方法.md"])

    def test_no_scores_anywhere(self):
        out = self.audit("style", self.file("稿.md", "综上所述，不是甲，而是乙。需要指出的是：没有。"))
        keys = set()

        def walk(value):
            if isinstance(value, dict):
                keys.update(value)
                value = list(value.values())
            for item in value if isinstance(value, list) else ():
                walk(item)

        walk(out)
        self.assertEqual(keys, {
            "command", "files", "skipped", "counts", "findings",
            "cliche", "not_but", "parallel", "enumeration", "lead_colon", "long_modifier",
            "label", "total", "listed", "type", "file", "line", "paragraph", "match", "text"})

    def test_limit_still_counts_everything(self):
        out = self.audit("style", "--limit", "2", self.file("稿.md", "综上所述。\n\n" * 5))
        self.assertEqual(out["counts"]["cliche"], {"label": "套话", "total": 5, "listed": 2})
        self.assertEqual(len(out["findings"]), 2)

    def test_custom_and_broken_patterns(self):
        with open(os.path.join(SOURCE, "patterns.json"), encoding="utf-8") as f:
            text = f.read()
        draft = self.file("稿.md", "综上所述，芝麻开门。")

        def using(change):
            rules = json.loads(text)
            change(rules)
            return "--patterns", self.file("我的.json", json.dumps(rules, ensure_ascii=False)), draft

        out = self.audit("style", *using(lambda r: r["cliche"].update(phrases=["芝麻开门"], regexes=[])))
        self.assertEqual([f["match"] for f in out["findings"]], ["芝麻开门"])
        for change, said in [
            (lambda r: r.pop("not_but"), "缺 not_but"),
            (lambda r: r["enumeration"].pop("max_marks"), "缺 enumeration.max_marks"),
            (lambda r: r["enumeration"].update(max_marks="5"), "enumeration.max_marks 要是正整数"),
            (lambda r: r["cliche"].update(phrases=["甲", 3]), "cliche.phrases 第 2 条"),
            (lambda r: r["cliche"].update(regexes=["(没关上"]), "cliche.regexes 第 1 条"),
        ]:
            self.assertIn(said, self.fails("style", *using(change)))
        broken = self.file("坏.json", text.replace('"phrases": [', '"phrases": ', 1))
        self.assertRegex(self.fails("style", "--patterns", broken, draft), "坏.json 有问题：第 [0-9]+ 行")


SENTENCE = "学生每天课外阅读的时间越长，他们在期末考试里的作文得分就越高"


class Overlap(Case):
    def run_on(self, draft, source, *more, name="稿.md", other="对方.txt"):
        return self.audit("overlap", self.file(name, draft), "--against", self.file(other, source), *more)

    def one(self, *args, **kw):
        out = self.run_on(*args, **kw)
        self.assertEqual((out["total"], out["listed"], len(out["matches"])), (1, 1, 1), out)
        return out["matches"][0]

    def test_punctuation_and_spacing_do_not_hide_a_copy(self):
        m = self.one("前面没有关系。" + SENTENCE + "。", "学生每天课外阅读的 时间越长；他们在“期末考试”里的\n作文得分，就越高！")
        self.assertTrue(m["verbatim"])
        self.assertEqual((m["chars"], m["similarity"], m["differences"]), (29, 1.0, []))
        self.assertEqual(m["manuscript"]["text"], SENTENCE)
        self.assertEqual(m["source"]["text"], "学生每天课外阅读的 时间越长；他们在“期末考试”里的\n作文得分，就越高")
        self.assertEqual((m["source"]["line"], m["source"]["end_line"]), (1, 2))

    def test_traditional_and_full_width(self):
        m = self.one("实验在２０２３年用ＢＥＲＴ模型处理了三万条学生留言记录。", "實驗在2023年用bert模型處理了三萬條學生留言記錄。")
        self.assertTrue(m["verbatim"])
        self.assertEqual((m["chars"], m["words"]), (19, 2))
        self.assertEqual(m["manuscript"]["text"], "实验在２０２３年用ＢＥＲＴ模型处理了三万条学生留言记录")

    def test_small_edits_stay_one_match(self):
        # 三截都不到 13 个字，单独哪一截都够不上
        m = self.one("学生每天课外阅读时长越久，他们在期末考试的作文分就越高。", "学生每天课外阅读时间越久，他们在期末考试里的作文分就越高。")
        self.assertFalse(m["verbatim"])
        self.assertEqual(m["differences"], [{"manuscript": "长", "source": "间"}, {"manuscript": "", "source": "里"}])
        self.assertLess(m["similarity"], 1)
        self.assertGreater(m["similarity"], 0.9)
        self.assertEqual(m["chars"], 25)

    def test_threshold(self):
        draft, source = "他说今天下午三点开始上课吧。", "通知：今天下午三点开始上课，请准时。"
        self.assertEqual(self.run_on(draft, source)["total"], 0)
        self.assertEqual(self.one(draft, source, "--min", "10")["manuscript"]["text"], "今天下午三点开始上课")
        exact = "一二三四五六七八九十甲乙丙"
        self.assertEqual(self.one("前" + exact + "后", "左" + exact + "右")["chars"], 13)
        self.assertEqual(self.run_on("前" + exact[1:] + "后", "左" + exact[1:] + "右")["total"], 0)

    def test_english_counts_words(self):
        source = "Earlier work shows that reading for pleasure improves writing scores in most schools."
        m = self.one("We agree that Reading for pleasure im-\nproves writing scores in most schools!", source)
        self.assertEqual((m["chars"], m["words"], m["verbatim"]), (0, 10, True))
        self.assertEqual(self.run_on("They like reading for pleasure improves writing scores.", source)["total"], 0)
        self.assertEqual(self.run_on("They like reading for pleasure improves writing scores.", source, "--min-words", "6")["total"], 1)

    def test_lines_and_paragraphs_come_from_the_original(self):
        draft = "\n".join(["---", "a: 1", "---", "# 题目", "", "```", SENTENCE, "```", "", "第一段。", "",
                           "第二段的开头，", SENTENCE + "[@a]。", ""])
        m = self.one(draft, "一\n二\n\n" + SENTENCE)
        self.assertEqual((m["manuscript"]["line"], m["manuscript"]["end_line"], m["manuscript"]["paragraph"]), (13, 13, 2))
        self.assertEqual((m["source"]["line"], m["source"]["end_line"]), (4, 4))

    def test_citations_inside_a_copy_are_ignored(self):
        half = len(SENTENCE) // 2
        m = self.one(SENTENCE[:half] + "[@a2020]" + SENTENCE[half:], SENTENCE[:half] + "[12, 15]" + SENTENCE[half:])
        self.assertTrue(m["verbatim"])
        self.assertIn("[@a2020]", m["manuscript"]["text"])

    def test_a_copy_across_paragraphs_is_split_by_paragraph(self):
        second = "写作课每周两节，由语文老师带着学生互相批改，学期末再挑出十篇装订成册"
        out = self.run_on(SENTENCE + "。\n\n" + second + "。", SENTENCE + "。" + second + "。")
        self.assertEqual([(m["manuscript"]["paragraph"], m["manuscript"]["text"]) for m in out["matches"]], [(1, SENTENCE), (2, second)])

    def test_quotes_are_marked_and_references_skipped(self):
        other = "写作课每周两节，由语文老师带着学生互相批改，学期末再挑出十篇装订成册"
        title = "中学生课外阅读时间与写作能力关系的追踪研究报告"
        source = "\n".join([SENTENCE, other, title])
        out = self.run_on("他写道：“" + SENTENCE + "”。\n\n> " + other + "\n\n## 参考文献\n\n[1] " + title, source)
        self.assertEqual([m["quoted"] for m in out["matches"]], [True, True])
        self.assertEqual([(s["lines"], s["why"]) for s in out["skipped"]], [([5, 7], "参考文献")])
        self.assertFalse(self.one(SENTENCE, source)["quoted"])

    def test_one_place_is_reported_once(self):
        a = self.file("库/a.txt", "开头。" + SENTENCE + "。结尾。")
        b = self.file("库/b/b.md", SENTENCE)
        draft = self.file("库/稿.md", SENTENCE)
        out = self.audit("overlap", draft, "--against", os.path.join(self.dir, "库"))
        self.assertEqual(out["total"], 1)
        m = out["matches"][0]
        self.assertEqual({m["source"]["file"], m["also"][0]["file"]}, {a, b})
        self.assertIn({"file": draft, "why": "就是稿件"}, out["skipped"])

    def test_a_repeated_term_is_one_match(self):
        term = "基于注意力机制的多模态情感识别模型"
        self.file("报告/01.md", "我们提出" + term + "。\n\n前人也用过" + term + "，但数据少。")
        # 换了标点、断在两段里的，归一后还是同一串；引号里的单独标出来
        self.file("报告/02.md", "本章训练基于注意力机制的，多模态情感识别模型。\n\n再看基于注意力机制的\n\n多模态情感识别模型。\n\n"
                  "所谓“" + term + "”就是它。")
        # 差一个字的不并
        self.file("报告/03.md", "对照组是基于注意力机制的双模态情感识别模型。")
        other = self.file("对方.txt", "文献：" + term + "。\n另一处：" + term + "？")
        out = self.audit("overlap", os.path.join(self.dir, "报告"), "--against", other)
        self.assertEqual((out["total"], out["listed"]), (2, 2))
        m, near = out["matches"]
        self.assertEqual((os.path.basename(m["manuscript"]["file"]), m["manuscript"]["line"]), ("01.md", 1))
        self.assertEqual([(os.path.basename(p["file"]), p["line"], p["quoted"]) for p in m["repeats"]["places"]],
                         [("01.md", 3, False), ("02.md", 1, False), ("02.md", 3, False), ("02.md", 7, True)])
        self.assertEqual(m["repeats"]["total"], 4)
        self.assertFalse(near["verbatim"])
        self.assertEqual(near["repeats"], {"total": 0, "places": []})

    def test_repeats_are_capped_and_limit_counts_merged_ones(self):
        out = self.run_on((SENTENCE + "。\n\n") * 30 + "春天的操场上有一群学生在练习接力。",
                          SENTENCE + "。\n隔开的一行字。\n春天的操场上有一群学生在练习接力。", "--limit", "2")
        self.assertEqual((out["total"], out["listed"]), (2, 2))
        repeats = out["matches"][0]["repeats"]
        self.assertEqual((repeats["total"], len(repeats["places"])), (29, 20))

    def test_limit_keeps_the_longest(self):
        parts = ["春天的操场上有一群学生在练习接力", SENTENCE, "图书馆的灯一直亮到晚上十点才关掉"]
        out = self.run_on("\n\n".join(parts), "\n隔开的一行字。\n".join(reversed(parts)), "--limit", "1")
        self.assertEqual((out["total"], out["listed"]), (3, 1))
        self.assertEqual(out["matches"][0]["manuscript"]["text"], SENTENCE)

    def test_matches_may_share_an_edge(self):
        text = "春夏秋冬东西南北日月山水火木金土风雨雷电江河湖海云"
        a, b = self.file("a.txt", text[:13]), self.file("b.txt", text[12:])
        out = self.audit("overlap", self.file("稿.md", text), "--against", a, b)
        self.assertEqual([m["manuscript"]["text"] for m in out["matches"]], [text[:13], text[12:]])
        out = self.audit("overlap", self.file("稿.md", text[12:] + "。\n\n" + text), "--against", a, b)
        self.assertEqual([(m["manuscript"]["text"], m["repeats"]["total"]) for m in out["matches"]], [(text[12:], 1), (text[:13], 0)])

    def test_the_longest_copy_wins_however_late_it_comes(self):
        m = self.one("甲" * 14, ("甲" * 13 + "乙\n") * 9 + "甲" * 14)
        self.assertEqual((m["chars"], m["source"]["line"]), (14, 10))

    def test_every_exact_copy_is_found(self):
        """和最笨的算法对：够长的逐字重合，没报到的部分不会过半，也不会够报一条。"""
        for seed in range(12):
            rng = random.Random(seed)
            letters = "甲乙丙丁戊己庚辛"[:rng.choice([2, 3, 8])]
            source = "".join(rng.choices(letters, k=300))
            draft = ""
            while len(draft) < 200:
                at = rng.randrange(280)
                draft += source[at:at + rng.randrange(5, 40)] + rng.choice(["", "壬"])
            out = self.run_on("\n\n".join(["癸", draft]), source, "--limit", "9999", "--min", "12")
            covered = set()
            for m in out["matches"]:
                # 一模一样的并成了一条，别处从原文里找回来
                text = m["manuscript"]["text"]
                for at in range(len(draft)):
                    if draft.startswith(text, at):
                        covered.update(range(at, at + len(text)))
            reach = 0
            for at in range(len(draft)):
                end = max(at, reach)
                while end < len(draft) and draft[at:end + 1] in source:
                    end += 1
                if end > reach and end - at >= 12:
                    self.assertLessEqual(2 * len(set(range(at, end)) - covered), end - at, (seed, at, end))
                reach = max(reach, end)

    def test_also_points_at_the_same_passage(self):
        one, two = "春天的操场上有一群学生在练习接力", "图书馆的灯一直亮到晚上十点才关掉"
        a, b = self.file("a.txt", one + "\n" + two), self.file("b.txt", one + "\n" + two)
        c = self.file("c.txt", "\n\n" + two)
        out = self.audit("overlap", self.file("稿.md", one + "\n\n" + two), "--against", a, b, c)
        self.assertEqual([m["source"]["line"] for m in out["matches"]], [1, 2])
        self.assertEqual([m["also"] for m in out["matches"]],
                         [[{"file": b, "line": 1}], [{"file": b, "line": 2}, {"file": c, "line": 3}]])

    def test_a_bad_file_in_a_folder_does_not_hide_the_rest(self):
        self.file("库/a.txt", SENTENCE)
        bad = os.path.join(self.dir, "库", "b.txt")
        with open(bad, "wb") as f:
            f.write(b"\xff")
        draft = self.file("稿.md", SENTENCE)
        out = self.audit("overlap", draft, "--against", os.path.dirname(bad))
        self.assertEqual(out["total"], 1)
        self.assertEqual([s["file"] for s in out["skipped"]], [bad])
        self.assertIn("编码", out["skipped"][0]["why"])
        # 点名给的照旧报错
        self.assertIn("编码", self.fails("overlap", draft, "--against", os.path.dirname(bad), bad))
        self.assertIn("编码", self.fails("style", bad))

    def test_unicode_punctuation_and_accents(self):
        self.assertEqual(self.run_on("・" * 13, "・" * 13)["total"], 0)
        text = "A naïve method can easily detect such duplication"
        m = self.one(text, text.replace("ï", "i\u0308"))
        self.assertEqual((m["words"], m["verbatim"]), (8, True))
        self.assertIn("i\u0308ve", m["source"]["text"])
        # 撇号后面的词也一样，行尾断开也接得上
        text = "The model is based on l’échelle of adaptation"
        for other in (text.replace("é", "e\u0301"), text.replace("échelle", "éche-\nlle")):
            m = self.one(text, other, other="对方.md")
            self.assertEqual((m["words"], m["verbatim"], m["source"]["text"]), (8, True, other))

    def test_crlf_text_is_the_original(self):
        half = 13
        m = self.one("一行。\r\n\r\n" + SENTENCE[:half] + "\r\n" + SENTENCE[half:], "无关\r\n" + SENTENCE)
        self.assertEqual(m["manuscript"]["text"], SENTENCE[:half] + "\r\n" + SENTENCE[half:])
        self.assertEqual((m["manuscript"]["line"], m["manuscript"]["end_line"], m["source"]["text"]), (3, 4, SENTENCE))

    def test_memory_does_not_grow_with_the_threshold(self):
        rng = random.Random(3)
        draft, source = (self.file(n, "".join(chr(rng.randrange(0x4E00, 0x9000)) for _ in range(30000))) for n in ("稿.md", "对方.txt"))
        code = "import resource, runpy, sys\nsys.argv = sys.argv[1:]\ntry: runpy.run_path(sys.argv[0], run_name='__main__')\n" \
               "except SystemExit: print(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss, file=sys.stderr)"
        used = []
        for size in ("13", "2000"):
            done = subprocess.run([sys.executable, "-B", "-c", "import os, sys\nsys.path.insert(0, os.path.dirname(sys.argv[1]))\n" + code,
                                   os.path.join(SOURCE, "text_audit.py"), "overlap", draft, "--against", source, "--min", size],
                                  stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, check=True)
            used.append(int(done.stderr))
        self.assertLess(used[1], used[0] * 1.5)

    def test_other_encodings(self):
        draft = self.file("稿.md", "\ufeff" + SENTENCE)
        out = self.audit("overlap", draft, "--against", self.file("旧.txt", SENTENCE, "gb18030"), self.file("新.txt", SENTENCE, "utf-16"))
        self.assertEqual(out["total"], 1)
        self.assertEqual(out["matches"][0]["manuscript"]["text"], SENTENCE)

    def test_repeats_stay_linear(self):
        """逐对去比的话这几份都要跑上几分钟。"""
        line = "这个句子在全文里出现了几百遍而且每次都一模一样"
        edited = line.replace("几百", "好多")
        cases = [
            ("的" * 60000, "的" * 300000, 1),
            ("哈嘿嗬" * 20000, "哈嘿嗬" * 100000, 1),
            ((line + "。\n\n") * 500, (line + "。\n") * 5000, 500),
            ((edited + "。\n\n") * 500, (line + "。\n") * 5000, 500),
        ]
        for draft, source, lines in cases:
            began = time.monotonic()
            out = self.run_on(draft, source, "--limit", "9999")
            self.assertLess(time.monotonic() - began, 15)
            # 每一行都报到（一模一样的并在 repeats 里）、稿件的同一个字不报两遍
            spots = [m["manuscript"] for m in out["matches"]]
            covered = {n for s in spots for n in range(s["line"], s["end_line"] + 1, 2)}
            self.assertEqual(len(covered) + sum(m["repeats"]["total"] for m in out["matches"]), lines)
            self.assertLessEqual(sum(len(s["text"]) for s in spots), len(draft))
            self.assertLessEqual(out["total"], lines)

    def test_a_long_draft_against_a_long_corpus(self):
        rng = random.Random(7)
        common = [chr(c) for c in range(0x4E00, 0x4E00 + 3000)]
        weights = [1 / (i + 5) for i in range(len(common))]

        def text(size):
            return "\n".join("".join(rng.choices(common, weights, k=100)) for _ in range(size // 100))

        source, draft = text(1000000), text(100000)
        copied = source[500000:500060].replace("\n", "")
        began = time.monotonic()
        out = self.run_on(draft + "\n\n" + copied, source)
        self.assertLess(time.monotonic() - began, 20)
        self.assertEqual(out["matches"][-1]["manuscript"]["text"], copied)


class Errors(Case):
    def test_one_line_in_chinese(self):
        draft = self.file("稿.md", SENTENCE)
        self.assertIn("找不到", self.fails("style", os.path.join(self.dir, "没有.md")))
        self.assertIn("只收 Markdown 和 txt", self.fails("style", self.file("稿.docx", "x")))
        os.mkdir(os.path.join(self.dir, "空"))
        self.assertIn("没有能读的", self.fails("style", os.path.join(self.dir, "空")))
        self.assertIn("没有别的能读的文件", self.fails("overlap", draft, "--against", draft))
        self.assertIn("最小是 5", self.fails("overlap", draft, "--against", draft, "--min", "2"))
        self.assertIn("参数不对", self.fails("overlap", draft))
        self.assertIn("太大", self.fails("overlap", draft, "--against", draft, "--min-words", str(2 ** 64)))
        self.assertIn("参数不对", self.fails())
        self.assertIn("不是文字文件", self.fails("style", self.file("稿.txt", "a\x00b")))

    def test_empty_files_are_fine(self):
        empty = self.file("空.md", "")
        self.assertEqual(self.audit("style", empty)["findings"], [])
        self.assertEqual(self.audit("overlap", empty, "--against", self.file("对方.txt", "\n"))["total"], 0)

    def test_nothing_is_written(self):
        copy = os.path.join(self.dir, "text-audit")
        shutil.copytree(SOURCE, copy, ignore=shutil.ignore_patterns("__pycache__"))
        before = sorted(os.listdir(copy))
        self.audit("overlap", self.file("稿.md", SENTENCE), "--against", self.file("对方.txt", SENTENCE), script=copy)
        self.audit("style", self.file("稿.md", SENTENCE), script=copy)
        self.assertEqual(sorted(os.listdir(copy)), before)
        done = self.call("style", os.path.join(self.dir, "没有.md"), script=copy)
        self.assertEqual((done.returncode, done.stdout), (2, b""))
        self.assertIn("找不到", done.stderr.decode("utf-8"))

    def test_isolated_mode_finds_its_own_files(self):
        """`python3 -I` 不把脚本所在的文件夹放进 sys.path；当前文件夹里同名的也不能顶上来。"""
        self.file("documents.py", "raise SystemExit('拿错了')\n")
        draft = self.file("稿.md", SENTENCE)
        for args in (["style", draft], ["overlap", draft, "--against", self.file("对方.txt", SENTENCE)]):
            done = subprocess.run([sys.executable, "-I", os.path.join(SOURCE, "text_audit.py"), *args], cwd=self.dir,
                                  stdout=subprocess.PIPE, stderr=subprocess.PIPE)
            self.assertEqual((done.returncode, done.stderr), (0, b""))

    def test_a_missing_file_only_stops_the_commands_that_need_it(self):
        copy, draft = os.path.join(self.dir, "text-audit"), self.file("稿.md", SENTENCE)
        shutil.copytree(SOURCE, copy, ignore=shutil.ignore_patterns("__pycache__"))
        os.remove(os.path.join(copy, "style.py"))
        for args, code, said in ((("style", draft), 2, "style.py"), (("report", "没有.html"), 2, "找不到报告"),
                                 (("overlap", draft, "--against", self.file("对方.txt", SENTENCE)), 0, "")):
            done = self.call(*args, script=copy)
            self.assertEqual((done.returncode, b"Traceback" in done.stderr), (code, False), args)
            self.assertIn(said, done.stderr.decode())


if __name__ == "__main__":
    unittest.main()
