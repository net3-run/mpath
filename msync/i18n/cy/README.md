# Sincroniad ffeiliau cynyddol aml-lwybr

Mae `msync` yn offeryn llinell-orchymyn ar gyfer cydamseriad cynyddol sydd wedi'i ddylunio ar gyfer oedi uchel, colli pecynnau ar hap a dosbarthu cyfresi ar draws rhwydweithiau; gellir ei ddefnyddio hefyd fel llyfrgell fewnosodedig.

Mae'n sefydlu sianel reoli drwy [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) ac yn cychwyn y derbynnydd o bell yn awtomatig, gan ddefnyddio pedwar sianel cludo cyfochrog: y rhwydwaith cyhoeddus dwy-stack a'r rhwydwaith gorchudd. Os methu'r trawstio naid, mae'n dychwelyd i agoriad TCP aml-lwybr [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio), gan ddefnyddio DPLPMTUD i ganfod MTU'r llwybr yn addasol.

Mae'r haen ddata yn defnyddio rhannu cynnwys FastCDC, cymharu crynodebau ystod, cyflwyn uniongyrchol cynyddol sero-RTT a llif fframiau `Bytes` sero-gopïo, gan ddefnyddio `zstd` yn dryloyw yn addasol yn ôl cyfradd llinell gwirioneddol. Mae mynegai'r cyfresi yn dtabl drefnus fflat gyda chrynodeb rhagflas; mae rhannu ffeiliau mawr, hash gwreiddyn BLAKE3 a chrynodebau'r darnau yn cael eu cwblhau yn yr un tro o ddarllen y ddisg.

## Cymhariaeth perfformiad

${ ./bench/overview.md }

## Gosod

Mae angen gosod `msync` ar y cleient a'r derbynnydd o bell ar yr un pryd. Os nad yw wedi'i osod ar y system o bell, mae'r llinell-orchymyn yn dychwelyd y cod allan `127` a chyfarwyddyd gosod:

```bash
cargo install msync
```

Os yn cael ei integreiddio fel llyfrgell cydamseriad cynyddol asyncron yn unig, gellir analluogi nodwedd `cli` ddiofyn yn `Cargo.toml` (`default-features = false`).

## Defnydd

Mae'r sintacs paramedrau lleoli yn gyson â thulliau cydamseru cyfresi cyffredin. Ar ôl sefydlu'r sianel reoli drwy SSH am y tro cyntaf, caiff y cludo cyfochrog drwy naid ei gwblhau yn awtomatig:

```bash
# Pwysu cyfres leol i'r system o bell
msync -avz ./src user@host:/srv/assets

# Rhagolwg o'r cynllun cynyddol a hepgor logiau a ffeiliau dros dro
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Tynnu o'r system o bell i'r cyfres leol
msync -avz user@host:/srv/assets ./dst
```

Yn y modd cysylltu uniongyrchol, mae'r system o bell yn gwrando ar fportiau UDP lluosog; dim ond un cyfeiriad mynediad sydd ei angen ar y cleient, ac fe'i ehonir yn awtomatig i'r holl fportiau yn ystod y cam cydymffurfio:

```bash
# Gwrando ar y system o bell; :0 yn golygu bod y system yn neilltuo port ac yn ei gadw'n gyson rhwng sesiynau
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Pwysu, tynnu neu gydamseru deuol
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Canfod math NAT y peiriant lleol a chyfeiriadau ymgeisio dwy-stack/rhwydwaith gorchudd
msync probe
msync probe --json
```

### Llyfrgell fewnosodedig

