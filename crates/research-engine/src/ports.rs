//! 按量计费的接口（Mathpix、引擎里按量计费的工具）查月上限时的出错。查上限在 `src-tauri` 的 `gateway::port_meter`。

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// 会超过月度上限，没有发送
    Budget,
    /// 账本读不了这类：不当成没花钱，整个流程停下
    Fatal,
}

/// 调用失败。给用户看的中文在 `message`
#[derive(Clone, Debug, PartialEq)]
pub struct PortError {
    pub kind: ErrorKind,
    pub message: String,
}

impl PortError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        PortError { kind, message: message.into() }
    }
}
