# Sioncronachadh meudachail ioma-shligheach airson faidhlichean

Tha `msync` na inneal slighe-mhìnigh sioncronachaidh meudachail airson dàil àrd, call pacaidean air thuaiream, agus dàileadh clàran eadar lìonraidhean; faodar a chleachdadh cuideachd mar leabharlann a ghabhas amalachadh.

Stèidhichidh e seanal-smachd tro [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) agus togaidh e an t-eadar-theachdaiche aig an deireadh fad às gu fèin-obrachail; nì e ceadachadh trìdhallaidh ceithir-shligheach aig an aon àm tro dhà-stac phoballach agus lìonra còmhdachaidh. Ma dh'fhailligidh an trìdhalladh, tilleadh e gu co-aonadh ioma-TCP [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) agus rannsachaidh e MTU na slighe gu h-adaptaichte le DPLPMTUD.

Air an taobh-dàta, cleachdaidh e sgoltadh susbaint FastCDC, coimeas geàrr-chunntais raoin, putadh dìreach meudachail zero RTT agus sruthaichean fhrèama `Bytes` gun leth-bhreac, agus thèid `zstd` a phasgadh troimhe gu h-adaptaichte a rèir fhìor astar loidhne. 'S e clàr rèiteachail rèidh le geàrr-chunntasan ro-ràdh a th' ann an clàr-innse nam clàran; thèid faidhlichean mòra a sgoltadh, agus thèid hash-ridse BLAKE3 agus geàrr-chunntasan nam blocaichean a chrìochnachadh uile anns an aon turas leughaidh-diosg.

## Coimeas coileanaidh

${ ./bench/overview.md }

## Stàladh

Feumar `msync` a stàladh aig an neach-dèiligidh agus aig an eadar-theachdaiche fad às aig an aon àm. Ma tha an deireadh fad às gun stàladh, tillidh an lìon-raon còd-earrann `127` agus beachd stàlaidh:

```bash
cargo install msync
```

Ma thèid a amalachadh dìreach mar leabharlann sioncronachaidh meudachail asioncronach, faodar an t-èifeach `cli` àbhaisteach a chur dheth ann an `Cargo.toml` (`default-features = false`).

## Cleachdadh

Tha sintacs nam paramadairean àiteachaidh co-ionann ri innealan sioncronachaidh clàran cumanta. An dèidh an t-seanal-smachd a stèidheachadh tro SSH airson a' chiad uair, crìochnaichidh e an trìdhalladh agus an ceadachadh aig an aon àm gu fèin-obrachail:

```bash
# Pusadh an t-clàr ionadail gu deireadh fad às
msync -avz ./src user@host:/srv/assets

# Ro-shealladh air a' phlana meudachail agus dì-chlàradh logaichean agus faidhlichean sealadach
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Tarraing bho dheireadh fad às gu clàr ionadail
msync -avz user@host:/srv/assets ./dst
```

Ann am modh ceangail dhìreach, bidh an deireadh fad às a' èisteachd air iomadh port UDP; chan eil feum air an neach-dèiligidh ach aon sheòladh-inntrigidh, agus leudaichidh e gu fèin-obrachail gu na portaichean uile ìre a' làmh-shàlaidh:

```bash
# Èisteachd aig an deireadh fad às; thèid port a sheòladh leis an t-siostam airson `:0` agus a chumail seasmhach eadar seiseanan
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Pusadh, tarraing no sioncronachadh dà-shligheach
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Rannsachadh seòrsa NAT an inneil agus seòlaidhean tagraiche dà-stac/còmhdachaidh
msync probe
msync probe --json
```

### Leabharlann amalachaidh