```rust
//! Dangosiad o ddefnyddio `StandaloneSecretAuth`, `bind_listener`, `serve_conn` a `run_pull` mewn rhedegwr `hio` un-linyn i wneud cydamseriad tynnu cylchdroi lleol.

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

## Diogelwch

Mae'n rhaid darparu allwedd gyfrin (trwy `--secret` neu `--secret-file`) ar gyfer moddau UDP/TCP cysylltu uniongyrchol; os nad yw'n bresennol, mae'r rhaglen yn methu ac yn allan yn syth, heb ddychwelyd i'r gwerth diofyn mewnbuilt. Ar gyfer profion lleol yn unig, gellir defnyddio `--insecure-dev-secret`. Os na chaiff `SyncConfig::session_key` ei osod wrth alw'r llyfrgell, bydd rhybudd yn cael ei roi a bydd yr allwedd datblygu cyhoeddus yn cael ei defnyddio; mewn amgylchedd cynhyrchu, mae'n rhaid ei basio'n amlwg.

Mae'r haen ddata yn deillio AES-256-GCM cyfeiriadol o allwedd y sesiwn, gan wirio pob pecyn a chadw yn erbyn ailchwarae; mae fframiau rheoli wedi'u newid neu'u ffugio yn cael eu gwrthod yn ystod y cam ddirymu. Mae'r allwedd yn cael ei guddio o allbynnau `Debug`, ac yn cael ei glirio i sero wrth ryddhau.

Mae dadansoddiad y llwybr storio yn defnyddio disgrifiadur y ffeil o'r cyfres wreiddiol cydamserol fel ancor: ar Linux, caiff `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)` flaenoriaeth; ar systemau Unix eraill, caiff `O_NOFOLLOW` ei wirio yn raddol i atal dianc symlinkau. Er bod yna ffenestr gyfochrog rhwng y gwiriad a'r agoriad llwybr dilynol, er mwyn dileu TOCTOU yn llwyr, mae angen newid y gweithrediadau darllen/ysgrifennu ar y ddisg i weithrediadau cymharol fd llawn; dyma addasiad i'w wneud yn y dyfodol.

## Gwacáu cyflwr

Mae `.msync/` o fewn y cyfres wreiddiol cydamserol yn cadw mynegai'r darnau a'r llinell sylfaen cydamseriad, er mwyn neilltuo ffeiliau heb eu newid. Mae'r ffeil cyflwr yn cynnwys diweddglo gwiriad 16 bait; ar ôl ei hysgrifennu, mae'n cael ei chyd-amseru i'r ddisg a'i diweddaru yn y cyfres rieni. Os oes colled pŵer neu os yw'r gwacáu wedi'i dorri, caiff y gwacáu ei daflu wrth ei lwytho a'i ail-lunio fel cydamseriad cyntaf.

Dim ond un sesiwn ysgrifennu y caniateir ar yr un cyfres ar yr un pryd: mae `.msync/state.lock` yn cael ei feddianu gan `File::try_lock`, ac os ceisir ail ysgrifennydd, mae'n methu yn syth. Nid yw modd ymarfer yn creu'r cyfres hon.

## Paramedrau

### Paramedrau cyffredinol

- `-a`, `--archive`: Rhagosodiad cydamseru archif, nod cydnawsedd, sy'n galluogi ailadroddiad cyfresi.
- `-r`, `--recursive`: Sganio cyfresi yn ailadroddol (yn cael ei alluogi'n ddiofyn).
- `-z`: Galluogi rhagosodiad cywasgu cludo `zstd`.
- `-v`, `--verbose`: Dangos manylion ystadegau cludo.
- `-q`, `--quiet`: Atal allbynnau nad ydynt yn wallau.
- `-P`, `--progress`: Dangos telegymharydd cynnydd cludo.
- `-n`, `--dry-run`: Ymarfer y cynllun cydamseru heb ysgrifennu na dileu ffeiliau ar y ddisg.
- `--stall-timeout <SECS>`: Os na ddaw unrhyw byciau cynyddol neu os na chaiff unrhyw beth ei ysgrifennu i'r ddisg am fwy na'r nifer o eiliadau a nodir, mae'r gweithrediad yn cael ei dorri (diofyn `60`, `0` yn ei analluogi).
- `--exclude <PATTERN>`: Hegpo llwybrau yn ôl patrwm nodau cyfnewid; gellir ei nodi droeon.
- `--subdir <PATH>`: Cyfyngu'r cyfres cydamserol i isgyfres berthnasol.
- `--no-gitignore`: Peidio â darllen `.gitignore`.
- `--ignore-file <PATH>`: Nodi ffeil rheolau hepgor arferol.
- `--delete`: Cydamseru gweithrediadau dileu i'r system arall.
- `--conflict <POLICY>`: Polisi datrys gwrthdaro; gellir dewis `newest` (diofyn) neu `keep-both`.
- `--watch`: Gwrando'n barhaus ar newidiadau i'r system ffeiliau a chyd-amseru'n gynyddol.

### Cludo a chysylltiad

- `-p`, `--ssh-port <PORT>`: Drosi port y cysylltiad SSH.
- `-i`, `--identity <KEY_PATH>`: Nodi allwedd breifat SSH; gellir ei nodi droeon.
- `--remote-bin <BIN>`: Llwybr `msync` i'w redeg ar y system o bell, diofyn `msync`.
- `--strict-host-key <POLICY>`: Polisi allwedd gwesteiwr SSH; gellir dewis `accept-new` (diofyn), `strict` neu `insecure`.
- `--tcp-only`: Neilltuo trawstio naid UDP a galluogi agoriad TCP aml-lwybr [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) drwy gydgysylltu SSH.
- `--ports <N>`: Nifer y portiau UDP cyfochrog i'w hagor, ystod `1..=8`, diofyn `4`.
- `--tcp-conns <N>`: Nifer y cysylltiadau TCP cyfochrog wrth ddychwelyd i TCP neu gyda `--tcp-only`, ystod `1..=6`, diofyn `3`, gan rannu un port gwrando ar hap.
- `--workers <N>`: Nifer y linydd cyfrifo; `0` yn golygu neilltuo awtomatig.
- `--no-pin`: Analluogi cydberthynas neilltuol i graiddau CPU.
- `--cc <MODE>`: mod rheoli prysurder, gyda `highspeed` (rhagosodedig), `smooth` neu `balanced` ar gael.
- `--compress <LEVEL>`: lefel `zstd`, gyda `auto` (rhagosodedig), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong` neu `high` ar gael.

### Dilysiad ac allbynnu

- `--secret <TEXT>`: y cyfrinair cyffredin ar gyfer modd cysylltu uniongyrchol.
- `--secret-ro`: dilysu â pherchnogaeth darllen-yn-unig.
- `--secret-file <PATH>`: darllen y cyfrinair cyffredin o ffeil.
- `--insecure-dev-secret`: caniatáu cyfrinair datblygu mewnol, ar gyfer profi lleol yn unig.
- `--json`: allbynnu data deledmetrig trosglwyddo fel JSON.
- `-V`, `--version`: dangos gwybodaeth fersiwn.

### Is-gyfarwyddiadau

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: gwrando ar gyfeiriadur; mae `--once` yn gyfwerth â `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: gwthio cyfeiriadur neu ffeil unigol.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: tynnu i gyfeiriadur lleol.
- `sync <LOCAL_DIR> <PEER>`: cysoni dwyochrog.
- `probe`: allbynnu proffil NAT a rhyngwyneb y peiriant lleol, y gellir ei ddefnyddio gyda `--json`.

## Manylet gwerthusiad perfformiad

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Meincen-ardal Criterion un-peiriant (macOS arm64): mae un tro o arglafn cymysg 64 MiB gyda FastCDC + BLAKE3 yn cyrraedd tua 966 MiB/s; mae mewnosod 100,000 o eitemau mynegai fflat yn cymryd tua 21.1 ms (4.7 M eitem/s).

${ ./bench/detail.md }
