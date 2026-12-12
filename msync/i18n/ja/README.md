# 複数パスによる増分ファイル同期

`msync`は、高遅延・ランダムパケットロス・ネットワークをまたいだディレクトリ配信を想定した増分同期用のコマンドラインツールであり、組み込みライブラリとしても利用できます。

`[mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh)` を介して制御チャネルを確立し、リモート側で受信側を自動的に起動します。その後、デュアルスタックの公衆インターネットとオーバーレイネットワークの4チャネルで並行してホールパンキング転送を行います。ホールパンキングが失敗した場合は `[mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)` によるマルチ路TCP集約にフォールバックし、DPLPMTUDでパスMTUを適応的に探査します。

データ面ではFastCDCによるコンテンツチャンキング、範囲サマリの比較、ゼロRTT増分直接プッシュ、ゼロコピーの`Bytes`フレームストリームを使用し、実際の回線速度に応じて`zstd`を透過的に伝送します。ディレクトリインデックスはフラットなソート済みテーブルとプレフィックスサマリで構成され、大規模ファイルのチャンキング、BLAKE3ルートハッシュ、チャンクサマリの生成はいずれもディスクの1パス読み取り内で完了します。

## パフォーマンス比較

${ ./bench/overview.md }

## インストール

クライアントとリモート受信機に`msync`を同時にインストールする必要があります。リモート側にインストールされていない場合、コマンドラインは終了コード`127`とインストール案内を返します：

```bash
cargo install msync
```

非同期増分同期ライブラリとしてのみ統合する場合、`Cargo.toml`でデフォルトの`cli`機能を無効にできます（`default-features = false`）。

## 使用方法

位置引数の構文は一般的なディレクトリ同期ツールと一致します。初回にSSHで制御チャネルが確立されると、自動的にホールパンキングと並行転送が完了します：

```bash
# ローカルディレクトリをリモートにプッシュ
msync -avz ./src user@host:/srv/assets

# 増分同期計画をプレビューし、ログと一時ファイルを除外
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# リモートからローカルディレクトリにプル
msync -avz user@host:/srv/assets ./dst
```

ダイレクト接続モードでは、リモート側が複数のUDPポートでリッスンします。クライアントは入口のアドレスを1つ指定するだけで、ハンドシェイク段階で自動的に全ポートに拡張されます：

```bash
# リモートでのリッスン。:0はシステムがポートを割り当て、セッション間で固定します
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# プッシュ、プル、または双方向同期
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# 本機のNATタイプとデュアルスタック/オーバーレイネットワークの候補アドレスを探査
msync probe
msync probe --json
```

### 組み込みライブラリ

