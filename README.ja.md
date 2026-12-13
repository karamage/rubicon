# rubicon

rubicon は、普段書いている Markdown の仕様書を読み、論理構造を検査して、構造化された1次データに変換します。さらにその仕様を [meta-lang](https://github.com/karamage/meta-lang) の Quality Gate にコンパイルします。判定表と状態遷移は、コードを書く前に証明されます。仕様に反するコードは CI で止まります。

[English README](README.md) · [ルール一覧](docs/rules.md) · [仕様の書き方](docs/writing-specs.md) · [IR スキーマ](docs/ir-schema.json)

![普通の Markdown 仕様から、判定表の漏れ・行の重なり・数値の矛盾・行き止まり状態を見つけた rubicon の出力](docs/demo-ja.svg)

上の仕様書は、ID 付きの箇条書きと表を並べただけの普通の Markdown です。テストは1行も書いておらず、LLM も使っていません。それでも rubicon は次の4つを見つけました。

- 割引率の表に「チーム」プランの行がない
- 契約月数がちょうど 12 のとき、2つの行が別々の割引率を返す
- 「12文字以上」と「8文字以下」を両方満たすパスワードは存在しない
- 契約が「停止中」に入ると二度と抜け出せない（そこに至る経路つき）

## なぜ作ったか

AI 駆動開発では、非決定的な工程が掛け算で連なります。AI が md の仕様を読み、設計し、実装し、別の AI がレビューする。各工程が9割正しくても、5工程つなげば全体で正しいのは59%です。必要なのはプロンプトの改善ではなく、掛け算の鎖を断ち切り、出口を決定的な Quality Gate で閉じることです。背景は[この記事](https://zenn.dev/karamage/articles/b43b54961559ea)にまとめています。

鎖の最初の輪は仕様書そのものです。仕様が曖昧だったり矛盾していたり、ケースが抜けていたりすると、後ろの工程はすべてその穴を引き継ぎます。仕様が決めていないことは、レビューでは見つかりません。rubicon はこの最初の輪を検査できるものに変えます。

| | 散文の仕様 | rubicon |
|---|---|---|
| 「適切にリトライする」 | 読む人ごとに回数が変わる | `RB0301` 曖昧語として指摘し、数値で書くよう促す |
| ケースが抜けた判定表 | 実装者が勝手に決める | `RB0501` 抜けている入力を具体的に示す |
| 互いに矛盾する要件 | 本番で発覚する | `RB0210` / `RB0701` でマージ前に止める |
| BDD の具体例と仕様がずれる | 気づかないまま乖離する | `RB0806` / `RB0807` で `Examples:` を判定表・状態遷移と照合する |
| この PR は後方互換を壊すか | レビューの勘に頼る | `rubicon compat --base main` で旧仕様の入力を新仕様に流して判定 |
| 「浮動小数点を使ってはならない」 | レビューで気づけば指摘される | ゲートの検査がビルドを落とし、仕様に書いたヒントを表示する |
| 仕様はどこまで固まったか | 感覚でしか分からない | 形式化カバレッジとして 14% → 100% で測れる |

## インストール

```sh
cargo install --git https://github.com/karamage/rubicon
```

Rust 1.88 以降が必要です。meta-lang はバイナリに組み込まれているので、ほかに入れるものはありません。

Linux（x86_64、aarch64）、macOS（Intel、Apple シリコン）、Windows（x86_64）向けのビルド済みバイナリも、各[リリース](https://github.com/karamage/rubicon/releases)に SHA-256 チェックサム付きで添付しています。

## 1分で試す

```sh
rubicon init                 # 全構文を使ったサンプル spec.md を生成（--lang en で英語版）
rubicon check spec.md        # 論理・言語・証明・カバレッジを検査
rubicon build spec.md        # Quality Gate（spec.meta）を書き出す
rubicon gate spec.md         # コードベースに対してゲートを実行
```

![問題のない仕様の出力。判定表と状態遷移が証明され、形式化カバレッジは 100%](docs/demo-pass.svg)

引数なしの `rubicon check` は `spec.md`、`SPEC.md`、`specs/`、`docs/specs/` を探します。

## 仕様書の書き方

新しい言語は覚えなくて構いません。仕様書でよく見かける書き方を、日本語でも英語でもそのまま読み取ります。

````markdown
---
spec: checkout
tier: standard
coverage: 80          # 形式化カバレッジが 80% を下回ったら失敗
---

## 用語

| 用語 | 定義 |
|---|---|
| 加盟店 | 決済サービスを利用して販売する事業者 |

## 型

- プラン (Plan): 無料 (Free) | プロ (Pro) | チーム (Team)
- 金額 (amount): 0〜1,000,000

## 金額の扱い

- **PAY-001** 金額は日本円の整数で扱い、浮動小数点を使ってはならない。
  - 根拠: 丸め誤差による過請求（障害 #142）の再発防止
  - 検証: `files "src/payments/**/*.ts" must not contain /parseFloat|toFixed/`
  - ヒント: 金額は整数の円で扱い、表示するときだけ整形してください

## 手数料

- **FEE-001** 加盟店の手数料は次の判定表に従わなければならない。

判定表: 手数料 (fee)

| プラン | 金額 | → | 手数料 |
|---|---|---|---|
| 無料 | 0〜999 | → | 0 |
| 無料 | 1,000以上 | → | 50 |
| プロ | - | → | 0 |
| チーム | - | → | 0 |

## 注文の状態遷移

- **ORD-001** 注文の状態は次の遷移表に従わなければならない。

初期状態: 下書き
終了状態: 出荷済み, 取消

| 現在の状態 | イベント | 次の状態 |
|---|---|---|
| 下書き (Draft) | 確定 (submit) | 支払待ち (AwaitingPayment) |
| 支払待ち | 支払 (pay) | 支払済み (Paid) |
| 支払待ち | 取消 (cancel) | 取消 (Cancelled) |
| 支払済み | 出荷 (ship) | 出荷済み (Shipped) |
````

| 書き方 | 読み取られる内容 | 検査・証明 |
|---|---|---|
| `- **PAY-001** …しなければならない` | 要件と義務の強さ（しなければならない／してはならない／すべきである／してもよい、MUST など） | 構造と言語のルール |
| `検証:` の後に `` `meta-lang` `` | ゲートの検査 | `rubicon gate` で meta-lang が実行 |
| `テスト:` の後に `` `tests/**` `` | 要件とテストの対応 | テストファイルが要件 ID に言及しているか |
| `→` 列がある表、または `判定表:` の見出し | 判定表 | 網羅性・無矛盾性・死に行がないことを証明 |
| `現在の状態 / イベント / 次の状態` の表、Mermaid の `stateDiagram` | 状態遷移 | 到達可能性・デッドロックがないこと・決定性を証明 |
| 「500ms以内」「8文字以下」 | 数値制約 | 文書全体で矛盾を検出 |
| `前提 / もし / ならば`、MDG（`ルール`・`背景`・`シナリオアウトライン`・`例`）、```` ```gherkin ````、`.feature` | BDD シナリオ・Pickle | 抜け・プレースホルダ整合・**判定表や状態遷移との矛盾検査**、タグ式で絞り込んだ `.feature` / Pickles JSON |
| `照合:` の後に `` `cli "…"` `` | 判定表を実装しているコマンド | 全テストベクタを実装に流して照合 |
| ```` ```meta ```` ブロック | meta-lang そのもの（law、`run`、`json` など） | meta-lang |

日本語の状態名や値はそのままで構いません。`無料 (Free)` のように括弧で識別子を添えると、生成されるゲートで使われます。添えなくても動きます。反例も「(プラン: チーム, 契約月数: 0)」のように元の日本語で表示します。書き方の全体は [docs/writing-specs.md](docs/writing-specs.md) にまとめています。

## 検査の内容

ルールは 57 個あり、9つの系統に分かれています。どれも固定のコードと解説（`rubicon explain RB0501 --lang ja`）を持っています。

| 系統 | 主な検出内容 |
|---|---|
| 文書構造 `RB01` | 見出しレベルの飛び、`#アンカー` のリンク切れ、front matter の誤記 |
| 要件 `RB02` | ID の重複、存在しない ID への参照、複合要件、検査で裏付けられていない MUST、要件どうしの矛盾 |
| 言語 `RB03` | 曖昧語（適切に、速やかに）、逃げ道表現（原則として、可能であれば）、閉じていない列挙（など）、未定、指示語（それ、上記）、主観的な品質、推量、二重否定 |
| 用語 `RB04` | 用語の二重定義、定義したのに使われない用語、表記ゆれ（ユーザー／ユーザ） |
| 判定表 `RB05` | 網羅漏れ、行の重なり、決して適用されない行、不正なセル、列の型の混在 |
| 状態遷移 `RB06` | 到達できない状態、行き止まり、一意に決まらない遷移、未宣言の初期状態 |
| 数値制約 `RB07` | 両立しない上下限、同じ対象での単位系の食い違い |
| シナリオ `RB08` | 「ならば」や「もし」がない、Examples 欠落、プレースホルダ不一致、重複シナリオ、**具体例と判定表・状態遷移の矛盾**、定義域外の値、Gherkin 構文エラー |
| 形式化 `RB09`–`RB10` | 埋め込み meta-lang のエラー、カバレッジ不足、生成ゲートと仕様のずれ |

結果は完全に決定的です。同じ入力からは、どのマシンでもバイト単位で同じ出力が得られます。LLM もネットワークもタイムスタンプも使いません。一般的な仕様書なら数ミリ秒で終わるので、pre-commit フックにも入れられます。

## 構造化された1次データ

正本は Markdown の仕様書です。rubicon はそこから、場面ごとに必要な形を描き出します。

```sh
rubicon emit spec.md --to ir        # JSON の IR（rubicon.spec/v1）。要件・用語・型・表・状態遷移・制約・シナリオ・証明結果
rubicon emit spec.md --to meta      # meta-lang の Quality Gate
rubicon emit spec.md --to gherkin   # .feature を生成（--tags "@smoke and not @wip" や --synthesize に対応）
rubicon emit spec.md --to pickles   # 展開済みの Cucumber Pickles JSON（rubicon.pickles/v1）
rubicon emit spec.md --to vectors   # 正常系・境界値（BVA）・異常系のテストベクタ JSON（rubicon.vectors/v1）
rubicon emit spec.md --to trace     # 要件 → 検査 → テストのトレーサビリティ表
```

IR の形式は JSON Schema（[docs/ir-schema.json](docs/ir-schema.json)）で定義しています。`v1` の間は互換性を保ちます。テスト生成やダッシュボード、独自の検査の入力に使ってください。

## Gherkin（MDG）・具体例の契約照合・テストベクタ自動生成

Markdown の中に **Markdown with Gherkin (MDG)**（`Rule:` / `ルール:`、`Background:` / `背景:`、`Scenario Outline:` / `シナリオアウトライン:`、`Examples:` / `例:`、`DataTable`、`DocString`、`` `@タグ` ``）をそのまま書けます。`.feature.md` や `.feature` ファイル（`# language:` で11言語に対応）も直接 `rubicon check` に渡せます。

`Examples:` 表の列が同じ仕様書内の判定表・状態遷移・型定義と対応する場合、rubicon はすべての行を形式モデルと照合します。

```
error[RB0806]: example contradicts decision table `fee` (plan=Free, amount=1000): table produces `50`, example expects `0`
  --> spec.md:30
   |
30 | | Free | 1000 | 0 |
   |
17 | | Free | >= 1000 | → | 50 |
   | - matching decision table row
```

意図的な異常系ケースには `@negative` タグを付けておけば、定義域外の入力であることを逆に検証します。また、証明済みの判定表や状態遷移から、正常系・境界値（BVA）・異常系のテストベクタを自動合成できます。

```sh
rubicon emit spec.md --to vectors                # JSON ベクタ（判定表の境界値・定義域外、状態遷移の全遷移網羅・禁止遷移）
rubicon emit spec.md --to gherkin --synthesize   # @generated @positive @boundary @negative 付きの .feature を生成
```

## 後方互換性チェック（`rubicon compat`）

仕様書の変更が既存のクライアントや実装を壊さないか、git の履歴や旧ファイルとオフラインで比較できます。

```sh
rubicon compat spec.md --base main                  # 2ファイル比較: rubicon compat v1.md v2.md
rubicon compat spec.md --base main --format markdown
```

```
breaking[BC0103]: enum variant removed from `Plan` (`Team`) (L24 → L24)
breaking[BC0203]: previously handled input is no longer covered in `fee` (plan=Team, amount=0) (L45 → L40)
breaking[BC0203]: decision table behavior changed: `fee` (plan=Free, amount=1000): `50` → `100` (L43 → L43)
breaking[BC0304]: transition removed from `Order lifecycle` (`AwaitingPayment` --`cancel`--> `Cancelled`) (L56 → L50)
breaking[BC0401]: numeric constraint tightened: `checkout API` (<= 500 ms → <= 200 ms) (L64 → L62)

✗ BREAKING CHANGES (5 breaking) · 0 warnings · 0 compatible additions
```

入力の列挙値追加や範囲拡大、新しい遷移や要件の追加は後方互換ありとして通過します。入力は反変・出力は共変で判定し、旧判定表の全入力区分を新判定表に流して挙動の差を反例つきで報告します。

## 形式化カバレッジ

最初から全文を形式的に書く必要はありません。rubicon は、仕様のうち機械が強制できる割合を測ります。

- proved は、meta-lang が証明した判定表と状態遷移
- checked は、ゲートで実行される `検証:` のスニペット
- traced は、ID に言及するテストが存在しなければならない要件
- none は、散文のままの要件

カバレッジは「ゲート化された規範文 ÷ すべての規範文」です。front matter に `coverage: 80` と書くか `--min-coverage 80` を渡すと、仕様が散文に逆戻りしたときに CI が落ちます。

## 証明のあとに実装と照合する

証明で分かるのは、表が正しいことです。実装が表のとおりに動くかどうかは `照合:`（`Bind:`）で確かめます。meta-lang は表の入力の区分ごとにテストベクタを作り、ゲートはそのすべてについて指定したコマンドを実行します。

```markdown
- **EXIT-001** `rubicon check` は次の表の終了コードで終了しなければならない。
  - 照合: `cli "sh scripts/exit-code.sh {errors} {warnings} {strict}"`
```

```
✗ decision exit conformance via cli "sh scripts/exit-code.sh {errors} {warnings} {strict}" (8 vectors)
  `exit` row 3: (errors: false, warnings: true, strict: false) expected `1`, got `0`
```

rubicon 自身も、この方法で [SPEC.md](SPEC.md) に縛られています。CI が実行するのは `rubicon gate SPEC.md` だけです。このゲートは終了コードの判定表を証明して実際のバイナリと照合し、rustfmt・clippy・テストを走らせ、全ルールに発火するフィクスチャがあることも確かめます。

## CI への組み込み

```yaml
# .github/workflows/spec.yml
on: [push, pull_request]
jobs:
  spec:
    runs-on: ubuntu-latest
    permissions: { contents: read, security-events: write }
    steps:
      - uses: actions/checkout@v4
        with: { fetch-depth: 0 }
      - uses: karamage/rubicon@v0.1.1
        with:
          args: check specs/ --format github --strict
      - uses: karamage/rubicon@v0.1.1
        with:
          args: build specs/checkout.md --check   # コミット済みのゲートが仕様と一致しているか
      - uses: karamage/rubicon@v0.1.1
        if: github.event_name == 'pull_request'
        with:
          args: compat specs/checkout.md --base origin/${{ github.base_ref }} --format github
```

`--format sarif` は GitHub の code scanning に、`--format json` はそれ以外のツールに渡せます。

## コーディングエージェントと使う

記事で挙げた3つの原則は、そのまま rubicon の機能に対応しています。

1. 被害の大きさに応じてゲートの重さを変える。front matter の `tier: prototype | standard | critical` で指定します。`critical` では全要件がテストに紐づいていなければなりません。
2. 実装する AI に審判を触らせない。生成されたゲートは Markdown の仕様書と自分自身を保護します。エージェントがどちらかを書き換えると、`rubicon gate` は `RULER` で失敗します。
3. 決定的で、直し方の分かるエラーで差し戻す。`--format agent` は番号付きの修正リストを出します。ファイル・行・仕様に書いたヒントを並べ、「ゲートではなくコードを直せ」と指示します。

[Claude Code 用のスキル](.claude/skills/rubicon/SKILL.md)を同梱しています。プロジェクトにコピーすると、エージェントは仕様を編集したら `rubicon check` を、作業完了を報告する前に `rubicon gate` を実行するようになります。

## 指摘の抑制

```markdown
<!-- rubicon-disable-next-line RB0301 -->
- **UX-004** ページは速やかに表示されなければならない。

<!-- rubicon-disable RB0402 -->
…
<!-- rubicon-enable -->
```

ファイル全体で止めたい場合は、front matter に `disable: [RB0402]` と書きます。

## 仕組み

```
Markdown ──► ブロック ──► IR (rubicon.spec/v1) ──► meta-lang ──► 証明 ──► 指摘を Markdown の行に戻す
               │              │                                     │
               └─ lint ───────┴─ 構造・言語・用語 ────────────────────┴─► human / agent / json / github / sarif
```

Markdown の解析には [pulldown-cmark](https://github.com/pulldown-cmark/pulldown-cmark) を使い、上記の書き方を辞書と正規表現で読み取ります。生成する meta-lang には行の対応表を持たせ、プロセス内でコンパイルします。meta-lang の診断はすべて、元の Markdown の行と、仕様に書いた日本語のラベルに戻して表示します。

## できないこと

- 読み取りは書き方の規約に基づいており、文意を理解しているわけではありません。ID も義務を表す語もない段落は要件として扱われません。ただし ID のない規範文は `RB0204` で指摘します。
- 矛盾の検出は、同じ形の文どうしの比較です。同じ述語で肯定と否定が食い違う文は見つけますが、世界知識が必要な矛盾は見つけられません。
- 整数の判定表は、宣言された定義域の上で証明します。定義域が宣言されていなければ、負の値を使う行がない限り 0 以上を仮定し、そのことを `RB0507` で伝えます。

## 開発に参加する

[CONTRIBUTING.md](CONTRIBUTING.md) を参照してください。要点は `cargo build && ./target/debug/rubicon gate SPEC.md` です。

## ライセンス

MIT または Apache-2.0 のいずれかを選べます。
