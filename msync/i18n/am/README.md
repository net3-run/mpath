# ብዙ-መንገድ መጨመሪያ ፋይል ማስተካከል

`msync` ከፍተኛ ሂደት-ጊዜ፣ ዘፈጭት ፓኬት ማጣት እና በመረጃ-ገበታዎች መካከል ያለ ሳጥን ንክፍፍል ለሚወገዱ መጨመሪያ ማስተካከል ቀዲመ-ጊዜ መሣሪያ ነው፤ እንዲሁም እንቀባብስ ማጭሪት ሆኖ መጠቀም ይቻላል።

በ [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) ማቀናቻ መስመር ይፈጥራል፣ በርቀት ጫላ ላይ መቀበያን በራስ-ራስ ያነሳል፤ በኩር-ሴክ ዓለም አቀፍ ንጣፍ እና ኦገር-ግራ ስርዓት አራት መንገዶች በአንድ ጊዜ ጭንቅስት-ቀጠን ነጠቅሳ ያደርጋል። ጭንቅስት-ቀጠን ሲቅል ለ [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ብዙ-መንገድ TCP አጥባጣ ይመለሳል፣ DPLPMTUD ራስ-ራስ ፍለጋ በመጠቀም መንገድ MTU ያስተካክላል።

ዳታ ገጽ FastCDC ይዘት ማክፈል፣ ክልል ማጠቃለያ ምርጫ፣ ዜሮ RTT መጨመሪያ ቀጥተኛ ነጠቅሳ እና ዜሮ-ጠቀስ `Bytes` ፍሬም ፍሰት ይጠቀማል፣ በእውነተኛ መስመር-ፍጥነት ራስ-ራስ ፈጸማ `zstd` ቀጥተኛ አስተላላጊ ያደርጋል። ሳጥን ማጣሻ ጠፍጣፋ አወሳሰል ሰንጠረዥ ከፊት-ግልብ ማጠቃለያ ጋር ነው፤ ትልቅ ፋይሎች ማክፈል፣ BLAKE3 ሥርህ ሕጽ እና ማክፈል ማጠቃለያዎች በአንድ ዙር ዳቀ ማንበብ ውስጥ ይጠናከላሉ።

## ፍጥነት ምረጥ

${ ./bench/overview.md }

## ማስገባት

ጫላ እና በርቀት መቀበያ ሁለቱም `msync` መጫን አለባቸው። በርቀት ላይ ከሌለ፣ ቀዲመ-ጊዜ መሣሪያ የማውጫ ኮድ `127` ከማስገባት ጥቅሰት ጋር ይመልሳል፦

```bash
cargo install msync
```

እንደ አሲንክሮነስ መጨመሪያ ማስተካከል ማጭሪት ብቻ እንዲገባ ሲፈለግ፣ በ `Cargo.toml` ውስጥ መጀመሪያዊ `cli` ሥሪትን ጠፍጣፋ ማድረግ (`default-features = false`) ይቻላል።

## መጠቀም

አቀማመጥ-አርጓሜ ግጥሚ-ቃላት ከታዋቂ ሳጥን ማስተካከል መሣሪያዎች ጋር ይመሳሳላሉ። ለመጀመሪያ ጊዜ በ SSH ማቀናቻ መስመር ከተፈጠረ በኋላ፣ ጭንቅስት-ቀጠን እና በአንድ ጊዜ ነጠቅሳ በራስ-ራስ ይጠናከላሉ፦

```bash
# ጠባብ ሳጥንን ወደ በርቀት ማሸጋገር
msync -avz ./src user@host:/srv/assets

# መጨመሪያ ሕንፁጥን በፊት ለማየት እና ሎጎችን እና ድምጣዝ-ፋይሎችን ለማስወገድ
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# ከበርቀት ወደ ጠባብ ሳጥን መሳብ
msync -avz user@host:/srv/assets ./dst
```

ቀጥተኛ ግንኙነት ሁነት በርቀት ላይ ብዙ-ፖርት UDP ያጠብቃል፣ ጫላ አንድ ኢንትሪ-ፖይንት ድረት-ወሳ ብቻ ያስፈልገዋል፣ ንግግር-ግፊት ጥቅም ላይ ሲዋል በራስ-ራስ ወደ ሁሉም ፖርቶች ይሰፋል፦

```bash
# በርቀት ያጠብቃል፤ :0 በሥርዓቱ የሚመደብ ፖርት ሲከፍተው በግፊቶች መካከል ቋሚ ይሆናል
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# ማሸጋገር፣ መሳብ ወይም ካልክለ-አንፈት ማስተካከል
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# በገዛ ላይ ያለ NAT ዓይነት እና ኩር-ሴክ/ኦገር-ግራ ስርዓት ምርጫ ድረት-ወሶችን ማጥናት
msync probe
msync probe --json
```

### እንቀባብስ ማጭሪት

```rust
//! በአንድ-ጆባ `hio` ራኒታይም ውስጥ በ `StandaloneSecretAuth`፣ `bind_listener`፣ `serve_conn` እና `run_pull` ውላጥ-ዙር መሳብ ማስተካከል ማረጋገጫ ያቀርባል።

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

## ደህንነት

ቀጥተኛ UDP/TCP ሁነት ምርጫ-ሥር (shared secret) መስጠት አለብት (ለ `--secret` ወይም `--secret-file`)፤ ሲሌቀም ቀጥተኛ ጌጃ ተስማሪ ማውጫ ይወስዳል፣ ወደ ውስጣዊ ቁርስ ዋጋ ማይ-መመለሲያ የለም። ጠባብ ምርመራ ብቻ `--insecure-dev-secret` መጠቀም ይቻላል። ማጭሪት ጥሞ ከሆነ `SyncConfig::session_key` ከሌለ ግልጽ-ማስታወሻ ይሰጣል እና ግልጽ ዕዋብ-ፈጣሪ ሥር ይጠቀማል፣ በሥራ ሁነት ግልጽ መግባት ያስፈልጋል።

ዳታ ገጽ በግፊት-ሥር ወጭ አቅጣጫዊ AES-256-GCM መስጠሪያ ይጠቀማል፣ ከፓኬት-በ-ፓኬት ማረጋገጫ እና ማጭበሻ ግንባታ ጋር፤ ወድመ-ጣልቃ ወይም ማደላ ማቀናቻ ፍሬም በመቅገበያ ጥቅም ላይ ሲዋል ይነጻል። ሥር በ `Debug` ማውጫ ውስጥ ይጠጠራል፣ ሲለቀቅ ይጣራል።

ዳቀ ድረት-ወሳ ምርጫ ማስተካከል ሥርህ ሳጥን ፋይል-መግልገያን መስፈርት ሆኖ ይወስዳል፦ Linux ጋር `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)` ይመርጣል፣ ሌሎች Unix ሲስተሞች ተከታታይ `O_NOFOLLOW` ማረጋገጫ ይጠቀማሉ፣ ሲምቦላ-ገመድ ክምችትን ይገድባሉ። ማረጋገጫ እና ከዚያ በኋላ በድረት-ወሳ መክፈት መካከል አሁንም ተዋዛዳኝ መቀየሪያ ማዕቀል አለው፣ TOCTOU ሙሉ በሙሉ ለማስወገድ ዳቀ ክፈት/ጻፍን ወደ ሙሉ fd-ማዕዘነ-አካል ግብረ-መሣሪያ ማወሰር ያስፈልጋል፣ ይህ ቀጣይ ሥራ-ፈጸማ ነው።

## ሁነታ ማጠራቀሪ

በማስተካከል ሥርህ ሳጥን ውስጥ ያለው `.msync/` ማክፈል ማጣሻን እና ማስተካከል መሠረትን ያቀራረባል፣ ያልተቀየሩ ፋይሎችን ለማስወገድ ይጠቀማል። ሁነታ ፋይል 16 ባይት ማረጋገጫ መጨረሻ አለው፣ ጻፍከው በኋላ በቀጥታ ወደ ዳቀ ይጠፋል እና ወላጅ ሳጥን ይመሻማሳል፤ ኤሌክትሪክ ሲቆም ወይም ሲቆረጠው ያለው ማጠራቀሪ በመጫን ጊዜ ይገድላል፣ እንደ የመጀመሪያ ማስተካከል ይታቀራል።

አንድ ሳጥን በአንድ ጊዜ አንድ ጻፊ ግፊት ብቻ ይፈቀዳል፦ `.msync/state.lock` በ `File::try_lock` ይነሳል፣ ሁለተኛው ጻፊ ቀጥተኛ ጌጃ ይቀበላል። ተልምዶ ሁነት ይህን ሳጥን አይፈጥርም።

## መለዋወጫዎች

### አጠቃላይ መለዋወጫዎች

- `-a`, `--archive`፦ አርባያ ማስተካከል ቅድመ-ማዘጋጅ፣ ፋቲት-ሙዋ መልክ፣ ሳጥን አድፋይ-ቁል ማብቃት።
- `-r`, `--recursive`፦ ሳጥንን አድፋይ-ቁል ማጥናት (በቁርስ ተቆጣጠሯል)።
- `-z`፦ `zstd` ነጠቅሳ መጭበር ቅድመ-ማዘጋጅ ማብቃት።
- `-v`, `--verbose`፦ ነጠቅሳ ስታቲስቲክስ ሙሉ-ሙሉ ማውጫ።
- `-q`, `--quiet`፦ ከጌጃ ውጪ ያለ ማውጫን ማስወገድ።
- `-P`, `--progress`፦ ነጠቅሳ ግምት-ግፊት ማውጫ።
- `-n`, `--dry-run`፦ ማስተካከል ሕንፁጥን ማሞከር፣ ዳቀ ፋይሎችን ሳይጻፍ ወይም ሳይገድል።
- `--stall-timeout <SECS>`፦ መጨመሪያ ባይቶች ከመምጣት ወይም ዳቀ ላይ ከመጻፍ በላይ በተወሰነ ሰከንዶች ውስጥ መቀራረብ (ቁርስ `60`፣ `0` ማጥፋት)።
- `--exclude <PATTERN>`፦ በጂ-ክፍተኛ መልክ ድረት-ወሶችን ለማስወገድ፣ ማጣራ።
- `--subdir <PATH>`፦ ማስተካከል ክልልን ወደ ርካሳዊ ንቁሽ-ሳጥን ውስጥ ለማስገደብ።
- `--no-gitignore`፦ `.gitignore` ሳይነበብ።
- `--ignore-file <PATH>`፦ ውጭኛ መውገድ ሕግ ፋይል ማረጋገጥ።
- `--delete`፦ ለተቃራኒኝ ማስተካከል ማጥፋት ተግባራትን።
- `--conflict <POLICY>`፦ ክርክር ፍርድ፣ ምርጫዎች `newest` (ቁርስ) ወይም `keep-both`።
- `--watch`፦ ተከታት ሥርዓተ-ፋይል ለውጦችን ማካካብ እና በመጨመሪያ ማስተካከል።

### ነጠቅሳ እና ግንኙነት

- `-p`, `--ssh-port <PORT>`፦ SSH ግንኙነት ፖርትን መቀየር።
- `-i`, `--identity <KEY_PATH>`፦ SSH ግሌ-ሥር ማረጋገጥ፣ ማጣራ።
- `--remote-bin <BIN>`፦ በርቀት ላይ የሚሰራው `msync` ድረት-ወሳ፣ ቁርስ `msync`።
- `--strict-host-key <POLICY>`፦ SSH ሃስት-ሥር ፖሊሲ፣ ምርጫዎች `accept-new` (ቁርስ)፣ `strict`፣ `insecure`።
- `--tcp-only`፦ UDP ጭንቅስት-ቀጠንን ያልፋል፣ በ SSH ፈጸመ-ግፊት [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ብዙ-መንገድ TCP አጥባጣን ያብቃል።
- `--ports <N>`፦ በአንድ ጊዜ የሚከናወኑ UDP ፖርቶች ቁጥር፣ ክልል `1..=8`፣ ቁርስ `4`።
- `--tcp-conns <N>`፦ TCP ማይ-መመለሲያ ወይም `--tcp-only` ስር በአንድ ጊዜ የሚከናወኑ TCP ግንኙነቶች ቁጥር፣ ክልል `1..=6`፣ ቁርስ `3`፣ ትናንሳ አንድ ዘረፋ-ባይ ጥብቀት ፖርት ይጠቀማሉ።
- `--workers <N>`፦ ሕሳብ ቶረንዶች ቁጥር፣ `0` ለራስ-ራስ ስርጭት።
- `--no-pin`፦ CPU ጥገኝ-አግባቢ ማጥፋት።
- `--cc <MODE>`：የጥቅጥቅ ቁጥጥር ሁነታ፤ `highspeed`（ቅድመ-ምረጣ）፣ `smooth`፣ `balanced` ሊሆኑ ይችላሉ።
- `--compress <LEVEL>`：የ`zstd` ደረጃ፤ `auto`（ቅድመ-ምረጣ）፣ `off`፣ `ultrafast`፣ `superfast`፣ `fastest`፣ `fast`፣ `balanced`፣ `strong`፣ `high` ሊሆኑ ይችላሉ።

### ማረጋገጫ እና ውጤት

- `--secret <TEXT>`：በቀጥታ መገናኛ ሁነታ የጋራ ቁልፍ።
- `--secret-ro`：በንባብ-ብቻ ፈቃድ ማረጋገጥ።
- `--secret-file <PATH>`：የጋራ ቁልፉን ከፋይል ማንበብ።
- `--insecure-dev-secret`：የተከተሉ የልማት ቁልፎችን መፈቀድ፤ ለአካባቢያዊ ሙከራ ብቻ።
- `--json`：የማስተላለፊያ ቴሌሜትሪን በ JSON ማውጣት።
- `-V`, `--version`：የቅጂ መረጃን ማሳየት።

### ንዑስ ትእዛዞች

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`：ዳይሬክቶሪን መከታተል፤ `--once` ከ `--max-sessions 1` ጋር እኩል ነው።
- `push <SRC> <PEER> [REMOTE_SUBDIR]`：ዳይሬክቶሪ ወይም አንድ ፋይል መላክ።
- `pull <PEER> <DST> [REMOTE_SUBDIR]`：ወደ አካባቢያዊ ዳይሬክቶሪ መሳብ።
- `sync <LOCAL_DIR> <PEER>`：ሁለት አቅጣጫዊ ማመሳሰል።
- `probe`：የአካባቢያዊ ማሽን NAT እና የመሳሪያ ሁነታን መግለጫ ማውጣት፤ ከ `--json` ጋር ሊጠቀም ይችላል።

## የአፈጻጸም ግምገማ ዝርዝር

${ ./bench/pairwise.md }

${ ./bench/local.md }

> የብቻ ማሽን Criterion ማይክሮ ምርመራ（macOS arm64）：64 MiB የተቀላቀለ ሥራ አንድ ዙር FastCDC + BLAKE3 ገደማ 966 MiB/s፤ 100,000 የፕላት ኢንዴክስ ግብዓት ገደማ 21.1 ms（4.7 M ግብዓት/s）።

${ ./bench/detail.md }
