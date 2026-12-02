# StudyNotes

とてもシンプル。でも学習に必要な機能はすべて入った、Windows 用のノートアプリです。

- ノートは普通の **.md ファイル**（メモ帳や Obsidian でも開けます）
- **書いたまま整形表示**（カーソルのある行だけ記号が見える）。画像も本文中に表示、書式は下のツールバーからも付けられる
- `[[ノート名]]` で**ノート同士をリンク**（`[[` で候補表示、名前を変えるとリンクも自動で更新）
- **表**：行の頭で `/` → 大きさを選んで入れ、マス目のまま直接書ける。右クリックで行・列の追加削除、**セルの結合**、境目のドラッグで**列の幅**。セルに画像を貼って大きさも変えられる
- **2つのノートを左右に並べて表示**（Ctrl+クリックで反対側に開く）
- **暗記モード**：`==キーワード==` や `{{穴埋め}}` を塗りつぶし、クリックで1つずつ表示
- **フォルダ構造のエクスプローラー**、Ctrl+P のノート検索、全文検索、ピン留め
- **画像の貼り付け**（attachments フォルダに保存。同じ名前でも上書きしない）
- **AIチェック**：誤字・表記ゆれ・内容の誤りを指摘（OpenAI / DeepSeek / Gemini / Claude / OpenAI互換）
- **AIチャット**：ノートを参照しながら質問。要約・確認問題づくりもワンタッチ、回答はノートに挿入できる

詳しい仕様は [docs/SPEC.md](docs/SPEC.md) を見てください。

## インストール

1. [Releases](https://github.com/nagamine-rgb/studynotes/releases/latest) の **Assets** から `StudyNotes_x.y.z_x64-setup.exe` をダウンロード
2. ダウンロードしたファイルを実行（新しい版も同じ手順で上書きインストールできます。ノートは消えません）
3. 初回起動時にノートを保存するフォルダを選ぶ

> 署名のないアプリのため、初回は Windows SmartScreen の警告が出ることがあります。「詳細情報」→「実行」で起動できます。

## Android 版（スマホ）

PC 版から AI と 2画面を省いた、シンプルなスマホ版です（1パネル・編集・暗記・リンク・画像）。

1. [Releases](https://github.com/nagamine-rgb/studynotes/releases/latest) から `StudyNotes_x.y.z_android.apk` をスマホでダウンロードしてインストール
   （「提供元不明のアプリ」のインストールを許可する必要があります）
2. 初回起動時に「すべてのファイルへのアクセス」の設定画面が開くので、StudyNotes を許可して戻る
3. 「ノートフォルダを選ぶ」で、FolderSync などで同期しているフォルダ（FolderSync の「ローカルフォルダ」に設定したフォルダ。例：`/storage/emulated/0/Documents/StudyNotes`）を選ぶ

> 同じノートを PC とスマホで同時に編集すると、同期アプリが「競合コピー」を作ることがあります。片方で編集したら、同期が終わってからもう片方で開いてください。

## RedNote（秘密の日記・創作ノート）

StudyNotes の姉妹アプリです。使い方は同じで、**フォルダの中身をファイル名も含めてすべて暗号化**します。

- [Releases](https://github.com/nagamine-rgb/studynotes/releases) の `RedNote_<版>_x64-setup.exe`（Windows）／`RedNote_<版>_android.apk`（Android）
- StudyNotes と同時に起動できます（設定・APIキーも別々）
- はじめては**空のフォルダ**を選びます。表示される**回復キーは必ず控えてください**（スマホなどほかの端末で初めて開くときに1回入れます）
- 鍵は端末ごとに保存されるので、パスコードはいりません。同期先から中身は読めないままです
- ［今日の日記］とカレンダーで日記を書けます
- Dropbox などで同期しても、同期先には `data/英数字.sn` のようなファイルしか見えません

## AIチェックの準備

⚙ 設定 → AIチェック で

1. サービスを選ぶ
2. API キーを貼り付けて［保存］（Windows の資格情報マネージャーに保存され、ファイルには残りません）
3. ［一覧を更新］で、そのサービスで今使えるモデルを取得し、プルダウンから選ぶ

## よく使うショートカット

| 操作 | キー |
| --- | --- |
| ノート名でジャンプ | Ctrl+P |
| 全文検索 | Ctrl+Shift+F |
| 暗記モード | Ctrl+M（Space で次を表示） |
| 選択をキーワード化（`==` の付け外し） | Ctrl+H |
| 1画面 ⇔ 2画面 | Ctrl+\ |
| 太字／斜体／リンク | Ctrl+B ／ Ctrl+I ／ Ctrl+K |
| AIパネル | Ctrl+Shift+A |

## 開発

必要なもの：Node.js 22、Rust（stable）、Windows では WebView2（Windows 10/11 には標準で入っています）

```sh
npm install
npm run tauri dev      # 開発用に起動
npm test               # 画面側のテスト
cd src-tauri && cargo test   # Rust 側のテスト
npm run tauri build    # インストーラーを作成（Windows 上で実行）
```

### リリースの手順

RedNote は `src-tauri/tauri.rednote.conf.json` を重ねて作ります（`npx tauri dev --config src-tauri/tauri.rednote.conf.json`）。版番号はそのファイルの `version`、リリースの変更点は `docs/releases/rednote-v<版>.md`、タグは `rednote-v<版>` です。


1. `package.json`・`src-tauri/Cargo.toml`・`src-tauri/tauri.conf.json` の版番号を上げる
2. `docs/releases/v<版番号>.md` に変更点を書く
3. main に push → GitHub Actions がビルドし、その版のリリースがまだなければ、タグ `v<版番号>` を付けて Releases に自動で公開する

構成：Tauri 2（Rust）＋ TypeScript ＋ Vite、エディタは CodeMirror 6、表示は markdown-it。
