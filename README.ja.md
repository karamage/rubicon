<p align="center">
  <a href="https://karamage.github.io/rubicon/ja/">
    <img src="site/og-image-ja.png" width="100%" alt="rubicon — 仕様書から、証明へ。Markdown 仕様書のリンター・形式検証 CLI。">
  </a>
</p>

<p align="center">
  <a href="https://karamage.github.io/rubicon/ja/#showcase"><strong>デモ →</strong></a> ·
  <a href="#インストール">導入手順</a> ·
  <a href="https://karamage.github.io/rubicon/ja/guide.html">ガイド</a> ·
  <a href="https://karamage.github.io/rubicon/rules.html">ルール</a> ·
  <a href="README.md">English</a>
</p>

<p align="center">
  <a href="https://github.com/karamage/rubicon/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/karamage/rubicon/ci.yml?branch=main&amp;label=CI&amp;labelColor=22211e&amp;style=flat-square"></a>
  <a href="https://github.com/karamage/rubicon/releases"><img alt="Release" src="https://img.shields.io/github/v/release/karamage/rubicon?color=d93317&amp;label=tag&amp;labelColor=22211e&amp;style=flat-square"></a>
  <img alt="Rust 1.88+" src="https://img.shields.io/badge/Rust-1.88%2B-5a554e?labelColor=22211e&amp;style=flat-square">
  <a href="#ライセンス"><img alt="MIT OR Apache-2.0" src="https://img.shields.io/badge/MIT%20%2F%20Apache--2.0-5a554e?style=flat-square"></a>
</p>

# rubicon

rubicon は Markdown 仕様書の矛盾や抜け漏れを見つけ、仕様を **CI の品質ゲート**に変える Rust 製 CLI です。日本語と英語の仕様書を 63 のルールで検査し、**判定表**と **Mermaid の状態遷移図**を形式検証します。検査はオフラインで実行でき、LLM は不要です。

下の割引表では、契約がちょうど **12 か月**のときに 2 行が一致し、割引率が一意に決まりません。

<p align="center">
  <a href="https://karamage.github.io/rubicon/ja/#showcase">
    <picture>
      <source media="(max-width: 640px)" srcset="docs/assets/playground-mobile-ja.webp">
      <img src="docs/assets/playground-ja.webp" width="100%" alt="契約月数が 12 のときに重なる 2 行を rubicon が検出した画面。クリックしてブラウザで試す">
    </picture>
  </a>
</p>

