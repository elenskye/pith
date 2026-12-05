// 几处共用的显示小工具。

/** 美元：不到一分钱的写到 4 位，免得显示成 $0.00 */
export function money(n: number): string {
  if (n > 0 && n < 0.01) return `$${n.toFixed(4)}`;
  return `$${n.toFixed(2)}`;
}

/** 搜索服务的中文名 */
export const ENGINE: Record<string, string> = {
  tavily: "Tavily",
  claude_web_search: "Claude 网页搜索",
  openai_web_search: "OpenAI 网页搜索",
  google_search: "Google 搜索",
  meta_web_search: "Meta 网页搜索",
  aliyun_web_search: "阿里云联网搜索",
  stepfun_search: "阶跃搜索",
  kimi_search: "Kimi 搜索",
  openrouter_web_search: "OpenRouter 网页搜索",
  mock: "模拟搜索",
};
