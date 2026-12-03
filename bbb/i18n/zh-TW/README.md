# 跨平台多路徑弱網終端

`bbb` 是跨平台弱網互動終端與單行命令執行工具。它用 [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) 完成 SSH 控制面引導並自動拉起遠端會話，透過 [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) 同時嘗試公網 IPv4 / IPv6、覆蓋網與 LAN 四通道 UDP 打洞及共享 TCP 聚合，由 [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) 提供狀態同步、游標樣式透傳與本機按鍵預測。

所有會話共享同一背景守護程序埠池。Wi-Fi 與蜂巢網路切換或臨時斷網後自動重新打洞並恢復原會話，無需退出遠端終端或重新載入 `tmux`。

## 效能對比

${ ./bench/overview.md }

## 安裝

兩端同時執行 `bbb`。可在本倉庫建置後依 `~/.config/action` 設定分發，或直接本機編譯：

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## 使用

互動式登入與單行命令的語法與 `ssh` 一致；遇到 TTY 與遠端命令時依 SSH 慣例自動分配或略過 PTY。

```bash
# 互動式登入遠端終端
bbb user@host

# 遠端單行命令執行（不分配 PTY）
bbb user@host ls -la

# 強制分配 PTY 進入遠端互動式程式
bbb -t user@host tmux attach

# 不經 SSH 直連已知守護埠与会話 UUID
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# 重新啟動遠端守護程序（升級遠端 bbb 後執行）
bbb --restart user@host

# 只重新啟動本機守護程序
bbb --restart

# 查看本機 bbb 行程、連線與打洞狀態
bbb --status

# 同時查看遠端主機狀態（經 SSH 擷取一次快照）
bbb --status user@host

# 機器可讀輸出
bbb --status --json
```

用戶端與遠端 `bbb` 的引導協定不一致時，會在引導階段直接報出版本不匹配，不會靜默降級。升級兩端二進位檔後，用 `bbb --restart user@host` 讓遠端守護程序換用新二進位檔；重新啟動會終止該守護程序上正在運行的會話。

### 命令列參數

- `-t`, `--tty`：即使指定了遠端命令也強制分配偽終端。
- `-T`, `--no-tty`：禁用偽終端分配，不可與 `-t` 混用。
- `-p`, `--port <PORT>`：覆寫遠端 SSH 埠。
- `-i`, `--identity <PATH>`：指定 SSH 私密金鑰路徑。
- `--ssh-host-key <POLICY>`：SSH 主機金鑰策略，可選 `strict`、`accept-new`（預設）、`no`。
- `--remote-bin <BIN>`：遠端透過 SSH 拉起的 `bbb` 可執行檔名稱，預設 `bbb`。
- `--predict <MODE>`：本機回顯預測，可選 `always`（預設）、`adaptive`、`never`、`experimental`。
- `--ports <N>`：每個位址族併行綁定的 UDP 埠數，範圍 `1..=8`，預設 `4`。
- `--tcp-only`：禁用 UDP 打洞，直接使用共享 TCP 通道。
- `--timeout <SEC>`：零心跳與零封包聯繫後回收遠端會話 PTY 的秒數，預設 `86400`，`0` 不回收。
- `--daemon-idle <SEC>`：會話數歸零後守護程序退出並移除套接字的秒數，預設 `60`，`0` 常駐。
- `--sock <PATH>`：覆寫本機使用者級守護程序的 Unix 套接字路徑。
- `--restart`：重新啟動使用者級守護程序；帶 `[user@]host` 時經 SSH 重新啟動該主機，不帶時重新啟動本機。
- `--direct <ADDR>`：不經 SSH，直接連接運行中守護程序的 UDP/TCP 端點。
- `--uuid <HEX>`：配合 `--direct` 使用的 32 位十六進位會話金鑰。
- `--status`：輸出本機守護程序与会話狀態；帶 `[user@]host` 時一併輸出遠端狀態。
- `--json`：以 JSON 輸出 `--status` 或 `--ls` 結果。
- `--daemon`：明確以背景共享埠守護程序模式啟動。
- `--serve-session`：經標準輸入輸出執行 `MPCTL1` 框引導，把單次會話託管給使用者級守護程序。
- `--ls`：列出本機使用者級守護程序中的存活會話。
- `--attach <ID>`：重新接入本機存活會話的 PTY，並從框 0 全螢幕同步畫面；TTY 中可用 `Ctrl-^ d` 保留遠端會話並分離，`Ctrl-^ .` 斷開。
- `--kill <ID>`：終止指定 32 位十六進位會話 ID 的存活會話。

