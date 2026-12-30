//! The rule catalogue behind `rubicon explain`, `rubicon rules` and SARIF.

use crate::diag::{Lang, Severity};

pub struct Rule {
    pub code: &'static str,
    pub severity: Severity,
    pub title: (&'static str, &'static str),
    pub why: (&'static str, &'static str),
    pub bad: &'static str,
    pub good: &'static str,
}

impl Rule {
    pub fn title(&self, l: Lang) -> &'static str {
        l.t(self.title.0, self.title.1)
    }

    pub fn why(&self, l: Lang) -> &'static str {
        l.t(self.why.0, self.why.1)
    }
}

use Severity::*;

pub const RULES: &[Rule] = &[
    Rule {
        code: "RB0101",
        severity: Warning,
        title: ("Heading level skipped", "見出しレベルの飛び"),
        why: (
            "Sections define scope: which requirement a table belongs to, which glossary applies. A skipped level makes the tree ambiguous.",
            "セクションは表や要件の所属範囲を決めます。レベルが飛ぶと構造が曖昧になります。",
        ),
        bad: "## Fees\n#### Rules",
        good: "## Fees\n### Rules",
    },
    Rule {
        code: "RB0102",
        severity: Warning,
        title: ("Duplicate heading", "同名の見出し"),
        why: (
            "Two sections with the same title under one parent produce ambiguous links and ambiguous scope.",
            "同じ親の下に同名の見出しがあると、リンク先と所属範囲が曖昧になります。",
        ),
        bad: "## Limits\n...\n## Limits",
        good: "## Request limits\n...\n## Storage limits",
    },
    Rule {
        code: "RB0103",
        severity: Error,
        title: ("Broken internal link", "リンク切れ"),
        why: (
            "A link to a heading that does not exist points the reader nowhere.",
            "存在しない見出しへのリンクは読み手をどこへも導きません。",
        ),
        bad: "see [fees](#fee)",
        good: "see [fees](#fees)",
    },
    Rule {
        code: "RB0104",
        severity: Warning,
        title: ("Front matter problem", "front matter の問題"),
        why: (
            "Front matter configures the gate (spec name, tier, coverage). A typo silently changes nothing.",
            "front matter はゲート設定（spec 名・tier・カバレッジ）です。誤記は黙って無視されます。",
        ),
        bad: "tier: strict",
        good: "tier: critical",
    },
    Rule {
        code: "RB0201",
        severity: Error,
        title: ("Duplicate requirement id", "要件IDの重複"),
        why: (
            "An id must name exactly one obligation, or traces, tests and references become ambiguous.",
            "IDは1つの義務だけを指さなければ、トレース・テスト・参照が曖昧になります。",
        ),
        bad: "- **PAY-001** ...\n- **PAY-001** ...",
        good: "- **PAY-001** ...\n- **PAY-002** ...",
    },
    Rule {
        code: "RB0202",
        severity: Error,
        title: ("Reference to an undefined requirement", "未定義の要件への参照"),
        why: (
            "A dangling reference means a dependency was renamed or never written.",
            "参照先がないのは、依存先が改名されたか、書かれていないことを意味します。",
        ),
        bad: "Depends: PAY-009",
        good: "Depends: PAY-002",
    },
    Rule {
        code: "RB0203",
        severity: Warning,
        title: ("No normative keyword", "規範語がない"),
        why: (
            "Without MUST/SHOULD/MAY (しなければならない/すべきである/してもよい) readers disagree on whether the statement is mandatory.",
            "義務の強さを示す語がないと、必須かどうかの解釈が人によって分かれます。",
        ),
        bad: "- **PAY-001** 金額は整数で扱う。",
        good: "- **PAY-001** 金額は整数で扱わなければならない。",
    },
    Rule {
        code: "RB0204",
        severity: Warning,
        title: ("Normative statement without id", "IDのない規範文"),
        why: (
            "An obligation without an id cannot be traced to a test, referenced, or gated.",
            "IDのない義務はテストへの追跡・参照・ゲート化ができません。",
        ),
        bad: "Passwords MUST be hashed.",
        good: "- **SEC-004** Passwords MUST be hashed.",
    },
    Rule {
        code: "RB0205",
        severity: Warning,
        title: ("Compound requirement", "複合要件"),
        why: (
            "One id with several obligations passes or fails as a block; a partial implementation looks done.",
            "1つのIDに複数の義務があると一括でしか合否を出せず、部分的な実装でも完了に見えます。",
        ),
        bad: "- **A-1** ログを出力し、かつ通知しなければならない。監査ログも残すこと。",
        good: "- **A-1** ログを出力しなければならない。\n- **A-2** 通知しなければならない。",
    },
    Rule {
        code: "RB0206",
        severity: Note,
        title: ("Lowercase RFC 2119 keyword", "小文字の RFC 2119 キーワード"),
        why: (
            "RFC 8174: only UPPERCASE keywords carry normative meaning once a document uses them.",
            "RFC 8174 では大文字のキーワードだけが規範的意味を持ちます。",
        ),
        bad: "Clients must retry.",
        good: "Clients MUST retry.",
    },
    Rule {
        code: "RB0207",
        severity: Note,
        title: ("Inconsistent id format", "ID書式の不統一"),
        why: (
            "`PAY-1` next to `PAY-001` invites duplicates and breaks sorting.",
            "`PAY-1` と `PAY-001` が混在すると重複や並び順の崩れを招きます。",
        ),
        bad: "PAY-001, PAY-2",
        good: "PAY-001, PAY-002",
    },
    Rule {
        code: "RB0208",
        severity: Warning,
        title: ("Duplicate requirement text", "要件本文の重複"),
        why: (
            "Two ids for one obligation drift apart as one of them is edited.",
            "同じ義務に2つのIDがあると、片方だけ編集されて食い違っていきます。",
        ),
        bad: "- **A-1** X MUST hold.\n- **B-7** X MUST hold.",
        good: "- **A-1** X MUST hold.\n- **B-7** See A-1.",
    },
    Rule {
        code: "RB0209",
        severity: Note,
        title: ("Mandatory requirement not gated", "ゲートされていない必須要件"),
        why: (
            "Prose cannot fail a build. A MUST without a check, model or trace is a wish, not a gate.",
            "散文はビルドを落とせません。検査・モデル・トレースのない MUST は願望であってゲートではありません。",
        ),
        bad: "- **PAY-001** 金額は浮動小数点を使ってはならない。",
        good: "- **PAY-001** 金額は浮動小数点を使ってはならない。\n  - 検証: `files \"src/**/*.ts\" must not contain /parseFloat/`",
    },
    Rule {
        code: "RB0210",
        severity: Error,
        title: ("Contradictory requirements", "要件の矛盾"),
        why: (
            "The same predicate is required and forbidden; every implementation violates one of them.",
            "同じ述語が要求と禁止の両方を受けています。どんな実装もどちらかに違反します。",
        ),
        bad: "- **A-1** 平文でログに出力しなければならない。\n- **A-2** 平文でログに出力してはならない。",
        good: "Keep one, or make the conditions disjoint.",
    },
    Rule {
        code: "RB0211",
        severity: Warning,
        title: ("Verify clause without a snippet", "スニペットのない検証句"),
        why: (
            "A `Verify:` clause in prose is still prose. Write the check as meta-lang in backticks.",
            "散文の検証句は散文のままです。meta-lang の検査をバッククォートで書いてください。",
        ),
        bad: "- 検証: レビューで確認する",
        good: "- 検証: `files \"src/**\" must not contain /parseFloat/`",
    },
    Rule {
        code: "RB0213",
        severity: Error,
        title: ("Empty requirement", "本文のない要件"),
        why: ("An id with no statement obliges nothing.", "本文のないIDは何も義務づけません。"),
        bad: "- **PAY-003**",
        good: "- **PAY-003** 返金は元の決済手段に戻さなければならない。",
    },
    Rule {
        code: "RB0214",
        severity: Error,
        title: ("Invalid verification schedule", "無効な検証スケジュール"),
        why: (
            "`Schedule:` controls when a requirement's checks run (`always` in every CI/hook run, `heavy` with `--extended`, `manual` with `--full`). Unknown values break CI filtering.",
            "`スケジュール:` は検査の実行タイミング（常時 `always`・拡張 `heavy`・手動 `manual`）を制御します。未定義の値は CI フィルタを壊します。",
        ),
        bad: "- **PAY-001** Amounts MUST be integer yen.\n  - Schedule: nightly",
        good: "- **PAY-001** Amounts MUST be integer yen.\n  - Schedule: heavy",
    },
    Rule {
        code: "RB0215",
        severity: Error,
        title: ("Invalid proof target", "無効な証明ターゲット"),
        why: (
            "`Proof:` must specify a supported prover (`lean4`) and a shell-safe fully qualified theorem name (`Module.theorem`), so `rubicon gate` and `rubicon lock` can verify and hash the theorem statement safely.",
            "`証明:` には対応証明系（`lean4`）と安全な完全修飾定理名（`Module.theorem`）が必要です。これにより `rubicon gate` と `rubicon lock` が定理文を安全に検証・固定できます。",
        ),
        bad: "- **LOOP-001** The loop MUST terminate.\n  - Proof: `coq loop_terminates`",
        good: "- **LOOP-001** The loop MUST terminate.\n  - Proof: `lean4 Proofs.Termination.loop_terminates`",
    },
    Rule {
        code: "RB0216",
        severity: Warning,
        title: ("Invalid or unsafe lock glob", "無効または安全でないロックグロブ"),
        why: (
            "`Lock:` patterns are hashed into `rubicon.lock` to prevent agents from tampering with tests or contracts. Empty patterns or shell metacharacters are rejected.",
            "`ロック:` パターンは `rubicon.lock` にハッシュ固定され、エージェントによるテストや契約の改ざんを防ぎます。空パターンやシェルメタ文字は使用できません。",
        ),
        bad: "- **PAY-001** Amounts MUST be integer yen.\n  - Lock: `tests/*.rs; rm -rf /`",
        good: "- **PAY-001** Amounts MUST be integer yen.\n  - Lock: `tests/payments/**`",
    },
    Rule {
        code: "RB0301",
        severity: Warning,
        title: ("Vague term", "曖昧語"),
        why: (
            "`appropriately`, `適切に`, `速やかに` have no pass/fail criterion: two reviewers will judge differently, and so will two model runs.",
            "「適切に」「速やかに」には合否基準がなく、レビュアーごと・実行ごとに判定が変わります。",
        ),
        bad: "エラー時は適切にリトライしなければならない。",
        good: "エラー時は1秒間隔で最大3回リトライしなければならない。",
    },
    Rule {
        code: "RB0302",
        severity: Warning,
        title: ("Escape clause", "逃げ道表現"),
        why: (
            "`原則として`, `if possible` turn a MUST into a MAY without saying when.",
            "「原則として」「可能であれば」は、いつ例外なのかを書かずに MUST を MAY に変えます。",
        ),
        bad: "原則として24時間以内に返金する。",
        good: "返金は24時間以内に行わなければならない。ただし不正検知中の取引を除く。",
    },
    Rule {
        code: "RB0303",
        severity: Warning,
        title: ("Open-ended list", "閉じていない列挙"),
        why: (
            "`など`, `etc.` make completeness uncheckable: is the next value in or out?",
            "「など」「etc.」があると、次の値が含まれるのか判断できず網羅を検査できません。",
        ),
        bad: "カード、銀行振込などに対応する。",
        good: "カード・銀行振込・コンビニ払いに対応しなければならない。",
    },
    Rule {
        code: "RB0304",
        severity: Error,
        title: ("Unresolved placeholder", "未確定のプレースホルダ"),
        why: (
            "`TBD`, `未定` in a normative statement mean the gate would encode a guess.",
            "規範文の「TBD」「未定」は、ゲートが推測を固定することを意味します。",
        ),
        bad: "上限金額は未定。",
        good: "上限金額は100万円とする。",
    },
    Rule {
        code: "RB0305",
        severity: Warning,
        title: ("Ambiguous reference", "曖昧な指示語"),
        why: (
            "`それ`, `上記`, `the above` depend on where the sentence sits; moved or quoted alone it means something else.",
            "「それ」「上記」は文の位置に依存し、移動や引用で意味が変わります。",
        ),
        bad: "それを暗号化しなければならない。",
        good: "カード番号を暗号化しなければならない。",
    },
    Rule {
        code: "RB0306",
        severity: Warning,
        title: ("Subjective quality", "主観的な品質"),
        why: (
            "`使いやすい`, `user-friendly` cannot be tested. Name the observable criterion.",
            "「使いやすい」はテストできません。観測可能な基準にしてください。",
        ),
        bad: "画面は直感的でなければならない。",
        good: "初回利用者が3分以内に購入を完了できなければならない。",
    },
    Rule {
        code: "RB0307",
        severity: Warning,
        title: ("Speculative wording", "推量表現"),
        why: (
            "`かもしれない`, `probably` in a requirement leave the obligation undefined.",
            "要件の「かもしれない」は義務を未定義にします。",
        ),
        bad: "タイムアウトが発生する場合がある。",
        good: "応答が5秒を超えた場合、タイムアウトとしなければならない。",
    },
    Rule {
        code: "RB0308",
        severity: Warning,
        title: ("Double negative", "二重否定"),
        why: (
            "Double negatives invert easily when read quickly.",
            "二重否定は流し読みで意味が反転しやすくなります。",
        ),
        bad: "送信できないわけではない。",
        good: "送信してもよい。",
    },
    Rule {
        code: "RB0401",
        severity: Warning,
        title: ("Term defined twice", "用語の二重定義"),
        why: (
            "Two definitions for one term mean two meanings.",
            "1つの用語に2つの定義があれば、意味も2つあります。",
        ),
        bad: "| 会員 | 有料登録者 |\n| 会員 | 登録者全員 |",
        good: "One definition per term.",
    },
    Rule {
        code: "RB0402",
        severity: Note,
        title: ("Unused term", "未使用の用語"),
        why: (
            "A defined term never used is dead weight or a sign the text uses a synonym instead.",
            "使われない定義は不要か、本文が別の言い方をしている兆候です。",
        ),
        bad: "Glossary defines `Merchant`, text says `seller`.",
        good: "Use `Merchant` in the text.",
    },
    Rule {
        code: "RB0403",
        severity: Warning,
        title: ("Inconsistent notation (表記ゆれ)", "表記ゆれ"),
        why: (
            "`ユーザー` and `ユーザ` look like two entities to a reader and to search.",
            "「ユーザー」と「ユーザ」は読み手にも検索にも別物に見えます。",
        ),
        bad: "ユーザーは… ユーザが…",
        good: "ユーザーは… ユーザーが…",
    },
    Rule {
        code: "RB0404",
        severity: Note,
        title: ("Quoted term not in glossary", "用語集にない用語"),
        why: (
            "A term set off in 「」 is being used as a defined term.",
            "「」で強調された語は定義語として使われています。",
        ),
        bad: "「確定済み」の注文は…",
        good: "Add 確定済み to the glossary.",
    },
    Rule {
        code: "RB0501",
        severity: Error,
        title: ("Decision table not exhaustive", "判定表の網羅漏れ"),
        why: (
            "meta-lang proved an input that no row covers. The implementation will do something the spec never decided.",
            "どの行にも当てはまらない入力を meta-lang が見つけました。仕様が決めていない挙動を実装が勝手に決めることになります。",
        ),
        bad: "| plan | amount | → | fee |\n| Free | 0..=999 | → | 0 |",
        good: "add rows until every input is covered",
    },
    Rule {
        code: "RB0502",
        severity: Error,
        title: ("Decision table rows conflict", "判定表の行の衝突"),
        why: (
            "Two rows match the same input with different outcomes; which one wins is undefined.",
            "2つの行が同じ入力に当てはまり結果が違います。どちらが優先かは未定義です。",
        ),
        bad: "| Free | 0..=50 | → | 0 |\n| Free | 40..=100 | → | 5 |",
        good: "| Free | 0..=39 | → | 0 |\n| Free | 40..=100 | → | 5 |",
    },
    Rule {
        code: "RB0503",
        severity: Error,
        title: ("Dead decision row", "決して適用されない行"),
        why: (
            "A row shadowed by earlier rows never applies: it documents a rule that does not exist.",
            "前の行に隠されて決して適用されない行は、存在しない規則を記述しています。",
        ),
        bad: "first_match with `| _ | → | 0 |` above `| Pro | → | 5 |`",
        good: "move the catch-all row to the end",
    },
    Rule {
        code: "RB0504",
        severity: Error,
        title: ("Decision output out of type", "判定表の出力が型の範囲外"),
        why: (
            "An output violates its declared type (for example a negative fee).",
            "出力が宣言された型に違反しています（負の手数料など）。",
        ),
        bad: "fee: Cents (>= 0) with a row `-50`",
        good: "fix the row or the type",
    },
    Rule {
        code: "RB0505",
        severity: Error,
        title: ("Invalid table cell", "不正なセル"),
        why: (
            "The cell cannot be read as a value, range, alternative or wildcard.",
            "セルを値・範囲・選択肢・ワイルドカードとして読めません。",
        ),
        bad: "| 1.5% |",
        good: "| 150 | (basis points)",
    },
    Rule {
        code: "RB0506",
        severity: Error,
        title: ("Column type mismatch", "列の型の不一致"),
        why: (
            "A column mixes kinds of values, or uses a value its declared type does not have.",
            "列に異なる種類の値が混在しているか、宣言された型にない値が使われています。",
        ),
        bad: "| Free | 10 | ○ |",
        good: "one kind of value per column",
    },
    Rule {
        code: "RB0507",
        severity: Note,
        title: ("Domain inferred from the table", "表から推定した定義域"),
        why: (
            "Completeness is only as good as the domain. Values never written in any row cannot be reported as missing unless the type is declared.",
            "網羅性は定義域しだいです。型を宣言しない限り、どの行にも書かれていない値の漏れは検出できません。",
        ),
        bad: "plan column with only Free and Pro rows",
        good: "## Types\n- Plan: Free | Pro | Team",
    },
    Rule {
        code: "RB0508",
        severity: Error,
        title: ("Requirement contradicts the decision table", "要件と判定表の矛盾"),
        why: (
            "A requirement bounds a value (`fee MUST be at most 40`) and a row of the table outputs one outside the bound. Reported as a note when the row computes its output or only one side states a unit, so that nothing can be decided.",
            "要件が値の範囲を定めているのに（「手数料は最大40とする」）、範囲外の値を出力する行があります。出力が式の場合や、単位が片方にしか書かれていない場合は判定できないため、note として報告します。",
        ),
        bad: "fee MUST be at most 40. / | Free | >= 1000 | → | 50 |",
        good: "correct the row or the bound",
    },
    Rule {
        code: "RB0509",
        severity: Warning,
        title: ("Units disagree in a column", "列内の単位の不一致"),
        why: (
            "`1000円` next to `10万` or `ms` next to `s` compares numbers in different units.",
            "単位の異なる数値を比較することになります。",
        ),
        bad: "| 500ms | 2s |",
        good: "| 500 | 2000 | (ms)",
    },
    Rule {
        code: "RB0601",
        severity: Error,
        title: ("Nondeterministic transition", "遷移の非決定性"),
        why: (
            "The same state and event lead to different states without a distinguishing condition.",
            "同じ状態とイベントから、区別する条件なしに異なる状態へ遷移します。",
        ),
        bad: "| 申請中 | 承認 | 承認済み |\n| 申請中 | 承認 | 差戻し |",
        good: "add a condition column",
    },
    Rule {
        code: "RB0602",
        severity: Error,
        title: ("Unreachable state", "到達不能な状態"),
        why: (
            "meta-lang explored every path from the initial state and never reached it.",
            "meta-lang が初期状態からの全経路を探索しても到達しませんでした。",
        ),
        bad: "a state with no incoming transition",
        good: "add the missing transition or delete the state",
    },
    Rule {
        code: "RB0603",
        severity: Error,
        title: ("Dead-end state", "行き止まりの状態"),
        why: (
            "A reachable state that is not terminal and has no way out: the process gets stuck there.",
            "終了状態ではないのに出口のない状態です。処理がそこで止まります。",
        ),
        bad: "支払待ち with no outgoing transition",
        good: "add `期限切れ` or declare it terminal",
    },
    Rule {
        code: "RB0604",
        severity: Warning,
        title: ("Initial state", "初期状態"),
        why: (
            "The initial state is unknown or not one of the states.",
            "初期状態が不明か、状態の一覧にありません。",
        ),
        bad: "初期状態: 下書",
        good: "初期状態: 下書き",
    },
    Rule {
        code: "RB0605",
        severity: Error,
        title: ("Requirement contradicts the state machine", "要件と状態遷移の矛盾"),
        why: (
            "A requirement says that one state must not become another, and the transitions lead there. Every path counts, not only a single step; write `directly` to forbid only the single step. Reported as a note when the only path depends on conditions.",
            "ある状態から別の状態になってはならないと書かれているのに、遷移をたどると到達できます。1回の遷移だけでなく、途中の状態を経由する経路も対象です。1回の遷移だけを禁じる場合は「直接」と書いてください。条件つきの遷移を通らないと到達できない場合は、note として報告します。",
        ),
        bad: "A Cancelled order MUST NOT become Shipped. / Cancelled --reopen--> Waiting --pay--> Paid --ship--> Shipped",
        good: "remove a transition on the path, or: A Cancelled order MUST NOT directly become Shipped.",
    },
    Rule {
        code: "RB0606",
        severity: Warning,
        title: ("Terminal state with outgoing transition", "終了状態からの遷移"),
        why: (
            "A state declared terminal should not be left.",
            "終了状態として宣言した状態から遷移が出ています。",
        ),
        bad: "終了状態: 完了 and `| 完了 | 再開 | 処理中 |`",
        good: "remove the declaration or the row",
    },
    Rule {
        code: "RB0607",
        severity: Error,
        title: ("Unknown terminal state", "不明な終了状態"),
        why: (
            "The declared terminal state does not appear in any transition.",
            "宣言した終了状態がどの遷移にも出てきません。",
        ),
        bad: "終了状態: 完了済",
        good: "終了状態: 完了",
    },
    Rule {
        code: "RB0608",
        severity: Note,
        title: ("Event with no defined behavior", "動作が未定義のイベント"),
        why: (
            "An event can arrive in a state that has no transition for it, and the spec does not say what happens then. Terminal states are not listed.",
            "ある状態で起こりうるイベントに対する遷移がなく、そのときの動作が書かれていません。終了状態は対象外です。",
        ),
        bad: "`pay` arrives while the order is still a Draft",
        good: "Otherwise: reject",
    },
    Rule {
        code: "RB0701",
        severity: Error,
        title: ("Contradictory numeric constraints", "数値制約の矛盾"),
        why: (
            "No value satisfies all bounds stated for the subject.",
            "対象に対して述べられた範囲をすべて満たす値がありません。",
        ),
        bad: "パスワードは8文字以上… パスワードは6文字以下…",
        good: "make the bounds intersect",
    },
    Rule {
        code: "RB0702",
        severity: Warning,
        title: ("Incompatible units", "単位系の不一致"),
        why: (
            "Constraints on one subject use units that cannot be compared (e.g. 件 and 秒).",
            "同じ対象の制約が比較できない単位を使っています。",
        ),
        bad: "上限は100件… 上限は30秒…",
        good: "name the two subjects differently",
    },
    Rule {
        code: "RB0801",
        severity: Error,
        title: ("Scenario without outcome", "期待結果のないシナリオ"),
        why: ("A scenario with no Then cannot fail.", "Then のないシナリオは失敗し得ません。"),
        bad: "- Given ...\n- When ...",
        good: "- Then ...",
    },
    Rule {
        code: "RB0802",
        severity: Warning,
        title: ("Scenario without action", "操作のないシナリオ"),
        why: (
            "Without When it is unclear what triggers the outcome.",
            "When がないと、何が結果を引き起こすのか不明です。",
        ),
        bad: "- Given ...\n- Then ...",
        good: "- When ...",
    },
    Rule {
        code: "RB0803",
        severity: Error,
        title: ("Scenario Outline without Examples", "Examples のないシナリオアウトライン"),
        why: (
            "A Scenario Outline is a template that compiles to zero tests unless it has an Examples table with at least one data row.",
            "シナリオアウトラインはテンプレートであり、1行以上のデータを持つ Examples（例）表がなければテストが1件も生成されません。",
        ),
        bad: "### Scenario Outline: Fee\n- Given <plan>\n- When charging <amount>\n- Then fee is <fee>",
        good: "#### Examples:\n| plan | amount | fee |\n| Free | 500 | 0 |",
    },
    Rule {
        code: "RB0804",
        severity: Error,
        title: ("Scenario Outline placeholder mismatch", "シナリオアウトラインのプレースホルダ不一致"),
        why: (
            "Every `<placeholder>` in a Scenario Outline must match a column in its Examples table, and unused columns invite stale test data.",
            "シナリオアウトライン内のすべての `<プレースホルダ>` は Examples 表の列と一致する必要があり、未使用列は古いデータが残る原因になります。",
        ),
        bad: "When charging <amt> yen  (Examples header: `amount`)",
        good: "When charging <amount> yen  (Examples header: `amount`)",
    },
    Rule {
        code: "RB0805",
        severity: Warning,
        title: ("Duplicate scenario name or malformed tag", "シナリオ名の重複または不正なタグ"),
        why: (
            "Duplicate scenario names make test reports ambiguous; malformed `@tags` fail tag-expression filtering.",
            "同名のシナリオはテスト結果を曖昧にし、不正な `@タグ` はタグ式による絞り込みを壊します。",
        ),
        bad: "Scenario: Checkout\n...\nScenario: Checkout",
        good: "Give each scenario a unique name and valid `@tag` tokens.",
    },
    Rule {
        code: "RB0806",
        severity: Error,
        title: ("Example contradicts formal model", "例が形式モデルと矛盾"),
        why: (
            "A concrete row in a Gherkin Examples table disagrees with the spec's own decision table or state machine. The prose examples and the formal contract have drifted apart.",
            "Gherkin の Examples 表にある具体例が、同じ仕様書内の判定表または状態遷移と矛盾しています。例と形式契約が食い違っています。",
        ),
        bad: "Decision table says `(Free, 1000) → 50`, Examples says `| Free | 1000 | 0 |`",
        good: "Align the Examples row with the decision table (or tag negative cases `@negative`).",
    },
    Rule {
        code: "RB0807",
        severity: Error,
        title: ("Example value outside declared domain", "例の値が宣言された定義域外"),
        why: (
            "A positive example uses an enum value or integer outside the declared type domain.",
            "正常系の例に、宣言された列挙型や整数範囲の外にある値が使われています。",
        ),
        bad: "Plan: Free | Pro | Team, Examples row `| Enterprise | 500 | 0 |`",
        good: "Use a declared value, or tag the negative test case `@negative`.",
    },
    Rule {
        code: "RB0808",
        severity: Error,
        title: ("Gherkin syntax error", "Gherkin 構文エラー"),
        why: (
            "The embedded Gherkin block, `.feature` file, or Markdown-with-Gherkin structure has invalid syntax (unknown `# language:`, ragged table, unclosed DocString, misplaced Background or Examples).",
            "埋め込み Gherkin・`.feature`・Markdown-with-Gherkin に構文エラーがあります（不明な `# language:`、列数不一致の表、閉じない DocString、位置不正の Background / Examples 等）。",
        ),
        bad: "# language: unknown\nFeature: Broken",
        good: "# language: en\nFeature: Valid",
    },
    Rule {
        code: "RB0901",
        severity: Error,
        title: ("Embedded meta-lang error", "埋め込み meta-lang のエラー"),
        why: (
            "A check written in the Markdown does not compile.",
            "Markdown に書いた検査がコンパイルできません。",
        ),
        bad: "`files \"src/**\" must not contian /x/`",
        good: "`files \"src/**\" must not contain /x/`",
    },
    Rule {
        code: "RB0902",
        severity: Warning,
        title: ("meta-lang warning", "meta-lang の警告"),
        why: (
            "The meta-lang compiler flagged something suspicious.",
            "meta-lang コンパイラが疑わしい点を指摘しました。",
        ),
        bad: "",
        good: "",
    },
    Rule {
        code: "RB0903",
        severity: Error,
        title: ("Formal model error", "形式モデルのエラー"),
        why: (
            "meta-lang rejected the model generated from the Markdown.",
            "Markdown から生成したモデルを meta-lang が拒否しました。",
        ),
        bad: "",
        good: "",
    },
    Rule {
        code: "RB1001",
        severity: Error,
        title: ("Coverage below minimum", "カバレッジ不足"),
        why: (
            "Too few normative statements are backed by a deterministic check. Raise the bar over time (ratchet).",
            "決定論的な検査で裏付けられた規範文が少なすぎます。下限は段階的に引き上げてください。",
        ),
        bad: "coverage: 80 with 50% gated",
        good: "add checks, models or traces",
    },
    Rule {
        code: "RB1002",
        severity: Error,
        title: ("Generated gate out of date", "生成ゲートが古い"),
        why: (
            "The committed .meta no longer matches the Markdown it was generated from.",
            "コミットされた .meta が元の Markdown と一致していません。",
        ),
        bad: "",
        good: "run `rubicon build`",
    },
];

