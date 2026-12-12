# Sioncronú comhaid incrimiúil ilpháiste

Is uirlis chomhainn-líne sioncronaithe incrimiúil í `msync` atá tiotailte don dhíoláithriú trasna-nónaí in éineacht le haomhardaithe ard agus calan pacéad randamach, agus is féidir í a úsáid mar leabharlainn a chuirtear isteach freisin.

Tógann sí ceanal rialaithe trí [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) agus arosaíonn sí an glacadóir go huathoibríoch ar an gcéim chineaid; aistíonn sí trí cheithre ghnáthphorta tarrna-phróca comhpharthaigh trasna an ghréasaigh poiblí dhá-stacach agus an réimse chuingil, agus nuair a theipeann ar an tarrna-phróca, titheann sí ar [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) chun iompar il-sreangach a dhéanamh, agus úsáideann sí DPLPMTUD chun MTU an chosúin a shcoleáil go huathoibríoch.

Úsáideann an t-eadar-aistrithe gearrthóin eoláin FastCDC, comparáid dhigéistí raonta, brú incrimiúil díreach RTT nialasach agus sruthanna frámaí `Bytes` gan chóipeáil, le trasteacht `zstd` uathoibríoch ag luas líne fíor. Is tábla sórtáilte cothromach le digéistí réamhgháire é innéacs an chomhla; déantar gearrthóin na gcomhad mór, hasá BLAKE3 freasúra agus digéistí na ngearrthón ar fad laistigh de leithéid amháin dhísca.

## Comparáid Féinchumhais

${ ./bench/overview.md }

## Cuiteáil

Caithfidh `msync` a bheith suite ag an gcliant agus ag an nglacadóir cinaide ag an am céanna. Mura bhfuil suite ar an gcéim chineaid, ar ais cód scrúdaithe `127` agus glaoch cúithaithe:

```bash
cargo install msync
```

Nuair a chuirtear isteach í mar leabharlainn sioncronaithe incrimiúil asínchróin amháin, is féidir an gné `cli` réamhshuite a dhíchumasú i `Cargo.toml` (`default-features = false`).

## Úsáid

Tá sintxis na gcomhpháirí suímh comhoibre le huirlisí sioncronaithe comhla is gnáithí. Tar éis an ceanal rialaithe a thógal trí SSH den chéad uair, déanann an tarrna-phróca agus an t-aistrithe comhpharthaigh go huathoibríoch:

```bash
# Comhla áitiúil a bhrú go dtí an céim chineaid
msync -avz ./src user@host:/srv/assets

# Comhroghnú ar phlean incrimiúil agus comhaid logála agus sealadacha a eisiaí
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Tharraingt ón gcéim chineaid go comhla áitiúil
msync -avz user@host:/srv/assets ./dst
```

Sa mhodh díreach, éisteadh an chéim chineaid ar phortaí UDP ilghonta, ní mór don ghlódóir seoladh isteach amháin, agus leathnú leorthaig go léir i ngnáth na d lámh-lap:

```bash
# Éisteacht cian; alocálann an córas port do `:0` agus é a choinneáil seasmhach idir seiseáin
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Bhrú, tharraingt nó sioncronú dhá-threo
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# An chineál NAT áitiúil agus seoltaí roghnacha dhá-stacach/réimse chuingil a scagáil
msync probe
msync probe --json
```

### Leabharlainn aonchodáin

