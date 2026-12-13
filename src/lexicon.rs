//! The deterministic vocabulary of specification prose, in Japanese and
//! English: normative keywords (RFC 2119/8174 and their Japanese equivalents)
//! and the words that make a requirement untestable.

use regex::Regex;
use serde::Serialize;
use std::sync::OnceLock;

/// Normative strength of a statement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Strength {
    Must,
    MustNot,
    Should,
    ShouldNot,
    May,
}

impl Strength {
    pub fn is_negative(self) -> bool {
        matches!(self, Strength::MustNot | Strength::ShouldNot)
    }

    pub fn is_mandatory(self) -> bool {
        matches!(self, Strength::Must | Strength::MustNot)
    }

    pub fn keyword(self) -> &'static str {
        match self {
            Strength::Must => "MUST",
            Strength::MustNot => "MUST NOT",
            Strength::Should => "SHOULD",
            Strength::ShouldNot => "SHOULD NOT",
            Strength::May => "MAY",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Modal {
    pub strength: Strength,
    /// The matched text.
    pub text: String,
    /// Byte offset in the analysed string.
    pub start: usize,
    pub end: usize,
    /// English keyword written in RFC 8174 uppercase.
    pub rfc_upper: bool,
    pub english: bool,
}

struct ModalPattern {
    strength: Strength,
    re: Regex,
    english: bool,
}

fn modal_patterns() -> &'static [ModalPattern] {
    static P: OnceLock<Vec<ModalPattern>> = OnceLock::new();
    P.get_or_init(|| {
        let ja = |s: Strength, p: &str| ModalPattern {
            strength: s,
            re: Regex::new(p).unwrap(),
            english: false,
        };
        let en = |s: Strength, p: &str| ModalPattern {
            strength: s,
            re: Regex::new(p).unwrap(),
            english: true,
        };
        use Strength::*;
        // Order matters: negative and longer forms first; overlapping matches
        // of later patterns are discarded.
        vec![
            ja(MustNot, r"ないようにしなければならない|ないようにすること|ないようにする(?:もの)?とする|てはならない|ではならない|てはいけない|ではいけない|てはならぬ|禁止する|禁止とする|禁止である|を禁ずる|ないものとする|不可とする|不可である|ないこと[。．.]?$"),
            ja(ShouldNot, r"べきでない|べきではない|ないことが望ましい|ない方が(?:よい|良い)|ないほうが(?:よい|良い)|避けるべき|推奨しない|推奨されない|非推奨"),
            ja(Must, r"なければならない|なくてはならない|ねばならない|なければいけない|なくてはいけない|必須とする|必須である|義務とする|義務を負う|ものとする|とする[。．.]?$|こと[。．.]?$"),
            ja(Should, r"べきである|べきだ|べき[。．.]?$|すべき|ことが望ましい|のが望ましい|が望ましい|推奨する|推奨される"),
            ja(May, r"てもよい|ても良い|てもかまわない|ても構わない|ことができる|ことが出来る|任意とする|任意である|差し支えない|ことを許可する|ことを許容する"),
            en(MustNot, r"\b(?:MUST NOT|SHALL NOT|(?i:must not|mustn't|shall not|shan't|is not allowed to|are not allowed to|is prohibited from|are prohibited from))\b"),
            en(ShouldNot, r"\b(?:SHOULD NOT|NOT RECOMMENDED|(?i:should not|shouldn't))\b"),
            en(Must, r"\b(?:MUST|SHALL|REQUIRED|(?i:must|shall|is required to|are required to|has to|have to|needs to|need to))\b"),
            en(Should, r"\b(?:SHOULD|RECOMMENDED|(?i:should))\b"),
            en(May, r"\b(?:MAY|OPTIONAL)\b"),
        ]
    })
}

/// Find every normative keyword in one sentence, without overlaps.
pub fn find_modals(sentence: &str) -> Vec<Modal> {
    let mut found: Vec<Modal> = Vec::new();
    let trimmed = sentence.trim_end();
    for p in modal_patterns() {
        for m in p.re.find_iter(trimmed) {
            if found.iter().any(|f| m.start() < f.end && f.start < m.end()) {
                continue;
            }
            let text = m.as_str().to_string();
            let rfc_upper = p.english && text.chars().all(|c| c.is_ascii_uppercase() || c == ' ' || c == '\'');
            found.push(Modal {
                strength: p.strength,
                text,
                start: m.start(),
                end: m.end(),
                rfc_upper,
                english: p.english,
            });
        }
    }
    found.sort_by_key(|m| m.start);
    found
}

/// The single strength of a statement: the first modal of its first
/// normative sentence.
pub fn strength_of(text: &str) -> Option<(Strength, Modal)> {
    for (_, s) in crate::text::sentences(text) {
        if let Some(m) = find_modals(s).into_iter().next() {
            return Some((m.strength, m));
        }
    }
    None
}

/// Categories of untestable language.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weasel {
    Vague,
    Loophole,
    OpenEnded,
    Placeholder,
    Reference,
    Subjective,
    Speculative,
    DoubleNegative,
}

