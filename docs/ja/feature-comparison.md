# エミュレーターの機能比較

<!-- markdownlint-configure-file {"MD013": {"tables": false}} -->

同じ行では、すべての製品を同じ操作・範囲で評価します。
対応予定の機能は加点しません。✅は記載範囲で利用可能、◐は一部不足または未検証、
❌は利用不可です。API全体との完全互換を表す記号ではありません。

[English](../en/feature-comparison.md) ·
[実装状態の原本](../../compatibility/features.json)

比較対象は、gcs-mimic（gcs-mimicの列は`0.5.0`に更新）、fake-gcs-server`v1.56.1`、
gcp-storage-emulator`v2026.07.19`です。基本比較は2026-10-23、
ファイル操作の追加調査は2026-10-24時点です。
本番に近いアクセスの追加調査（2026-11-08）では、0.14.0以降が必要なgcs-mimicの機能を加えています。該当するセルにはその旨を書いています。
[READMEの機能の比較](README.md#機能の比較)にはfloci-gcp 0.16.0も含まれます。
[確認結果（英語）](../en/evidence/product-comparison-1.0.2.md#feature-comparison)
を参照してください。

## バケットとファイル操作

| 同じ範囲で比較する操作 | gcs-mimic | fake-gcs-server | gcp-storage-emulator |
| --- | --- | --- | --- |
| バケットの作成・取得・空バケット削除 | ✅ | ✅ | ✅ |
| バケット一覧のprefix・ページ分割 | ✅ | ✅ | ◐ 全件一覧のみ |
| ファイルの保存・全体取得・削除 | ✅ | ✅ | ✅ |
| JSON multipartアップロード | ✅ | ✅ | ✅ |
| 再開可能アップロードの開始・送信・確定 | ✅ | ✅ | ✅ |
| 単一Rangeの取得 | ✅ | ✅ | ◐ 開始位置が必要 |
| オブジェクト一覧のページ分割 | ✅ | ✅ | ❌ |
| 現在のファイル本体をコピー | ✅ | ✅ | ✅ |
| 1回で完了するrewrite | ✅ | ✅ | ✅ |
| 継続トークンを使うrewrite | ✅ | ❌ | ❌ |
| 複数オブジェクトのcompose | ✅ | ✅ | ✅ |
| オブジェクトの世代履歴 | ✅ 永続化 | ◐ メモリのみ | ❌ |
| オブジェクトのsoft delete・復元（バケット・一括は除く） | ✅ | ❌ | ✅ |

コピーとrewriteはファイル本体の比較で、ACLや所有者の完全な再現を含みません。
Rangeは開始・終了・末尾からの取得が対象で、If-Rangeや透過的な展開は除きます。
composeはgcs-mimicの宣言済みローカル範囲で、1〜32個の世代を固定した入力を扱います。
soft delete・復元は[SDKスコアカード](../../sdk-scorecard/results/2026-10-29-5/summary.md)の
5つのSDKでの実行結果に基づきます。gcs-mimicのsoft deleteは既定で無効で、1秒以上の任意の保持期間を受け付けます。どちらもCloud Storageとは異なります。

| メタデータの操作 | gcs-mimic | fake-gcs-server | gcp-storage-emulator |
| --- | --- | --- | --- |
| 応答の`fields`選択 | ✅ 対応リソース | ❌ | ❌ |
| JSON読み取りのETag条件 | ✅ 対象GET | ❌ | ❌ |
| バケットlabels・既定classのPATCH | ✅ | ❌ 指定を無視 | ◐ キー単位の削除なし |
| バケットlabels・既定classのPUT | ✅ | ❌ | ❌ |
| オブジェクトの標準・独自メタデータPATCH | ✅ | ◐ null削除なし | ◐ マップを置換 |
| オブジェクトの標準・独自メタデータPUT | ✅ | ◐ 一部項目を保持 | ❌ |

バケットのPATCHは省略項目を保持します。PUTは指定したlabelsのマップを全置換します。
ネイティブのプロファイルでは、省略したlabels・versioning・CORS・lifecycle・保持ポリシー（Cloud Storageでの記録どおり）と
既定のイベントホールド（記録した他の項目から推定）を消します（storageClass・soft delete・アクセス設定は保持）。
fake-gcs-serverのプロファイルは省略項目を保持します。
オブジェクトのPUTは省略項目のリセットを含む置換で比較します。
標準メタデータはContent-Typeなどの内容属性で、オブジェクト本体は変更しません。
対象フィールド、nullの扱い、gcs-mimic独自の既定値は
[英語版の更新条件](../en/feature-comparison.md#metadata-update-comparison-criteria)
を参照してください。Google実環境との未検証事項は残っています。

## URL・権限・ブラウザー

| 同じ範囲で比較する操作 | gcs-mimic | fake-gcs-server | gcp-storage-emulator |
| --- | --- | --- | --- |
| path-styleのGET・HEAD・PUTで本体転送 | ✅ | ✅ public-host経由 | ◐ HEADなし |
| JSON APIの既定CORS | ✅ | ✅ | ❌ |
| バケットごとのXML CORSを強制 | ✅ ルールのないバケットは`cors_fallback`に従う。0.14.0以降では、permissiveの既定はfake-gcs-serverと同じくすべてのオリジンを許す`allow-all`、strictの既定は`none` | ❌ | ❌ |
| 無条件のバケットIAMを保存・取得 | ✅ | ❌ | ✅ 保存のみ |
| 既定ロールのバケットIAMを強制 | ✅ strict | ❌ | ❌ |
| `allUsers`と`allAuthenticatedUsers`の読取権限を区別 | ✅ strict | ❌ | ❌ |
| V4 RSA署名形式のGET・PUTで本体転送 | ✅ | ✅ 検証なし | ✅ 検証なし |
| V4 RSA署名と期限を検証 | ✅ 0.14.0以降では、permissiveでも`signed_urls=verify`で検証する。`signed_host_port=lenient`は、Go storageが署名するポートなしのhostを受け付ける。既定では、有効にした組み込みのテスト署名者自身の署名だけが対象 | ❌ | ❌ |
| 鍵の生成・登録なしで使え、エミュレーターが署名を検証する組み込みの署名者 | ✅ 鍵を公開済みの`test-signer@gcs-mimic.invalid`。`gcs-mimic test-signer credentials`がサービスアカウントの鍵ファイルを出力し、`url sign`は既定でこの署名者を使う。strictでは`test_signer=enabled`か、IDに宣言したときに有効。0.14.0以降が必要 | ❌ 署名を検証しないため署名者も不要 | ❌ 署名を検証しないため署名者も不要 |
| ブラウザーは匿名のまま、アプリのサーバーは認証情報なしで使う | 🚧 strictの信頼済みリスナー。公開しないポートで、認証情報のないリクエストを`trusted_principal`（既定は`roles/storage.admin`を持つ組み込みの`trusted-app@gcs-mimic.invalid`）として同じIAM・ACL・公開アクセス防止の判定にかける。ブラウザーからのリクエストと想定外のHostは拒否。構成の公開メインリスナーに対するChromiumの実行は済んでいるが、既知の差分が残るためDESIGN-101は`PARTIAL`。0.14.0以降が必要 | ❌ アクセス制御なし。すべて受け付ける | ❌ アクセス制御なし。すべて受け付ける |
| TLSで待ち受ける | ✅ | ✅ | ❌ |
| gRPC Storage v2を公式Goクライアントで使う（h2cまたはTLS。バケットCRUD・更新・IAM、オブジェクトの読み書き・一覧・更新・削除・復元、resumableの開始・照会・取消、範囲・双方向読み取り、rewrite・compose・move、Writer.Append・takeover・確定によるappendableオブジェクト。ゾーンのRapidバケットは扱わない） | ✅ JSON・XMLと状態・strict認可を共有 | ❌ Storage v1のみ | ❌ |
| 旧Storage v1 gRPC（比較対象の12 RPC。複数メッセージのInsertObject、プロジェクト省略のListBucketsを含む） | ✅ 記載したフィールド範囲 | ◐ InsertObjectは最初のメッセージのデータだけ | ❌ |
| ACL操作 | 🚧 バケット・既定オブジェクト・オブジェクトACLのCRUD、PATCH・PUTでの置換、既定ACLの継承。strictではオブジェクトACLをIAMと合わせて判定（[ACLの効果（英語）](../en/slices/acl-permission-effects.md)） | 🚧 メタデータ操作のみ。強制なし | 🚧 メタデータ・一覧のみ。強制なし |
| プロジェクトのHMACキー | 🚧 キーの管理と1回だけ表示するsecret | ❌ | ❌ |
| バケットの通知設定 | 🚧 保存・一覧と、ローカルPub/Subエミュレーターへの配信 | ✅ SDKスコアカードの往復 | ❌ |
| V4署名POST policyのフォームアップロード | ✅ RSA署名・条件・期限を検証 | ◐ RubyはPASS、Goは失敗 | ❌ |
| object retentionと顧客指定キー | 🚧 retentionを削除・上書きで強制。CSEKは読取時に照合し、ディスク上は暗号化しない | ❌ | ❌ |

署名らしいURLを受け付けることと、署名・期限・権限を検証することを分けています。
IAMの保存やCORSの成功も、アクセス制御を保証しません。
gcs-mimicの公開主体判定はローカルのstrictの範囲です。ACLとUBLAの効果と残る条件は[ACLの効果（英語）](../en/slices/acl-permission-effects.md)に記録しています。
組み込みの署名者、信頼済みリスナー、`cors_fallback`はエミュレーター独自の機能で、Cloud Storageの動作ではありません。
組み込みの署名者の秘密鍵は公開されていて、信頼済みリスナーはそのポートに届くものすべてにIDを与えるため、どちらもローカルの開発とテスト専用です。
[strictのローカル構成（英語）](../../examples/strict-local/README.md)はこれらを組み合わせたものです。
コンテナのsmoke testは、この構成をブラウザーではなくcurlで実行しています。

## ローカルでの使い方

| 同じ範囲で比較する操作 | gcs-mimic | fake-gcs-server | gcp-storage-emulator |
| --- | --- | --- | --- |
| APIで保存した本体を再起動後も保持 | ✅ | ✅ ファイル方式 | ✅ ディスク方式 |
| APIの保存先をバケット名・ファイル名で見る | ❌ 不透明な保存。`seed_dir`はフォルダを読み込むだけで、書き込みはしません | ✅ ファイル方式 | ✅ ディスク方式 |
| 外部編集後にhash・世代も整合させる | ❌ | ❌ | ❌ |
| 任意のメモリ保存モード | ✅ 上限付きRAM（`--backend memory`） | ✅ | ✅ |
| バケット・ファイルの初期ディレクトリ読込 | ✅ 毎回の起動時・稼働中に`seed_watch_interval_ms`ごとにフォルダを再反映する監視・明示的に有効にしたreseed | ✅ 起動・reseed | ❌ |
| 起動時の文書から、設定（CORS・versioning・プロジェクト・IAMポリシー）付きでバケットを作る | 🚧 `buckets_file`のJSON文書か、`GCS_MIMIC_BUCKETS`のインラインの文書。最初の`iamPolicy`を書け、既定の`buckets_mode=reconcile`は編集したフィールドを既存バケットに書き、`create`は既存バケットを保って適用しなかった編集を警告する。インライン・`iamPolicy`・reconcileは0.14.0以降、`buckets_mode`の名前とファイルでの既定は0.20.0以降が必要。クラッシュ境界とレビューのケースは未完了（DESIGN-062は`PARTIAL`） | ❌ 起動時のバケット文書なし。初期ディレクトリは設定なしでバケットを作る | ❌ 起動時のバケット文書なし |
| 公開済みのDockerイメージ | ✅ GHCR・Docker Hub（amd64・arm64） | ✅ | ✅ |
| 公開済みの単体バイナリ | ✅ macOS・Windows・Linux | ✅ | ❌ Pythonが必要 |

fake-gcs-serverは実ファイルの直接編集がGETに反映される場合もありますが、
hashや世代が古いまま残ります。[保存方式の調査](storage-backends.md)を参照してください。
gcs-mimicは起動のたびにreadinessより前に初期ファイルを反映し、
イメージは追加の設定なしで`/data`を読み込みます。fake-gcs-serverと同じく、起動時には本体やメタデータが
初期ファイルと異なるオブジェクト（APIでのメタデータ変更を含む）は新しい現行世代になります。
初期ファイルから書き込む内容と完全に同じオブジェクトだけは世代を変えずに残しますが、
fake-gcs-serverはこの場合も新しい世代を書き込みます。fake-gcs-serverは`/_internal/reseed`も備えています。
fake-gcs-serverには初期ファイルの監視がありませんが、gcs-mimicは稼働中も`seed_watch_interval_ms`
（既定は1000、0なら起動時だけ）ごとにフォルダを再反映し、`gcs-mimic seed wait`で1回の反映を待てます。
0.8.0以降は管理APIを明示的に有効にして`/_internal/reseed`を呼ぶこともできます。
fake-gcs-serverは、初期ファイルを消してもオブジェクトを削除しません。
gcs-mimicは、初期ファイルを消すと、初期ファイルの反映が公開したオブジェクトを削除します。
ただしAPIで変更したオブジェクトと、ホールドや保持期間で保護されたオブジェクトは残します
（[稼働中の反映（英語）](../en/slices/seed.md#passes-while-the-server-runs)）。

ディレクトリ同期は削除されました。`seed_dir`はフォルダを読み込むだけで、フォルダへは書き込みません。
ディスクへの保存は、停電耐性や同等の性能を保証しません。
速度・メモリ・サイズは、一般には製品間で順位を付けません。オブジェクトの読み取りに限ったfake-gcs-serverとの同条件の比較が1件あり、[読み取り経路の計測（英語）](../en/evidence/read-path-performance.md)に記録しています。

## 検証の範囲

他製品は固定した版のソースと文書を調査しています。
fake-gcs-serverにはバケットAPI比較とmacOSのファイル・CORS確認を実行しましたが、
製品全体のテストや他製品でのブラウザー検証は実施していません。
gcs-mimicのブラウザー検証は、信頼したHTTPSを使うChromiumの宣言済み範囲です。

操作ごとの証跡・出典と省略した詳細は[英語の比較表](../en/feature-comparison.md)、
機能IDごとの状態は[生成された機能表](feature-matrix.md)を参照してください。
このページは台帳と別の実装状態を管理しません。
