# Sincronizzazione incrementale di file tramite percorsi multipli

`msync` è uno strumento da riga di comando per la sincronizzazione incrementale, progettato per ambienti ad alta latenza, perdita casuale di pacchetti e distribuzione di directory attraverso reti eterogenee; può essere utilizzato anche come libreria incorporabile.

Crea un canale di controllo tramite [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) e avvia automaticamente il ricevitore sul lato remoto, effettuando il traversal simultaneo di quattro canali attraverso le reti pubbliche dual-stack e la rete overlay; in caso di fallimento del traversal ricade su [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) per l'aggregazione multipla di TCP e usa DPLPMTUD per rilev

Il piano dati utilizza chunking dei contenuti FastCDC, confronto di riepiloghi di intervallo, spinta incrementale zero RTT e flussi di frame `Bytes` zero-copy, adattando la trasmissione `zstd` in pass-through alla velocità di linea effettiva. L'indice directory è una tabella piatta ordinata con riepiloghi di prefisso; il chunking dei file di grandi dimensioni, l'hash radice BLAKE3 e i riepiloghi dei chunk vengono tutti completati in un'unica passata di lettura dal disco.

## Confronto delle prestazioni

${ ./bench/overview.md }

## Installazione

Client e ricevitore remoto devono entrambi avere `msync` installato. Se il lato remoto non lo ha, il comando restituisce il codice di uscita `127` e un messaggio di installazione:

```bash
cargo install msync
```

Quando viene integrato solo come libreria di sincronizzazione incrementale asincrona, è possibile disattivare la feature `cli` predefinita in `Cargo.toml` (`default-features = false`).

## Utilizzo

La sintassi dei parametri posizionali è coerente con i comuni strumenti di sincronizzazione directory. Dopo la prima apertura del canale di controllo via SSH, il nat-hole punching e la trasmissione concurrente vengono completati automaticamente:

```bash
# Invio di una directory locale al remoto
msync -avz ./src user@host:/srv/assets

# Anteprima del piano incrementale ed esclusione di log e file temporanei
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Recupero dal remoto alla directory locale
msync -avz user@host:/srv/assets ./dst
```

La modalità diretta ascolta su più porte UDP sul lato remoto; il client necessita di un solo indirizzo di ingresso e la fase di handshake si estende automaticamente a tutte le porte:

```bash
# Ascolto remoto; :0 viene assegnato dal sistema e mantenuto fisso tra le sessioni
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Invio, recupero o sincronizzazione bidirezionale
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Rilevamento del tipo di NAT locale e degli indirizzi candidati per dual-stack/overlay
msync probe
msync probe --json
```

### Libreria embedded

