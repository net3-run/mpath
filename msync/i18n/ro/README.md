# Sincronizarea incrementală a fișierelor prin multiple căi

`msync` este un instrument de linie de comandă pentru sincronizare incrementală, conceput pentru latențe ridicate, pierderi aleatorii de pachete și distribuirea de directoare peste rețele diferite; poate fi utilizat și ca bibliotecă încorporabilă.

Acesta stabilește un canal de control prin [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) și pornește automat componenta de recepție la distanță, efectuând transmisii concurente prin patru canale, inclusiv rețeaua publică dual-stack și rețeaua de acoperire; în cazul eșecului deschiderii canalelor, revine la agregarea multiplă TCP din [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) și utilizează DPLPMTUD pentru a sonda adaptiv MTU-ul căii.

Planul de date folosește segmentarea conținutului prin FastCDC, compararea rezumatelor de interval, transmiterea directă incrementală cu zero RTT și fluxuri de cadre `Bytes` fără copiere, adaptând transparent compresia `zstd` la viteza reală a liniei. Indicele directoarelor este o tabelă plată ordonată, completată cu rezumate de prefix; fragmentarea fișierelor mari, hash-ul rădăcină BLAKE3 și rezumatele fragmentelor sunt toate finalizate într-o singură parcurgere a discului.

## Comparație de performanță

${ ./bench/overview.md }

## Instalare

Atât clientul, cât și receptorul de la distanță trebuie să aibă instalat `msync`. Dacă acesta nu este instalat la distanță, linia de comandă returnează codul de ieșire `127` și un mesaj de instalare:

```bash
cargo install msync
```

Când este integrat doar ca bibliotecă pentru sincronizare incrementală asincronă, se poate dezactiva caracteristica implicită `cli` în `Cargo.toml` (`default-features = false`).

## Utilizare

Sintaxa parametrilor de poziție este identică cu cea a instrumentelor obișnuite de sincronizare a directoarelor. După stabilirea inițială a canalului de control prin SSH, se finalizează automat deschiderea canalelor și transmisia concurentă:

```bash
# Încărcarea directorului local pe distanță
msync -avz ./src user@host:/srv/assets

# Previzualizarea planului incremental și excluderea fișierelor de log și temporare
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Descărcarea de la distanță în directorul local
msync -avz user@host:/srv/assets ./dst
```

Modul de conexiune directă ascultă pe mai multe porturi UDP la distanță; clientul are nevoie doar de o singură adresă de intrare, iar faza de handshake extinde automat conexiunea la toate porturile:

```bash
# Ascultare la distanță; :0 face ca sistemul să aloce un port și să-l mențină fix între sesiuni
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Încărcare, descărcare sau sincronizare bidirecțională
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Sondarea tipului de NAT local și a adreselor candidate dual-stack/de rețea de acoperire
msync probe
msync probe --json
```

### Bibliotecă încorporabilă

