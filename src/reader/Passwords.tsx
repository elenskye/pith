// 密码（1.2.0 第 5 期，decisions/0042）：
// - 打开有密码的 PDF 时问密码：只在这次打开时记在内存里，关上阅读器就忘了；
// - 设密码另存：给别人的加锁副本，存到你选的地方，不进文献库（加了锁的附件后台读不了字、进不了知识库）；
// - 去掉密码：存成同一条文献下的新附件「去掉密码」，从此能搜、能进知识库、能整理。要权限密码（设密码的人定的那个）。
import { useState } from "react";
import { LockKeyhole } from "lucide-react";
import { Modal } from "@/shared/ui";

/** 打开时问密码（盖在页面区上） */
export function PasswordPrompt({ wrong, onOpen, onSystem, onClose }: { wrong: boolean; onOpen: (pw: string) => void; onSystem: () => void; onClose: () => void }) {
  const [pw, setPw] = useState("");
  return (
    <form
      className="rd-lock"
      onSubmit={(e) => {
        e.preventDefault();
        if (pw) onOpen(pw);
      }}
    >
      <LockKeyhole size={22} strokeWidth={1.5} />
      <h3>这份 PDF 有密码</h3>
      <p>{wrong ? "密码不对，再试一次。" : "输入打开密码。只在这次打开时记着，关上就忘了。"}</p>
      <input type="password" autoFocus value={pw} onChange={(e) => setPw(e.target.value)} placeholder="密码" aria-label="PDF 的密码" className={`pith-field ${wrong ? "is-wrong" : ""}`} />
      <div>
        <button type="button" className="pith-button pith-button--quiet" onClick={onClose}>
          返回
        </button>
        <button type="button" className="pith-button pith-button--quiet" onClick={onSystem}>
          用系统程序打开
        </button>
        <button type="submit" className="pith-button" disabled={!pw}>
          打开
        </button>
      </div>
    </form>
  );
}

/** 设密码另存 */
export function LockDialog({ hasMarks, onSave, onClose }: { hasMarks: boolean; onSave: (o: { password: string; restrict: boolean; withMarks: boolean }) => void; onClose: () => void }) {
  const [restrict, setRestrict] = useState(false);
  const [pw, setPw] = useState("");
  const [again, setAgain] = useState("");
  const [withMarks, setWithMarks] = useState(false);
  const mismatch = again.length > 0 && again !== pw;
  const ok = pw.trim().length > 0 && pw === again;
  return (
    <Modal title="设密码另存一份" onClose={onClose} width="w-[440px]">
      <div className="rd-form">
        <label className="rd-check">
          <input type="radio" className="pith-radio" name="lock" checked={!restrict} onChange={() => setRestrict(false)} />
          <span>
            <b>打开就要密码</b>
            <small>没有密码看不到内容</small>
          </span>
        </label>
        <label className="rd-check">
          <input type="radio" className="pith-radio" name="lock" checked={restrict} onChange={() => setRestrict(true)} />
          <span>
            <b>能打开，打印、复制、修改要密码</b>
            <small>别人能看，不能随手打印、复制字、改动</small>
          </span>
        </label>
        <input type="password" autoFocus value={pw} onChange={(e) => setPw(e.target.value)} placeholder="密码" aria-label="密码" className="pith-field" />
        <input type="password" value={again} onChange={(e) => setAgain(e.target.value)} placeholder="再输一次" aria-label="再输一次密码" className={`pith-field ${mismatch ? "is-wrong" : ""}`} />
        {hasMarks && (
          <label className="rd-check">
            <input type="checkbox" className="pith-check" checked={withMarks} onChange={(e) => setWithMarks(e.target.checked)} />
            <span>带上库里的标注</span>
          </label>
        )}
        <p className="rd-form-note">{mismatch ? "两次输的不一样。" : "原文件不动；这一份存到你选的地方，不进文献库。密码 Pith 不记，忘了就打不开了。"}</p>
      </div>
      <footer className="pith-dialog-acts">
        <span className="flex-1" />
        <button className="pith-button pith-button--quiet" onClick={onClose}>
          取消
        </button>
        <button className="pith-button" disabled={!ok} onClick={() => onSave({ password: pw, restrict, withMarks })}>
          选个地方存…
        </button>
      </footer>
    </Modal>
  );
}

/** 去掉密码：存成新附件 */
export function UnlockDialog({ initial, onSave, onClose }: { initial: string; onSave: (pw: string) => void; onClose: () => void }) {
  const [pw, setPw] = useState(initial);
  return (
    <Modal title="去掉密码" onClose={onClose} width="w-[420px]">
      <form
        className="rd-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (pw) onSave(pw);
        }}
      >
        <p>存成同一条文献下的一份新附件「去掉密码」：能搜、能种进知识库、能整理页面。原来那份不动。</p>
        <input type="password" autoFocus value={pw} onChange={(e) => setPw(e.target.value)} placeholder="权限密码" aria-label="权限密码" className="pith-field" />
        <p className="rd-form-note">要用权限密码（设密码的人定的那个，常常和打开密码一样）。</p>
        <footer className="pith-dialog-acts">
          <span className="flex-1" />
          <button type="button" className="pith-button pith-button--quiet" onClick={onClose}>
            取消
          </button>
          <button type="submit" className="pith-button" disabled={!pw}>
            去掉密码
          </button>
        </footer>
      </form>
    </Modal>
  );
}
