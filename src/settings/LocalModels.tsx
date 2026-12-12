// 设置 › 知识库与检索 › 本机模型（Studio/LLM 里的向量和重排）：只显示状态。Pith 只读那个文件夹，启动时在后台起好服务，退出不停。
import { useQuery } from "@tanstack/react-query";
import { api, type LocalStatus } from "@/shared/ipc";
import "@/styles/st-skills.css";

export function LocalModels() {
  const q = useQuery({ queryKey: ["localStatus"], queryFn: api.localStatus, staleTime: 0 });
  const st: LocalStatus | undefined = q.data;
  if (!st) return null;
  const row = (label: string, m: LocalStatus["embedding"], running: boolean) => (
    <div className="st-row">
      <span className="st-k">{label}</span>
      <span className="st-v">
        {m ? (
          <>
            {m.name}
            <span className={`st-tag ${running ? "is-accent" : ""}`}>{running ? "在运行" : "未运行"}</span>
          </>
        ) : (
          <span className="st-dim">—</span>
        )}
      </span>
    </div>
  );
  return (
    <section className="set-block is-next">
      <h3 className="set-block-title">本机模型</h3>
      <div className="st">
        {st.mode === "mock" && <p className="mock-tag">模拟</p>}
        {st.issue && <p className="st-err selectable">{st.issue}</p>}
        <div className="st-rows">
          <div className="st-row">
            <span className="st-k">位置</span>
            <span className="st-v">
              <span className="st-path selectable">{st.dir}</span>
            </span>
          </div>
          {st.mode !== "off" && row("向量", st.embedding, st.embeddingRunning)}
          {st.mode !== "off" && row("重排", st.rerank, st.rerankRunning)}
        </div>
      </div>
    </section>
  );
}
