# බහුපථ ඉන්ක්‍රිමෙන්ටල් ගොනු සමකරණය

`msync` යනු ඉහළ ප්‍රමාද, අහඹු පැකට් හානි සහ ජාල අතර දැරප් ව්‍යාප්තිය සඳහා සකසා ඇති ඉන්ක්‍රිමෙන්ටල් සමකරණයේ පෙළපොළ මෙවලමකි; එය ඇතුළත් කරන ලද පුස්තකාලයක් ලෙසද භාවිතා කළ හැක.

එය [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) හරහා පාලන නාලිකාවක් ස්ථාපිත කර දුරස්ථ පැත්තේ ලබාගන්නා අභ්‍යන්තය ස්වයංක්‍රීයව ආරම්භ කරයි; ද්වි-ස්ටැක් ජනරාජ්‍ය ජාලය සහ ආවරණ ජාලය හරහා නාලිකා හතරකින් සමපාර්ශ්වික වරය සම්ප්‍රේෂණය කරයි. වරය අසාර්ථක වූ විට [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) බහු-පථ TCP එකවර්තනයට ආපසු හැරෙන අතර DPLPMTUD මගින් පථ MTU ස්වයංක්‍රීයව සොයා ගනී.

දත්ත තලය FastCDC අන්තර්ගත කැබලි කිරීම, පරාස සාරාංශ සංසන්දනය, ශුන්‍ය RTT ඉන්ක්‍රිමෙන්ටල් සෘජු තල්ලු සහ ශුන්‍ය-පිටපත් `Bytes` ෆ්‍රේම් ප්‍රවාහය භාවිතා කරන අතර, සැබෑ රේඛන වේගයට අනුව `zstd` පාරදෘශ්‍ය සම්ප්‍රේෂණය ස්වයංක්‍රීයව සකසයි. දැරප් දර්ශකය ඝනකතා අනුපිළිවෙල වගුවකට ඉදිරිපෙළ සාරාංශයක් එක් කළ ලෙස වන අතර, විශාල ගොනු කැබලි කිරීම, BLAKE3 මූල හැශ් සහ කැබලි සාරාංශ සියල්ල එකම ඩිස්ක් කියවීමේදී සම්පූර්ණ වේ.

## කාර්යසාධන සංසන්දනය

${ ./bench/overview.md }

## ස්ථාපනය

පාරිභෝගික පැත්ත සහ දුරස්ථ ලබාගන්නා අභ්‍යන්තය යන දෙකම `msync` ස්ථාපනය කළ යුතුය. දුරස්ථ පැත්තේ ස්ථාපනය කර නොමැති විට, පෙළපොළ පිටවීමේ කේතය `127` සහ ස්ථාපන උපදෙස් ආපසු ලබා දේ:

```bash
cargo install msync
```

අසමකාලීන ඉන්ක්‍රිමෙන්ටල් සමකරණ පුස්තකාලයක් ලෙස පමණක් ඒකාබද්ධ කරන විට, `Cargo.toml` හි ඉලක්කම `cli` විශේෂාංගය අක්‍රීය කළ හැක (`default-features = false`).

## භාවිතය

ස්ථාන පරාමිති ව්‍යාකරණය සාමාන්‍ය දැරප් සමකරණ මෙවලම් සමඟ සමාන වේ. පළමු වරට SSH හරහා පාලන නාලිකාව ස්ථාපිත කළ පසු, වරය සහ සමපාර්ශ්වික සම්ප්‍රේෂණය ස්වයංක්‍රීයව සම්පූර්ණ වේ:

```bash
# ස්ථානීය දැරප් දුරස්ථ පැත්තට තල්ලු කිරීම
msync -avz ./src user@host:/srv/assets

# ඉන්ක්‍රිමෙන්ටල් සැලැස්ම පූර්වාලෝකනය කිරීම සහ ලොග් සහ තාවකාලික ගොනු ඉවත් කිරීම
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# දුරස්ථ පැත්තෙන් ස්ථානීය දැරප්‌යට ඇද ගැනීම
msync -avz user@host:/srv/assets ./dst
```

