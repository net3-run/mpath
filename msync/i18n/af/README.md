# Multi-padige inkrementele lêersinchronisering

`msync` is 'n inkrementele sinchroniseringsbevellynstelsel wat ontwerp is vir hoë vertraging, ewekansige pakketverlies en katalogusverspreiding oor netwerke; dit kan ook as ingebedde biblioteek gebruik word.

Dit vestig 'n beheerkanaal deur [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) en begin outomaties die ontvanger op die afstandskant; data word gelyktydig oor vier kanale oorgedra via dubbelstapel-Openbare-Netwerk- en Oorkoepelingsnetwerk-penetrasie. Wanneer penetrasie misluk, val dit terug na [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) se multi-pad-TCP-aggregasie en gebruik DPLPMTUD om die pad-MTU aanpassend te ondersoek.

Die datavlak gebruik FastCDC-inhoudsegmentering, omvangopsommingvergelyking, nul-RTT-inkrementele regstreekse stoot en nul-kopie-`Bytes`-raamstrome, met `zstd`-deurvoer wat aanpassend volgens die werklike lynspoed ingestel word. Die katalogusindeks is 'n plat, gesorteerde tabel met voorvoegselopsommings; groot lêersegmentering, BLAKE3-wortelhas en blokontoppommings word alles binne dieselfde skyf leesgang voltooi.

## Prestasievergelyking

${ ./bench/overview.md }

## Installasie

Sowel die kliënt as die afstandsontvanger moet `msync` hê geïnstalleer. Indien dit nie op die afstandskant geïnstalleer is nie, gee die bevellyn uitvoerkode `127` en 'n installasiewenkblik terug:

```bash
cargo install msync
```

Wanneer dit slegs as 'n asinkrone inkrementele sinchroniseringsbibliotheek geïntegreer word, kan die verstek-`cli`-kenmerk in `Cargo.toml` uitgeschakel word (`default-features = false`).

## Gebruik

Die sintaksis vir posisieparameters stem ooreen met dié van algemene katalogussinchroniseringshulpmiddels. Nadat die beheerkanaal die eerste keer deur SSH gevestig is, word penetrasie en gelyktydige oordrag outomaties voltooi:

```bash
# Stoot die plaaslike katalogus na die afstandskant
msync -avz ./src user@host:/srv/assets

# Kyk na die inkrementele plan en sluit log- en tydelike lêers uit
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Haal vanaf die afstandskant na die plaaslike katalogus
msync -avz user@host:/srv/assets ./dst
```

In regstreekse modus luister die afstandskant na UDP op verskeie poorte. Die kliënt benodig slegs een toegangsadres; tydens die handskakelingsfase word die verbindings outomaties na al die poorte uitgebrei:

```bash
# Luister op die afstandskant; :0 laat die stelsel 'n poort toeken en dit tussen sessies konsekwent behou
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Stoot, haal of sinchroniseer in albei rigtings
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Ondersoek die plaaslike NAT-tipe en kandidaatadresse vir dubbelstapel- en oorkoepelingsnetwerke
msync probe
msync probe --json
```

### Ingbedde biblioteek