```rust
//! Sampla sioncronú tarraingte lúbaitigh áitiúil i rith amáin `hio` aonshríneach ag baint úsáide as `StandaloneSecretAuth`, `bind_listener`, `serve_conn` agus `run_pull`.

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

## Sábháil

I ngnáthphortaí UDP/TCP díreach, is gá eochair roinnte a sholáthar (`--secret` nó `--secret-file`), agus nuair atá in-éag, fágann sé earráid go díreach, gan titim ar luach réamhshuite istigh. Is féidir `--insecure-dev-secret` a úsáid le tástáláid áitiúil amháin. Mura bhfuil `SyncConfig::session_key` socraithe ar ghlaoch leabharlainne, cabhraíonn sé agus úsáideann sé eochair fhorbairt poiblí, agus in timpeallacht táirgthe is gá í a chur isteach go soiléir.

Cruthaíonn an t-eadar-aistrithe criptiú AES-256-GCM treoigh ó eochair seiseáin, dearbhaithe pacáiste nuair a áiríonn agus cosaint athchluiche; frámaí rialaithe atá athraithe nó bréagach a dtaoibhítear sa chéim dhíchrioptaithe. Laistigh de `Debug` a thaispeántar, maileataítear an eochair, agus nialaítear í nuair a chlaistear.

Baineann anailís bealaí ar an bhfísic an t-úsáideoir comhaid den chomhla freamh sioncronaithe mar phointe ancair: tugann Linux tosaíocht do `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`, agus déanann Unix eile dearbhú céim ar chéim `O_NOFOLLOW`, chun anailís nasc simidiúil a chur istigh. Tá fuinneog athchur comhpharthaigh fós ann idir an dearbhú agus an oscailt bealaigh inárthach; chun TOCTOU a gháradh go hiomlán, is gá na léamhaí/scríobhthaí ar an bhfísic a athrú go n-othairiú iomlán fd-ghaolmhar, agus sin t-áras athchórais i leith a bhfóillireacht.

## Eastósc Stádais

Coinníonn `.msync/` faoin chomhla freamh sioncronaithe innéacs gearrthón agus bonnlíne sioncronaithe, chun comhaid gan athrú a rith thar. Tá deireadh díreach 16 bhyte ag an gcomhad stádais, scríobhtar go comhsioncronach ar an bhfísic agus athnuaítear an tathair comhla; scriosann an eastósc atá curtha as cumhacht nó ghearrtha nuair a luchtófar, agus cuireann sé arís de réir an chéad sioncronaithe.

Ní cheadaítear ach seisiún scríobhach amháin ag an am céanna i gcomhla amháin: gheobhaidh `File::try_lock` ar `.msync/state.lock`, agus fágfaidh an dara scríbhneoir earráid díreach. Ní chruthófaidh an gnáthphortaigh tortha an comhla seo.

## Comhpháirí

### Comhpháirí ginearálta

- `-a`, `--archive`: réamhshuite sioncronaithe cartlainne, marcáil gnáthphortaigh ceangail, cumasaíonn réchriú comhla.
- `-r`, `--recursive`: scanálann comhlacha go réchriúil (cruthaithe faoi réamhshuite).
- `-z`: cumasaíonn réamhshuite comhbhrú aistrithe `zstd`.
- `-v`, `--verbose`: taispeántar sonraí staitistíochta aistrithe.
- `-q`, `--quiet`: laigh aistrithe seachas earráidí.
- `-P`, `--progress`: taispeánann teileamaitic leathanaigh aistrithe.
- `-n`, `--dry-run`: tástáil plean sioncronaithe, gan comhaid dísca a scríobh nó a scrios.
- `--stall-timeout <SECS>`: má theipeann ar bhithe incrimiúla a fháil nó a scríobh ar an bhfísic ar feadh na soicind sonraithe, stopann sé (réamhshuite `60`, `0` díchumasaithe).
- `--exclude <PATTERN>`: seachnaíonn bealaí de réir mhúnla aithnidh, is féidir é a athdhéanamh.
- `--subdir <PATH>`: srianonn raon sioncronaithe laistigh de sheasamh comhla comparáideach.
- `--no-gitignore`: ná línigh `.gitignore`.
- `--ignore-file <PATH>`: seoltar comhad rialacha seachain saincheaptha.
- `--delete`: aistíonn gníomhartha scriochóide go dtí an taobh eile.
- `--conflict <POLICY>`: ginearaltaí de choinfhlict, roghnaigh `newest` (réamhshuite) nó `keep-both`.
- `--watch`: éisteacht leanúnach ar athrú ar an gcóras comhad agus sioncronú incrimiúil.

### Aistrithe agus Ceangal

- `-p`, `--ssh-port <PORT>`: forscríobhann port ceangail SSH.
- `-i`, `--identity <KEY_PATH>`: seolta eochair phríobháideach SSH, is féidir a athdhéanamh.
- `--remote-bin <BIN>`: bealach `msync` a ríon ar an gcéim chineaid, réamhshuite `msync`.
- `--strict-host-key <POLICY>`: polasaí eochairí ósta SSH, roghnaigh `accept-new` (réamhshuite), `strict`, `insecure`.
- `--tcp-only`: caithfidh tarrna-phróca UDP, agus cuireann ceangal SSH i gcur i gcumas iompar il-sreangach TCP [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio).
- `--ports <N>`: líon port UDP comhpharthaigh sa chomhpháirt, raon `1..=8`, réamhshuite `4`.
- `--tcp-conns <N>`: líon ceangal TCP comhpharthaigh faoi tharchur TCP nó `--tcp-only`, raon `1..=6`, réamhshuite `3`, aon phort éisteachta randamach roinnte.
- `--workers <N>`: líon sráinge ríomha, `0` le haghaidh dlíne uathoibríoch.
- `--no-pin`: díchumasaíonn gaolú núicléas CPU.
- Mód rialaithe sáraithe é `--cc <MODE>`; is féidir `highspeed` (réamhshocraithe), `smooth` nó `balanced` a roghnú.
- Leibhéal `zstd` is ea `--compress <LEVEL>`; is féidir `auto` (réamhshocraithe), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong` nó `high` a roghnú.

### Fíordheimhniú agus aschur

- `--secret <TEXT>`: an eochair roinnte don mhód nasc díreach.
- `--secret-ro`: fíordheimhniú le ceadanna inléite amháin.
- `--secret-file <PATH>`: an eochair roinnte a léamh ó chomhad.
- `--insecure-dev-secret`: cead a thabhairt don eochair fhorbartha ionsuite, le haghaidh tástála áitiúla amháin.
- `--json`: teileamhéadracht a aistriú amach i bhformáid JSON.
- `-V`, `--version`: faisnéis faoin leagan a thaispeáint.

### Fochommands

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: éisteacht le comhadlann; tá `--once` comhionann le `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: comhadlann nó comhad aonair a bhrú.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: a tharraingt isteach i gcomhadlann áitiúil.
- `sync <LOCAL_DIR> <PEER>`: sioncronú déthreoch.
- `probe`: próifíl NAT agus comhéadan an ríomhair áitiúil a aistriú amach; is féidir é a úsáid le `--json`.

## Sonraí mheastóireachta feidhmíochta

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Mionbhreatnú Criterion ar aon mheaisín (macOS arm64): le hualach measctha 64 MiB, sroicheann FastCDC + BLAKE3 thart ar 966 MiB/s in aon phas amháin; tógann sé thart ar 21.1 ms 100,000 iontráil innéacs réidh a chur isteach (4.7 M iontráil/s).

${ ./bench/detail.md }
