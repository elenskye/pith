/// <reference types="node" />
// 文献入库的纯函数（2.0.0 第 17 期）：收哪些文件、文件夹怎么走、贴的字像不像标识、行怎么排和淡出
import { test } from "node:test";
import assert from "node:assert/strict";
import type { IntakeRow } from "@/shared/ipc";
import { DONE_HOLD, FADE, MAX_SHOWN, POLL_AHEAD, SKIP_HOLD, acceptName, capRows, dotOf, intakeText, markSeen, mergeOrder, needsPoll, nextTick, searching, shownRows, stuck, walkEntries, type EntryLike } from "./intake.ts";

test("only PDF, BibTeX and RIS; hidden files are skipped", () => {
  assert.equal(acceptName("Smith 2020.pdf"), true);
  assert.equal(acceptName("refs.BIB"), true);
  assert.equal(acceptName("export.ris"), true);
  assert.equal(acceptName(".hidden.pdf"), false);
  assert.equal(acceptName("paper.pdf.crdownload"), false);
  assert.equal(acceptName("notes.docx"), false);
  assert.equal(acceptName("pdf"), false);
});

/** 假的文件夹：目录是对象，文件是字符串；readEntries 一次只给两个（像 Chromium 分批） */
type Tree = { [name: string]: Tree | string };
function entry(name: string, node: Tree | string): EntryLike<string> {
  if (typeof node === "string") return { name, isFile: true, isDirectory: false, file: (ok) => ok(node) };
  return {
    name,
    isFile: false,
    isDirectory: true,
    createReader: () => {
      const kids = Object.entries(node).map(([n, x]) => entry(n, x));
      let at = 0;
      return { readEntries: (ok) => ok(kids.slice(at, (at += 2))) };
    },
  };
}

test("folders are walked all the way down, in name order, keeping only PDF / bib / ris", async () => {
  const dropped = entry("论文", {
    "b.pdf": "论文/b.pdf",
    "a.pdf": "论文/a.pdf",
    "readme.txt": "论文/readme.txt",
    ".git": { "x.pdf": "论文/.git/x.pdf" },
    "2021": { "refs.bib": "论文/2021/refs.bib", "deep": { "c.ris": "论文/2021/deep/c.ris", "d.PDF": "论文/2021/deep/d.PDF" } },
  });
  const loose = entry("e.pdf", "e.pdf");
  assert.deepEqual(await walkEntries([dropped, loose]), ["论文/2021/deep/c.ris", "论文/2021/deep/d.PDF", "论文/2021/refs.bib", "论文/a.pdf", "论文/b.pdf", "e.pdf"]);
  assert.equal((await walkEntries([dropped], 2)).length, 2);
});

test("pasted text goes in only when every token looks like an identifier, a URL or a citation record", () => {
  assert.equal(intakeText("10.1000/xyz123"), "10.1000/xyz123");
  assert.equal(intakeText("  https://doi.org/10.1000/abc  "), "https://doi.org/10.1000/abc");
  assert.equal(intakeText("doi: 10.1000/abc"), "doi:10.1000/abc");
  assert.equal(intakeText("arXiv: 2101.00001v2"), "arXiv:2101.00001v2");
  assert.equal(intakeText("2101.00001"), "2101.00001");
  assert.equal(intakeText("hep-th/9901001"), "hep-th/9901001");
  assert.equal(intakeText("ISBN 978-7-108-01234-5"), "ISBN:978-7-108-01234-5");
  assert.equal(intakeText("9780000000002\n10.1000/a, 10.1000/b"), "9780000000002\n10.1000/a\n10.1000/b");
  const bib = "@article{key,\n  title = {A Title},\n  year = {2020}\n}";
  assert.equal(intakeText(bib), bib);
  const ris = "TY  - JOUR\nTI  - A Title\nER  - ";
  assert.equal(intakeText(ris), ris.trim());
  // 随手贴的一句话、混着别的字的不进
  assert.equal(intakeText("这篇文章很好 10.1000/xyz"), null);
  assert.equal(intakeText("hello world"), null);
  assert.equal(intakeText("12345"), null);
  assert.equal(intakeText("   "), null);
});

const row = (uid: string, status: IntakeRow["status"]): IntakeRow => ({ uid, label: `${uid}.pdf`, kind: "pdf", status, step: "lookup", reason: null, error: null, note: null, itemId: null, title: null, updatedAt: "2026-12-06T08:00:00Z", nextTry: null });

test("rows keep the order they first appeared in; new ones go below, gone ones drop out", () => {
  let order = mergeOrder([], [row("a", "queued"), row("b", "queued")]);
  assert.deepEqual(order, ["a", "b"]);
  order = mergeOrder(order, [row("c", "queued"), row("b", "reading"), row("a", "done")]);
  assert.deepEqual(order, ["a", "b", "c"]);
  order = mergeOrder(order, [row("c", "reading"), row("b", "done")]);
  assert.deepEqual(order, ["b", "c"]);
});