```rust
//! Toon hoe om `StandaloneSecretAuth`, `bind_listener`, `serve_conn` en `run_pull` binne 'n enkel-draad-`hio`-uitvoeringsomgewing te gebruik vir plaaslike terugkoppel-sinchronisering deur data op te haal.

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

## Sekuriteit

Regstreekse UDP/TCP-modusse vereis 'n gedeelde sleutel (`--secret` of `--secret-file`). Sonder een word 'n fout onmiddellik gegenereer en die uitvoering beëindig, sonder om na die ingeboude verstekwaarde terug te val. Vir plaaslike toetsing slegs kan `--insecure-dev-secret` gebruik word. Indien `SyncConfig::session_key` nie deur 'n biblioteekaanroep ingestel word nie, word 'n waarskuwing gegenereer en die openbare ontwikkelingssleutel gebruik; produksieomgewings moet dit uitdruklik deurgee.

Die datavlak ontleed rigtingspesifieke AES-256-GCM-enkripsie uit die sessiesleutel, met pakketvir-pakket-verifikasie en beskerming teen herhaling. Gemanipuleerde of vervalste beheerrame word reeds tydens die ontsleutelingsfase verwerp. Sleutels word in `Debug`-uitvoer gemaskeer en tydens vrystelling nulis gemaak.

Die ontleding van lêerpadde gebruik die lêerbeskrywer van die sinchroniseringswortelkatalogus as ankerpunt: Linux gee voorkeur aan `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`, terwyl ander Unix-stelsels stapsgewys `O_NOFOLLOW`-verifikasie uitvoer om uitbreking deur simboolskakels te voorkom. Daar bestaan steeds 'n gelyktydige vervangingsvenster tussen die verifikasie en die latere oopmaak volgens die pad. Om TOCTOU volledig uit te skakel, moet die skryf- en leesoperasies op die skyf na volledige relatiewe fd-operasies oorgeskakel word; dit is 'n toekomstige aanpassing.

## Statuskas

Die `.msync/`-katalogus binne die sinchroniseringswortelkatalogus bewaar blokontoppommings en die sinchroniseringsbasislyn, sodat onveranderde lêers oorgeslaan kan word. Die statuslêer het 'n 16-greep-verifikasieswael; ná skrywing word dit gelyktydig na die skyf gesinchroniseer en die ouerkatalogus opgedateer. Beskadigde of afgekapte kassies word tydens laaiing verwerp en vanaf die eerste sinchronisering herbou.

Slegs een skryfsessie is terselfdertyd in dieselfde katalogus toegelaat: `.msync/state.lock` word deur `File::try_lock` beset, en 'n tweede skrywer veroorsaak onmiddellik 'n fout. Oefenmodus skep nie hierdie katalogus nie.

## Parameters

### Algemene parameters

- `-a`, `--archive`: Argiefsinchroniseringsvoorafinstelling; 'n versoenbaarheidsmerk wat rekursiewe katalogussinchronisering aktiveer.
- `-r`, `--recursive`: Skandeer katalogusse rekursief (verstek is aangeskakel).
- `-z`: Aktiveer die `zstd`-oordragkompressievoorafinstelling.
- `-v`, `--verbose`: Toon uitvoerige oordragstatistiek.
- `-q`, `--quiet`: Onderdruk nie-foutuitvoer.
- `-P`, `--progress`: Toon oordragvorderings-telemetrie.
- `-n`, `--dry-run`: Oefen die sinchroniseringsplan sonder om lêers op die skyf te skryf of te verwyder.
- `--stall-timeout <SECS>`: Beëindig die oordrag indien geen inkrementele grepe ontvang of na die skyf geskryf word binne die opgegeve sekondes nie (verstek `60`; `0` deaktiveer dit).
- `--exclude <PATTERN>`: Sluit paaie uit volgens 'n wildkaartpatroon; kan verskeie kere gespesifiseer word.
- `--subdir <PATH>`: Beperk die sinchroniseringsomvang tot 'n relatiewe subkatalogus.
- `--no-gitignore`: Moenie `.gitignore` lees nie.
- `--ignore-file <PATH>`: Spesifiseer 'n pasgemaakte ignoreerreëllêer.
- `--delete`: Sinchroniseer verwyderings na die teenoorgestelde kant.
- `--conflict <POLICY>`: Konfliktbesleissing; moontlike waardes is `newest` (verstek) of `keep-both`.
- `--watch`: Monitor voortdurend lêerstelselveranderinge en voer inkrementele sinchronisering uit.

### Oordrag en verbindings

- `-p`, `--ssh-port <PORT>`: Oorskryf die SSH-verbindingspoort.
- `-i`, `--identity <KEY_PATH>`: Spesifiseer 'n SSH-privaatsleutel; kan verskeie kere gespesifiseer word.
- `--remote-bin <BIN>`: Die pad na die `msync`-uitvoerbaar wat op die afstandskant geloop word; verstek is `msync`.
- `--strict-host-key <POLICY>`: SSH-hostsleutelbeleid; moontlike waardes is `accept-new` (verstek), `strict` of `insecure`.
- `--tcp-only`: Slaan UDP-penetrasie oor en aktiveer [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) se multi-pad-TCP-aggregasie deur middel van SSH-koördinasie.
- `--ports <N>`: Aantal gelyktydige UDP-poorte vir aggregasie, in die reeks `1..=8`; verstek is `4`.
- `--tcp-conns <N>`: Aantal gelyktydige TCP-verbindings tydens TCP-terugval of wanneer `--tcp-only` gebruik word, in die reeks `1..=6`; verstek is `3`, en almal deel een ewekansige luisterpoort.
- `--workers <N>`: Aantal berekeningsdrae; `0` beteken outomatiese toewysing.
- `--no-pin`: Deaktiveer CPU-kernbinding en affiniteit.
- `--cc <MODE>`: Opstapelbeheermodus, met die opsies `highspeed` (standaard), `smooth` en `balanced`.
- `--compress <LEVEL>`: `zstd`-vlak, met die opsies `auto` (standaard), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong` en `high`.

### Goedgeuring en uitvoer

- `--secret <TEXT>`: Die gedeelde sleutel vir regstreekse modus.
- `--secret-ro`: Goedgeur met slegs-lees-bevoegdhede.
- `--secret-file <PATH>`: Lees die gedeelde sleutel uit 'n lêer.
- `--insecure-dev-secret`: Laat die ingeboude ontwikkelingssleutel toe, slegs vir plaaslike toetse.
- `--json`: Voer oordragtelemetrie as JSON uit.
- `-V`, `--version`: Wys weergaweinligting.

### Subopdragte

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: Luister na 'n gids; `--once` is gelykstaande aan `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: Stoot 'n gids of 'n enkele lêer.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: Haal data na 'n plaaslike gids.
- `sync <LOCAL_DIR> <PEER>`: Tweerigting-sinkronisering.
- `probe`: Voer die plaaslike NAT- en koppelvlakprofiel uit; kan saam met `--json` gebruik word.

## Uitgebreide prestasie-evaluering

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Enkelmasjien-Criterion-mikrotoetse (macOS arm64): 'n enkele deurgang van 'n 64 MiB gemengde las met FastCDC + BLAKE3 lewer ongeveer 966 MiB/s; die invoeging van 100 000 plat indekse neem ongeveer 21,1 ms (4,7 M indekse/s).

${ ./bench/detail.md }
