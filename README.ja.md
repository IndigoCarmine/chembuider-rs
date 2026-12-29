# chembuider-rs

*[English README →](README.md)*

Rust 製の **2D 化学構造式エディタ** を提供する [egui](https://github.com/emilk/egui) ウィジェット
ライブラリです。骨格式、立体結合、環・官能基テンプレート、2D 自動クリーンアップ、MOL2 / SMILES 出力、
そして（Windows 上では）ChemDraw 互換のクリップボード連携をサポートします。

中心となる型は [`ChemStructEditor`](src/widget/mod.rs) で、アプリ内に1つ保持して毎フレーム
`editor.ui(ui)` を呼ぶイミディエイトモードのウィジェットです。ツールバー・メニュー・ファイル
ダイアログといったアプリ固有の部分はホストアプリ側に置きます。完全な実装例は
[`examples/editor.rs`](examples/editor.rs) を参照してください。

## 機能

- **描画ツール** — Select / Bond / Eraser。ホバーのハイライトとスナップに対応。
- **原子・元素** — ヘテロ原子や電荷をワンキーで配置。炭素は省略表示し、暗黙の水素（CH₃, OH,
  NH₂ …）を下付き文字で補完。
- **リッチラベル** — 原子ラベルはベースラインを正確に揃えた本物の上付き・下付き文字で描画
  （NH₃⁺, SO₄²⁻）。カスタムラベルは上付き・下付き・太字・斜体の軽量マークアップに対応
  （[リッチテキストラベル](#リッチテキストラベル) を参照）。
- **結合** — 単結合 / 二重結合 / 三重結合（クリックで切り替え）に加え、楔（wedge）・破線楔（hash）・
  太線（bold）・破線（dashed）・波線（wavy）の立体結合。
- **テンプレート** — 環（3〜10 員環）、ジグザグ鎖、ベンゼン、組み込みの官能基**フラグメント**
  （Boc, Cbz, CF₃, CO₂Me, TMS, BPin …）。フラグメントは追加可能。
- **編集操作** — 投げ縄 / `Ctrl`+ドラッグの四角形 / ダブルクリック選択、ドラッグ（または任意の場所からの `Shift`+ドラッグ）で移動、`Alt`+ドラッグで回転、原子の上に
  ドラッグして結合、`Delete` で削除。
- **2D クリーンアップ** — 力学モデルによるレイアウト緩和。**バックグラウンドスレッド**で実行され
  UI を固めず、途中キャンセルも可能。
- **原子価ヒント** — 結合数が過剰な原子を赤い破線の円で警告。
- **エクスポート** — `molecule::mol2::to_mol2_string` で Tripos **MOL2** 形式を、
  `molecule::smiles::to_smiles` で正準 **SMILES**（ケクレ表記・決定論的・立体情報なし）を出力。
- **クリップボード（Windows）** — 構造を ChemDraw 互換の **CDX**・透過**画像**・**OLE** オブジェクト
  としてコピー/ペースト。PowerPoint に貼り付けると編集可能な ChemDraw 図として埋め込まれます。

## クイックスタート

同梱のエディタアプリを起動します:

```sh
cargo run --example editor
```

## 自分のアプリに組み込む

クレートと、対応する egui / eframe を依存に追加します:

```toml
[dependencies]
chembuider-rs = { git = "https://github.com/IndigoCarmine/chembuider-rs" }
eframe = "0.37"
```

ウィジェットは `egui` のみに依存します（`chembuider_rs::egui` として再エクスポートしているので、
常にバージョン整合した API を使えます）。任意の `egui::Ui` に埋め込めます:

```rust
use chembuider_rs::{egui, ChemStructEditor};

#[derive(Default)]
struct MyApp {
    editor: ChemStructEditor,
}

impl eframe::App for MyApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // エディタを描画し、このフレームの入力を処理する。
        // 構造が変更されたフレームでは `true` を返す。
        let _changed = self.editor.ui(ui);
    }
}
```

`ChemStructEditor::default()` は**ファイル I/O を行いません** — 組み込みのショートカットと
フラグメント（`Config::embedded()`）を使います。ユーザーのショートカット/フラグメントを
ディスクから読み込みたい場合は `editor.config = Config::load();` を代入してください
（example アプリはこの方法を採っています）。

## 操作方法

### ツール

| ツール | 操作 |
| --- | --- |
| **Select** | クリック / 投げ縄ドラッグで選択 ・ `Ctrl`+ドラッグ（macOS は `⌘`）で四角形を描くと、囲んだものを選択に加える（どのツールでも） ・ ダブルクリックで分子全体 ・ `Ctrl`+`A`（macOS は `⌘`+`A`）ですべて選択 ・ 何もない場所のダブルクリックで図全体を表示（Bond・Arrow・Text 以外のどのツールでも。この 3 つではそこへのクリックが描画になるため） ・ ドラッグで移動、または `Shift`+ドラッグでどこから始めても選択を移動（Arrow・曲矢印以外のどのツールでも） ・ 選択の上に出るハンドルをドラッグして 15° 刻みで回転（`Shift` で自由回転）、または `Alt`+ドラッグで回転 ・ `Ctrl`+`R`（またはハンドルをダブルクリック）で角度を数値入力して回転 ・ `Ctrl`+`Shift`+`F`（またはハンドル左のボタン）で、選択から 1 本だけ出ている結合を軸に反転 ・ `Delete` で削除 |
| **Bond** | 選んである元素と違う原子をクリックするとその元素に差し替え、同じ元素の原子なら鎖を伸ばす ・ 原子→原子へドラッグで結合 ・ 結合をクリックで単/二重/三重を切り替え |
| **Eraser** | 原子や結合をクリックして削除。ドラッグすると、通った所にあるものをすべて削除 |
| **Shape** | ほかのツールにないものをドラッグやクリックで描く: 共鳴・逆合成などの矢印、化学記号（原子をクリックすると孤立電子対をその横に置く）、図形、軌道、TLC プレート ・ 選択中のハンドルをドラッグして変形（`ShapeKind` と `PageShape` を参照） |

どのツールでも、マウスホイール（またはピンチ）でカーソル位置を中心にズームし、中ボタンか
右ボタンのドラッグで表示をパンします。macOS ではトラックパッドの2本指スワイプでもパンします
（ほかの OS では egui がホイールと区別できないため、ズームになります）。`Shift`+ホイールは横方向の
パンです。上のツールのドラッグは左ボタンの操作なので、中ボタン・
右ボタンのドラッグはパンするだけで、投げ縄選択や選択の変更、原子の移動にはなりません。右ボタンは
ポインタが数ピクセル動いてからパンを始めます。それより動かない右クリックはクリックのままで、
ホストのコンテキストメニューを開きます（ドラッグでは開きません）。

### キーボード

キャンバスにホバー中、単キーで元素・フラグメント・テンプレートを配置できます。macOS では `⌘` が
`Ctrl` の代わりになります（`Ctrl` も効きます）。例:

| キー | 結果 |
| --- | --- |
| `o` / `n` / `s` / `f` | OH ・ NH₂ ・ SH ・ F |
| `O` / `N` | 単独の O ・ 単独の N 原子 |
| `2` | カルボニル（=O） |
| `a` / `3` | ベンゼン環 |
| `4`〜`8` | 4〜8 員環 |
| `z` / `Z` | ジグザグ鎖 |
| `+` / `-` | 電荷を増やす / 減らす |
| `Ctrl`+`K` | レイアウトをクリーンアップ |
| `Ctrl`+`Z`| undo（元に戻す） |
| `Ctrl`+`Y` / `Ctrl`+`Shift`+`Z`| redo（やり直し） |
| `Ctrl`+`C` / `Ctrl`+`V` | コピー / ペースト（Windows） |
| `Esc` | 進行中のドラッグや開いている入力ボックスがあればそれを取り消す（選択は残る）。なければ選択を解除（どのツールでも） |
| `Ctrl`+`0` | 構造全体がキャンバスに収まるように表示（何もない場所のダブルクリックでも同じ） |
| `Ctrl`+`1` / `2` / `3` / `4` | Select / Bond / Eraser / 3D 回転ツールに切り替え |

テキスト欄（ラベル編集ボックスやツールバーの入力欄）にフォーカスがある間、キャンバスはツールの
キー・マウス操作と中ボタン・右ボタンのパン、`Ctrl`+`C` / `Ctrl`+`V`、`Ctrl`+`0` を受け付けません。
undo/redo、`Ctrl`+`K`、`Ctrl`+`1`〜`4` はその間もキャンバスに効きます。クリーンアップの
実行中は、ツールのキー・マウス操作と中ボタン・右ボタンのパンが止まり、`Ctrl`+`K`（中止）、`Ctrl`+`0`、
ズーム、`Ctrl`+`1`〜`4`、コピー / ペーストは効きます。実行中の undo はクリーンアップを取り消して
開始前の構造に戻し、redo とペーストはクリーンアップをその時点の配置で止めてから行われます。詳しい一覧は
[docs/MANUAL.ja.md](docs/MANUAL.ja.md) §2 を参照してください。

結合の上では、結合に意味のあるキー（`w` 楔、`h` 破線楔、`b` 太線、`d` 破線。楔の細い側はポインタに
近い原子）は、元素を表すキーでもあっても結合に効きます。

キーは続けて打てます。フラグメントは第 2 の接続位置（JSON の `next_attach_idx`、省略可）を持つことが
でき、それをキーで描いたあとは、ポインタが動くまで、ポインタの下の原子よりもその位置に次のキーが
効きます。鎖・`e`・環にはあり、環の原子の上で `1` `q` と打つとメトキシ基になります。ほかの基では対象は
変わりません。

原子を 2 個以上選択し、その 1 つの上で原子キー・`x`・ラベル（`` ` ``）を使うと、選択した原子すべてに
Undo 1 回分で適用されます。例: 3 つの OH をクリックし、`` ` `` → `OC12H25` → `Enter`。分子全体が
選択されているときは、その 1 原子だけに効きます。

選択した原子は `Shift`+矢印（または `Ctrl`+矢印）で移動、`Alt`+矢印で回転できます。
編集可能なキーマップの全体は [`assets/default_config.json`](assets/default_config.json) にあります。

egui の既定の `zoom_with_keyboard` も `Ctrl`+`0` を「GUI の倍率を元に戻す」に使うため、`Ctrl`+`+`/`-` で
GUI の倍率を変えていた場合は同時に元に戻ります。ホストアプリは
`ctx.options_mut(|o| o.zoom_with_keyboard = false)` でこれを止められます。

## リッチテキストラベル

原子ラベルは専用のリッチテキストレンダラ（`widget::rich_text`）で描画されます。スタイルごとの
テキスト片をそれぞれ独立したガレー（galley）としてレイアウトし、ベースラインを厳密に計算して
配置するため、上付き・下付き・太字・斜体がどのズーム倍率でもきれいに描画されます。水素数は
下付き、電荷は上付きに自動でなります（NH₃⁺, SO₄²⁻）。

ラベルは ChemDraw の描画慣習に従います: ラベル全体の外接矩形ではなく**元素記号そのもの**が
原子座標にセンタリングされ、結合が右から来る場合は水素が空いている側に反転し（HO–, H₂N–）、
結合線はラベルを貫通せず境界でトリミングされます。多数の構造での描画確認には
`cargo run --example render_gallery` が使えます（`tests/fixtures/rendering/` の RDKit 生成
フィクスチャを、生座標とクリーンアップ後の 2 通りでヘッドレス描画し BMP を出力）。

カスタムラベル（原子上で `` ` `` キーを押して編集）と単体の `RichLabel` ウィジェットは、次の
軽量マークアップを解釈します。

| 記法            | 結果                                    |
|-----------------|-----------------------------------------|
| `_2` / `_{aq}`  | 下付き（1 文字 / `{}` グループ）        |
| `^+` / `^{2-}`  | 上付き（1 文字 / `{}` グループ）        |
| `**text**`      | 太字                                    |
| `//text//`      | 斜体                                    |
| `\x`            | リテラル `x`（エスケープ）              |

例えば `CO_2Et` は CO₂Et、`//t//Bu` は *t*Bu と描画されます。レンダラはホストアプリからも
使えるよう公開されています。

```rust
use chembuider_rs::{RichLabel, RichText};

ui.add(RichLabel::new("[Cu(NH_3)_4]^{2+}").size(20.0)); // egui ウィジェットとして
RichText::parse("SO_4^{2-}")                            // あるいは Painter に直接描画
    .paint(&painter, pos, egui::Align2::CENTER_CENTER, &style);
```

## 表示言語

ウィジェットのラベル・メニュー・メッセージ（解析パネル、結合メニュー、ibisOffice 用エディタ）は、
日本語・英語・簡体字中国語・繁体字中国語・スペイン語・フランス語・ドイツ語・ポルトガル語（ブラジル）・
韓国語・ロシア語・イタリア語で表示できます。言語はプロセス全体で一度設定します。

```rust
use chembuider_rs::i18n::{self, Language};

i18n::set_language(Language::Ko);
// BCP-47 タグや POSIX ロケールから
i18n::set_language(Language::from_tag("zh-TW").unwrap_or(Language::En));
```

設定しない限り表示は変わりません（英語。従来のフラグ `AnalysisPanel::ja` や
`bond_menu(ui, bond, true)` を指定した箇所は日本語）。IUPAC 名はどの言語でも英語です。
中国語・日本語・韓国語の表示にはそれらの字形を持つフォントが必要で、
`widget::fonts::add_cjk_ui_font(&mut fonts, language)` がシステムのフォントを追加します
（簡体字・繁体字・韓国語では YaHei / JhengHei / Malgun Gothic、PingFang SC / TC /
Apple SD Gothic Neo、Noto Sans CJK SC / TC / KR を優先し、それ以外では日本語フォント）。

## 設定

`Config` はキーボードショートカット、描画スタイル（ラベルサイズ、結合の太さ、破線間隔 …）、
フラグメントライブラリを保持します。デフォルトはクレートに組み込まれています。`Config::load()`
は加えてカレントディレクトリの `chembuilder_config.json` と `fragments/` ディレクトリを読み込み、
`Config::save()` はそれらを書き戻します。`Config::load_from(dir)` と `Config::save_to(dir)` は
同じことを任意のディレクトリ（ユーザーの設定ディレクトリなど）で行うので、設定がプログラムを
起動した場所に左右されません。`Config::is_saved_in(dir)` はそのディレクトリに保存済みの設定が
あるかを返します。新しいフラグメントは example アプリのツールバーから直接保存できます。

## ibisOffice で ChemDraw オブジェクトを編集する

`chembuilder-office`（feature `office`、Windows）は ibisOffice の外部エディタです。
埋め込まれる構造式は ChemDraw のオブジェクト（`ChemDraw_x64.Document.6.0`、`CONTENTS` に CDX）
なので、ibisOffice で保存したファイルは PowerPoint/Word/Excel + ChemDraw でそのまま開いて編集
でき、その逆も同様です。

```sh
cargo build --release --features office --bin chembuilder-office
target/release/chembuilder-office --install-ibis-handler   # %APPDATA%\ibisOffice\embed-handlers\chembuilder.toml を書き出す
```

ibisOffice では次のことができます。

- ChemDraw オブジェクトをダブルクリックすると ChemBuilder で編集でき、編集は自動的に文書へ反映されます
- ChemDraw（または ChemBuilder）でコピーした構造式を Ctrl+V すると ChemDraw オブジェクトとして貼り付けられます
- 挿入 ▸ オブジェクト ▸ ChemBuilder で新規作成、▸ ファイルから で `.cdx` を挿入できます
- オブジェクトを Ctrl+C すると Office や ChemDraw にそのまま貼り付けられます

Office が保存した ChemDraw のプレビュー（ベクター EMF）は画面上では ChemBuilder が描き直します。
ファイル内のプレビューはオブジェクトを編集するまで元のまま保持されます。単体で
`chembuilder-office file.cdx` と起動すると CDX ファイルを編集できます。プロトコルは ibisOffice
が公開している仕様から実装しており、ibisOffice のコードは含みません。

## 対応プラットフォーム

エディタ本体はクロスプラットフォームです。CDX / 画像 / OLE の**クリップボード**機能は Windows
専用で（`#[cfg(windows)]` でガード）、他のプラットフォームではコピー/ペーストはプレーンテキストに
フォールバックします。

example は wgpu ではなく eframe の **glow**（OpenGL）バックエンドを使用します。これは現行の
Windows ツールチェインで発生する wgpu-hal の Direct3D12 ビルド不具合を回避するためです。

## プロジェクト構成

```
src/lib.rs            ライブラリのルートと公開 API
src/widget/           ChemStructEditor ウィジェット（描画 + 操作）
src/molecule/         データモデル、MOL2、SMILES、2D クリーンアップ、CDX/画像/OLE（Windows）
src/config.rs         ショートカット、スタイル、フラグメントライブラリ
src/bin/clipdump.rs   診断ツール: クリップボードの各フォーマットをダンプ（Windows）
examples/editor.rs    完全なホストアプリ
examples/render_gallery.rs  描画フィクスチャのヘッドレス BMP ギャラリー
scripts/gen_test_structures.py  tests/fixtures/rendering/ の RDKit 生成スクリプト
assets/               デフォルト設定と組み込みフラグメント JSON
```

## 既知の制限

ChemDraw 文書への保存（`molecule::cdx::merge_into_cdx`。CDXML での保存もこれを通ります）は、文書の
設定、エディタが表示しないオブジェクト、そしてエディタがモデル化していない原子・結合ごとの ChemDraw
の情報（同位体、ラジカル、enhanced stereo、クエリの制約とクエリ結合次数、元素リストと汎用ニックネーム
（`R`）、原子番号、他のプログラムのオブジェクトタグ）を保ちます。エディタはこれらを表示も編集もしません
が、編集によって正しくなくならない限り書き戻します。元素を変えた原子はこれらを失い、原子の結合が
変わるとその原子の enhanced stereo が、結合の次数や立体が変わるとその結合のクエリ次数が外れます。
保存しても残らないもの：

- ChemDraw が保存した CIP 表示（R/S, E/Z）、結合の幾何、化学的な警告。編集で正しくなくなり得るので
  書きません。ChemDraw が保存のたびに付け直す Z 順、原子 ID、「要クリーンアップ」フラグも書きません。
- 略号（ニックネーム）の隠れた構造、リンクノード、多点・可変結合ノード、代替グループ、組成式ノード。
  テキストのラベルとして書き戻します。
- 他のオブジェクトを ID で指すプロパティ（ノードの結合順序、結合の巡回順序・交差結合・結合点）と、
  ノード・結合・フラグメントを指す文書内の他のオブジェクト（エディタが読むブラケット・曲がった矢印・
  反応表を除く）。構造を書くときに ID を振り直すためです。
- フラグメント自身のプロパティとオブジェクトタグ（このライブラリのドロップシャドウを除く）。
- CDXML では、CDXML コーデックが知らない属性（新しい ChemDraw が加えたもの）は読まれず、CDX から
  読んだプロパティのうち CDXML に名前のないものは書かれません。
- 新しい文書としての書き出し（`molecule_to_cdxml`・`molecule_to_cdx_document`）は、読み込んだページの
  図形（四角、楕円、軌道、TLC プレートなど）を元の種類のオブジェクトとして書きます。軌道と TLC の
  デザインはこのライブラリの表示なので、ChemDraw では ChemDraw の見た目になります。
- ChemDraw のクリップボードから貼り付けた構造は、エディタがモデル化している情報だけを持ちます。

## ステータス

1.0 以前で開発中です。公開 API はマイナーバージョン間で変更される可能性があります。

## ライセンス

Copyright © 2026 IndigoCarmine.

[MIT](LICENSE-MIT) または [Apache-2.0](LICENSE-APACHE) のどちらか好きな方（MIT OR Apache-2.0）の下でライセンスされています。
