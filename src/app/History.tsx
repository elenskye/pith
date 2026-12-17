// 对话历史：没有按钮，⌘\（Ctrl+\）或两指往右滑叫出来，往左滑、Esc、点空白处收起。
// 不是有底色的侧栏，是从左边长出来的枝桠，和对话页是同一张纸；叫出来时页面往右让 60、正文变淡。
// 有项目时按项目分组（2.0.0 第 2 期）：组头是项目名和一个「＋」（在这个项目里开新对话），最后一组是「没有项目的」；没有项目照旧按时间分。
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Plus } from "lucide-react";
import { useQuery } from "@tanstack/react-query";
import { api, type ChatSummary, type Project } from "@/shared/ipc";
import { Mark } from "@/shared/marks";
import { useNav, skillName, when } from "@/app/nav";
import { branch, labelDelay, type BranchNode } from "@/app/branch";
import { ProjectPop } from "@/app/ProjectPop";

type Row = BranchNode & { t?: string; c?: ChatSummary; p?: Project };
type Group = { t: string; p?: Project; chats: ChatSummary[] };

/** 最多列这么多段对话；按项目分组时是每组各这么多（前面的组再长，后面的组也看得到） */
const MAX = 60;

/** 按项目分：项目按最近一段对话排（没有对话的按项目自己的时间），没有项目的放最后 */
function byProject(chats: ChatSummary[], projects: Project[]): Group[] {
  const known = new Set(projects.map((p) => p.uid));
  const latest = (p: Project) => chats.find((c) => c.project === p.uid)?.updatedAt ?? p.updatedAt;
  const groups: Group[] = [...projects].sort((a, b) => latest(b).localeCompare(latest(a))).map((p) => ({ t: p.name, p, chats: chats.filter((c) => c.project === p.uid) }));
  groups.push({ t: "没有项目的", chats: chats.filter((c) => !c.project || !known.has(c.project)) });
  return groups;
}

function byTime(chats: ChatSummary[]): Group[] {
  const groups: Group[] = [];
  for (const c of chats) {
    const t = group(c.updatedAt);
    if (groups[groups.length - 1]?.t !== t) groups.push({ t, chats: [] });
    groups[groups.length - 1].chats.push(c);
  }
  return groups;
}

function group(iso: string): string {
  const days = (Date.now() - new Date(iso).getTime()) / 86400000;
  if (days < 1 && new Date(iso).toDateString() === new Date().toDateString()) return "今天";
  if (days < 7) return "这周";
  return "更早";
}

