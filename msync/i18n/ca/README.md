# Sincronització incremental de fitxers mitjançant múltiples camins

`msync` és una eina de línia d'ordres de sincronització incremental, dissenyada per a entorns d'alta latència, pèrdua aleatòria de paquets i distribució de directoris entre xarxes; també es pot utilitzar com a biblioteca integrada.

Estableix un canal de control mitjançant [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) i inicia automàticament el receptor a la màquina remota; la transmissió concurrent utilitza quatre canals a través de la doble pila pública i la xarxa d'encobriment. Si la perforació falla, es retorna a l'agregació multipath TCP de [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) i s'utilitza DPLPMTUD per detectar adaptativament el MTU del camí.

La capa de dades utilitza la fragmentació de contingut de FastCDC, la comparació de resums per intervals, l'enviament directe incremental amb zero RTT i un flux de trames `Bytes` sense còpia, amb transmissió transparent adaptativa de `zstd` a la velocitat real de línia. L'índex de directoris consisteix en una taula plana ordenada amb resums de prefixos; la fragmentació de fitxers grans, el hash d'arrel BLAKE3 i els resums dels fragments es completen tots en una única passada de lectura del disc.

## Comparativa de rendiment

${ ./bench/overview.md }

## Instal·lació

Tant el client com el receptor remot han d'instal·lar `msync` simultàniament. Si no està instal·lat a la màquina remota, la línia d'ordres retorna el codi de sortida `127` i un missatge d'instal·lació:

```bash
cargo install msync
```

Quan només s'integra com a biblioteca de sincronització incremental asincrònica, es pot desactivar la característica predeterminada `cli` a `Cargo.toml` (`default-features = false`).

## Ús

La sintaxi dels paràmetres de posició és compatible amb les eines habituals de sincronització de directoris. Després d'establir inicialment el canal de control mitjançant SSH, es completen automàticament la perforació i la transmissió concurrent:

```bash
# Enviar un directori local a la màquina remota
msync -avz ./src user@host:/srv/assets

# Previsualitzar el pla incremental i excloure fitxers de registre i temporals
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Baixar des de la màquina remota al directori local
msync -avz user@host:/srv/assets ./dst
```

El mode de connexió directa manté escoltant diversos ports UDP a la màquina remota; el client només necessita una adreça d'entrada i, durant la fase de comprovació, s'amplia automàticament a tots els ports:

```bash
# Escoltar a la màquina remota; :0 fa que el sistema assigni un port i el mantingui fix entre sessions
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Enviar, baixar o sincronitzar en ambdues direccions
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Detectar el tipus de NAT local i les adreces candidates de doble pila/xarxa d'encobriment
msync probe
msync probe --json
```

### Biblioteca integrada

