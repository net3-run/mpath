# Višestazno inkrementalno sinkroniziranje datoteka

`msync` je naredbeni alat za inkrementalno sinkroniziranje namijenjen visokim kašnjenjima, nasumičnom gubitku paketa i distribuciji direktorija preko različitih mreža, a može se upotrebljavati i kao ugrađena biblioteka.

Pomoću [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) uspostavlja kontrolni kanal i automatski pokreće primatelja na udaljenom sustavu, nakon čega istodobno otvara četiri kanala putem dvostazne javne mreže i prekrivne mreže; ako otvaranje ne uspije, vraća se na višestruku TCP agregaciju iz [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) te prilagodljivo ispituje MTU putanje pomoću DPLPMTUD-a.

Podatkovna ravnina upotrebljava FastCDC za dijeljenje sadržaja na blokove, usporedbu sažetaka raspona, izravno inkrementalno slanje bez RTT-a i protok okvira `Bytes` bez kopiranja, uz prilagodljivo prozirno komprimiranje `zstd` prema stvarnoj brzini veze. Indeks direktorija sastoji se od ravne sortirane tablice i sažetaka prefiksa, dok se dijeljenje velikih datoteka na blokove, korijenski hash BLAKE3 i sažeci blokova izrađuju tijekom jednog čitanja diska.

## Usporedba performansi

${ ./bench/overview.md }

## Instalacija

Na klijentu i udaljenom primatelju mora biti instaliran `msync`. Ako nije instaliran na udaljenom sustavu, naredbeni redak vraća kod izlaza `127` i prikazuje upute za instalaciju:

```bash
cargo install msync
```

Kada se integrira isključivo kao asinkrona biblioteka za inkrementalno sinkroniziranje, zadanu značajku `cli` možete deaktivirati u datoteci `Cargo.toml` (`default-features = false`).

## Upotreba

Sintaksa pozicijskih parametara ista je kao kod uobičajenih alata za sinkronizaciju direktorija. Nakon što se prvi put putem SSH-a uspostavi kontrolni kanal, automatski se dovršava otvaranje kanala i počinje istodobni prijenos:

```bash
# Pošalji lokalni direktorij na udaljeni sustav
msync -avz ./src user@host:/srv/assets

# Pregledaj plan inkrementalne sinkronizacije i izuzmi dnevnike te privremene datoteke
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Preuzmi sadržaj s udaljenog sustava u lokalni direktorij
msync -avz user@host:/srv/assets ./dst
```

U izravnom načinu rada udaljeni sustav sluša na više UDP-portova, a klijentu je potreban samo jedan ulazni adresni podatak jer se tijekom rukovanja automatski proširuje na sve portove:

```bash
# Udaljeni sustav sluša; :0 ostavlja sustavu da dodijeli port te ga fiksira između sesija
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Pošalji, preuzmi ili sinkroniziraj u oba smjera
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Ispitaj vrstu lokalnog NAT-a te kandidatske adrese za dvostaznu/prekrivnu mrežu
msync probe
msync probe --json
```

### Ugrađena biblioteka

