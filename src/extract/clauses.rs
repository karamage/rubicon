//! Labeled clauses under a requirement (`根拠: ...`, `Verify: ...`) and
//! Given/When/Then steps, recognized in Japanese and English.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClauseKind {
    Rationale,
    Verify,
    Hint,
    Trace,
    Depends,
    Priority,
    /// Test a decision table against the implementation (`bind cli "…"`).
    Bind,
    /// Execution schedule (`always`, `heavy`, `manual`).
    Schedule,
    /// Explicit documented skip with reason.
    Skip,
    /// Contract lock globs hashed into `rubicon.lock`.
    Lock,
    /// Property-based test command.
    Property,
    /// External formal proof target (e.g. `lean4 Module.theorem`).
    Proof,
    /// Independent external agent review prompt.
    Review,
    /// Interactive human sign-off instruction.
    Human,
    Note,
    Acceptance,
    Given,
    When,
    Then,
    And,
    Initial,
    Terminal,
    Policy,
    /// What a state machine does with an event no transition handles.
    Otherwise,
}

const LABELS: &[(ClauseKind, &[&str])] = &[
    (
        ClauseKind::Rationale,
        &["根拠", "理由", "背景", "目的", "rationale", "reason", "why", "background", "motivation"],
    ),
    (
        ClauseKind::Verify,
        &[
            "検証",
            "検査",
            "チェック",
            "ゲート",
            "判定方法",
            "検証方法",
            "verify",
            "verification",
            "check",
            "checks",
            "gate",
            "enforce",
            "enforced by",
        ],
    ),
    (
        ClauseKind::Hint,
        &["ヒント", "修正方法", "対処", "対処法", "hint", "fix", "remedy", "how to fix"],
    ),
    (
        ClauseKind::Trace,
        &["テスト", "トレース", "試験", "trace", "traces", "test", "tests", "tested by"],
    ),
    (
        ClauseKind::Depends,
        &[
            "依存",
            "関連",
            "参照",
            "関連要件",
            "depends",
            "depends on",
            "refs",
            "references",
            "see",
            "related",
            "see also",
        ],
    ),
    (ClauseKind::Priority, &["優先度", "重要度", "priority", "moscow"]),
    (ClauseKind::Bind, &["照合", "実装照合", "バインド", "bind", "binding", "conformance"]),
    (ClauseKind::Schedule, &["スケジュール", "実行条件", "実行タイミング", "schedule"]),
    (ClauseKind::Skip, &["スキップ", "除外", "skip"]),
    (ClauseKind::Lock, &["ロック", "固定", "lock", "locks"]),
    (
        ClauseKind::Property,
        &["プロパティ", "性質テスト", "プロパティテスト", "property", "property test"],
    ),
    (ClauseKind::Proof, &["証明", "形式証明", "proof", "prover"]),
    (ClauseKind::Review, &["レビュー", "エージェントレビュー", "review", "agent review"]),
    (ClauseKind::Human, &["目視確認", "手動確認", "人間確認", "human", "manual check"]),
    (
        ClauseKind::Note,
        &["備考", "補足", "注記", "注意", "メモ", "note", "notes", "remark", "remarks", "example", "例"],
    ),
    (
        ClauseKind::Acceptance,
        &[
            "受け入れ条件",
            "受入条件",
            "受け入れ基準",
            "受入基準",
            "シナリオ",
            "acceptance",
            "acceptance criteria",
            "scenario",
        ],
    ),
    (ClauseKind::Given, &["前提", "given"]),
    (ClauseKind::When, &["もし", "操作", "when"]),
    (ClauseKind::Then, &["ならば", "期待", "期待結果", "結果", "then"]),
    (ClauseKind::And, &["かつ", "しかし", "ただし", "但し", "and", "but"]),
    (ClauseKind::Initial, &["初期状態", "開始状態", "initial", "initial state", "start state"]),
    (
        ClauseKind::Terminal,
        &[
            "終了状態",
            "最終状態",
            "終端状態",
            "完了状態",
            "terminal",
            "terminal states",
            "final",
            "final states",
            "end states",
        ],
    ),
    (ClauseKind::Policy, &["評価順", "優先順位", "policy"]),
    (
        ClauseKind::Otherwise,
        &["それ以外", "上記以外", "その他のイベント", "otherwise", "other events"],
    ),
];

