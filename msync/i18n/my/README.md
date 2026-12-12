# လမ်းကြောင်းအများအပြားဖြင့် ဖိုင်များကို ပြောင်းလဲမှုအလိုက် ချိန်ညှိခြင်း

`msync` သည် latency မြင့်မားခြင်း၊ packet များ ကျပန်းဆုံးရှုံးခြင်းနှင့် ကွန်ရက်အမျိုးမျိုးကြား directory ဖြန့်ဝေခြင်းတို့အတွက် ရည်ရွယ်ထားသည့် incremental sync command-line tool တစ်ခုဖြစ်ပြီး embedded library အဖြစ်လည်း အသုံးပြုနိုင်သည်။

၎င်းသည် [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) မှတစ်ဆင့် control channel တစ်ခုတည်ဆောက်ပြီး remote receiver ကို အလိုအလျောက်စတင်ပေးကာ dual-stack public network နှင့် overlay network မှ channel လေးခုဖြင့် concurrent hole punching transmission ပြုလုပ်သည်။ Hole punching မအောင်မြင်ပါက [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) multipath TCP aggregation သို့ fallback ပြုလုပ်ပြီး DPLPMTUD ဖြင့် path MTU ကို adaptive probing ပြုလုပ်သည်။

Data plane တွင် FastCDC content chunking၊ range digest comparison၊ zero-RTT incremental direct push နှင့် zero-copy `Bytes` frame stream တို့ကို အသုံးပြုပြီး လက်တွေ့ line speed အလိုက် `zstd` passthrough ကို adaptive လုပ်ဆောင်သည်။ Directory index သည် flat sorted table နှင့် prefix digest များဖြင့် ဖွဲ့စည်းထားပြီး large file chunking၊ BLAKE3 root hash နှင့် chunk digest များကိုလည်း disk ကို တစ်ကြိမ်တည်းဖတ်ရှုရာတွင်ပင် အပြီးစီးစေသည်။

## စွမ်းဆောင်ရည်နှိုင်းယှဉ်ချက်

${ ./bench/overview.md }

## ထည့်သွင်းခြင်း

Client နှင့် remote receiver နှစ်ခုလုံးတွင် `msync` ကို ထည့်သွင်းထားရမည်။ Remote တွင်မထည့်သွင်းထားပါက command line မှ exit code `127` နှင့် ထည့်သွင်းရန်ညွှန်ကြားချက်ကို ပြန်ပေးမည်။

```bash
cargo install msync
```

Asynchronous incremental sync library အဖြစ်သာ integrate ပြုလုပ်လိုပါက `Cargo.toml` တွင် default `cli` feature ကို ပိတ်နိုင်သည် (`default-features = false`)။

## အသုံးပြုပုံ

Positional argument syntax သည် အသုံးများသော directory sync tool များနှင့် ကိုက်ညီသည်။ SSH မှတစ်ဆင့် control channel ကို ပထမဆုံးအကြိမ်တည်ဆောက်ပြီးနောက် hole punching နှင့် concurrent transmission ကို အလိုအလျောက်ပြီးစီးစေမည်။

```bash
# Local directory ကို remote သို့ push ပြုလုပ်ခြင်း
msync -avz ./src user@host:/srv/assets

# Incremental plan ကို အကြိုကြည့်ရှုပြီး log နှင့် temporary file များကို ဖယ်ထားခြင်း
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Remote မှ local directory သို့ pull ပြုလုပ်ခြင်း
msync -avz user@host:/srv/assets ./dst
```

Direct connection mode တွင် remote ဘက်က UDP ကို port အများအပြားဖြင့် listen ပြုလုပ်ထားပြီး client ဘက်တွင် entry address တစ်ခုသာ လိုအပ်သည်။ Handshake အဆင့်တွင် port အားလုံးသို့ အလိုအလျောက်ချဲ့ထွင်ပေးမည်။