export function History() {
  const nav = useNav();
  const list = useQuery({ queryKey: ["chats"], queryFn: api.chatList, enabled: nav.side, staleTime: 0 });
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projectList, enabled: nav.side, staleTime: 0 });
  const running = useQuery({ queryKey: ["chatRunning"], queryFn: api.chatRunning, enabled: nav.side, refetchInterval: nav.side ? 1500 : false });
  const busy = new Set(running.data ?? []);
  const current = nav.chat?.kind === "chat" ? nav.chat.uid : null;
  const [pop, setPop] = useState<{ uid: string; p: Project; open: boolean } | null>(null);
  const popAnchor = useRef<HTMLElement | null>(null);
  const closePop = useCallback(() => setPop((s) => (s ? { ...s, open: false } : null)), []);
  useEffect(() => {
    if (!nav.side) closePop();
  }, [nav.side, closePop]);

  const rows = useMemo(() => {
    const out: Row[] = [{ kind: "new", y: 54 }];
    let y = 54;
    const chats = list.data ?? [];
    const ps = projects.data ?? [];
    const grouped = ps.length > 0;
    const groups = grouped ? byProject(chats, ps).filter((g) => g.p || g.chats.length) : byTime(chats);
    let left = MAX;
    // 间距：新对话 → 组头 58，组头 → 组头 44（空的项目），对话 → 组头 78，组头 → 对话 34，对话 → 对话 56
    let prev: Row["kind"] = "new";
    for (const g of groups) {
      y += prev === "new" ? 58 : prev === "g" ? 44 : 78;
      out.push({ kind: "g", y, t: g.t, p: g.p, on: !!g.p && nav.chat?.kind === "project" && nav.chat.project === g.p.uid });
      prev = "g";
      const shown = g.chats.slice(0, grouped ? MAX : left);
      for (const c of shown) {
        y += prev === "g" ? 34 : 56;
        out.push({ kind: "i", y, c, on: c.uid === current });
        prev = "i";
      }
      left = Math.max(0, left - shown.length);
    }
    return out;
  }, [list.data, projects.data, current, nav.chat]);

  const height = rows[rows.length - 1].y + 80;
  const { paths, dots } = branch(30, height - 40, rows);
  const popP = pop ? (projects.data?.find((x) => x.uid === pop.uid) ?? pop.p) : null;

  return (
    <>
      {nav.side && <button className="hist-scrim" onClick={() => nav.setSide(false)} aria-label="收起以前的对话" />}
      <nav className="hist" aria-label="以前的对话">
        <div style={{ position: "relative", height }}>
          <svg className="br-svg" width={340} height={height} viewBox={`0 0 340 ${height}`} aria-hidden="true">
            {paths.map((p, i) => (
              <path key={i} className={p.cls} pathLength={1} d={p.d} style={{ "--d": `${p.delay}s`, ...(p.dur ? { "--dur": `${p.dur}s` } : {}) } as React.CSSProperties} />
            ))}
            {dots.map((d, i) => (
              <circle key={i} className={d.on ? "on" : ""} cx={d.cx} cy={d.cy} r={2.8} style={{ "--d": `${d.delay}s` } as React.CSSProperties} />
            ))}
          </svg>
          {rows.map((r, k) => {
            const style = { "--d": `${labelDelay(k)}s` } as React.CSSProperties;
            if (r.kind === "new")
              return (
                <button key="new" className="br-lbl br-new pith-row" style={{ ...style, top: r.y - 12 }} onClick={() => nav.openChat(null)}>
                  <Mark path="icons/new" />
                  新对话<kbd>⌘N</kbd>
                </button>
              );
            if (r.kind === "g")
              return r.p ? (
                <p key={`p${r.p.uid}`} className={`br-lbl br-g br-pj ${r.p.missing ? "is-missing" : ""} ${r.on ? "is-on" : ""}`} style={{ ...style, top: r.y - 7 }} title={r.p.root}>
                  <button
                    type="button"
                    className="br-pj-name"
                    onClick={(e) => {
                      popAnchor.current = e.currentTarget;
                      setPop({ uid: r.p!.uid, p: r.p!, open: true });
                    }}
                  >
                    {r.t}
                  </button>
                  <button className="br-add" onClick={() => nav.openChat({ kind: "project", project: r.p!.uid })} aria-label={`在「${r.t}」里开新对话`}>
                    <Plus size={12} strokeWidth={2} />
                  </button>
                </p>
              ) : (
                <p key={`g${k}`} className="br-lbl br-g" style={{ ...style, top: r.y - 7 }}>
                  {r.t}
                </p>
              );
            const c = r.c!;
            return (
              <button
                key={c.uid}
                className={`br-lbl br-it pith-row ${r.on ? "is-on" : ""}`}
                style={{ ...style, top: r.y - 11 }}
                onClick={() => nav.openChat({ kind: "chat", uid: c.uid })}
              >
                <b className={`w${Math.max(0, Math.min(2, c.stage))}`}>
                  {busy.has(c.uid) && <i className="br-run" aria-label="在回答" />}
                  {c.title}
                </b>
                <span>
                  {[c.skill ? skillName(c.skill) : "", when(c.updatedAt)].filter(Boolean).join(" · ")}
                </span>
              </button>
            );
          })}
        </div>
      </nav>
      {pop && popP && <ProjectPop p={popP} anchor={popAnchor} open={pop.open} onClose={closePop} />}
    </>
  );
}