```rust
//! Esempio di sincronizzazione pull in loopback locale utilizzando `StandaloneSecretAuth`, `bind_listener`, `serve_conn` e `run_pull` in un runtime `hio` single-thread.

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

## Sicurezza

In modalità UDP/TCP a connessione diretta è obbligatorio fornire una chiave condivisa (`--secret` o `--secret-file`); in sua assenza il programma termina con errore senza più ripiegare sul valore predefinito integrato. Solo per i test locali è consentito `--insecure-dev-secret`. Se una chiamata alla libreria non imposta `SyncConfig::session_key`, viene emesso un avviso e viene utilizzata la chiave di sviluppo pubblica; in ambiente di produzione è necessario passarla esplicitamente.

Il piano dati è cifrato con AES-256-GCM direzionale derivato dalla chiave di sessione, con verifica pacchetto per pacchetto e protezione contro le riproduzioni; i frame di controllo alterati o contraffatti vengono rifiutati già in fase di decrittazione. Le chiavi sono mascherate nell'output `Debug` e azzerate al rilascio.

La risoluzione del percorso di scrittura su disco usa come riferimento il descrittore di file della directory radice di sincronizzazione: su Linux si preferisce `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`, sugli altri sistemi Unix si verifica a ogni livello con `O_NOFOLLOW` per impedire l'escapement tramite link simbolici. Tra la verifica e l'apertura successiva per percorso esiste ancora una finestra di sostituzione concorrente; per eliminare completamente il TOCTOU sarà necessario convertire le operazioni di lettura/scrittura su disco in operazioni interamente relative ai fd: si tratta di un refactoring previsto in seguito.

## Cache di stato

La directory `.msync/` all'interno della radice di sincronizzazione conserva l'indice a blocchi e la baseline di sincronizzazione, per consentire di saltare i file non modificati. I file di stato sono dotati di una coda di controllo da 16 byte; dopo la scrittura vengono sincronizzati su disco e la directory padre viene aggiornata. Le cache interrotte da un blackout o da un troncamento vengono scartate al caricamento e ricostruite a partire dalla prima sincronizzazione.

Per ogni directory è consentita un'unica sessione di scrittura simultanea: `.msync/state.lock` viene acquisita tramite `File::try_lock` e un secondo scrittore genera immediatamente un errore. La modalità dry-run non crea tale directory.

## Parametri

### Parametri generali

- `-a`, `--archive`: preset di sincronizzazione archivio, flag di compatibilità, abilita la ricorsione sulle directory.
- `-r`, `--recursive`: scansione ricorsiva delle directory (abilitata di default).
- `-z`: abilita il preset di compressione `zstd` per la trasmissione.
- `-v`, `--verbose`: stampa i dettagli delle statistiche di trasferimento.
- `-q`, `--quiet`: sopprime gli output non relativi ad errori.
- `-P`, `--progress`: stampa la telemetria dell'avanzamento del trasferimento.
- `-n`, `--dry-run`: simula il piano di sincronizzazione senza scrivere né eliminare file su disco.
- `--stall-timeout <SECS>`: interrompe se non arrivano byte incrementali o se la scrittura su disco supera il numero di secondi specificato (default `60`; `0` per disabilitare).
- `--exclude <PATTERN>`: esclude i percorsi in base a un modello con wildcard; può essere specificato più volte.
- `--subdir <PATH>`: limita l'ambito di sincronizzazione a una sotto-directory relativa.
- `--no-gitignore`: non legge `.gitignore`.
- `--ignore-file <PATH>`: specifica un file personalizzato di regole di ignorazione.
- `--delete`: propaga le operazioni di eliminazione alla controparte.
- `--conflict <POLICY>`: risoluzione dei conflitti; opzioni: `newest` (default) o `keep-both`.
- `--watch`: monitora in continuazione le modifiche al file system ed esegue la sincronizzazione incrementale.

### Trasferimento e connessione

- `-p`, `--ssh-port <PORT>`: sovrascrive la porta di connessione SSH.
- `-i`, `--identity <KEY_PATH>`: specifica la chiave privata SSH; può essere indicata più volte.
- `--remote-bin <BIN>`: percorso del binario `msync` da eseguire lato remoto; default `msync`.
- `--strict-host-key <POLICY>`: policy per le chiavi host SSH; opzioni: `accept-new` (default), `strict`, `insecure`.
- `--tcp-only`: salta il hole-punching UDP e, tramite coordinamento SSH, abilita l'aggregazione multipath TCP di [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio).
- `--ports <N>`: numero di porte UDP concorrenti per l'aggregazione, range `1..=8`, default `4`.
- `--tcp-conns <N>`: numero di connessioni TCP concorrenti in caso di fallback TCP o con `--tcp-only`, range `1..=6`, default `3`, con condivisione di una singola porta di ascolto casuale.
- `--workers <N>`: numero di thread di calcolo; `0` per assegnazione automatica.
- `--no-pin`: disabilita l'affinità di binding alla CPU.
- `--cc <MODE>`: modalità di controllo della congestione; opzioni: `highspeed` (predefinita), `smooth`, `balanced`.
- `--compress <LEVEL>`: livello di `zstd`; opzioni: `auto` (predefinito), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`.

### Autenticazione e output

- `--secret <TEXT>`: chiave condivisa per la modalità di connessione diretta.
- `--secret-ro`: autenticazione con permessi di sola lettura.
- `--secret-file <PATH>`: legge la chiave condivisa da un file.
- `--insecure-dev-secret`: consente l'uso di chiavi di sviluppo integrate, riservato ai test locali.
- `--json`: esporta la telemetria di trasferimento in formato JSON.
- `-V`, `--version`: mostra le informazioni sulla versione.

### Sottocomandi

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: avvia un server in ascolto sulla directory; `--once` equivale a `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: carica una directory o un singolo file.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: scarica nella directory locale.
- `sync <LOCAL_DIR> <PEER>`: sincronizzazione bidirezionale.
- `probe`: mostra le informazioni sulla NAT e sull'interfaccia del dispositivo; può essere usato con `--json`.

## Dettagli sulla valutazione delle prestazioni

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Microbenchmark standalone con Criterion (macOS arm64): un passaggio con carico misto di 64 MiB tramite FastCDC + BLAKE3 raggiunge circa 966 MiB/s; l'inserimento di 100 000 voci in un indice piatto richiede circa 21,1 ms (4,7 M voci/s).

${ ./bench/detail.md }