/// The rule catalogue as Markdown; `docs/rules.md` is this output, and a
/// test keeps the two in step.
pub fn catalogue_markdown() -> String {
    let mut out = String::from(
        "# Rules\n\n<!-- Generated by `rubicon explain --markdown`. Do not edit by hand. -->\n\n\
         Every finding has a stable code. `rubicon explain <CODE>` prints the same text in the terminal \
         (`--lang ja` for Japanese). Silence a finding on one line with `<!-- rubicon-disable-next-line CODE -->`, \
         or for the whole file with `disable: [CODE]` in the front matter.\n\n\
         | Code | Severity | Rule | ルール |\n|---|---|---|---|\n",
    );
    for r in RULES {
        out.push_str(&format!(
            "| [{c}](#{l}) | {s} | {en} | {ja} |\n",
            c = r.code,
            l = r.code.to_lowercase(),
            s = r.severity.label(),
            en = r.title.0,
            ja = r.title.1
        ));
    }
    let fence = |s: &str| format!("```markdown\n{s}\n```\n");
    for r in RULES {
        out.push_str(&format!(
            "\n## {}\n\n**{}** · {} · {}\n\n{}\n\n{}\n",
            r.code,
            r.title.0,
            r.title.1,
            r.severity.label(),
            r.why.0,
            r.why.1
        ));
        if !r.bad.is_empty() {
            out.push_str("\nFlagged:\n\n");
            out.push_str(&fence(r.bad));
        }
        if !r.good.is_empty() {
            out.push_str("\nInstead:\n\n");
            out.push_str(&fence(r.good));
        }
    }
    out
}

pub fn find(code: &str) -> Option<&'static Rule> {
    let c = code.to_uppercase();
    RULES.iter().find(|r| r.code == c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_unique_and_sorted() {
        let mut prev = "";
        for r in RULES {
            assert!(r.code > prev, "{} after {}", r.code, prev);
            prev = r.code;
        }
    }
}