test("done rows hold, then fade, then go; skipped ones flash; dismissed ones never show", () => {
  const rows = [row("a", "done"), row("b", "reading"), row("c", "skipped"), row("d", "failed")];
  const seen = markSeen(new Map(), rows, 1000);
  assert.deepEqual([...seen.keys()], ["a", "c"]);
  // 再看一次不改第一次看到的时间
  assert.equal(markSeen(seen, rows, 5000).get("a"), 1000);
  const order = mergeOrder([], rows);
  const at = (t: number, hidden: string[] = []) => shownRows(rows, order, seen, new Set(hidden), t).map((r) => `${r.uid}${r.fading ? "~" : ""}`);
  assert.deepEqual(at(1000), ["a", "b", "c", "d"]);
  assert.deepEqual(at(1000 + SKIP_HOLD), ["a", "b", "c~", "d"]);
  assert.deepEqual(at(1000 + SKIP_HOLD + FADE), ["a", "b", "d"]);
  assert.deepEqual(at(1000 + DONE_HOLD), ["a~", "b", "d"]);
  assert.deepEqual(at(1000 + DONE_HOLD + FADE), ["b", "d"]);
  assert.deepEqual(at(1000, ["d"]), ["a", "b", "c"]);
  assert.equal(nextTick(rows, seen, 1000), 1000 + SKIP_HOLD);
  assert.equal(nextTick(rows, seen, 1000 + DONE_HOLD + FADE), null);
});

test("each status has its dot", () => {
  assert.deepEqual((["queued", "reading", "completing", "done", "needs_you", "failed", "skipped"] as const).map(dotOf), ["read", "read", "fill", "done", "you", "fail", "skip"]);
});

test("polls only while a working row may change soon", () => {
  const now = Date.parse("2026-12-06T08:00:00Z");
  const waiting = (ms: number): IntakeRow => ({ ...row("w", "completing"), nextTry: new Date(now + ms).toISOString() });
  assert.equal(needsPoll([row("a", "reading")], now), true);
  assert.equal(needsPoll([row("a", "done"), row("b", "needs_you")], now), false);
  // 断网在等一小时以后再试：不拉，等 Rust 再试时的事件
  assert.equal(needsPoll([waiting(60 * 60_000)], now), false);
  assert.equal(needsPoll([waiting(POLL_AHEAD - 1000)], now), true);
  assert.equal(needsPoll([waiting(-1000)], now), true);
  assert.equal(needsPoll([waiting(60 * 60_000), row("a", "queued")], now), true);
});

test("Zotero and Pith data folders inside a dropped folder are skipped whole", async () => {
  const dropped = entry("我的文档", {
    "mine.pdf": "mine.pdf",
    Zotero: { "zotero.sqlite": "z.sqlite", storage: { AB12CD34: { ".zotero-ft-cache": "c", "z.pdf": "Zotero/z.pdf" } } },
    // 只拖了 Zotero 的附件文件夹（认它的全文索引）
    AB12CD34: { ".zotero-ft-cache": "c", "y.pdf": "AB12CD34/y.pdf" },
    "Old Pith": { "library.db": "db", attachments: { ab: { ["ab".padEnd(64, "0") + ".pdf"]: "Old Pith/stored.pdf" } } },
    // 只拖了 Pith 文件库的一角（文件名是 sha256）
    ab: { ["ab".padEnd(64, "1") + ".pdf"]: "ab/stored.pdf", "named.pdf": "ab/named.pdf" },
  });
  assert.deepEqual(await walkEntries([dropped]), ["ab/named.pdf", "mine.pdf"]);
});

test("at most a few rows show; the rest fold into one number", () => {
  const rows = Array.from({ length: 12 }, (_, i) => row(`r${i}`, "queued"));
  const { rows: shown, more } = capRows(rows);
  assert.equal(shown.length, MAX_SHOWN);
  assert.equal(more, 12 - MAX_SHOWN);
  assert.deepEqual(capRows(rows.slice(0, 3)), { rows: rows.slice(0, 3), more: 0 });
});

test("a skipped row with an error stays like a failed one and does not fade", () => {
  const bad: IntakeRow = { ...row("b", "skipped"), error: "不是 UTF-8 编码。" };
  const same = row("s", "skipped");
  assert.equal(stuck(bad), true);
  assert.equal(stuck(same), false);
  const seen = markSeen(new Map(), [bad, same], 1000);
  assert.deepEqual([...seen.keys()], ["s"]);
  assert.deepEqual(shownRows([bad, same], ["b", "s"], seen, new Set(), 1000 + SKIP_HOLD + FADE).map((r) => r.uid), ["b"]);
});

test("the search step shows while it searches or waits for the owner's yes", () => {
  assert.equal(searching({ ...row("s", "completing"), step: "search" }), true);
  assert.equal(searching({ ...row("s", "needs_you"), step: "search" }), true);
  assert.equal(searching({ ...row("s", "completing"), step: "model" }), false);
  assert.equal(searching({ ...row("s", "done"), step: "done" }), false);
});