impl Weasel {
    pub fn code(self) -> &'static str {
        match self {
            Weasel::Vague => "RB0301",
            Weasel::Loophole => "RB0302",
            Weasel::OpenEnded => "RB0303",
            Weasel::Placeholder => "RB0304",
            Weasel::Reference => "RB0305",
            Weasel::Subjective => "RB0306",
            Weasel::Speculative => "RB0307",
            Weasel::DoubleNegative => "RB0308",
        }
    }
}

#[derive(Clone, Debug)]
pub struct WeaselHit {
    pub kind: Weasel,
    pub text: String,
    pub start: usize,
}

struct WeaselPattern {
    kind: Weasel,
    re: Regex,
}

fn weasel_patterns() -> &'static [WeaselPattern] {
    static P: OnceLock<Vec<WeaselPattern>> = OnceLock::new();
    P.get_or_init(|| {
        let w = |kind: Weasel, p: &str| WeaselPattern {
            kind,
            re: Regex::new(p).unwrap(),
        };
        use Weasel::*;
        vec![
            // Japanese
            w(Placeholder, r"TBD|TBA|TBC|TODO|FIXME|XXX|未定|要確認|要検討|検討中|調整中|仮置き|仮決め|（仮）|\(仮\)|別途定める|別途検討|追って定める|後で決める|？？|\?\?"),
            w(Loophole, r"原則として|原則的に|基本的には|基本的に|通常は|一般的には|一般的に|可能であれば|可能なら|できれば|出来れば|場合によっては|状況に応じて|特段の事情がない限り|特に問題がなければ|必要があれば|やむを得ない場合"),
            w(Vague, r"適切に|適切な|適宜|必要に応じて|十分な|十分に|充分な|充分に|迅速に|迅速な|速やかに|すみやかに|なるべく|できるだけ|出来るだけ|可能な限り|ある程度|それなりに|しばらく|一定期間|一定の|大量の|多数の|少数の|多くの|若干の|若干|頻繁に|時々|適度な|適度に|妥当な|相当数|高速に|高速な|高速化|低速な|軽量な|大規模な|小規模な|最小限|最大限|最適な|最適に|最適化|効率的な|効率的に|柔軟な|柔軟に|すぐに|直ちに|定期的に|随時|ほぼ|およそ|程度"),
            w(OpenEnded, r"などの|などを|などが|などに|などは|など[、。]|など$|等々|その他の|その他|ほか多数"),
            w(Subjective, r"使いやすい|使い易い|わかりやすい|分かりやすい|見やすい|直感的な|直感的に|シンプルな|簡単に|簡単な|容易に|容易な|快適な|快適に|親切な|ユーザーフレンドリー|美しい|きれいな|綺麗な|自然な|スムーズな|スムーズに|シームレスな|シームレスに|モダンな|高品質な|高品質|堅牢な|高性能な|高性能"),
            w(Speculative, r"かもしれない|と思われる|と考えられる|はずである|はずだ|のはず|おそらく|恐らく|たぶん|多分|可能性がある|場合がある|こともある"),
            w(DoubleNegative, r"ないことはない|ないわけではない|なくはない|ないとは限らない|ないでもない"),
            w(Reference, r"上記の|上記|前述の|前述|前記の|前記|後述の|後述|同上|同様に"),
            // English
            w(Placeholder, r"\b(?i:to be determined|to be defined|to be decided|placeholder)\b|\?\?\?"),
            w(Loophole, r"\b(?i:if possible|where possible|when possible|if feasible|where feasible|if practical|as far as possible|as much as possible|to the extent possible|if necessary|where necessary|when necessary|in principle|unless otherwise noted|best effort|ideally)\b"),
            w(Vague, r"\b(?i:appropriate|appropriately|adequate|adequately|sufficient|sufficiently|reasonable|reasonably|as needed|as required|as appropriate|as soon as possible|asap|quickly|promptly|timely|in a timely manner|fast|efficient|efficiently|optimal|optimally|optimi[sz]e[sd]?|minimi[sz]e[sd]?|maximi[sz]e[sd]?|numerous|various|several|significant|significantly|substantial|substantially|approximately|roughly|nearly|almost|frequently|periodically|regularly|occasionally|often|rarely|normally|typically|usually|generally|lightweight|scalable|flexible|robust)\b"),
            w(OpenEnded, r"\b(?i:etc\.?|and so on|and so forth|including but not limited to|among others|and/or|or similar|and more)(?:\b|$)"),
            w(Subjective, r"\b(?i:user-friendly|user friendly|easy|easily|intuitive|intuitively|convenient|conveniently|nice|beautiful|modern|elegant|seamless|seamlessly|smooth|smoothly|high-quality|state-of-the-art|simple|simply)\b"),
            w(Speculative, r"\b(?i:might|possibly|probably|perhaps|maybe|likely|presumably|supposed to)\b"),
            w(DoubleNegative, r"\b(?i:not un[a-z]+|never not|not impossible|not insignificant)\b"),
            w(Reference, r"\b(?i:the above|above-mentioned|aforementioned|the former|the latter|same as above)\b|^It\b|\bthey\b"),
        ]
    })
}

