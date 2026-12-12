# 遠端控制面傳輸

`mpath-ssh` 在 `hio` 非同步運行環境上直接實作 SSHv2 協定堆疊，不依賴外部 `ssh` 子程序或 `tokio`。它可以在遠端啟動服務端，並透過標準輸入輸出傳遞 [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) 控制訊號。

支援 `curve25519-sha256` 金鑰交換、`chacha20-poly1305@openssh.com`、`aes256-gcm@openssh.com` 與 `aes128-gcm@openssh.com` 認證加密、OpenSSH 設定與 `known_hosts` 主機驗證，以及 `ssh-agent`、金鑰檔案與密碼認證。

## 使用與介面

```rust
//! 示範解析遠端目標、讀取 OpenSSH 設定規則、轉義遠端命令並初始化 `SshTarget`。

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

### 遠端目標解析

`parse_remote_spec` 解析 `user@host:path`、`[ipv6]:path` 與 `ssh://` 格式。`SshTarget` 結合 `~/.ssh/config`（含 `ProxyJump` 與 `RequestTTY`）與命令列覆寫參數，產生最終連線目標。

### SSH 客戶端與執行通道

`SshClient` 基於 `hio` 非同步 TCP 流完成傳輸握手，支援金鑰檔案、`ssh-agent` 或密碼認證（`SshAuthConfig` 的 `Debug` 輸出全量脫敏，會話銷毀時將 AEAD、`Poly1305` 與 `PadRng` 金鑰資料歸零）。

`SshExecChannel` 在單一連線開啟遠端執行通道，以位元組視窗雙向讀寫標準流；支援迭代式多跳 `ProxyJump`（深度上限 8）與依傳輸位元組數或時長觸發的客戶端主動 KEX 金鑰輪換，strict-KEX 下重設序號並喚醒等待任務。啟用 `test-util` 功能可匯出可重用的 `MockSshServer` 測試替身。

### 控制通道

- `SshControlChannel`：在已認證的 `SshExecChannel` 上建立 `ControlChannel`，讀取 `MPCTL1\n` 前導幀，收發長度前綴的 [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) 控制訊息；遠端缺少可執行檔案（傳回碼 127）時回傳安裝提示錯誤。
- `StdioControlChannel`：服務端實作，基於標準輸入輸出管道收發附 4 位元組大端長度前綴的 [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) 控制訊息。

### 主機金鑰策略

`HostKeyPolicy` 控制 `~/.ssh/known_hosts` 的簽章驗證行為：`Strict` 嚴格比對，`AcceptNew` 首次信任並寫入，`Insecure` 跳過驗證。
