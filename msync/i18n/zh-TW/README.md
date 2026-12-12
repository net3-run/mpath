# 多路徑增量檔案同步

`msync` 是一款針對高延遲、隨機封包遺失與跨網路目錄分發的增量同步命令列工具，也可作為嵌入式函式庫使用。

它透過 [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) 建立控制通道，並在遠端自動啟動接收端；經由雙棧公共網路與覆蓋網路的四個通道並行打洞傳輸；打洞失敗時會回退到 [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) 的多路徑 TCP 聚合，並使用 DPLPMTUD 自適應探測路徑 MTU。

資料面採用 FastCDC 內容分塊、範圍摘要比對、零 RTT 增量直推與零拷貝 `Bytes` 封包流，並依實際線速自適應 `zstd` 透傳。目錄索引為扁平排序表搭配字首摘要，大檔案分塊、BLAKE3 根雜湊與分塊摘要皆在同一遍讀盤中完成。

## 效能比對

${ ./bench/overview.md }

## 安裝

客戶端與遠端接收端需同時安裝 `msync`。遠端未安裝時，命令列傳回退出碼 `127` 與安裝提示：

```bash
cargo install msync
```

若僅作為非同步增量同步函式庫整合，可在 `Cargo.toml` 中關閉預設的 `cli` 功能（`default-features = false`）。

## 使用

位置參數語法與常見目錄同步工具一致。首次經 SSH 建立控制通道後，即自動完成打洞並行傳輸：

```bash
# 將本機目錄推送到遠端
msync -avz ./src user@host:/srv/assets

# 預覽增量計劃並排除日誌與臨時檔案
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# 從遠端拉取到本機目錄
msync -avz user@host:/srv/assets ./dst
```

直連模式會在遠端監聽多個 UDP 埠，客戶端只需一個入口位址，握手階段會自動擴展到所有埠：

```bash
# 遠端監聽；:0 由系統指派埠，並在各會話間維持固定
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# 推送、拉取或雙向同步
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# 偵測本機 NAT 類型與雙棧/覆蓋網路候選位址
msync probe
msync probe --json
```

### 嵌入式函式庫

