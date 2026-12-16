import assert from "node:assert/strict";
import test from "node:test";
import { attachedNotes } from "./notes.ts";

test("正文行只收挂在该段上的旁注和注释，其他落点保留独立显示", () => {
  const heading = { seq: 0, role: "heading", attached: null } as const;
  const first = { seq: 1, role: "body", attached: null } as const;
  const sidenote = { seq: 2, role: "sidenote", attached: 1 } as const;
  const second = { seq: 3, role: "body", attached: null } as const;
  const note = { seq: 4, role: "note", attached: 1 } as const;
  const secondNote = { seq: 5, role: "note", attached: 3 } as const;
  const standalone = { seq: 6, role: "note", attached: null } as const;
  const missing = { seq: 7, role: "sidenote", attached: 20 } as const;
  const onHeading = { seq: 8, role: "note", attached: 0 } as const;
  const otherRole = { seq: 9, role: "guide", attached: 1 } as const;
  const notes = attachedNotes([heading, first, sidenote, second, note, secondNote, standalone, missing, onHeading, otherRole]);
  assert.deepEqual([...notes], [[1, [sidenote, note]], [3, [secondNote]]]);
});