```rust
//! スレッド単一の`hio`実行環境で`StandaloneSecretAuth`、`bind_listener`、`serve_conn`、`run_pull`を用いてローカルループバックのプル同期を行うデモ。

use std::{
  env::temp_dir,
  fs,
  net::SocketAddr,
  path::PathBuf,
  process,
  time::{SystemTime, UNIX_EPOCH},
};

use hio::{Runtime, spawn_local};
use msync::{SeedPolicy, StandaloneSecretAuth, SyncConfig, bind_listener, run_pull, serve_conn};

fn make_temp_dir(tag: &str) -> aok::Result<PathBuf> {
  let nanos = SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map_or(0, |d| d.as_nanos());
  let path = temp_dir().join(format!("msync-example-{tag}-{}-{nanos}", process::id()));
  fs::create_dir_all(&path)?;
  Ok(path)
}

fn main() -> aok::Result<()> {
  let srv_dir = make_temp_dir("srv")?;
  let cli_dir = make_temp_dir("cli")?;
  fs::write(srv_dir.join("hello.txt"), b"msync standalone sync\n")?;

  let mut srv_cfg = SyncConfig::new(srv_dir.clone());
  srv_cfg.pin_cpu = false;
  srv_cfg.seed_policy = SeedPolicy::Public;
  let srv_auth = StandaloneSecretAuth::with_node_seed(b"demo-secret", b"server-node");

  let mut cli_cfg = SyncConfig::new(cli_dir.clone());
  cli_cfg.pin_cpu = false;
  let cli_auth = StandaloneSecretAuth::with_node_seed(b"demo-secret", b"client-node");

  let cli_dir_chk = cli_dir.clone();
  Runtime::new()?.block_on(async move {
    let listen: SocketAddr = "127.0.0.1:0".parse()?;
    let listener = bind_listener(listen, &srv_cfg).await?;
    let peer_addr_li = listener.local_addr_li();

    let srv_task = spawn_local(async move { serve_conn(listener, srv_cfg, srv_auth).await });
    let cli_stats = run_pull(peer_addr_li, cli_cfg, cli_auth).await?;
    let _srv_stats = srv_task
      .await
      .map_err(|_| aok::anyhow!("server task panicked"))??;

    let synced = fs::read_to_string(cli_dir_chk.join("hello.txt"))?;
    assert_eq!(synced, "msync standalone sync\n");
    println!(
      "synced {} bytes over {} ports",
      cli_stats.logical_bytes, cli_stats.ports_used
    );
    aok::OK
  })?;

  let _ = fs::remove_dir_all(srv_dir);
  let _ = fs::remove_dir_all(cli_dir);
  Ok(())
}
```

## セキュリティ

UDP/TCPのダイレクト接続モードでは共有シークレット（`--secret`または`--secret-file`）の提供が必須であり、指定がない場合は直接エラーで終了し、組み込みデフォルト値へのフォールバックは行われません。ローカルテストのみ`--insecure-dev-secret`が利用可能です。ライブラリ呼び出しで`SyncConfig::session_key`が設定されていない場合、警告が発行され公開開発シークレットが使用されますが、本番環境では明示的に渡す必要があります。

データ面はセッションキーから派生した方向性AES-256-GCMで暗号化し、パケットごとの検証とリプレイ保護を行います。改ざんまたは偽造された制御フレームは復号段階で拒否されます。シークレットは`Debug`出力ではマスキングされ、解放時にはクリアされます。

ディスクへの書き込みパスの解決は、同期ルートディレクトリのファイル記述子をアンカーとします。Linuxでは`openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`が優先され、その他のUnix系では段階的に`O_NOFOLLOW`で検証し、シンボリックリンクによる脱出を防ぎます。検証とその後のパスによるオープンとの間には依然として並行置換のウィンドウが存在するため、TOCTOUを完全に排除するには、ディスクへの読み書きをすべてfd相対操作に変更する必要があります。これは今後の改修項目です。

## 状態キャッシュ

同期ルートディレクトリ下の`.msync/`にはチャンクインデックスと同期ベースラインが保存され、変更されていないファイルのスキップに利用されます。状態ファイルには16バイトのチェックサムが末尾に付与され、書き込み後に同期してディスクにフラッシュし、親ディレクトリを更新します。停電や切断による破損キャッシュは読み込み時に破棄され、初回同期として再構築されます。

同一ディレクトリでの書き込みセッションは1つに限定されます。`.msync/state.lock`は`File::try_lock`によって争奪され、2番目の書き込み試行は直接エラーになります。演習モードではこのディレクトリは作成されません。

## パラメータ

### 共通パラメータ