最初の行の上限を `12` から `11` に変えると、重複が解消します。[ブラウザで試す →](https://karamage.github.io/rubicon/ja/#showcase)

<details>
<summary>サブスクリプションの仕様書で見つかった 4 つの問題</summary>

[サンプルの仕様書](examples/broken/spec.md) に `rubicon check` を実行した結果から、4 件を抜粋しました。

- 割引率の表に「チーム」プランの行がない
- 契約月数がちょうど12のとき、2つの行が別々の割引率を返す
- 「12文字以上」と「8文字以下」を両方満たすパスワードは存在しない
- 契約が「停止中」に入ると二度と抜け出せない（そこに至る経路つき）

![普通の Markdown 仕様から、判定表の漏れ・行の重なり・数値の矛盾・行き止まり状態を見つけた rubicon の出力](docs/demo-ja.svg)

</details>

<details>
<summary>仕様の書き方・品質ゲート・AI エージェント</summary>

Markdown から [JSON IR](docs/ir-schema.json) を生成し、CI で実行できる [meta-lang](https://github.com/karamage/meta-lang) の品質ゲートにコンパイルします。Gherkin・MDG の具体例と仕様の照合や、Git の履歴を使った後方互換性の検査にも対応しています。仕様・テスト・Lean 4 の定理文を `rubicon.lock` に SHA-256 で固定し、形式検証済みのワーカーループで Claude Code、Cursor、Codex、Gemini CLI を実行できます。

<p>
  <a href="#仕様書の書き方">仕様の書き方</a> ·
  <a href="#ワーカーループrubicon-loop">ワーカーループ</a> ·
  <a href="#検証スペクトラムとスケジュール">検証スペクトラム</a> ·
  <a href="#契約ロックrubicon-lockとgit固定--pin">契約ロック</a> ·
  <a href="#gherkinmdg具体例の契約照合テストベクタ自動生成">Gherkin / MDG</a> ·
  <a href="#後方互換性チェックrubicon-compat">後方互換チェック</a> ·
  <a href="#他ツールとの比較">他ツールとの比較</a> ·
  <a href="docs/rules.md">ルール一覧</a> ·
  <a href="docs/writing-specs.md">仕様作成ガイド</a>
</p>

</details>

## なぜ作ったか

AI駆動開発では、非決定的な工程が掛け算で連なります。AIがmdの仕様を読み、設計し、実装し、別のAIがレビューします。各工程が9割正しくても、5工程つなげば全体で正しいのは59%です。必要なのはプロンプトの改善ではなく、掛け算の鎖を断ち切り、出口を決定的なQuality Gateで閉じることです。背景は[この記事](https://zenn.dev/karamage/articles/b43b54961559ea)にまとめています。

鎖の最初の輪は仕様書そのものです。仕様が曖昧だったり矛盾していたり、ケースが抜けていたりすると、後ろの工程はすべてその穴を引き継ぎます。仕様が決めていないことは、レビューでは見つかりません。rubiconはこの最初の輪を検査できるものに変えます。

| | 散文の仕様 | rubicon |
|---|---|---|
| 「適切にリトライする」 | 読む人ごとに回数が変わる | `RB0301` 曖昧語として指摘し、数値で書くよう促す |
| ケースが抜けた判定表 | 実装者が勝手に決める | `RB0501` 抜けている入力を具体的に示す |
| 互いに矛盾する要件 | 本番で発覚する | `RB0210` / `RB0701` でマージ前に止める |
| BDDの具体例と仕様がずれる | 気づかないまま乖離する | `RB0806` / `RB0807` で `Examples:` を判定表・状態遷移と照合する |
| このPRは後方互換を壊すか | レビューの勘に頼る | `rubicon compat --base main` で旧仕様の入力を新仕様に流して判定 |
| 「浮動小数点を使ってはならない」 | レビューで気づけば指摘される | ゲートの検査がビルドを落とし、仕様に書いたヒントを表示する |
| 仕様はどこまで固まったか | 感覚でしか分からない | 形式化カバレッジとして 14% → 100% で測れる |

## インストール

```sh
cargo install --git https://github.com/karamage/rubicon
```

Rust 1.88以降が必要です。meta-langはバイナリに組み込まれているため、ほかに入れるものはありません。

Linux（x86_64、aarch64）、macOS（Intel、Appleシリコン）、Windows（x86_64）向けのビルド済みバイナリも、各[リリース](https://github.com/karamage/rubicon/releases)にSHA-256チェックサム付きで添付しています。

## 1分で試す

```sh
rubicon init                 # 全構文を使ったサンプル spec.md を生成（--lang en で英語版）
rubicon check spec.md        # 論理・言語・証明・カバレッジを検査
rubicon build spec.md        # Quality Gate（spec.meta）を書き出す
rubicon gate spec.md         # コードベースに対してゲートを実行
```

![問題のない仕様の出力。判定表と状態遷移が証明され、形式化カバレッジは 100%](docs/demo-pass-ja.svg)

引数なしの `rubicon check` は `spec.md`、`SPEC.md`、`specs/`、`docs/specs/` を探します。

## コマンド一覧

| コマンド | 役割 | 主なオプション |
|---|---|---|
| `rubicon init` | 全構文入りのサンプル `spec.md` を生成 | `--lang ja\|en`, `--force` |
| `rubicon check [paths...]` | Markdown・`.feature` の構文・論理検査と形式証明を実行 | `--strict`, `--pin`, `--format human\|agent\|json\|jsonl\|github\|sarif`, `--min-coverage <N>` |
| `rubicon build <spec>` | 仕様書から決定的な `.meta` Quality Gate を生成 | `--check`（CIでの差分検知）, `-o <path>` |
| `rubicon gate <spec>` | 仕様検査・ゲート生成・コードベースへのゲートおよび型付き検証を実行 | `--pin`, `--lock`, `--auto\|--extended\|--full`, `--format ...\|jsonl`, `--base <ref>`, `--strict` |
| `rubicon loop <spec>` | 形式検証済み状態機械でAIエージェントやスクリプトを反復実行・検証 | `--worker <cmd>`, `--prompt`, `--max-iterations`, `--stuck-threshold`, `--pin`, `--no-lock`, `--format ...\|jsonl` |
| `rubicon lock [paths...]` | 仕様・ゲート・テストファイル・Lean 4定理文のSHA-256契約ロックを生成・検証 | `--check`, `-o <path>`, `--format human\|json\|jsonl` |
| `rubicon promote <spec>` | 開発タスク用仕様書からワーカー設定を取り除き、恒久CIゲート仕様へ昇格 | `-o <path>`, `--in-place`, `--archive`, `--format human\|json` |
| `rubicon emit <spec>` | 仕様書から構造化データ（シーン）を書き出す | `--to ir\|meta\|gherkin\|pickles\|vectors\|trace`, `--tags`, `--synthesize` |
| `rubicon compat <old> <new>` | 仕様書どうし、またはgit履歴との後方互換性を判定 | `--base <git-ref>`, `--format human\|agent\|json\|github\|markdown`, `--strict` |
| `rubicon mutate <spec>` | 判定表と状態遷移を少しずつ壊し、どの検査も気づかない変更を一覧にする | `--only <ID>`, `--format human\|agent\|json` |
| `rubicon explain [CODE]` | 各ルールの詳細・違反例・直し方を表示 | `--lang ja\|en`, `--markdown` |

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
それ以外: 拒否

| 現在の状態 | イベント | 次の状態 |
|---|---|---|
| 下書き (Draft) | 確定 (submit) | 支払待ち (AwaitingPayment) |
| 支払待ち | 支払 (pay) | 支払済み (Paid) |
| 支払待ち | 取消 (cancel) | 取消 (Cancelled) |
| 支払済み | 出荷 (ship) | 出荷済み (Shipped) |
````

| 書き方 | 読み取られる内容 | 検査・証明 |
|---|---|---|
| `- **PAY-001** …しなければならない` | 要件と義務の強さ（しなければならない／してはならない／すべきである／してもよい、MUSTなど） | 構造と言語のルール |
| `検証:` の後に `` `meta-lang` `` | ゲートの検査 | `rubicon gate` でmeta-langが実行 |
| `テスト:` の後に `` `tests/**` `` | 要件とテストの対応 | テストファイルが要件IDに言及しているか |
| `→` 列がある表、または `判定表:` の見出し | 判定表 | 網羅性・無矛盾性・死に行がないことを証明 |
| `現在の状態 / イベント / 次の状態` の表、Mermaidの `stateDiagram` | 状態遷移 | 到達可能性・デッドロックがないこと・決定性を証明 |
| 「500ms以内」「8文字以下」 | 数値制約 | 文書全体と、判定表の出力との矛盾を検出 |
| 「取消の注文は出荷済みになってはならない」 | 禁止された状態 | 状態遷移に対して証明。違反なら最短経路を反例として表示 |
| `それ以外: 拒否`（`無視`） | 表にないイベントが来たときの動作 | 宣言するまで、未定義の状態とイベントの組を一覧表示 |
| `前提 / もし / ならば`、MDG（`ルール`・`背景`・`シナリオアウトライン`・`例`）、```` ```gherkin ````、`.feature` | BDDシナリオ・Pickle | 抜け・プレースホルダ整合・**判定表や状態遷移との矛盾検査**、タグ式で絞り込んだ `.feature` / Pickles JSON |
| `照合:` の後に `` `cli "…"` `` | 判定表や状態遷移を実装しているコマンド | 全テストベクタを実装に流して照合 |
| ```` ```meta ```` ブロック | meta-langそのもの（law、`run`、`json` など） | meta-lang |

日本語の状態名や値はそのままで構いません。`無料 (Free)` のように括弧で識別子を添えると、生成されるゲートで使われます。添えなくても動きます。反例も「(プラン: チーム, 契約月数: 0)」のように元の日本語で表示します。書き方の全体は[docs/writing-specs.md](docs/writing-specs.md)や[オンラインガイド](https://karamage.github.io/rubicon/guide.html)にまとめています。

## 検査の内容

ルールは63個あり、9つの系統に分かれています。どれも固定のコードと解説（`rubicon explain RB0501 --lang ja`）を持っています（[Web版ルール検索](https://karamage.github.io/rubicon/rules.html)）。

| 系統 | 主な検出内容 |
|---|---|
| 文書構造 `RB01` | 見出しレベルの飛び、`#アンカー` のリンク切れ、front matterの誤記 |
| 要件 `RB02` | IDの重複、存在しないIDへの参照、複合要件、検査で裏付けられていないMUST、要件どうしの矛盾 |
| 言語 `RB03` | 曖昧語（適切に、速やかに）、逃げ道表現（原則として、可能であれば）、閉じていない列挙（など）、未定、指示語（それ、上記）、主観的な品質、推量、二重否定 |
| 用語 `RB04` | 用語の二重定義、定義したのに使われない用語、表記ゆれ（ユーザー／ユーザ） |
| 判定表 `RB05` | 網羅漏れ、行の重なり、決して適用されない行、不正なセル、列の型の混在、**要件の範囲を外れる出力** |
| 状態遷移 `RB06` | 到達できない状態、行き止まり、一意に決まらない遷移、未宣言の初期状態、**禁止された状態への到達**、動作が未定義のイベント |
| 数値制約 `RB07` | 両立しない上下限、同じ対象での単位系の食い違い |
| シナリオ `RB08` | 「ならば」や「もし」がない、Examples欠落、プレースホルダ不一致、重複シナリオ、**具体例と判定表・状態遷移の矛盾**、定義域外の値、Gherkin構文エラー |
| 形式化 `RB09`–`RB10` | 埋め込みmeta-langのエラー、カバレッジ不足、生成ゲートと仕様のずれ |

結果は完全に決定的です。同じ入力からは、どのマシンでもバイト単位で同じ出力が得られます。LLMもネットワークもタイムスタンプも使いません。一般的な仕様書なら数ミリ秒で終わるため、pre-commitフックにも入れられます。

## 構造化された1次データ

正本はMarkdownの仕様書です。rubiconはそこから、場面ごとに必要な形を描き出します。

```sh
rubicon emit spec.md --to ir        # JSON の IR（rubicon.spec/v1）。要件・用語・型・表・状態遷移・制約・シナリオ・証明結果
rubicon emit spec.md --to meta      # meta-lang の Quality Gate
rubicon emit spec.md --to gherkin   # .feature を生成（--tags "@smoke and not @wip" や --synthesize に対応）
rubicon emit spec.md --to pickles   # 展開済みの Cucumber Pickles JSON（rubicon.pickles/v1）
rubicon emit spec.md --to vectors   # 正常系・境界値（BVA）・異常系のテストベクタ JSON（rubicon.vectors/v1）
rubicon emit spec.md --to trace     # 要件 → 検査 → テストのトレーサビリティ表
```

IRの形式はJSON Schema（[docs/ir-schema.json](docs/ir-schema.json)）で定義しています。`v1` の間は互換性を保ちます。テスト生成やダッシュボード、独自の検査の入力に使えます。

## Gherkin（MDG）・具体例の契約照合・テストベクタ自動生成

Markdownの中に **Markdown with Gherkin (MDG)**（`Rule:` / `ルール:`、`Background:` / `背景:`、`Scenario Outline:` / `シナリオアウトライン:`、`Examples:` / `例:`、`DataTable`、`DocString`、`` `@タグ` ``）をそのまま書けます。`.feature.md` や `.feature` ファイル（`# language:` で11言語に対応）も直接 `rubicon check` に渡せます。

`Examples:` 表の列が同じ仕様書内の判定表・状態遷移・型定義と対応する場合、rubiconはすべての行を形式モデルと照合します。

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

仕様書の変更が既存のクライアントや実装を壊さないか、gitの履歴や旧ファイルとオフラインで比較できます。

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

## 要件とモデルの突き合わせ

判定表に漏れがなく、状態遷移に行き止まりがなくても、隣に書かれた文章がそれと矛盾していることがあります。rubiconは定型の文を読み取り、同じ仕様書のモデルに対して判定します。

```markdown
- **ORD-001** 注文の状態は次の遷移表に従わなければならない。
- **ORD-002** 取消の注文は出荷済みになってはならない。
```

```
error[RB0605]: ORD-002 が状態遷移 `注文` と矛盾しています
   = note: 取消 --再開--> 支払待ち --支払--> 支払済み --出荷--> 出荷済み
```

- 「AはBになってはならない」は、AからBへのすべての経路を禁じます。1回の遷移だけを禁じる場合は「直接」と書きます。
- 「Xは最大N」「XはN以上」などの範囲は、Xを出力する判定表のすべての行で成り立つ必要があります（`RB0508`）。
- 条件や例外のついた文は推測で判定しません。未検証のまま残し、provedには数えません。

## 形式化カバレッジ

最初から全文を形式的に書く必要はありません。rubiconは、仕様のうち機械が強制できる割合を測ります。

- proved は、証明済みの判定表や状態遷移に従うと書かれた要件と、本文そのものをモデルに対して証明できた要件
- checked は、ゲートで実行される `検証:` のスニペット
- traced は、IDに言及するテストが存在しなければならない要件
- none は、散文のままの要件

カバレッジは「ゲート化された規範文 ÷ すべての規範文」です。front matterに `coverage: 80` と書くか `--min-coverage 80` を渡すと、仕様が散文に逆戻りしたときにCIが落ちます。

## 証明のあとに実装と照合する

証明で分かるのは、表が正しいことです。実装が表のとおりに動くかどうかは `照合:`（`Bind:`）で確かめます。meta-langは表の入力の区分ごとにテストベクタを作り、ゲートはそのすべてについて指定したコマンドを実行します。

```markdown
- **EXIT-001** `rubicon check` は次の表の終了コードで終了しなければならない。
  - 照合: `cli "sh scripts/exit-code.sh {errors} {warnings} {strict}"`
```

```
✗ decision exit conformance via cli "sh scripts/exit-code.sh {errors} {warnings} {strict}" (8 vectors)
  `exit` row 3: (errors: false, warnings: true, strict: false) expected `1`, got `0`
```

### ゲートは間違いに気づくか（`rubicon mutate`）

カバレッジで分かるのは、検査が付いているかどうかです。その検査が実際に間違いを見つけるかどうかは `rubicon mutate` で調べます。境界値を1ずらす、出力を変える、遷移を消すという変更を1つずつ加え、どの検査も気づかなかったものを一覧にします。

```
生存: FEE-001 行 2  50 → 51   どのチェックも失敗しない
  --> spec.md:43
  = 検査されていない入力: (プラン: 無料, 金額: 1000)
  = help: この判定表を実装と照合する `照合:` がありません

✗ 変異 9件 · 検出 4件 (証明 4) · 生存 5件
```

`照合:` のコマンドを実行するのは最初の1回だけです。変更のたびには実行しないので、所要時間はゲート1回分とほとんど変わりません。

rubicon自身も、この方法で[SPEC.md](SPEC.md)に縛られています。CIが実行するのは `rubicon gate SPEC.md` だけです。このゲートは終了コードの判定表とワーカーループ状態機械を形式証明し、実際のバイナリと照合し、rustfmt・clippy・テストを走らせ、全63ルールに発火するフィクスチャがあることも確かめます。

## ワーカーループ（`rubicon loop`）

AIコーディングエージェントの出力は非決定的ですが、検証と反復制御まで非決定的である必要はありません。`rubicon loop` は、Claude Code・Codex・Gemini CLI・Cursor あるいは独自スクリプトを、形式証明済みの純粋な状態機械（[SPEC.md](SPEC.md) 内で到達可能性とデッドロック不在を証明済み）の上で反復実行します。

```sh
# 既存のMarkdown仕様書を編集せず、そのままエージェントの反復ループにかけられる
rubicon loop spec.md \
  --worker 'claude -p "$RUBICON_WORKER_PROMPT"' \
  --prompt "決済手数料の要件を満たす実装を書いてください" \
  --max-iterations 5 \
  --stuck-threshold 2 \
  --pin
```

- **停止保証とスタック検知**：同じ失敗が `stuck_threshold` 回連続した時点で即座に `Stuck` として停止し、上限 `max_iterations` を超える無限ループを防ぎます。
- **構造化フィードバックの自動注入**：2回目以降の反復では `$RUBICON_WORKER_PROMPT` に前回の失敗一覧（`## Previous failures`）を自動追記し、`$RUBICON_WORKER_ITERATION` と `$RUBICON_WORKER_FAILURES_FILE`（JSON）をワーカーに渡します。
- **実行中3地点での改ざん検知**：ワーカー起動前・検証前・検証後の3地点で仕様書のSHA-256とメモリ上の `rubicon.lock` を照合します。ワーカーがテストを書き換えたうえで `rubicon.lock` 自体を上書きしても、メモリ上のスナップショットとの不一致で即座に `IntegrityViolation`（終了コード2）として中止します。
- **CIゲートへの昇格（`rubicon promote`）**：開発タスクが完了したら、`rubicon promote task.spec.md --output specs/checkout.md --archive` で一時的なワーカー設定だけを取り除き、恒久的なCI仕様書へ変換できます。
- **NDJSONストリーミング（`--format jsonl`）**：`check`・`gate`・`loop`・`lock` の進行イベントを1行1JSONでリアルタイム出力し、IDE拡張やダッシュボードへそのまま接続できます。

## 検証スペクトラムとスケジュール

要件の性質に合わせて、5種類の検証戦略をMarkdownの要件直下に記述できます。

| 句 | 検証方式 | 保証水準 | 既定スケジュール |
|---|---|---|---|
| `証明:`（`Proof:`） | 形式証明系（`lean4 Module.theorem` の `lake build` と推移的 `sorry` 検知）・判定表・状態遷移 | 数学的証明 | `always` |
| `検証:`（`Verify:`） | meta-lang の決定的検査（`files`・`run`・`json`・`照合:`） | 決定的 | `always` |
| `プロパティ:`（`Property:`） | プロパティベーステストのコマンド実行（タイムアウト付き） | 統計的 | `always` |
| `レビュー:`（`Review:`） | 独立した外部レビュアーCLI（`$RUBICON_REVIEW_PROMPT` → `{"pass": true/false}` 判定抽出） | 確率的 | `heavy` |
| `目視確認:`（`Human:`） | 対話式 `[y/n]` サインオフ（非対話環境では黙ってスキップせず失敗させる） | 人間の判断 | `manual` |

`スケジュール:`（`always` / `heavy` / `manual`）と理由付き `スキップ:`（`[SKIP]` として明示表示）により、実行環境ごとに走らせる検査を制御できます。

- `--auto`（`CI=true` のときは自動有効）：`always` のみ実行。
- `--extended`：`always` と `heavy` を実行（夜間CIでの外部エージェントレビュー向け）。
- `--full`（ローカル実行の既定）：`manual` を含む全検査を実行。

## 契約ロック（`rubicon lock`）とGit固定（`--pin`）

```sh
rubicon lock specs/                   # 決定的なSHA-256契約ロック rubicon.lock を生成
rubicon lock --check                  # CIで仕様・ゲート・テスト・Lean 4定理文の改ざんを検知
rubicon gate spec.md --pin --lock     # 未コミット仕様とロック対象ファイルの改ざんを同時に遮断
```

- **テスト・契約ファイルのロック（`ロック:` / `protect:`）**：`tests/**/*.ts` のようなグロブを展開してSHA-256で固定します。
- **Lean 4定理文の自動ロック（`証明:`）**：`theorem name ... :=` のシグネチャ部分だけを抽出してハッシュ化します。証明本体を埋める編集は通し、定理の条件を弱める改ざんだけを検知します。
- **Gitコミット固定（`--pin`）**：仕様書がgit追跡済みかつ `HEAD` と完全一致することを検証します。
- **`.rubiconignore`**：`archive/` や `*.draft.md`、`!important.draft.md`（否定ルール）で再帰探索の対象外を指定できます。

## 他ツールとの比較

| 機能・特性 | rubicon | qed | Markdown + LLMレビュー | textlint / Vale | Cucumber / Gherkin | TLA+ / Alloy |
|---|---|---|---|---|---|---|
| 普通のMarkdownで書ける（日英両対応） | 対応 | 非対応（TOML/JSON） | 対応 | 対応 | 一部（`.feature`） | 非対応（専用言語） |
| 決定的・オフライン・数ミリ秒で実行 | 対応 | 対応 | 非対応（確率的） | 対応 | 対応 | 対応 |
| 曖昧表現・RFC 2119・表記ゆれ検査 | 対応（63ルール） | 非対応 | ばらつきあり | 文体中心 | 非対応 | 非対応 |
| 形式証明（判定表・状態遷移・Lean 4） | 対応（meta-lang + Lean 4） | Lean 4のみ | 非対応 | 非対応 | 非対応 | 対応 |
| BDD具体例と形式モデルの矛盾検出 | 対応（`RB0806`/`RB0807`） | 非対応 | 非対応 | 非対応 | 実行時のみ | 非対応 |
| 仕様書の後方互換性チェック（`compat`） | 対応（git差分オフライン） | 非対応 | 非対応 | 非対応 | 非対応 | 非対応 |
| 契約ロック（`rubicon.lock`）と `--pin` | 対応（仕様・グロブ・定理文） | 対応 | 非対応 | 非対応 | 非対応 | 非対応 |
| 形式検証済みAIワーカーループ（`loop`） | 対応（スタック・上限・改ざん検知） | 対応 | 非対応 | 非対応 | 非対応 | 非対応 |

## CIへの組み込み

```yaml
# .github/workflows/spec.yml
on: [push, pull_request]
jobs:
  spec:
    runs-on: ubuntu-latest
    permissions: { contents: read, security-events: write }
    steps:
      - uses: actions/checkout@v5
        with: { fetch-depth: 0 }
      - uses: karamage/rubicon@v0.2.0
        with:
          args: check specs/ --pin --format github --strict
      - uses: karamage/rubicon@v0.2.0
        with:
          args: lock --check
      - uses: karamage/rubicon@v0.2.0
        with:
          args: build specs/checkout.md --check   # コミット済みのゲートが仕様と一致しているか
      - uses: karamage/rubicon@v0.2.0
        if: github.event_name == 'pull_request'
        with:
          args: compat specs/checkout.md --base origin/${{ github.base_ref }} --format github
```

`--format sarif` はGitHubのcode scanningに、`--format jsonl` はリアルタイムのNDJSONイベントストリームに、`--format json` はそれ以外のツールに渡せます。

## コーディングエージェントと使う

**Claude Code**、**Cursor**、**Codex**、**Gemini CLI** などのコーディングエージェントと組み合わせて使えます。記事で挙げた3つの原則は、そのままrubiconの機能に対応しています。

1. 被害の大きさに応じてゲートの重さを変える。front matterの `tier: prototype | standard | critical` で指定します。`critical` では全要件がテストに紐づいていなければなりません。
2. 実装するAIに審判を触らせない。生成されたゲートはMarkdownの仕様書と自分自身を保護します。エージェントがどちらかを書き換えると、`rubicon gate` は `RULER` で失敗します。
3. 決定的で、直し方の分かるエラーで差し戻す。`--format agent` は番号付きの修正リストを出します。ファイル・行・仕様に書いたヒントを並べ、「ゲートではなくコードを直せ」と指示します。

[Claude Code用のスキル](.claude/skills/rubicon/SKILL.md)を同梱しています。プロジェクトにコピーすると、エージェントは仕様を編集したら `rubicon check` を、作業完了を報告する前に `rubicon gate` を実行するようになります。

## エディタで使う（Prose Studio）

書きながら指摘を見たい場合は、macOS 用の無料アプリ [CC Harness Studio](https://github.com/karamage/cc-harness-studio) に入っている **Prose Studio** を使えます。同じ rubicon のエンジンをプロセス内で動かし、1文字入力するたびに検査します。オフラインで動き、LLM は使いません。指摘はそれぞれの行に表示されます。

<p align="center">
  <a href="https://github.com/karamage/cc-harness-studio/blob/main/README.ja.md#8-prose-studiomarkdown-仕様書の論理検査">
    <img src="site/assets/prose-studio.webp" alt="CC Harness Studio の Prose Studio。日本語の Markdown 仕様書の割引率の判定表に、(チーム, -) の抜けと (プロ, 12) で食い違う2行が表示され、「行を追加」ボタンと評価器が並んでいる" width="880">
  </a>
  <br>
  <sub>上のデモと同じ割引率の判定表。「行を追加」で抜けていた入力を <code>未定</code> の行として挿入し、値が決まるまで rubicon が指摘を出し続けます。</sub>
</p>

- **指摘とクイックフィックスをエディタ上に表示**：指摘ごとにルールのコードと理由を表示します。方針の1行の挿入、用語の統一、助動詞の大文字化、その行だけの抑制など、安全に直せるものはワンクリックで修正できます。
- **判定表と状態機械を確かめる**：評価器に `(プロ, 12)` のような入力を入れると、判定表が返す値がわかります。状態機械は図で表示され、到達不能な状態と行き止まりに印が付きます。シミュレータで遷移を1つずつ追うこともできます。
- **下書きからゲートまで**：カバレッジのリング、トレーサビリティ表、論理グラフで、検査のない MUST を確認できます。編集中の内容を `HEAD` や任意のリビジョンと比べたり、ゲートをコンパイルしたり、Claude Code の `Stop` フックや GitHub Actions のワークフローを生成したりできます。

[CC Harness Studio をダウンロード](https://github.com/karamage/cc-harness-studio/releases/latest)（macOS 13 以降、Apple シリコン・Intel。Prose Studio は v0.3.0 から） · [Prose Studio の紹介を読む](https://github.com/karamage/cc-harness-studio/blob/main/README.ja.md#8-prose-studiomarkdown-仕様書の論理検査)

## 指摘の抑制

```markdown
<!-- rubicon-disable-next-line RB0301 -->
- **UX-004** ページは速やかに表示されなければならない。

<!-- rubicon-disable RB0402 -->
…
<!-- rubicon-enable -->
```

ファイル全体で止めたい場合は、front matterに `disable: [RB0402]` と書きます。

## 仕組み

```
Markdown ──► ブロック ──► IR (rubicon.spec/v1) ──► meta-lang ──► 証明 ──► 指摘を Markdown の行に戻す
               │              │                                     │
               └─ lint ───────┴─ 構造・言語・用語 ────────────────────┴─► human / agent / json / github / sarif
```

Markdownの解析には[pulldown-cmark](https://github.com/pulldown-cmark/pulldown-cmark)を使い、上記の書き方を辞書と正規表現で読み取ります。生成するmeta-langには行の対応表を持たせ、プロセス内でコンパイルします。meta-langの診断はすべて、元のMarkdownの行と、仕様に書いた日本語のラベルに戻して表示します。

## できないこと

- 読み取りは書き方の規約に基づいており、文意を理解しているわけではありません。IDも義務を表す語もない段落は要件として扱われません。ただしIDのない規範文は `RB0204` で指摘します。
- 矛盾の検出は、同じ形の文どうしの比較です。同じ述語で肯定と否定が食い違う文は見つけますが、世界知識が必要な矛盾は見つけられません。
- 整数の判定表は、宣言された定義域の上で証明します。定義域が宣言されていなければ、負の値を使う行がない限り0以上を仮定し、そのことを `RB0507` で伝えます。

## 関連プロジェクト

- [meta-lang](https://github.com/karamage/meta-lang) — rubiconの内部に組み込まれている形式仕様言語およびQuality Gateエンジン。
- [CC Harness Studio](https://github.com/karamage/cc-harness-studio) — コーディングエージェントのハーネスを設計・検証する macOS アプリ。Prose Studio の画面に rubicon を組み込み、仕様書をリアルタイムに検査するエディタとして使えます。

## 開発に参加する

[CONTRIBUTING.md](CONTRIBUTING.md)を参照してください。要点は `cargo build && ./target/debug/rubicon gate SPEC.md` です。

## ライセンス

MITまたはApache-2.0のいずれかを選べます。
