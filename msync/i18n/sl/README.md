# Večpotna inkrementalna sinhronizacija datotek

`msync` je ukazno orodje za inkrementalno sinhronizacijo, namenjeno okolju z visoko zakasnitevijo, naključno izgubo paketov in distribucijo imenikov med omrežji; uporablja se lahko tudi kot vgrajena knjižnica.

S pomočjo [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) vzpostavi nadzorni kanal in na oddaljenem koncu samodejno zažene sprejemni del; prek dvocestnega javnega omrežja in prehodnega omrežja hkrati prebije pregrad na štirih kanalih za prenos. Če prebijanje ne uspe, preklopi na večpotno združevanje TCP prek [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ter s DPLPMTUD prilagodljivo preizkuša MTU poti.

Podatkovna plast uporablja razdeljevanje vsebine s FastCDC, primerjavo povzetkov območij, inkrementalno neposredno pošiljanje z nič RTT in pretok okvirjev `Bytes` brez kopiranja; prilagodljivo prenaša z `zstd` glede na dejansko hitrost povezave. Indeks imenikov je ravna urejena tabela s predponskimi povzetki; razdeljevanje velikih datotek, korenski hash BLAKE3 in povzetki posameznih delov se izvedejo v enem samem prehodu čez disk.

## Primerjava zmogljivosti

${ ./bench/overview.md }

## Namestitev

Odjemalec in oddaljeni sprejemnik morata imeti nameščen `msync`. Če na oddaljenem koncu ni nameščen, ukazno orodje vrne kodo izhoda `127` in prikaže navodila za namestitev:

```bash
cargo install msync
```

Če ga integrirate zgolj kot knjižnico za asinhrono inkrementalno sinhronizacijo, lahko v `Cargo.toml` onemogočite privzeto značilnost `cli` (`default-features = false`).

## Uporaba

Skladnja položajnih parametrov je enaka kot pri običajnih orodjih za sinhronizacijo imenikov. Ko je nadzorni kanal prvič vzpostavljen prek SSH, se samodejno izvede prebijanje pregrad in sočasen prenos:

```bash
# Pošiljanje lokalnega imenika na oddaljeni konec
msync -avz ./src user@host:/srv/assets

# Predogled inkrementalnega načrta ter izključitev dnevnikov in začasnih datotek
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Prenos iz oddaljenega imenika v lokalni imenik
msync -avz user@host:/srv/assets ./dst
```

V neposrednem načinu oddaljeni konec posluša na več UDP pristaniščih; odjemalec potrebuje le en vstopni naslov, med ročnim stiskanjem pa se samodejno razširi na vsa pristanišča:

```bash
# Poslušanje na oddaljenem koncu; :0 pomeni, da sistem dodeli pristanišče in ga ohrani nespremenjeno med sejami
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Pošiljanje, prenos ali dvosmerna sinhronizacija
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Preizkus vrste lokalnega NAT-ja ter kandidatnih naslovov za dvocestno/prehodno omrežje
msync probe
msync probe --json
```

### Vgrajena knjižnica

```rust
//! Demonstracija lokalne sinhronizacije prenosa prek petlje v enonitnem okolju `hio` s pomočjo `StandaloneSecretAuth`, `bind_listener`, `serve_conn` in `run_pull`.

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

## Varnost

Neposredna UDP/TCP omrežja zahtevata skupni ključ (`--secret` ali `--secret-file`); če ga ni, program izpiše napako in se takoj ustavi, ne da bi se vrnil na privzeto vrednost. Za lokalne preizkuse je na voljo `--insecure-dev-secret`. Če klic knjižnice ne nastavi `SyncConfig::session_key`, se izpiše opozorilo in uporabi javni razvojni ključ; v produkcijskem okolju je treba ključ izrecno posredovati.

Podatkovna plast s ključem seje izpelje smerno šifriranje AES-256-GCM, preverjanje vsakega paketa in zaščito pred ponovnim predvajanjem; spremenjeni ali ponarejeni nadzorni okvirji so zavrnjeni že med dešifriranjem. Ključi so v izpisu `Debug` prikazani v zakriveni obliki, ob sprostitvi pa se izničijo.

Razreševanje poti na disku temelji na deskriptorju datoteke korenskega imenika za sinhronizacijo: Linux prednostno uporabi `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`, ostali sistemi Unix pa korak za korakom preverjajo `O_NOFOLLOW`, da preprečijo izogibanje omejitvam s simbolnimi povezavami. Med preverjanjem in poznejšim odpiranjem po poti še vedno obstaja časovno okno za sočasno zamenjavo; za popolno odpravo težave TOCTOU bi bilo treba prebiranje in zapisovanje na disk spremeniti v izključno relativne operacije s deskriptorji datotek, kar je predvideno za prihodnjo izboljšavo.

## Predpomnjenje stanja

Imenik `.msync/` v korenskem imeniku za sinhronizacijo shranjuje indekse delov in osnovno raven sinhronizacije, s čimer omogoča preskok nespremenjenih datotek. Datoteka stanja ima 16-bajtno kontrolno končno oznako; po zapisu se sinhronizirano zapiše na disk in osveži starševski imenik. Ob izpadu napajanja ali krajšanju se predpomnjenje ob naložitvi zavrne in obnovi kot pri prvi sinhronizaciji.

V istem imeniku je hkrati dovoljena le ena seja zapisovanja: `.msync/state.lock` si pribori `File::try_lock`, drugi zapisoval pa takoj dobi napako. V simulacijskem načinu ta imenik ni ustvarjen.

## Parametri

### Splošni parametri

- `-a`, `--archive`: prednastavitev za arhivsko sinhronizacijo, oznaka združljivosti, ki omogoči rekurzijo imenikov.
- `-r`, `--recursive`: rekurzivno pregledovanje imenikov (privzeto vklopljeno).
- `-z`: omogoči prednastavitev stiskanja prenosa z `zstd`.
- `-v`, `--verbose`: izpiše podrobnosti statistike prenosa.
- `-q`, `--quiet`: zavre vse izpise, razen napak.
- `-P`, `--progress`: izpiše telemetrijo napredka prenosa.
- `-n`, `--dry-run`: simulira sinhronizacijski načrt brez pisanja ali brisanja datotek na disku.
- `--stall-timeout <SECS>`: prekinitev, če v določenem številu sekund ne prispejo nobeni inkrementalni bajti ali če se zapis na disk ne konča (privzeto `60`, `0` onemogoči).
- `--exclude <PATTERN>`: izključi poti glede na vzorac z nadomestnimi znaki; parameter je mogoče navesti večkrat.
- `--subdir <PATH>`: omeji obseg sinhronizacije na relativni podimenik.
- `--no-gitignore`: ne bere datoteke `.gitignore`.
- `--ignore-file <PATH>`: določi datoteko z lastnimi pravili ignoriranja.
- `--delete`: sinhronizira operacije brisanja na nasprotnem koncu.
- `--conflict <POLICY>`: pravilo za reševanje konfliktov; na voljo `newest` (privzeto) ali `keep-both`.
- `--watch`: nenehno spremlja spremembe datotečnega sistema in izvaja inkrementalno sinhronizacijo.

### Prenos in povezave

- `-p`, `--ssh-port <PORT>`: nadomesti pristanišče za SSH povezavo.
- `-i`, `--identity <KEY_PATH>`: določi zasebni SSH ključ; parameter je mogoče navesti večkrat.
- `--remote-bin <BIN>`: pot do `msync`, ki se izvaja na oddaljenem koncu; privzeto `msync`.
- `--strict-host-key <POLICY>`: politika gostiteljskih ključev SSH; na voljo `accept-new` (privzeto), `strict`, `insecure`.
- `--tcp-only`: preskoči prebijanje UDP pregrad in prek SSH koordinacije omogoči večpotno združevanje TCP prek [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio).
- `--ports <N>`: število sočasnih UDP pristanišč za združevanje, v razponu `1..=8`; privzeto `4`.
- `--tcp-conns <N>`: število sočasnih TCP povezav pri preklopu na TCP ali pri uporabi `--tcp-only`, v razponu `1..=6`; privzeto `3`, skupno na enem naključnem pristanišču za poslušanje.
- `--workers <N>`: število računalniških niti; `0` pomeni samodejno dodelitev.
- `--no-pin`: onemogoči vezavo procesorja na določena jedra.
- `--cc <MODE>`: način nadzora zastojev, na voljo so `highspeed` (privzeto), `smooth`, `balanced`.
- `--compress <LEVEL>`: raven stiskanja `zstd`, na voljo so `auto` (privzeto), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`.

### Avtentikacija in izhod

- `--secret <TEXT>`: skupni ključ za neposredno povezavo.
- `--secret-ro`: avtentikacija z dovoljenji samo za branje.
- `--secret-file <PATH>`: branje skupnega ključa iz datoteke.
- `--insecure-dev-secret`: omogoči vgrajeni razvojni ključ, namenjen samo lokalnemu testiranju.
- `--json`: izpis meritev prenosa v obliki JSON.
- `-V`, `--version`: prikaže informacije o različici.

### Podukazi

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: spremlja imenik; `--once` je enakovredno `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: pošlje imenik ali posamezno datoteko.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: pridobi vsebino v lokalni imenik.
- `sync <LOCAL_DIR> <PEER>`: dvosmerna sinhronizacija.
- `probe`: prikaže profil lokalnega NAT in vmesnikov; lahko se uporabi skupaj z `--json`.

## Podrobnosti meritev zmogljivosti

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Enojni mikrotest Criterion (macOS arm64): en sam prehod mešane obremenitve 64 MiB s FastCDC + BLAKE3 doseže približno 966 MiB/s; vstavljanje 100.000 ravnih indeksnih zapisov traja približno 21,1 ms (4,7 M zapisov/s).

${ ./bench/detail.md }
