//! 事实调查以前的执行模型（OpenAI 兼容的 chat completions，先接 DeepSeek，`decisions/0020`）。1.3.4 起两个模型都是预设、
//! 经模型网关发（`gateway::port`，`decisions/0051`），这里的客户端拿掉了，只留旧设置里的几个名字（读以前存的设置、账本用）。

pub const PROVIDER: &str = "openai_compatible";
pub const DEFAULT_BASE: &str = "https://api.deepseek.com";
pub const DEFAULT_MODEL: &str = "deepseek-flash";