සෘජු සම්බන්ධතා මාදිලියේ දුරස්ථ පැත්ත බහු-පෝර්ට් UDP අනුශ්‍රවණය කරයි; පාරිභෝගික පැත්තට ප්‍රවේශ ලිපිනයක් එකක් පමණක් අවශ්‍ය වන අතර, අත අල්පන අදියරේදී සියලු පෝර්ට්වලට ස්වයංක්‍රීයව විස්ථාරණය වේ:

```bash
# දුරස්ථ අනුශ්‍රවණය; :0 යනු පද්ධතිය විසින් පෝර්ට් එකක් වෙන් කර සැසි අතර ස්ථාවරව තබයි
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# තල්ලු, ඇද ගැනීම හෝ ද්විදිශාචීන සමකරණය
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# ස්ථානීය NAT වර්ගය සහ ද්වි-ස්ටැක්/ආවරණ ජාල අපේක්ෂිත ලිපින සොයා බැලීම
msync probe
msync probe --json
```

### ඇතුළත් කරන ලද පුස්තකාලය

```rust
//! තනි-ඛණ්ඩ `hio` චාලක වාතාවරණයක `StandaloneSecretAuth`, `bind_listener`, `serve_conn` සහ `run_pull` භාවිතා කර ස්ථානීය ලූප් ඇද ගැනීමේ සමකරණයක් සිදු කරන උදාහරණයක්。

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

## ආරක්ෂාව

සෘජු UDP/TCP මාදිලිය සඳහා සහෝදූෂිත යතුරක් (`--secret` හෝ `--secret-file`) අනිවාර්යයෙන් සපයිය යුතුය; එය නොමැති විට සෘජුව දෝෂයක් ප්‍රදර්ශනය කර පිටව යයි, ආන්තික ඉලක්කම අගයකට ආපසු නොහැරේ. ස්ථානීය පරීක්ෂණ සඳහා පමණක් `--insecure-dev-secret` භාවිත කළ හැක. පුස්තකාලයේ ක්‍රියා කිරීමකදී `SyncConfig::session_key` සකසා නොමැති නම් අනතුරු ඇඟවීමක් නිකුත් කර ප්‍රජාතනික සංවර්ධන යතුර භාවිතා කරයි; ධාරකර්ම වාතාවරණයේදී එය පැහැදිලිවම සපයා තිබිය යුතුය.

දත්ත තලය සැසි යතුරෙන් ව්‍යුත්පන්න කළ දිශානත AES-256-GCM ප්‍රයාප්තනය භාවිතා කරයි; පැකට්-පැකට් සත්‍යාපනය සහ නැවත-පරාවර්තන ආරක්ෂාව සපයන අතර, විකෘත හෝ ව්‍යාජ පාලන ෆ්‍රේම් විශ්‍රයාප්තනයේදීම ප්‍රතික්ෂේප වේ. යතුර `Debug` ප්‍රතිදානයෙන් සංවේදීතාවයෙන් තොර කරන අතර, මුදාහැරීමේදී ශුන්‍ය කිරීමට ලක් කරයි.

ඩිස්කයට ලියන පථ විශ්ලේෂණය සමකරණ මූල දැරප්‌යේ ගොනු විස්තරකය මඟින් අභිබන්ධ කරයි: Linux හි ප්‍රමුඛතාව `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)` වන අතර, අනෙක් Unix පද්ධතිවල පියවරෙන් පියවර `O_NOFOLLOW` සත්‍යාපනය කරයි; සංකේත ලින්ක් පිට නිස්සාරණය වැළකීය. සත්‍යාපනය සහ පසුව පථය අනුව විවෘත කිරීම අතර තවමත් සමපාර්ශ්වික ප්‍රතිස්ථාපන කවුළුවක් පවතී. TOCTOU සම්පූර්ණයෙන් ඉවත් කිරීමට නම් ඩිස්කයට කියවීම්/ලිවීම් සම්පූර්ණයෙන්ම fd-සාපේක්ෂ ක්‍රියාවලීන් බවට මාරු කළ යුතුය; මෙය පසු කාර්යයකි.

## තත්ත්ව කාශ්

සමකරණ මූල දැරප්‌ය යටතේ ඇති `.msync/` කැබලි දර්ශකය සහ සමකරණ මූල රේඛාව සුරකින අතර, වෙනස් නොවූ ගොනු ඉවත් කිරීමට භාවිතා කරයි. තත්ත්ව ගොනුවට බයිට් 16 ක සත්‍යාපන අවසානයක් ඇති අතර, ලියූ පසු ඩිස්කයට සමකාලීනව ලියා පියා දැරප්‌ය යාවත්කාලීන කරයි; විදුලි හැරවීම හෝ කපා දැමීම නිසා කාශ් හානි වූ විට, පූරණයේදී ඉවත් කර පළමු සමකරණය අනුව නැවත ගොඩනඟයි.

එකම දැරප්‌යේ එකවර එක් ලිවීමේ සැසියකට පමණක් අවසර ඇත: `.msync/state.lock` `File::try_lock` මඟින් අග්‍රමානුකරණය කරන අතර, දෙවන ලේඛකයාට සෘජුව දෝෂයක් ලැබේ. ඒකාන්ශන මාදිලියේ මෙම දැරප්‌ය නිර්මාණය නොකෙරේ.

## පරාමිති

### සාමාන්‍ය පරාමිති

- `-a`, `--archive`: ආරක්ෂණ සමකරණ පූර්වසැකසුම, අනුකූලතා මාදිලි සලකුණ, දැරප් පුනරාවර්තනය සක්‍රීය කරයි.
- `-r`, `--recursive`: දැරප්‌ය පුනරාවර්තනයෙන් පෙරහන් කිරීම (ඉලක්කමයෙන් සක්‍රීය).
- `-z`: `zstd` සම්ප්‍රේෂණ සම්පීඩන පූර්වසැකසුම සක්‍රීය කිරීම.
- `-v`, `--verbose`: සම්ප්‍රේෂණ සංඛ්‍යාන විස්තර ප්‍රදර්ශනය කිරීම.
- `-q`, `--quiet`: දෝෂ නොවන ප්‍රතිදානය මැඬලීම.
- `-P`, `--progress`：සම්ප්‍රේෂණ ප්‍රගති දුරස්ථ මනිනීම් ප්‍රදර්ශනය කිරීම।
- `-n`, `--dry-run`: සමකරණ සැලැස්ම ඒකාන්ශනයට පමණක් පරීක්ෂා කිරීම; ඩිස්ක ගොනු ලිවීම හෝ මකා දැමීම නොකරයි.
- `--stall-timeout <SECS>`: ඉන්ක්‍රිමෙන්ටල් බයිට් නොපැමිණීම හෝ ඩිස්කයට ලිවීම නිශ්චිත තත්පර ප්‍රමාණයකට වඩා ප්‍රමාද වූ විට ක්‍රියාව නවත්වයි (ඉලක්කම `60`, `0` නිෂ්ක්‍රීය කරයි).
- `--exclude <PATTERN>`: විල්ඩ්කාඩ් රටාවකට අනුව පථ ඉවත් කිරීම; බහු වර නිශ්චය කළ හැක.
- `--subdir <PATH>`: සමකරණ පරාසය සාපේක්ෂ උපදැරප්‌යයකට සීමා කිරීම.
- `--no-gitignore`: `.gitignore` කියවීම අත්හැරීම.
- `--ignore-file <PATH>`: භාවිතාකරු ඉවත් කිරීමේ රටා ගොනුවක් නිශ්චය කිරීම.
- `--delete`: ප්‍රතිවිරුද්ධ පැත්තට මකා දැමීමේ ක්‍රියාවලි සමකරණය කිරීම.
- `--conflict <POLICY>`: ආදීනව විසඳීමේ ප්‍රතිපත්තිය; `newest` (ඉලක්කම) හෝ `keep-both` විකල්ප ලබා ගත හැක.
- `--watch`: ගොනු පද්ධති වෙනස්කම් නිරන්තරයෙන් අනුශ්‍රවණය කර ඉන්ක්‍රිමෙන්ටල්ව සමකරණය කිරීම.

### සම්ප්‍රේෂණය සහ සම්බන්ධතා

- `-p`, `--ssh-port <PORT>`: SSH සම්බන්ධතා පෝර්ට් එක ආවරණය කිරීම.
- `-i`, `--identity <KEY_PATH>`: SSH පුද්ගලික යතුර නිශ්චය කිරීම; බහු වර නිශ්චය කළ හැක.
- `--remote-bin <BIN>`: දුරස්ථ පැත්තේ ක්‍රියාත්මක වන `msync` පථය; ඉලක්කම `msync`.
- `--strict-host-key <POLICY>`: SSH වාහක යතුර ප්‍රතිපත්තිය; `accept-new` (ඉලක්කම), `strict` හෝ `insecure` විකල්ප ලබා ගත හැක.
- `--tcp-only`: UDP වරය අනිවාර්යයෙන් අතහැර, SSH මඟින් සමන්වය කර [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) බහු-පථ TCP එකවර්තනය සක්‍රීය කිරීම.
- `--ports <N>`: එකවර්තනයේ සමපාර්ශ්වික UDP පෝර්ට් සංඛ්‍යාව, පරාසය `1..=8`, ඉලක්කම `4`.
- `--tcp-conns <N>`: TCP ආපසු හැරීමේදී හෝ `--tcp-only` යටතේ සමපාර්ශ්වික TCP සම්බන්ධතා සංඛ්‍යාව, පරාසය `1..=6`, ඉලක්කම `3`, සියල්ල එකම අහඹු අනුශ්‍රවණ පෝර්ට් එක බෙදා ගනී.
- `--workers <N>`: ගණනය ඛණ්ඩ සංඛ්‍යාව; `0` යනු ස්වයංක්‍රීය වෙන් කිරීම.
- `--no-pin`: CPU න්‍යාසය බන්ධන ඉක්මාව අක්‍රීය කිරීම.
- `--cc <MODE>`: උදාව පාලන මාදිලිය, තෝරාගත හැකි `highspeed` (පෙරනිමිය), `smooth`, `balanced`.
- `--compress <LEVEL>`: `zstd` මට්ටම, තෝරාගත හැකි `auto` (පෙරනිමිය), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`.