```rust
//! Exemple d'ús de `StandaloneSecretAuth`, `bind_listener`, `serve_conn` i `run_pull` per fer una sincronització de baixada per retroalimentació local dins d'un temps d'execució `hio` d'un únic fil.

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

## Seguretat

El mode UDP/TCP de connexió directa requereix obligatòriament una clau compartida (`--secret` o `--secret-file`); si falta, es genera un error i es surt directament, sense retrocedir al valor predeterminat integrat. Només es pot utilitzar `--insecure-dev-secret` per a proves locals. Si una crida a la biblioteca no estableix `SyncConfig::session_key`, emet un avís i utilitza la clau de desenvolupament pública; en entorns de producció cal passar-ne una explícitament.

La capa de dades deriva un xifratge AES-256-GCM direccional a partir de la clau de sessió, amb verificació per paquet i protecció contra reproduccions; els paquets de control manipulats o falsificats es rebutxen durant la fase de desxifratge. Les claus es redacten a la sortida `Debug` i es posen a zero en alliberar-les.

La resolució de rutes d'escriptura al disc utilitza com a punt d'ancoratge el descriptor de fitxer del directori arrel de la sincronització: a Linux es dona prioritat a `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`; en altres sistemes Unix es comprova progressivament amb `O_NOFOLLOW` per impedir l'escapament mitjançant enllaços simbòlics. Entre la comprovació i l'obertura posterior per ruta encara hi ha una finestra de substitució concurrent; per eliminar completament el TOCTOU caldria canviar les operacions de lectura i escriptura al disc perquè es fessin íntegrament de manera relativa als fd, una tasca de futur.

## Memòria cau d'estat

El directori `.msync/` situat al directori arrel de la sincronització emmagatzema els índexs de fragments i la base de sincronització, per ometre els fitxers sense canvis. Els fitxers d'estat incorporen una cua de verificació de 16 bytes; després d'escriure'ls, es sincronitzen al disc i s'actualitza el directori pare. Una memòria cau tallada pel corrent o truncada es descarta en carregar-la i es reconstrueix com en una sincronització inicial.

En un mateix directori només es permet una sessió d'escriptura alhora: `.msync/state.lock` s'adquireix mitjançant `File::try_lock`, i un segon intent d'escriptura genera un error directament. El mode d'assaig no crea aquest directori.

## Paràmetres

### Paràmetres generals

- `-a`, `--archive`: preconfiguració de sincronització d'arxiu; marca de compatibilitat que activa la recursió de directoris.
- `-r`, `--recursive`: escaneig recursiu de directoris (activat per defecte).
- `-z`: activa la preconfiguració de compressió de transmissió amb `zstd`.
- `-v`, `--verbose`: mostra estadístiques detallades de la transmissió.
- `-q`, `--quiet`: suprimeix la sortida que no sigui d'error.
- `-P`, `--progress`: mostra telemetria del progrés de la transmissió.
- `-n`, `--dry-run`: assaja el pla de sincronització sense escriure ni esborrar fitxers al disc.
- `--stall-timeout <SECS>`: interromp la sincronització si no arriben bytes incrementals o no es produeix cap escriptura al disc durant els segons especificats (per defecte `60`; `0` ho desactiva).
- `--exclude <PATTERN>`: exclou rutes segons un patró amb comodins; es pot especificar diverses vegades.
- `--subdir <PATH>`: limita l'abast de la sincronització a un subdirectori relatiu.
- `--no-gitignore`: no llegeix `.gitignore`.
- `--ignore-file <PATH>`: especifica un fitxer personalitzat de regles d'ignorament.
- `--delete`: sincronitza operacions d'esborrament a la contrapart.
- `--conflict <POLICY>`: política de resolució de conflictes; opcions: `newest` (per defecte) o `keep-both`.
- `--watch`: supervisa contínuament els canvis del sistema de fitxers i els sincronitza incrementalment.

### Transmissió i connexió

- `-p`, `--ssh-port <PORT>`: substitueix el port de connexió SSH.
- `-i`, `--identity <KEY_PATH>`: especifica una clau privada SSH; es pot indicar diverses vegades.
- `--remote-bin <BIN>`: ruta de `msync` a executar a la màquina remota; per defecte, `msync`.
- `--strict-host-key <POLICY>`: política de claus d'amfitrió SSH; opcions: `accept-new` (per defecte), `strict` o `insecure`.
- `--tcp-only`: omet la perforació UDP i, coordinat mitjançant SSH, activa l'agregació multipath TCP de [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio).
- `--ports <N>`: nombre de ports UDP concurrents per a l'agregació, en l'interval `1..=8`; per defecte, `4`.
- `--tcp-conns <N>`: nombre de connexions TCP concurrents en cas de retrocés a TCP o amb `--tcp-only`, en l'interval `1..=6`; per defecte, `3`, i comparteixen un únic port d'escolta assignat aleatòriament.
- `--workers <N>`: nombre de fils de càlcul; `0` indica assignació automàtica.
- `--no-pin`: desactiva l'afinitat de vinculació al nucli de la CPU.
- `--cc <MODE>`: mode de control de congestió; opcions: `highspeed` (per defecte), `smooth` i `balanced`.
- `--compress <LEVEL>`: nivell de `zstd`; opcions: `auto` (per defecte), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong` i `high`.

### Autenticació i sortida

- `--secret <TEXT>`: clau compartida per al mode de connexió directa.
- `--secret-ro`: autenticació amb permisos de només lectura.
- `--secret-file <PATH>`: llegeix la clau compartida des d'un fitxer.
- `--insecure-dev-secret`: permet utilitzar claus de desenvolupament integrades, només per a proves locals.
- `--json`: mostra la telemetria de transferència en format JSON.
- `-V`, `--version`: mostra la informació de versió.

### Subcomandes

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: escolta un directori; `--once` equival a `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: envia un directori o un fitxer individual.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: descarrega al directori local.
- `sync <LOCAL_DIR> <PEER>`: sincronització bidireccional.
- `probe`: mostra un perfil del NAT i les interfícies locals; es pot utilitzar amb `--json`.

## Detalls de l'avaluació de rendiment

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Benchmark micro de Criterion en una sola màquina (macOS arm64): una passada amb càrrega mixta de 64 MiB mitjançant FastCDC + BLAKE3 assoleix aproximadament 966 MiB/s; la inserció de 100.000 entrades d'índex planes triga uns 21,1 ms (4,7 M d'entrades/s).

${ ./bench/detail.md }