- `-a`, `--archive`：アーカイブ同期のプリセット。互換性モードのフラグであり、ディレクトリの再帰を有効にします。
- `-r`, `--recursive`：ディレクトリを再帰的にスキャンします（デフォルトで有効）。
- `-z`：`zstd`による転送圧縮のプリセットを有効にします。
- `-v`, `--verbose`：転送統計の詳細を出力します。
- `-q`, `--quiet`：エラー以外の出力を抑制します。
- `-P`, `--progress`：転送進捗のテレメトリを出力します。
- `-n`, `--dry-run`：同期計画を演習モードで実行し、ディスクへのファイル書き込みや削除は行いません。
- `--stall-timeout <SECS>`：指定された秒数を超えて増分バイトが到着しない、またはディスクへの書き込みが行われない場合に中止します（デフォルト`60`、`0`で無効）。
- `--exclude <PATTERN>`：ワイルドカードパターンでパスを除外します。複数回指定可能です。
- `--subdir <PATH>`：同期範囲を相対サブディレクトリ内に限定します。
- `--no-gitignore`：`.gitignore`を読み込みません。
- `--ignore-file <PATH>`：カスタムの無視ルールファイルを指定します。
- `--delete`：相手側に削除操作を同期します。
- `--conflict <POLICY>`：競合時の解決方針。`newest`（デフォルト）または`keep-both`が選択可能です。
- `--watch`：ファイルシステムの変更を継続的に監視し、増分同期します。

### 転送と接続

- `-p`, `--ssh-port <PORT>`：SSH接続ポートを上書きします。
- `-i`, `--identity <KEY_PATH>`：SSHの秘密鍵を指定します。複数回指定可能です。
- `--remote-bin <BIN>`：リモートで実行する`msync`のパスを指定します。デフォルトは`msync`。
- `--strict-host-key <POLICY>`：SSHホストキーのポリシー。`accept-new`（デフォルト）、`strict`、`insecure`が選択可能です。
- `--tcp-only`：UDPホールパンキングをスキップし、SSHによる調整で`[mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)`のマルチ路TCP集約を有効にします。
- `--ports <N>`：集約する並行UDPポート数。範囲は`1..=8`、デフォルトは`4`。
- `--tcp-conns <N>`：TCPフォールバック時または`--tcp-only`時の並行TCP接続数。範囲は`1..=6`、デフォルトは`3`。単一のランダムなリッスンポートを共有します。
- `--workers <N>`：計算用スレッド数。`0`で自動割り当て。
- `--no-pin`：CPUコアへのアフィニティ設定を無効にします。
- `--cc <MODE>`：混雑制御モード、指定可能値 `highspeed`（デフォルト）、`smooth`、`balanced`。
- `--compress <LEVEL>`：`zstd` の圧縮レベル。指定可能値：`auto`（デフォルト）、`off`、`ultrafast`、`superfast`、`fastest`、`fast`、`balanced`、`strong`、`high`。

### 認証と出力

- `--secret <TEXT>`：ダイレクト接続モード用の共有シークレット。
- `--secret-ro`：読み取り専用権限で認証する。
- `--secret-file <PATH>`：ファイルから共有シークレットを読み込む。
- `--insecure-dev-secret`：組み込みのデベロッパー用シークレットを許可。ローカルテスト専用。
- `--json`：転送テレメトリを JSON 形式で出力する。
- `-V`, `--version`：バージョン情報を表示する。

### サブコマンド

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`：ディレクトリを配信する。`--once` は `--max-sessions 1` と同等。
- `push <SRC> <PEER> [REMOTE_SUBDIR]`：ディレクトリまたは単一ファイルをプッシュする。
- `pull <PEER> <DST> [REMOTE_SUBDIR]`：ローカルディレクトリにプルする。
- `sync <LOCAL_DIR> <PEER>`：双方向同期。
- `probe`：ローカル機の NAT およびインターフェースプロファイルを出力。`--json` と組み合わせて使用可能。

## パフォーマンス評価の詳細

${ ./bench/pairwise.md }

${ ./bench/local.md }

> シングルマシンによる Criterion マイクロベンチマーク（macOS arm64）：64 MiB 混合ワークロード 1 パス FastCDC + BLAKE3 約 966 MiB/s；フラットインデックス 10 万条の挿入に約 21.1 ms（4.7 M 条/s）。

${ ./bench/detail.md }