```rust
//! Prikazuje lokalnu sinkronizaciju povlačenja u jednostradnom `hio` okruženju za izvršavanje, uz `StandaloneSecretAuth`, `bind_listener`, `serve_conn` i `run_pull`.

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

## Sigurnost

U izravnim UDP/TCP načinima rada obvezno je navesti zajednički ključ (`--secret` ili `--secret-file`); ako nije naveden, program odmah prijavljuje pogrešku i izlazi, bez pokušaja povratka na ugrađenu zadanu vrijednost. Za lokalna ispitivanja može se upotrijebiti `--insecure-dev-secret`. Ako poziv iz biblioteke ne postavi `SyncConfig::session_key`, prikazuje se upozorenje i upotrebljava javni razvojni ključ; u produkcijskom okruženju ključ se mora eksplicitno proslijediti.

Podatkovna ravnina izvodi AES-256-GCM šifriranje s ključevima izvedenima iz sesijskog ključa, pri čemu se određuje smjer šifriranja, provjerava svaki paket i sprječava ponavljanje. Manipulirani ili lažirani kontrolni okviri odbijaju se već tijekom dešifriranja. Ključevi se prikazuju prikrito u izlazu `Debug`, a pri oslobađanju brišu se.

Analiza putanje spremanja na disk temelji se na deskriptoru datoteke korijenskog direktorija za sinkronizaciju: na Linuxu se prvenstveno upotrebljava `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`, dok se na ostalim Unix sustavima korak po korak provjerava `O_NOFOLLOW` kako bi se spriječilo izbjegavanje ograničenja putem simbolskih poveznica. Između provjere i kasnijeg otvaranja datoteke prema putanji i dalje postoji vremenski prozor za istodobnu zamjenu. Za potpuno uklanjanje TOCTOU-a potrebno je čitanje i pisanje na disk zamijeniti isključivo relativnim operacijama na fd-ovima, što je planirano kao budući zahvat.

## Predmemoriranje stanja

Mapiranje `.msync/` unutar korijenskog direktorija za sinkronizaciju pohranjuje indekse blokova i osnovnu razinu sinkronizacije kako bi se preskočile nepromijenjene datoteke. Datoteke stanja imaju 16-bajtni kontrolni završetak, a nakon zapisivanja sinkronizirano se spremaju na disk i ažurira roditeljski direktorij. Predmemorirani podaci oštećeni nestankom napajanja ili skraćivanjem odbacuju se pri učitavanju te se ponovno izrađuju kao pri prvoj sinkronizaciji.

U istom direktoriju istodobno je dopuštena samo jedna sesija zapisivanja: `.msync/state.lock` zauzima se pozivom `File::try_lock`, pa drugi pokušaj zapisivanja odmah prijavljuje pogrešku. U demonstracijskom načinu rada taj se direktorij ne stvara.

## Parametri

### Opći parametri

- `-a`, `--archive`: unaprijed postavljena sinkronizacija arhive, oznaka kompatibilnosti koja omogućuje rekurzivno pregledavanje direktorija.
- `-r`, `--recursive`: rekurzivno pregledavanje direktorija (zadano uključeno).
- `-z`: omogućuje zadanu postavku prijenosnog komprimiranja `zstd`.
- `-v`, `--verbose`: prikazuje detaljne statistike prijenosa.
- `-q`, `--quiet`: potiskuje ishode koji nisu pogreške.
- `-P`, `--progress`: prikazuje telemetriju napretka prijenosa.
- `-n`, `--dry-run`: provodi demonstracijski pregled plana sinkronizacije bez zapisivanja ili brisanja datoteka na disku.
- `--stall-timeout <SECS>`: prekida prijenos ako tijekom navedenog broja sekundi ne stignu inkrementalni bajtovi ili se podaci ne spremaju na disk (zadano `60`, `0` deaktivira).
- `--exclude <PATTERN>`: izuzima putanje prema obrascu s simbolima zamjene; može se navesti više puta.
- `--subdir <PATH>`: ograničava područje sinkronizacije na relativni poddirektorij.
- `--no-gitignore`: ne čita `.gitignore`.
- `--ignore-file <PATH>`: navodi prilagođenu datoteku s pravilima zanemarivanja.
- `--delete`: sinkronizira operacije brisanja s drugom stranom.
- `--conflict <POLICY>`: određuje rješavanje sukoba; moguće su vrijednosti `newest` (zadano) ili `keep-both`.
- `--watch`: kontinuirano prati promjene u datotečnom sustavu i provodi inkrementalnu sinkronizaciju.

### Prijenos i veze

- `-p`, `--ssh-port <PORT>`: zamjenjuje port SSH-veze.
- `-i`, `--identity <KEY_PATH>`: navodi SSH-ključ privatnog tipa; može se navesti više puta.
- `--remote-bin <BIN>`: putanja do `msync` koji se izvršava na udaljenom sustavu; zadano `msync`.
- `--strict-host-key <POLICY>`: politika SSH-host ključeva; moguće su vrijednosti `accept-new` (zadano), `strict` ili `insecure`.
- `--tcp-only`: preskače otvaranje UDP-kanala te, uz koordinaciju putem SSH-a, omogućuje višestruku TCP agregaciju iz [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio).
- `--ports <N>`: broj istodobnih UDP-portova za agregaciju, raspon `1..=8`, zadano `4`.
- `--tcp-conns <N>`: broj istodobnih TCP-veza pri povratku na TCP ili u načinu `--tcp-only`, raspon `1..=6`, zadano `3`; sve veze dijele jedan nasumično odabrani slušajući port.
- `--workers <N>`: broj računalnih struja; `0` znači automatsku dodjelu.
- `--no-pin`: deaktivira vezivanje struja uz određena CPU-jadra.
- `--cc <MODE>`: način upravljanja gužvom; moguće vrijednosti su `highspeed` (zadano), `smooth` i `balanced`.
- `--compress <LEVEL>`: razina kompresije `zstd`; moguće vrijednosti su `auto` (zadano), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong` i `high`.

### Autentikacija i izlaz

- `--secret <TEXT>`: zajednički ključ za način izravne veze.
- `--secret-ro`: autentikacija s ovlastima samo za čitanje.
- `--secret-file <PATH>`: učitavanje zajedničkog ključa iz datoteke.
- `--insecure-dev-secret`: dopuštenje ugrađenog razvojnog ključa, isključivo za lokalno testiranje.
- `--json`: izlaz telemetrije prijenosa u formatu JSON.
- `-V`, `--version`: prikaz informacija o verziji.

### Podzapovijedi

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: nadgledanje direktorija; `--once` ekvivalentan je `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: slanje direktorija ili pojedinačne datoteke.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: preuzimanje u lokalni direktorij.
- `sync <LOCAL_DIR> <PEER>`: dvosmjerna sinkronizacija.
- `probe`: prikaz profila NAT-a i mrežnih sučelja na ovom stroju; može se kombinirati s `--json`.

## Detalji ocjene performansi

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Mikrobendmarking Criterion na jednom stroju (macOS arm64): 64 MiB miješanog opterećenja u jednom prolazu s FastCDC + BLAKE3 iznosi približno 966 MiB/s; umetanje 100 000 zapisa ravnog indeksa traje približno 21,1 ms (4,7 M zapisa/s).

${ ./bench/detail.md }