```bash
# Remote တွင် listen ပြုလုပ်ခြင်း; :0 သည် system မှ port ခွဲဝေပေးပြီး session များအကြား တည်ငြိမ်စေသည်
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Push၊ pull သို့မဟုတ် bidirectional sync ပြုလုပ်ခြင်း
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Local machine ၏ NAT အမျိုးအစားနှင့် dual-stack/overlay network candidate address များကို probe ပြုလုပ်ခြင်း
msync probe
msync probe --json
```

### Embedded library

```rust
//! Single-thread `hio` runtime တွင် `StandaloneSecretAuth`၊ `bind_listener`၊ `serve_conn` နှင့် `run_pull` တို့ကိုအသုံးပြု၍ local loopback pull sync ပြုလုပ်ပုံကို နမူနာပြသထားသည်။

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

## လုံခြုံရေး

Direct UDP/TCP mode တွင် shared secret (`--secret` သို့မဟုတ် `--secret-file`) ကို မဖြစ်မနေပေးထားရမည်။ မပါဝင်ပါက error ပြပြီး တိုက်ရိုက်ထွက်ခွာသွားမည်ဖြစ်ကာ built-in default value သို့ fallback မပြုလုပ်တော့ပေ။ `--insecure-dev-secret` ကို local testing အတွက်သာ အသုံးပြုနိုင်သည်။ Library call တွင် `SyncConfig::session_key` ကို မသတ်မှတ်ထားပါက warning ပြသပြီး public development key ကို အသုံးပြုမည်ဖြစ်သဖြင့် production environment တွင် ထို�key ကို တိကျစွာထည့်သွင်းပေးရမည်။

Data plane တွင် session key မှ directional AES-256-GCM encryption ကို derive ပြုလုပ်ပြီး packet တစ်ခုချင်းစီကို authentication ပြုလုပ်ကာ replay protection ထည့်သွင်းထားသည်။ ပြုပြင်ပြောင်းလဲထားသော သို့မဟုတ် အတုအယောင်ပြုလုပ်ထားသော control frame များကို decryption အဆင့်တွင်ပင် ငြင်းပယ်မည်။ Key များကို `Debug` output တွင် mask ပြုလုပ်ထားပြီး release ပြုလုပ်သည့်အခါ သုညသို့ရှင်းလင်းပေးသည်။

Disk သို့ရေးသွင်းရေး path resolution တွင် sync root directory ၏ file descriptor ကို anchor အဖြစ်အသုံးပြုသည်။ Linux တွင် `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)` ကို ဦးစားပေးအသုံးပြုပြီး အခြား Unix များတွင် `O_NOFOLLOW` ဖြင့် အဆင့်ဆင့်စစ်ဆေးကာ symbolic link escape များကို တားဆီးသည်။ စစ်ဆေးမှုနှင့် နောက်ပိုင်း path အတိုင်းဖွင့်ခြင်းတို့အကြားတွင် concurrent replacement window ရှိနေဆဲဖြစ်သောကြောင့် TOCTOU ကို လုံးဝဖယ်ရှားလိုပါက disk read/write လုပ်ငန်းများကို fd-relative operations အားလုံးသို့ ပြောင်းလဲရမည်ဖြစ်ပြီး ၎င်းသည် နောက်ပိုင်းပြုပြင်မွမ်းမံမည့် အလုပ်တစ်ခုဖြစ်သည်။

## State cache

Sync root directory အောက်ရှိ `.msync/` တွင် chunk index နှင့် sync baseline များကို သိမ်းဆည်းထားပြီး ပြောင်းလဲမှုမရှိသော file များကို ကျော်လွှားရန် အသုံးပြုသည်။ State file တွင် 16-byte checksum trailer ပါရှိပြီး ရေးသွင်းပြီးနောက် disk သို့ sync ပြုလုပ်ကာ parent directory ကို refresh ပြုလုပ်သည်။ Power loss သို့မဟုတ် truncation ကြောင့်ပျက်စီးနေသော cache ကို load ပြုလုပ်သည့်အခါ စွန့်ပယ်ပြီး ပထမဆုံး sync အတိုင်းပြန်လည်တည်ဆောက်မည်။

Directory တစ်ခုတည်းတွင် write session တစ်ခုသာ တစ်ပြိုင်နက်ခွင့်ပြုသည်။ `.msync/state.lock` ကို `File::try_lock` ဖြင့် ရယူထားသဖြင့် ဒုတိယ writer သည် error တိုက်ရိုက်ရရှိမည်။ Dry-run mode တွင် ဤdirectory ကို မဖန်တီးပေ။

## Parameter များ

### အထွေထွေ parameter များ

- `-a`, `--archive`: Archive sync preset ဖြစ်ပြီး compatibility mode flag အဖြစ်လည်းကောင်း၊ directory recursion ကို enable ပြုလုပ်ရန်အတွက်လည်းကောင်း အသုံးပြုသည်။
- `-r`, `--recursive`: Directory ကို recursive scan ပြုလုပ်သည် (default တွင် enable ဖြစ်သည်)။
- `-z`: `zstd` transmission compression preset ကို enable ပြုလုပ်သည်။
- `-v`, `--verbose`: Transmission statistics အသေးစိတ်ကို output ထုတ်ပြသည်။
- `-q`, `--quiet`: Error မဟုတ်သော output များကို ဖိနှိပ်သည်။
- `-P`, `--progress`: Transmission progress telemetry ကို output ထုတ်ပြသည်။
- `-n`, `--dry-run`: Sync plan ကို dry-run ပြုလုပ်ပြီး disk file များကို မရေးသွင်း သို့မဟုတ် မဖျက်ပစ်ပေ။
- `--stall-timeout <SECS>`: Incremental byte များမရောက်ရှိခြင်း သို့မဟုတ် disk သို့ရေးသွင်းမှုမရှိခြင်းသည် သတ်မှတ်စက္ကန့်ထက်ကျော်လွန်ပါက ရပ်တန့်သည် (default `60`၊ `0` ဖြင့် disable ပြုလုပ်သည်)။
- `--exclude <PATTERN>`: Wildcard pattern အတိုင်း path များကို ချန်လှပ်ပြီး ထပ်ခါထပ်ခါသတ်မှတ်နိုင်သည်။
- `--subdir <PATH>`: Sync scope ကို relative subdirectory အတွင်းသို့ ကန့်သတ်သည်။
- `--no-gitignore`: `.gitignore` ကို မဖတ်ရှုပေ။
- `--ignore-file <PATH>`: Custom ignore rule file ကို သတ်မှတ်သည်။
- `--delete`: Delete operation များကို peer သို့ sync ပြုလုပ်သည်။
- `--conflict <POLICY>`: Conflict ဆုံးဖြတ်ချက်အတွက် `newest` (default) သို့မဟုတ် `keep-both` ကို ရွေးချယ်နိုင်သည်။
- `--watch`: File system ပြောင်းလဲမှုများကို ဆက်တိုက်စောင့်ကြည့်ပြီး incremental sync ပြုလုပ်သည်။

### Transmission နှင့် connection

- `-p`, `--ssh-port <PORT>`: SSH connection port ကို override ပြုလုပ်သည်။
- `-i`, `--identity <KEY_PATH>`: SSH private key ကို သတ်မှတ်ပြီး ထပ်ခါထပ်ခါသတ်မှတ်နိုင်သည်။
- `--remote-bin <BIN>`: Remote တွင် run မည့် `msync` path ဖြစ်ပြီး default မှာ `msync` ဖြစ်သည်။
- `--strict-host-key <POLICY>`: SSH host key policy အတွက် `accept-new` (default)၊ `strict`၊ `insecure` တို့ထဲမှ ရွေးချယ်နိုင်သည်။
- `--tcp-only`: UDP hole punching ကို ကျော်လွှားပြီး SSH မှတစ်ဆင့် coordinate ပြုလုပ်ကာ [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) multipath TCP aggregation ကို enable ပြုလုပ်သည်။
- `--ports <N>`: Aggregation အတွက် concurrent UDP port အရေအတွက်ဖြစ်ပြီး range `1..=8`၊ default `4` ဖြစ်သည်။
- `--tcp-conns <N>`: TCP fallback သို့မဟုတ် `--tcp-only` အောက်ရှိ concurrent TCP connection အရေအတွက်ဖြစ်ပြီး range `1..=6`၊ default `3` ဖြစ်ကာ random listening port တစ်ခုတည်းကို မျှဝေအသုံးပြုသည်။
- `--workers <N>`: Compute thread အရေအတွက်ဖြစ်ပြီး `0` သတ်မှတ်ပါက အလိုအလျောက်ခွဲဝေပေးသည်။
- `--no-pin`: CPU core pinning affinity ကို disable ပြုလုပ်သည်။
- `--cc <MODE>`：အကျပ်အတည်းထိန်းချုပ်မှု ပုံစံ၊ `highspeed`（မူလသတ်မှတ်ချက်），`smooth`၊ `balanced` တို့ထဲမှ ရွေးချယ်နိုင်သည်။
- `--compress <LEVEL>`：`zstd` အဆင့်၊ `auto`（မူလသတ်မှတ်ချက်），`off`၊ `ultrafast`၊ `superfast`၊ `fastest`၊ `fast`၊ `balanced`၊ `strong`၊ `high` တို့ထဲမှ ရွေးချယ်နိုင်သည်။

### အတည်ပြုချက်နှင့် ထုတ်လွှတ်မှု

- `--secret <TEXT>`：တိုက်ရိုက်ချိတ်ဆက်မှုပုံစံအတွက် မျှဝေသော လျှို့ဝှက်သော့ချက်။
- `--secret-ro`：ဖတ်ရုံခွင့်ပြုချက်ဖြင့် အတည်ပြုသည်။
- `--secret-file <PATH>`：ဖိုင်မှ မျှဝေသော လျှို့ဝှက်သော့ချက်ကို ဖတ်ယူသည်။
- `--insecure-dev-secret`：တွင်းပိုင်းထည့်သွင်းသော ကွန်ပျူတာတည်ဆောက်ရေးသော့ချက်ကို ခွင့်ပြုသည်၊ ဒေသတွင်းစမ်းသပ်မှုအတွက်သာ။
- `--json`：ပို့ဆောင်မှုတယ်လီမက်ထရီများကို JSON ဖြင့် ထုတ်လွှတ်သည်။
- `-V`၊ `--version`：ဗားရှင်းအချက်အလက်များကို ပြသသည်။

### အစဉ်လိုက်အမိန့်များ

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`：ဖိုင်ခွက်ကို စောင့်ကြည့်သည်၊ `--once` သည် `--max-sessions 1` နှင့် တူညီသည်။
- `push <SRC> <PEER> [REMOTE_SUBDIR]`：ဖိုင်ခွက် သို့မဟုတ် ဖိုင်တစ်ခုတည်းကို တင်ပို့သည်။
- `pull <PEER> <DST> [REMOTE_SUBDIR]`：ဒေသတွင်းဖိုင်ခွက်သို့ ဆွဲယူသည်။
- `sync <LOCAL_DIR> <PEER>`：နှစ်ဖက်သားညှိနှိုင်းသည်။
- `probe`：ကိုယ်ပိုင်စက်၏ NAT နှင့်အင်တာဖေ့စ်အခြေအနေများကို ထုတ်လွှတ်သည်၊ `--json` နှင့်အတူသုံးနိုင်သည်။

## စွမ်းဆောင်ရည်တိုင်းတာမှုအသေးစိတ်

${ ./bench/pairwise.md }

${ ./bench/local.md }

> တစ်စက်တည်း Criterion မိုက်ခရိုဘေ့စ်အင်（macOS arm64）：64 MiB ရောစပ်လုပ်ဆောင်မှုတစ်ကြိမ် FastCDC + BLAKE3 ခန့် 966 MiB/s၊ ပြားညွှန်းကိန်း ၁၀၀,၀၀၀ ခုထည့်သွင်းမှုခန့် 21.1 ms（4.7 M ခု/s）。

${ ./bench/detail.md }