```rust
//! Eilean-dèimh a' cleachdadh `StandaloneSecretAuth`, `bind_listener`, `serve_conn` agus `run_pull` ann an àrainneachd-obraich `hio` aon-snàithleach gus sioncronachadh tarraing cearcall-ionadail a dhèanamh.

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

## Sàbhailteachd

Feumaidh modhan UDP/TCP ceangail dhìreach eàrlas co-roinnte a thoirt seachad (`--secret` no `--secret-file`); ma tha e a dhìth, thèid mearachd a thoirt a-mach agus an prògram a chur às sa bhad, gun tilleadh gu luach àbhaisteach. Airson deuchainn ionadail a-mhàin, faodar `--insecure-dev-secret` a chleachdadh. Ma cha tèid `SyncConfig::session_key` a shuidheachadh ann an gairm leabharlainn, thèid rabhadh a thoirt agus eàrlas leasachaidh fosgailte a chleachdadh; ann an àrainneachd riochdachaidh, feumar a bheith air a thoirt seachad gu follaiseach.

Air an taobh-dàta, thèid criptearadh AES-256-GCM taobhach a thoirt bho eàrlas an t-seisein, le dearbhadh air gach pacaid agus dìon an aghaidh ath-chluich; tèid frèamaichean-smachd air an milleadh no air an mealladh a dhiùltadh aig ìre an dì-chòdachaidh. Thèid eàrlasan a chealbh a-mach ann an toradh `Debug` agus thèid an neoniachadh nuair a thèid an leigeachd ma sgaoil.

Tha rèiteachadh shlighean an diosg stèidhichte air dearbh-aithne faidhle aig clàr-aghaidh na sioncronachaidh mar aonaid-raidh: air Linux, thèid `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)` a thaghadh an toiseach; air Unix eile, thèid `O_NOFOLLOW` a chur an sàs ceum air cheum, gus casg a chur air teannachaidhean-siùil bho bhith a' dol seachad air crìochan. Tha fad-ùine co-shioncronachaidh ann fhathast eadar an dearbhadh agus fosgladh na slighe às dèidh sin; gus TOCTOU a thoirt air falbh gu tur, feumar leughadh agus sgrìobhadh an diosg atharrachadh gu obrachaidhean coimeasach fd iomlan — 's e atharrachadh san àm ri teachd a th' ann.

## Tasgadh-staid

Stòras an fhaidhle `.msync/` fo chlàr-aghaidh na sioncronachaidh clàran-innse nam blocaichean agus bun-loidhne na sioncronachaidh, gus faidhlichean nach deach atharrachadh a leigeil seachad. Tha deireadh dearbhaidh 16-bhìteach aig faidhle na staid; an dèidh sgrìobhadh, thèid a sioncronachadh ris an diosg agus an clàr-màthair a ùrachadh. Ma thèid cumhachd a ghearradh no ma thèid an tasgadh a ghearradh, thèid an tasgadh a chur às nuair a thèid a luchdadh agus thèid a thogail a-rithist mar a' chiad sioncronachadh.

Chan eil ach aon sheisean-sgrìobhaidh ceadaichte aig an aon àm air an aon chlàr: thèid `.msync/state.lock` a ghlacadh le `File::try_lock`, agus thèid mearachd a thoirt sa bhad don dàrna neach-sgrìobhaidh. Ann am modh deuchainn, cha tèid an clàr seo a chruthachadh.

## Paramadairean

### Paramadairean coitcheann

- `-a`, `--archive`: roghainn àbhaisteach sioncronachaidh archaiv, comharradh co-chòrdail a chuireas rannsachadh clàran ath-chùrsach an gnìomh.
- `-r`, `--recursive`: rannsachadh clàran gu h-ath-chùrsach (air a chur an gnìomh mar àbhaist).
- `-z`: comasachadh roghainn àbhaisteach co-ghlasadh `zstd` airson ceadachaidh.
- `-v`, `--verbose`: mion-fhiosrachadh staitistigeil ceadachaidh a thoirt a-mach.
- `-q`, `--quiet`: cumail air ais toradh nach eil na mheirg.
- `-P`, `--progress`: teile-mheataigeadh adhartais ceadachaidh a thoirt a-mach.
- `-n`, `--dry-run`: deuchainn air a' phlana sioncronachaidh gun faidhlichean a sgrìobhadh no a sguabadh às an diosg.
- `--stall-timeout <SECS>`: cuir às ma thèid nas motha na an àireamh shònrach de shèicrean gun bhìtearan meudachail a ruighinn no gun sgrìobhadh air an diosg (mar àbhaist `60`; `0` ga chur dheth).
- `--exclude <PATTERN>`: slighean a dhì-chlàradh a rèir phàtran co-fhreagarrachd; faodar a shònrachadh iomadh turas.
- `--subdir <PATH>`: cuingealachadh raon na sioncronachaidh gu fo-chlàr coimeasach.
- `--no-gitignore`: gun `.gitignore` a leughadh.
- `--ignore-file <PATH>`: sònrachadh faidhle riaghailtean-dì-chlàraidh a tha air a dhealbhadh leis a' neach-cleachdaidh.
- `--delete`: ceadachadh obrachaidhean sguabadh-às chun taobh eile.
- `--conflict <POLICY>`: roghainn rèiteachaidh còmhstri; `newest` (mar àbhaist) no `keep-both`.
- `--watch`: cumail sùil air atharrachaidhean an t-siostaim-faidhle agus sioncronachadh meudachail a dhèanamh.

### Ceadachadh agus ceangal

- `-p`, `--ssh-port <PORT>`: port ceangail SSH a chur an àite.
- `-i`, `--identity <KEY_PATH>`: iuchair-phrìobhaideach SSH a shònrachadh; faodar a shònrachadh iomadh turas.
- `--remote-bin <BIN>`: slighe `msync` a thèid a ruith aig an deireadh fad às; `msync` mar àbhaist.
- `--strict-host-key <POLICY>`: poileasaidh iuchair-ostain SSH; `accept-new` (mar àbhaist), `strict` no `insecure`.
- `--tcp-only`: seachain trìdhalladh UDP agus cleachd co-aonadh ioma-TCP [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) fo cho-òrdanachadh SSH.
- `--ports <N>`: àireamh de phortaichean UDP co-shioncronach, raon `1..=8`, mar àbhaist `4`.
- `--tcp-conns <N>`: àireamh cheanglaichean TCP co-shioncronach ann an tilleadh TCP no `--tcp-only`, raon `1..=6`, mar àbhaist `3`, a' roinn aon phort-èisteachd air thuaiream.
- `--workers <N>`: àireamh snàithleanan coimpiutaireachd; `0` airson àireamh fèin-ghnàthaichte.
- `--no-pin`: cuir dheth co-fhreagarrachd ceangail ri cruan CPU.
- `--cc <MODE>`：Modh smachd trangalachaidh, roghainnean: `highspeed` (bunaiteach), `smooth`, `balanced`.
- `--compress <LEVEL>`：Ìre `zstd`, roghainnean: `auto` (bunaiteach), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`.