/// Split `Label: value` (half- or full-width colon). Gherkin steps may also
/// be written without a colon (`Given a user ...`).
pub fn parse_clause(text: &str) -> Option<(ClauseKind, String)> {
    let t = text.trim();
    // Label with colon.
    let colon = t.char_indices().find(|&(_, c)| c == ':' || c == '：').map(|(i, c)| (i, c.len_utf8()));
    if let Some((i, w)) = colon {
        let label = t[..i].trim().trim_matches('*').trim().to_lowercase();
        if label.chars().count() <= 24 {
            for (kind, words) in LABELS {
                if words.contains(&label.as_str()) {
                    let value = t[i + w..].trim().to_string();
                    // `Otherwise: retry twice` is prose; only the closed set of
                    // values is a declaration.
                    if *kind == ClauseKind::Otherwise && otherwise_value(&value).is_none() {
                        return None;
                    }
                    return Some((*kind, value));
                }
            }
        }
    }
    // Gherkin keyword without colon (English and Japanese).
    let first: String = t.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    let rest = t[first.len()..].trim_start();
    if !rest.is_empty() && t[first.len()..].starts_with(' ') {
        match first.as_str() {
            "Given" => return Some((ClauseKind::Given, rest.to_string())),
            "When" => return Some((ClauseKind::When, rest.to_string())),
            "Then" => return Some((ClauseKind::Then, rest.to_string())),
            "And" | "But" => return Some((ClauseKind::And, rest.to_string())),
            _ => {}
        }
    }
    for (kw, kind) in [
        ("前提 ", ClauseKind::Given),
        ("もし ", ClauseKind::When),
        ("ならば ", ClauseKind::Then),
        ("かつ ", ClauseKind::And),
        ("しかし ", ClauseKind::And),
        ("ただし ", ClauseKind::And),
        ("但し ", ClauseKind::And),
    ] {
        if let Some(rest) = t.strip_prefix(kw) {
            let rest = rest.trim();
            if !rest.is_empty() {
                return Some((kind, rest.to_string()));
            }
        }
    }
    None
}

/// `reject` or `ignore` for the value of an `Otherwise:` declaration.
pub fn otherwise_value(s: &str) -> Option<&'static str> {
    let v = s.trim().trim_matches('`').trim_end_matches(['。', '.']).trim().to_lowercase();
    match v.as_str() {
        "reject" | "rejected" | "error" | "拒否" | "拒否する" | "エラー" | "エラーにする" => Some("reject"),
        "ignore" | "ignored" | "無視" | "無視する" => Some("ignore"),
        _ => None,
    }
}

/// Split a comma/space separated list of identifiers or globs.
pub fn split_list(s: &str) -> Vec<String> {
    s.split(|c: char| c == ',' || c == '、' || c == '，' || c.is_whitespace())
        .map(|x| x.trim().trim_matches('`').trim().to_string())
        .filter(|x| !x.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(
            parse_clause("根拠：障害 #142 の再発防止"),
            Some((ClauseKind::Rationale, "障害 #142 の再発防止".into()))
        );
        assert_eq!(parse_clause("**Verify**: `file \"a\" exists`").map(|x| x.0), Some(ClauseKind::Verify));
        assert_eq!(parse_clause("Given a logged-in user").map(|x| x.0), Some(ClauseKind::Given));
        assert_eq!(parse_clause("終了状態: 出荷済み, 取消"), Some((ClauseKind::Terminal, "出荷済み, 取消".into())));
        assert_eq!(parse_clause("金額は整数とする: 例外なし"), None);
        assert_eq!(parse_clause("Whenever possible"), None);
        assert_eq!(parse_clause("Otherwise: `reject`").map(|x| x.0), Some(ClauseKind::Otherwise));
        assert_eq!(parse_clause("それ以外: 無視する").map(|x| x.0), Some(ClauseKind::Otherwise));
        assert_eq!(parse_clause("Otherwise: return 404 and log it"), None);
    }
}
