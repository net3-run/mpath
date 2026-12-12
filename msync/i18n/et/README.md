# Mitmepordiline inkrementaalne failide sünkroonimine

`msync` on inkrementaalse sünkroonimise käsureatööriist, mis on mõeldud suure viivituse, juhusliku paketikao ja üle erinevate võrkude toimuvate kataloogide levitamise jaoks; seda saab kasutada ka sisseehitatud raamatukoguna.

See loob [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) kaudu juhtkanali ja käivitab kaugemas automaatselt vastuvõtja, seejärel viib läbi samaaegse neljakanalise läbistamise üle topeltstaki avaliku võrgu ja ülekattevõrgu; läbistamise ebaõnnestumise korral lülitub see tagasi [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) mitme TCP kanaliga agregeerimisele ning kasutab DPLPMTUD-d teekonna MTU adaptiivseks tuvastamiseks.

Andmepind kasutab FastCDC sisuplokkideks jaotamist, vahemiku kokkuvõtete võrdlemist, null RTT inkrementaalset otseedastust ja nullkoopiaga `Bytes`-i raamivoo ning kohandab `zstd` läbipaistvat edastust reaalsete liinikiiruste järgi. Kataloogiindeks on lame sorteeritud tabel koos eesliitekokkuvõtetega; suurte failide plokkideks jaotamine, BLAKE3 juurhäšid ja plokkide kokkuvõtted tehakse kõik ühe sama ketta lugemise käigus.

## Tootlusvõrdlus

${ ./bench/overview.md }

## Paigaldamine

Nii klient kui ka kaugvastuvõtja peavad paigaldama `msync`. Kui kaugmas seda pole paigaldatud, tagastab käskridel väljumiskoodi `127` ja paigaldusjuhise:

```bash
cargo install msync
```

Kui seda integreeritakse ainult asünkroonse inkrementaalse sünkroonimise raamatukoguna, saab `Cargo.toml`-is keelata vaikimisi `cli` funktsionaalsuse (`default-features = false`).

## Kasutamine

Asetusparameetrite süntaks on kooskõlas tavaliste kataloogide sünkroonimise tööriistadega. Esimese SSH kaudu loodud juhtkanali järel viiakse automaatselt läbi läbistamine ja samaaegne edastus:

```bash
# Kohaliku kataloogi edastamine kaugmasse
msync -avz ./src user@host:/srv/assets

# Inkrementaalse plaani eelvaade ning logide ja ajutiste failide välistamine
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Kaugmasest kohalikku kataloogi allalaadimine
msync -avz user@host:/srv/assets ./dst
```

Otseühendusrežiimis kuuletakse kaugmas mitmel UDP-pordil; kliendil on vaja ainult üht sissepääsuadressi, sidumisetapis laiendatakse automaatselt kõiki porte:

```bash
# Kaugmas kuulates; :0 tähendab, et süsteem määrab pordi ja hoiab selle sessioonide vahel püsivana
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Edastamine, allalaadimine või kahesuunaline sünkroonimine
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Kohaliku NAT-i tüübi ning topeltstaki/ülekattevõrgu kandidaatadresside tuvastamine
msync probe
msync probe --json
```

### Sisseehitatud raamatukogu