### Dearbhadh agus toradh

- `--secret <TEXT>`：An iuchair cho-roinnte airson a' mhodh ceangail dhìrich.
- `--secret-ro`：Dearbhaich le ceadan leughaidh-a-mhàin.
- `--secret-file <PATH>`：Leugh an iuchair cho-roinnte bho fhaidhle.
- `--insecure-dev-secret`：Ceadaich an iuchair leasachaidh thogte; airson deuchainn ionadail a-mhàin.
- `--json`：Cuir a-mach telemeatraidh a' ghluasaid ann an JSON.
- `-V`, `--version`：Seall fiosrachadh an tionndaidh.

### Fo-àithnean

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`：Èist ri pasgan; tha `--once` co-ionann ri `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`：Brùth pasgan no aon fhaidhle.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`：Tarraing gu pasgan ionadail.
- `sync <LOCAL_DIR> <PEER>`：Sioncronachadh dà-thaobhach.
- Cuir a-mach ìomhaigh NAT agus eadar-aghaidh an inneil ionadail; faodar a chleachdadh còmhla ri `--json`.

## Mion-fhiosrachadh measaidh coileanaidh

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Meanbh-thomhas Criterion air aon inneal (macOS arm64): le eallach measgaichte 64 MiB, tha aon chuairt de FastCDC + BLAKE3 mu 966 MiB/s; tha cur a-steach 100 mìle clàr-innse rèidh mu 21.1 ms (4.7 M inntrig/s).

${ ./bench/detail.md }