```rust
//! 示範在單執行緒 `hio` 執行環境中，使用 `StandaloneSecretAuth`、`bind_listener`、`serve_conn` 與 `run_pull` 進行本機迴圈拉取同步。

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

## 安全

直連 UDP/TCP 模式必須提供共享金鑰（`--secret` 或 `--secret-file`），若未提供會直接報錯退出，不再回退到內建預設值。僅限本機測試時可使用 `--insecure-dev-secret`。函式庫呼叫時若未設定 `SyncConfig::session_key`，會發出警示並使用公開開發金鑰；生產環境必須明確傳入。

資料面會依會話金鑰衍生方向性 AES-256-GCM 加密，針對每個封包進行驗證與重播防護；遭竄改或偽造的控制封包會在解密階段即被拒絕。金鑰在 `Debug` 輸出中會進行脫敏處理，釋放時清零。

落盤路徑解析以同步根目錄的檔案描述符為錨點：Linux 優先使用 `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`，其他 Unix 系統則逐層使用 `O_NOFOLLOW` 進行驗證，以防止符號連結逃逸。驗證與後續依路徑開啟檔案之間仍存在並發替換視窗；若要徹底消除 TOCTOU，需將落盤讀寫改為全量 fd 相對操作，這是後續改造項目。

## 狀態快取

同步根目錄下的 `.msync/` 會儲存分塊索引與同步基準，用於跳過未變更的檔案。狀態檔案附有 16 位元組驗證尾碼，寫入後會同步落盤並更新父目錄；若發生斷電或檔案遭截斷，快取在載入時會被捨棄，並依首次同步重新建立。

同一目錄同時只允許一個寫入會話：`.msync/state.lock` 由 `File::try_lock` 搶佔，第二個寫入者會直接報錯。演練模式不會建立此目錄。

## 參數

### 通用參數

- `-a`, `--archive`：歸檔同步預設，相容模式標記，啟用目錄遞歸。
- `-r`, `--recursive`：遞迴掃描目錄（預設啟用）。
- `-z`：啟用 `zstd` 傳輸壓縮預設。
- `-v`, `--verbose`：輸出傳輸統計詳細資訊。
- `-q`, `--quiet`：抑制非錯誤輸出。
- `-P`, `--progress`：輸出傳輸進度遙測。
- `-n`, `--dry-run`：演練同步計劃，不寫入或刪除磁碟檔案。
- `--stall-timeout <SECS>`：若超過指定秒數仍未有增量位元組到達或落盤，即中止（預設 `60`，`0` 為停用）。
- `--exclude <PATTERN>`：依萬用字模式排除路徑，可重複指定。
- `--subdir <PATH>`：將同步範圍限制在相對子目錄內。
- `--no-gitignore`：不讀取 `.gitignore`。
- `--ignore-file <PATH>`：指定自訂忽略規則檔案。
- `--delete`：將刪除操作同步至對端。
- `--conflict <POLICY>`：衝突裁決，可選 `newest`（預設）或 `keep-both`。
- `--watch`：持續監聽檔案系統變更並進行增量同步。

### 傳輸與連線

- `-p`, `--ssh-port <PORT>`：覆寫 SSH 連線埠。
- `-i`, `--identity <KEY_PATH>`：指定 SSH 私鑰，可重複指定。
- `--remote-bin <BIN>`：遠端執行的 `msync` 路徑，預設為 `msync`。
- `--strict-host-key <POLICY>`：SSH 主機金鑰策略，可選 `accept-new`（預設）、`strict`、`insecure`。
- `--tcp-only`：跳過 UDP 打洞，經 SSH 協調啟用 [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) 多路徑 TCP 聚合。
- `--ports <N>`：聚合的並行 UDP 埠數，範圍 `1..=8`，預設 `4`。
- `--tcp-conns <N>`：TCP 回退或 `--tcp-only` 模式下的並行 TCP 連線數，範圍 `1..=6`，預設 `3`，共用單一隨機監聽埠。
- `--workers <N>`：計算執行緒數，`0` 為自動分配。
- `--no-pin`：關閉 CPU 綁核親和性。
- `--cc <MODE>`：壅塞控制模式，可選 `highspeed`（預設）、`smooth`、`balanced`。
- `--compress <LEVEL>`：`zstd` 等級，可選 `auto`（預設）、`off`、`ultrafast`、`superfast`、`fastest`、`fast`、`balanced`、`strong`、`high`。

### 認證與輸出

- `--secret <TEXT>`：直連模式的共用密鑰。
- `--secret-ro`：以唯讀權限認證。
- `--secret-file <PATH>`：從檔案讀取共用密鑰。
- `--insecure-dev-secret`：允許內建開發密鑰，僅供本機測試。
- `--json`：以 JSON 輸出傳輸遙測。
- `-V`, `--version`：顯示版本資訊。

### 子命令

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`：監聽目錄；`--once` 等同於 `--max-sessions 1`。
- `push <SRC> <PEER> [REMOTE_SUBDIR]`：推送目錄或單一檔案。
- `pull <PEER> <DST> [REMOTE_SUBDIR]`：拉取到本機目錄。
- `sync <LOCAL_DIR> <PEER>`：雙向同步。
- `probe`：輸出本機 NAT 與介面剖析，可搭配 `--json`。

## 效能評測明細

${ ./bench/pairwise.md }

${ ./bench/local.md }

> 單機 Criterion 微基準（macOS arm64）：64 MiB 混合負載單遍 FastCDC + BLAKE3 約 966 MiB/s；10 萬條扁平索引插入約 21.1 ms（4.7 M 條/s）。

${ ./bench/detail.md }