/// Japanese demonstratives that refer to something outside the sentence.
/// `それぞれ` ("each") and `それ以外` ("otherwise") are not references.
fn demonstratives(s: &str, out: &mut Vec<WeaselHit>) {
    const HEADS: [&str; 3] = ["それ", "これ", "あれ"];
    const NOT_REF: [&str; 14] = [
        "ぞれ",
        "以外",
        "以上",
        "以下",
        "以降",
        "以前",
        "まで",
        "から",
        "に対し",
        "に応じ",
        "ら",
        "により",
        "に伴",
        "と同時",
    ];
    for h in HEADS {
        let mut from = 0;
        while let Some(pos) = s[from..].find(h) {
            let at = from + pos;
            let after = &s[at + h.len()..];
            let prev = s[..at].chars().next_back();
            // `これ` inside a word such as `こそれ` is unlikely; require a
            // non-hiragana character (or start) before it.
            let standalone = prev.is_none_or(|c| !crate::text::is_hiragana(c));
            if standalone && !NOT_REF.iter().any(|n| after.starts_with(n)) {
                out.push(WeaselHit {
                    kind: Weasel::Reference,
                    text: h.to_string(),
                    start: at,
                });
            }
            from = at + h.len();
        }
    }
}

/// `等` as "etc." but not inside `等しい`, `平等`, `同等`, `上等`, `等級`.
fn open_ended_to(s: &str, out: &mut Vec<WeaselHit>) {
    for (at, _) in s.match_indices('等') {
        let prev = s[..at].chars().next_back();
        let next = s[at + '等'.len_utf8()..].chars().next();
        let bad_prev = matches!(
            prev,
            Some('平' | '同' | '上' | '対' | '均' | '高' | '初' | '中' | '劣' | '優' | '特' | '一' | '二' | '三' | '何' | '彼' | '我')
        );
        let bad_next = matches!(
            next,
            Some('し' | '級' | '価' | '号' | '分' | '間' | '式' | '比' | '倍' | '辺' | '圧' | '温' | '速' | '高')
        );
        let prev_ok = prev.is_some_and(|c| crate::text::is_kanji(c) || crate::text::is_katakana(c) || c.is_alphanumeric() || c == '）' || c == ')');
        if prev_ok && !bad_prev && !bad_next && !s[at..].starts_with("等々") {
            out.push(WeaselHit {
                kind: Weasel::OpenEnded,
                text: "等".to_string(),
                start: at,
            });
        }
    }
}

