-- 2.0.0 第 16 期：深度调研的报告（`decisions/0069`「报告的数据」）。一段对话最多一份报告，每改一次多一版，旧版本留着。
-- legacy_run：从旧的事实调查迁过来的那一次（research_runs.uid）；doc 是报告的 JSON（`report::Doc`），存的是原编号 [P12]、[W3]、[C1]；
-- ledger 是这一版引到的证据（编号、来源、位置、原话），报告离开对话也能核；message_id 是带这一版报告卡的那条回答。
CREATE TABLE reports (
    uid TEXT PRIMARY KEY,
    conversation TEXT,
    title TEXT NOT NULL,
    legacy_run TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
) STRICT;
CREATE INDEX reports_conversation ON reports(conversation);
CREATE INDEX reports_legacy_run ON reports(legacy_run);

CREATE TABLE report_versions (
    report TEXT NOT NULL REFERENCES reports(uid) ON DELETE CASCADE,
    version INTEGER NOT NULL,
    doc TEXT NOT NULL,
    ledger TEXT NOT NULL,
    message_id INTEGER,
    created_at TEXT NOT NULL,
    PRIMARY KEY (report, version)
) STRICT;