```rust
//! Näide, kuidas ühetöötlusega `hio` käituskeskkonnas kasutada `StandaloneSecretAuth`, `bind_listener`, `serve_conn` ja `run_pull` kohaliku silmussünkroonimise allalaadimiseks.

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

## Turvalisus

Otseühenduse UDP/TCP režiimid peavad esitama jagatud salasõna (`--secret` või `--secret-file`); puudumise korral esitatakse kohe tõrge ja programm lõpetab, ilma et lülituks tagasi sisseehitatud vaikimissalavõtmele. Ainult kohaliku testimise jaoks on lubatud `--insecure-dev-secret`. Kui raamatukogu kõnes ei määra `SyncConfig::session_key`, väljastatakse hoiatus ja kasutatakse avalikku arendussalavõtit; tootmiskeskkonnas tuleb see väljendlikult üle anda.

Andmepind tuletab sessioonivõtme põhjal suunatud AES-256-GCM-i krüpteeringu, kontrollib iga paketti ja kaitseb korduvete edastuste eest; muudetud või võltsitud juhtraamid lükatakse tagasi juba dekrüpteerimisetapis. Salasõnad varjatakse `Debug` väljundis ja vabastamisel nullitakse.

Kettale kirjutamise teekonna lahendamine kasutab sünkroonimise juurkataloogi failides kirjeldajat ankurina: Linuxis eelistatakse `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`, teistes Unix-süsteemides kontrollitakse samm-sammult `O_NOFOLLOW` abil, et takistada sümbolilinkidega põgenemist. Kontrollimise ja hilisema teekonna järgi avamise vahel on endiselt samaaegse asendamise aken; TOCTOU täielikuks kõrvaldamiseks tuleks kettale kirjutamine ja sealt lugemine muuta täielikult failides kirjeldajate suhtelisteks operatsioonideks — see on tulevane muudatus.

## Olekupuhver

Sünkroonimise juurkataloogi all asuv `.msync/` salvestab plokkide indeksi ja sünkroonimise baasjoone, et muutmata faile saaks vahele jätta. Olekufailil on 16-baidine kontrollsumma lõpp; pärast kirjutamist sünkroonitakse see kettale ja uuendatakse vanemkataloogi; voolukatkestuse või katkestatud kirjutamise korral visatakse puhver laadimisel ära ning taastatakse esimese sünkroonimise põhjal.

Samas kataloogis on korraga lubatud ainult üks kirjutamissessioon: `.msync/state.lock` hõivatakse `File::try_lock` abil ja teine kirjutaja kohtab kohe tõrget. Harjutusrežiimis seda kataloogi ei luua.

## Parameetrid

### Üldparameetrid

- `-a`, `--archive`: arhiivisünkroonimise eelseadistus, ühilduvusmärgis, mis lubab kataloogide rekursiivse sünkroonimise.
- `-r`, `--recursive`: kataloogide rekursiivne skaneerimine (lubatud vaikimisi).
- `-z`: `zstd` edastuskompressiooni eelseadistuse lubamine.
- `-v`, `--verbose`: edastusstatistika üksikasjalik väljund.
- `-q`, `--quiet`: mittevigade väljundi mahasurumine.
- `-P`, `--progress`: edastusprogresseerumise telemetria väljund.
- `-n`, `--dry-run`: sünkroonimisplaani harjutamine ilma kettale faile kirjutamata või kustutamata.
- `--stall-timeout <SECS>`: kui inkrementaalseid baiti ei saabu või kettale kirjutamine viibib määratud sekundite vältel, katkestatakse operatsioon (vaikimisi `60`, `0` keelab).
- `--exclude <PATTERN>`: teekondade välistamine mustrite järgi; saab määrata korduvalt.
- `--subdir <PATH>`: piirab sünkroonimisulatusi suhtelise alamkataloogiga.
- `--no-gitignore`: `.gitignore`-i faili lugemata jätmine.
- `--ignore-file <PATH>`: määrab kohandatud eiramisreeglite faili.
- `--delete`: kustutamistoimingute sünkroonimine teise poolega.
- `--conflict <POLICY>`: konfliktide lahendamine; võimalikud väärtused on `newest` (vaikimisi) või `keep-both`.
- `--watch`: jälgib pidevalt failisüsteemi muudatusi ja sünkroonib need inkrementaalselt.

### Edastus ja ühendus

- `-p`, `--ssh-port <PORT>`: SSH-ühenduse pordi ületähistamine.
- `-i`, `--identity <KEY_PATH>`: SSH privaatvõtme määratlemine; saab määrata korduvalt.
- `--remote-bin <BIN>`: kaugmas käivitatava `msync` teekond, vaikimisi `msync`.
- `--strict-host-key <POLICY>`: SSH hostivõtme poliitika; võimalikud väärtused on `accept-new` (vaikimisi), `strict` või `insecure`.
- `--tcp-only`: UDP läbistamise vahelejätmine ning SSH-i koordineerimisel [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) mitme TCP kanaliga agregeerimise lubamine.
- `--ports <N>`: agregeeritavaid samaaegseid UDP-porde, vahemikus `1..=8`, vaikimisi `4`.
- `--tcp-conns <N>`: TCP tagasivõimaluse või `--tcp-only` režiimi samaaegsete TCP-ühenduste arv, vahemikus `1..=6`, vaikimisi `3`; kasutatakse üht juhuslikult valitud kuulatesporti.
- `--workers <N>`: arvutustöötluse voogude arv; `0` tähendab automaatset määramist.
- `--no-pin`: CPU tuumade sidumise afiinsuse keelamine.
- `--cc <MODE>`: ummuskontrolli režiim; valikud on `highspeed` (vaikimisi), `smooth` ja `balanced`.
- `--compress <LEVEL>`: `zstd` kompressioonitaseme; valikud on `auto` (vaikimisi), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong` ja `high`.

### Autentimine ja väljund

- `--secret <TEXT>`: otseühenduse režiimi jagatud salavõti.
- `--secret-ro`: autentimine ainult lugemisõigusega.
- `--secret-file <PATH>`: jagatud salavõtme lugemine failist.
- `--insecure-dev-secret`: sisseehitatud arendusvõtme lubamine, ainult kohalikuks testimiseks.
- `--json`: ülekandetelomeetriandmete väljund JSON-i vormingus.
- `-V`, `--version`: versiooniandmete kuvamine.

### Alalkäsklused

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: jälgib kataloogi; `--once` on samaväärne `--max-sessions 1`-ga.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: tõukab kataloogi või üksiku faili.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: tõmbab kohalikku kataloogi.
- `sync <LOCAL_DIR> <PEER>`: kahepoolne sünkroonimine.
- `probe`: väljundab seadme NAT-i ja liideste profiili; saab kasutada koos `--json`-iga.

## Tootlikkuse hindamise üksikasjad

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Üksikarvuti Criterioni mikrobentšmark (macOS arm64): 64 MiB segakoormusega ühekordne FastCDC + BLAKE3 annab ligikaudu 966 MiB/s; 100 000 tasemelindeksi kirje sisestamine võtab ligikaudu 21,1 ms (4,7 M/s).

${ ./bench/detail.md }