### සත්‍යාපනය සහ ප්‍රතිදානය

- `--secret <TEXT>`: සෘජු සම්බන්ධතා මාදිලිය සඳහා බෙදාගත් රහස.
- `--secret-ro`: කියවීම-මැදි අයිතිකමින් සත්‍යාපනය.
- `--secret-file <PATH>`: ගොනුවෙන් බෙදාගත් රහස කියවීම.
- `--insecure-dev-secret`: අභ්‍යන්තර සංවර්ධන රහස ඉඩ දීම, ප්‍රාදේශීය පරීක්ෂණ සඳහා පමණි.
- `--json`: සම්ප්‍රේෂණ ටෙලිමෙට්‍රිය JSON ආකාරයෙන් ආදානය කිරීම.
- `-V`, `--version`: සංස්කරණ තොරතුරු පෙන්වීම.

### උප-ප්‍රතිපාදන

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: නිෂ්පාදනයක් සේවාව ලබා දීම; `--once` යනු `--max-sessions 1` ට සමාන වේ.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: නිෂ්පාදනයක් හෝ තනි ගොනුවක් තල්ලු කිරීම.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: ප්‍රාදේශීය නිෂ්පාදනයකට ඇදගැනීම.
- `sync <LOCAL_DIR> <PEER>`: ද්වි-දිශානුක සමකරණය.
- `probe`: මෙම යන්ත්‍රයේ NAT සහ අතුරුමුහුණත් පැතිකඩ ආදානය කිරීම; `--json` සමඟ භාවිත කළ හැක.

## කාර්යසාධන ඇගයීම් විස්තර

${ ./bench/pairwise.md }

${ ./bench/local.md }

> තනි යන්ත්‍ර Criterion මූලික පරීක්ෂණය (macOS arm64): 64 MiB මිශ්‍ර ආකෘති එක වාරයක FastCDC + BLAKE3 වේගය ආසන්න 966 MiB/s; පැතලි දර්ශක 100,000ක් ඇතුළත් කිරීම ආසන්න 21.1 ms (4.7 M/තැන්).

${ ./bench/detail.md }