```rust
//! Exemplu de sincronizare locală prin pull, folosind `StandaloneSecretAuth`, `bind_listener`, `serve_conn` și `run_pull` într-un runtime `hio` pe un singur fir de execuție.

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

## Securitate

Modurile UDP/TCP de conexiune directă trebuie să furnizeze o cheie partajată (`--secret` sau `--secret-file`); în lipsa acesteia, programul eșuează și se închide imediat, fără a reveni la valoarea implicită integrată. Pentru teste locale se poate utiliza `--insecure-dev-secret`. Dacă apelurile din bibliotecă nu setează `SyncConfig::session_key`, se emite o avertizare și se folosește cheia de dezvoltare publică; în mediul de producție, aceasta trebuie transmisă în mod explicit.

Planul de date este criptat cu AES-256-GCM direcțional, derivat din cheia sesiunii, cu verificare per pachet și protecție împotriva retransmiterii; cadrele de control modificate sau falsificate sunt respinse încă din faza de decriptare. Cheile sunt mascate în ieșirea `Debug` și șterse la eliberare.

Rezolvarea căilor de stocare pe disc se ancorează pe descriptorul de fișier al directorului rădăcină sincronizat: pe Linux se utilizează prioritar `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`, iar pe celelalte sisteme Unix se verifică treptat cu `O_NOFOLLOW`, pentru a preveni depășirea prin legături simbolice. Între verificare și deschiderea ulterioară a căii există totuși o fereastră de concurență pentru înlocuire; eliminarea completă a TOCTOU necesită transformarea operațiilor de citire/scriere pe disc în operații relative la fd pe întregul set, aceasta fiind o modificare viitoare.

## Cache de stare

Directorul `.msync/` din rădăcina sincronizată stochează indicii fragmentelor și linia de bază a sincronizării, permițând omiterea fișierelor nemodificate. Fișierele de stare includ un sufix de verificare de 16 octeți; după scriere, acestea sunt sincronizate pe disc, iar directorul părinte este actualizat. Cache-urile corupte sau trunchiate din cauza unei pene de curent sunt eliminate la încărcare și reconstruite ca la prima sincronizare.

În același director este permisă o singură sesiune de scriere: `.msync/state.lock` este preluat prin `File::try_lock`, iar un al doilea proces de scriere eșuează imediat. Modul de simulare nu creează acest director.

## Parametri

### Parametri generali

- `-a`, `--archive`: presetare de sincronizare arhivă, marcator de compatibilitate, activează recursivitatea directoarelor.
- `-r`, `--recursive`: scanare recursivă a directoarelor (activată implicit).
- `-z`: activează presetarea de compresie a transmisiei `zstd`.
- `-v`, `--verbose`: afișează detalii statistice despre transmisie.
- `-q`, `--quiet`: suprimă ieșirea care nu reprezintă erori.
- `-P`, `--progress`: afișează telemetria progresului transmisiei.
- `-n`, `--dry-run`: simulează planul de sincronizare, fără a scrie sau șterge fișiere pe disc.
- `--stall-timeout <SECS>`: anulează operațiunea dacă nu sunt primiți octeți incrementali sau dacă scrierea pe disc întârzie mai mult decât numărul specificat de secunde (implicit `60`, `0` dezactivează).
- `--exclude <PATTERN>`: exclude căi conform unui model cu caractere joker; poate fi specificat de mai multe ori.
- `--subdir <PATH>`: limitează domeniul de sincronizare la un subdirector relativ.
- `--no-gitignore`: nu citește `.gitignore`.
- `--ignore-file <PATH>`: specifică un fișier personalizat cu reguli de ignorare.
- `--delete`: sincronizează operațiunile de ștergere către cealaltă parte.
- `--conflict <POLICY>`: politică de rezolvare a conflictelor, opțiunile sunt `newest` (implicit) sau `keep-both`.
- `--watch`: monitorizează continuu modificările sistemului de fișiere și efectuează sincronizări incrementale.

### Transmisie și conexiune

- `-p`, `--ssh-port <PORT>`: suprascrie portul de conexiune SSH.
- `-i`, `--identity <KEY_PATH>`: specifică o cheie privată SSH; poate fi menționată de mai multe ori.
- `--remote-bin <BIN>`: calea către `msync` executat la distanță, implicit `msync`.
- `--strict-host-key <POLICY>`: politică pentru cheile de gazdă SSH, opțiunile sunt `accept-new` (implicit), `strict` sau `insecure`.
- `--tcp-only`: omite deschiderea canalelor UDP și, prin coordonarea SSH, activează agregarea multiplă TCP din [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio).
- `--ports <N>`: numărul de porturi UDP concurente pentru agregare, intervalul `1..=8`, implicit `4`.
- `--tcp-conns <N>`: numărul de conexiuni TCP concurente în cazul revenirii la TCP sau cu `--tcp-only`, intervalul `1..=6`, implicit `3`, toate partajând un singur port de ascultare ales aleatoriu.
- `--workers <N>`: numărul de fire de execuție pentru calcul; `0` înseamnă alocare automată.
- `--no-pin`: dezactivează afinitatea de legare la nucleele CPU.
- `--cc <MODE>`: modul de control al congestiei, opțiuni: `highspeed` (implicit), `smooth`, `balanced`.
- `--compress <LEVEL>`: nivel de compresie `zstd`, opțiuni: `auto` (implicit), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`.

### Autentificare și ieșire

- `--secret <TEXT>`: cheia partajată pentru modul de conexiune directă.
- `--secret-ro`: autentifică cu permisiuni doar citire.
- `--secret-file <PATH>`: citește cheia partajată dintr-un fișier.
- `--insecure-dev-secret`: permite cheile de dezvoltare încorporate, exclusiv pentru teste locale.
- `--json`: afișează telemetria transferului în format JSON.
- `-V`, `--version`: afișează informații despre versiune.

### Subcomenzi

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: ascultă un director; `--once` este echivalent cu `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: trimite un director sau un fișier individual.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: descarcă într-un director local.
- `sync <LOCAL_DIR> <PEER>`: sincronizare bidirecțională.
- `probe`: afișează profilul NAT și al interfețelor locale, compatibil cu `--json`.

## Detalii privind evaluarea performanței

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Microbenchmark Criterion pe un singur sistem (macOS arm64): o singură trecere cu sarcină mixtă de 64 MiB prin FastCDC + BLAKE3, aproximativ 966 MiB/s; inserarea a 100.000 de intrări într-un index plat, aproximativ 21,1 ms (4,7 M intrări/s).

${ ./bench/detail.md }