/// Every untestable phrase in `s`, in order, without overlaps.
pub fn find_weasels(s: &str) -> Vec<WeaselHit> {
    let mut hits: Vec<WeaselHit> = Vec::new();
    for p in weasel_patterns() {
        for m in p.re.find_iter(s) {
            if hits.iter().any(|h| m.start() < h.start + h.text.len() && h.start < m.end()) {
                continue;
            }
            let mut text = m.as_str().to_string();
            // Highlight the word, not the particle after it (`などに` → `など`).
            if p.kind == Weasel::OpenEnded {
                for w in ["など", "その他"] {
                    if text.starts_with(w) {
                        text = w.to_string();
                    }
                }
            }
            hits.push(WeaselHit {
                kind: p.kind,
                text,
                start: m.start(),
            });
        }
    }
    let mut extra = Vec::new();
    demonstratives(s, &mut extra);
    open_ended_to(s, &mut extra);
    for e in extra {
        if !hits.iter().any(|h| e.start < h.start + h.text.len() && h.start < e.start + e.text.len()) {
            hits.push(e);
        }
    }
    hits.sort_by_key(|h| h.start);
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strengths(s: &str) -> Vec<Strength> {
        find_modals(s).into_iter().map(|m| m.strength).collect()
    }

    #[test]
    fn japanese_modals() {
        use Strength::*;
        assert_eq!(strengths("金額は整数で扱わなければならない。"), vec![Must]);
        assert_eq!(strengths("浮動小数点を使ってはならない。"), vec![MustNot]);
        assert_eq!(strengths("ログを出力しないこと。"), vec![MustNot]);
        assert_eq!(strengths("ログを出力すること。"), vec![Must]);
        assert_eq!(strengths("タイムアウトは30秒とする。"), vec![Must]);
        assert_eq!(strengths("キャッシュすることが望ましい。"), vec![Should]);
        assert_eq!(strengths("再送してもよい。"), vec![May]);
        assert_eq!(strengths("管理者は削除することができる。"), vec![May]);
        assert_eq!(strengths("平文で保存しないようにしなければならない。"), vec![MustNot]);
        assert!(strengths("これは説明文です。").is_empty());
    }

    #[test]
    fn english_modals() {
        use Strength::*;
        assert_eq!(strengths("The API MUST NOT log secrets."), vec![MustNot]);
        assert_eq!(strengths("Clients SHOULD retry."), vec![Should]);
        assert_eq!(strengths("Clients may retry."), Vec::<Strength>::new());
        assert_eq!(strengths("Clients MAY retry."), vec![May]);
        let m = &find_modals("The server must respond.")[0];
        assert!(!m.rfc_upper);
        assert_eq!(m.strength, Must);
    }

    #[test]
    fn weasels() {
        let kinds = |s: &str| -> Vec<Weasel> { find_weasels(s).into_iter().map(|h| h.kind).collect() };
        assert_eq!(kinds("エラー時は適切にリトライする。"), vec![Weasel::Vague]);
        assert_eq!(kinds("原則として24時間以内に返金する。"), vec![Weasel::Loophole]);
        assert_eq!(kinds("カード、銀行振込などに対応する。"), vec![Weasel::OpenEnded]);
        assert_eq!(kinds("上限は未定。"), vec![Weasel::Placeholder]);
        assert_eq!(kinds("それを保存する。"), vec![Weasel::Reference]);
        assert!(kinds("それぞれの値を保存する。").is_empty());
        assert!(kinds("値が等しいこと。").is_empty());
        assert_eq!(kinds("画像等を添付できる。"), vec![Weasel::OpenEnded]);
        assert_eq!(kinds("The UI MUST be user-friendly and fast."), vec![Weasel::Subjective, Weasel::Vague]);
        assert_eq!(kinds("Retry if possible, etc."), vec![Weasel::Loophole, Weasel::OpenEnded]);
    }
}
