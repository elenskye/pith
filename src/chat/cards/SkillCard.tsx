// 提议写的项目技能：名字、一句话、全文；「存」才写进项目。
import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { api, type ChatSkillCard } from "@/shared/ipc";
import { Agent } from "@/shared/marks";
import { useNav } from "@/app/nav";
import { Markdown } from "@/chat/MarkdownView";

export function SkillCard({ skill, conv, position }: { skill: ChatSkillCard; conv: string; position: number }) {
  const nav = useNav();
  const qc = useQueryClient();
  const [open, setOpen] = useState(false);
  const [saving, setSaving] = useState(false);
  const save = async () => {
    setSaving(true);
    try {
      const chat = await api.chatSkillSave(conv, position);
      qc.setQueryData(["chat", conv], chat);
      void qc.invalidateQueries({ queryKey: ["chatSkills"] });
    } catch (e) {
      nav.say(String(e));
    } finally {
      setSaving(false);
    }
  };
  return (
    <article className={`pith-deliver skill-card ${skill.saved ? "is-saved" : ""}`}>
      <Agent id="skill" className="pith-agent skill-ic" />
      <div>
        <b className="pith-deliver-title skill-name num">
          /{skill.name}
          {skill.replaces && !skill.saved && <span className="mini-tag">换掉</span>}
        </b>
        <p className="pith-deliver-desc">{skill.description}</p>
        <p className="pith-deliver-meta num">{skill.saved ?? skill.path}</p>
        {open && (
          <div className="skill-body">
            <Markdown text={skill.body} />
          </div>
        )}
      </div>
      <div className="skill-acts">
        <button className="pith-link" onClick={() => setOpen((o) => !o)}>
          {open ? "收起" : "全文"}
        </button>
        {skill.saved ? (
          <span className="skill-ok">
            <Agent id="save" className="pith-agent" once />
            存了
          </span>
        ) : (
          <button className="pith-link act" onClick={() => void save()} disabled={saving}>
            存 →
          </button>
        )}
      </div>
    </article>
  );
}
