# リモート制御面の転送

`mpath-ssh` は `hio` の非同期ランタイム上で SSHv2 プロトコルスタックを直接実装し、外部の `ssh` サブプロセスや `tokio` に依存しません。リモートでサーバーを起動し、標準入出力を介して [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) の制御シグナルを転送できます。

`curve25519-sha256` による鍵交換、`chacha20-poly1305@openssh.com`、`aes256-gcm@openssh.com`、`aes128-gcm@openssh.com` による認証暗号化、OpenSSH 設定と `known_hosts` によるホスト検証、さらに `ssh-agent`、鍵ファイル、パスワード認証に対応しています。

## 使用法とインターフェース

```rust
//! リモートターゲットの解析、OpenSSH 設定ルールの読み込み、リモートコマンドのエスケープ、および `SshTarget` の初期化のデモ。

use mpath_ssh::{
  HostKeyPolicy, RemoteSpec, SshAuthConfig, SshTarget, parse_remote_spec, parse_ssh_config,
  shell_quote,
};

fn main() -> aok::Result<()> {
  let spec = parse_remote_spec("deploy@edge.example.com:/data/assets");
  let RemoteSpec::Remote {
    user,
    host,
    port,
    path,
  } = spec
  else {
    return Err(aok::anyhow!("expected remote SSH spec"));
  };

  let config_txt = "\
Host edge.example.com
  HostName 203.0.113.10
  User ops
  Port 2222
  StrictHostKeyChecking accept-new
";
  let rule_li = parse_ssh_config(config_txt);
  let target = SshTarget::resolve_with_rules(
    &host,
    user.as_deref(),
    port,
    None,
    Some(HostKeyPolicy::AcceptNew),
    &rule_li,
  );
  assert_eq!(target.user, "deploy");
  assert_eq!(target.hostname, "203.0.113.10");
  assert_eq!(target.port, 2222);

  let _auth = SshAuthConfig::default();
  let remote_cmd = format!(
    "{} --server --dir {}",
    shell_quote("msync"),
    shell_quote(&path)
  );
  println!("target={} remote_cmd={}", target.hostname, remote_cmd);
  aok::OK
}
```

### リモートターゲットの解析

`parse_remote_spec` は `user@host:path`、`[ipv6]:path`、`ssh://` 形式を解析します。`SshTarget` は `~/.ssh/config`（`ProxyJump` と `RequestTTY` を含む）とコマンドラインの上書きパラメータを組み合わせて、最終的な接続ターゲットを生成します。

### SSH クライアントと実行チャネル

`SshClient` は `hio` の非同期 TCP ストリームに基づいて転送ハンドシェイクを完了し、鍵ファイル、`ssh-agent`、またはパスワード認証に対応します（`SshAuthConfig` の `Debug` 出力はすべてマスキングされ、セッション破棄時に AEAD、`Poly1305`、`PadRng` の鍵素材をクリアします）。

`SshExecChannel` は単一の接続上でリモート実行チャネルを開放し、バイトウィンドウ方式で標準ストリームの双方向読み書きを行います。反復的なマルチホップ `ProxyJump`（深度上限 8）と、転送バイト数または時間に基づいてトリガーされるクライアント主導の KEX 鍵ローテーションに対応します。strict-KEX 下ではシーケンス番号をリセットし、待機中のタスクをウェイクアップします。`test-util` 機能を有効にすると、再利用可能な `MockSshServer` テストスタブをエクスポートできます。

### 制御チャネル

- `SshControlChannel`：認証済みの `SshExecChannel` 上で `ControlChannel` を確立し、`MPCTL1\n` 先頭フレームを読み取り、長さプレフィックス付きの [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) 制御メッセージを送受信します。リモート側に実行可能ファイルが存在しない場合（終了コード 127）は、インストールを促すエラーを返します。
- `StdioControlChannel`：サーバー側の実装で、標準入出力パイプに基づき、4 バイトのビッグエンディアン長さプレフィックス付きの [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) 制御メッセージを送受信します。

### ホスト鍵ポリシー

`HostKeyPolicy` は `~/.ssh/known_hosts` の署名検証動作を制御します：`Strict` は厳密に照合、`AcceptNew` は初回時に信頼して書き込み、`Insecure` は検証をスキップします。