### 狀態查看

`bbb --status` 讀取每個行程寫入執行目錄的版本化快照，預設 `<socket 目录>/bbb-stat/<pid>.stat`，每秒刷新，行程退出或失去聯絡 30 秒後清理。因此：

- `--status` 與守護程序之間沒有新增 IPC 訊息，也就不存在協定版本耦合；
- 守護程序假死或網路恢復之前仍可讀取狀態；
- 快照體積有固定上限，路徑表最多 32 筆，不隨路徑數線性膨脹。

輸出分三段：`daemon` 列出監聽埠、會話數與閒置退出策略；`client` 列出對端、會話時長、階段、rtt/封包遺失、累計收發與路徑數；`paths` 按 slot 列出 lane 類型、狀態、rtt、封包遺失、視窗、在途、累計收發及本端/對端位址。終端下按狀態著色，非終端或 `--json` 時輸出純文字或 JSON。

### 弱網恢復

恢復預設開啟，無需設定。用戶端靜默 600 ms 即判定失去聯絡，依以下順序恢復：

1. 用最近一次已知候選位址重新打洞（UDP，2.5 秒預算）；
2. 同時直連對端共享 TCP 埠，先成功者勝出；
3. 都失敗時重新經 SSH 引導：拉起遠端 `--serve-session`，交換雙方最新打洞檔案，由伺服器端向用戶端新位址重新打洞，並把新鏈路熱加入同一個 mpath 會話（uuid 不變，遠端 PTY 與流狀態保留）。

判定失去聯絡的依據是用戶端收到的訊息。為避免閒置會話被誤判，守護程序在閒置時每秒強制發送一次狀態同步（PTY）或 2 位元組心跳（exec），並立即回應用戶端每次心跳；只有真正雙向無聲才進入恢復。第 3 步依賴 SSH 這條普通出站 TCP 重新協商候選位址，伺服器端對同 uuid 的 `CreateSession` 冪等，只重打洞、不重建會話。單次恢復總預算 60 秒，失敗後依 2/3/5/8/10 秒退避重試。

伺服器端會話已不存在時（例如遠端 `--timeout` 到期或守護程序重新啟動），重新引導會建立新會話，舊鏈路的 `conv_id` 不再匹配，恢復失敗；此時用 `bbb --restart user@host` 清理後重連。

診斷開關（正常使用的話不要設定）：`BBB_ROAM_TEST_SEC=<秒>` 在會話進行到該秒數時強制執行一次恢復；`BBB_ROAM_TEST_SSH_ONLY=1` 略過前兩步，只走 SSH 重新引導。

### 守護程序與安全

- 套接字目錄正規化後校驗擁有者與 `0700` 權限，套接字本身為 `0600`。
- 首封包前依 `SO_PEERCRED`（Linux）/ `getpeereid`（macOS）攔截異 UID 用戶端。
- 守護程序只接管命令列 `--sock` 與自身路徑精確匹配、且對端已退出或未回應的陳舊套接字。
- Linux 使用 `pidfd_open` + `pidfd_send_signal`，其餘 Unix 在背景重驗身分，消除 PID 重用帶來的 TOCTOU。
- PTY 輸入、exec stdin（Unix）與守護程序輸出佇列均設 4 MiB 背壓上限，避免阻塞或拖垮整台機器。

## 效能評測明細

${ ./bench/detail.md }
