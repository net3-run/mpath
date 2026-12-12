# Sincronización incremental de ficheiros mediante múltiples rutas

`msync` é unha ferramenta de liña de comandos para sincronización incremental, orientada a redes con alta latencia, perda aleatoria de paquetes e distribución entre directorios de distintas redes; tamén pode empregarse como biblioteca integrada.

Establece un canal de control mediante [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) e inicia automaticamente o receptor no destino remoto; a continuación, realiza transmisión concurrente por catro canles mediante perforación de NAT a través da rede pública de dobre pila e da rede de superposición. Se a perforación falla, volve a [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) para agregar múltiples conexións TCP e emprega DPLPMTUD para detectar de forma adaptativa o MTU da ruta.

Na capa de datos utilízase FastCDC para dividir o contido en bloques, compáranse resumos por intervalos, emprégase a transmisión directa incremental con cero RTT e un fluxo de tramas `Bytes` sen copia, adaptando a transmisión transparente de `zstd` á velocidade real da liña. O índice de directorios é unha táboa plana ordenada con resumos de prefixos; a fragmentación de ficheiros grandes, o hash raíz BLAKE3 e os resumos dos bloques calcúlanse todos nunha única pasada polo disco.

## Comparación de rendemento

${ ./bench/overview.md }

## Instalación

Tanto o cliente como o receptor remoto deben instalar `msync`. Se non está instalado no destino remoto, a liña de comandos devolve o código de saída `127` e mostra unha mensaxe de instalación:

```bash
cargo install msync
```

Cando se integre unicamente como biblioteca de sincronización incremental asíncrona, pódese desactivar a funcionalidade predeterminada `cli` en `Cargo.toml` mediante `default-features = false`.

## Uso

A sintaxe dos parámetros de posición é coherente coa da maioría das ferramentas de sincronización de directorios. Tras establecer por primeira vez o canal de control mediante SSH, realízanse automaticamente a perforación e a transmisión concurrente:

```bash
# Enviar un directorio local ao destino remoto
msync -avz ./src user@host:/srv/assets

# Previsualizar o plan incremental e excluír rexistros e ficheiros temporais
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Descargar desde o destino remoto ao directorio local
msync -avz user@host:/srv/assets ./dst
```

No modo de conexión directa, o destino remoto permanece á espera en varios portos UDP. O cliente só necesita unha dirección de entrada; durante o proceso de manllevo, a conexión ampliarase automaticamente a todos os portos:

```bash
# Escutar no destino remoto; :0 fai que o sistema asigne un porto e o manteña fixo entre sesións
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Enviar, descargar ou sincronizar en ambas direccións
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Detectar o tipo de NAT local e as posibles direccións da dobre pila ou da rede de superposición
msync probe
msync probe --json
```

### Biblioteca integrada

```rust
//! Exemplo de sincronización de descarga en bucle local mediante `StandaloneSecretAuth`, `bind_listener`, `serve_conn` e `run_pull` nun tempo de execución `hio` dunha soa fío.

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

## Seguridade

Os modos UDP/TCP de conexión directa requiren necesariamente unha clave compartida (`--secret` ou `--secret-file`). Se non se proporciona, o programa sinala un erro e sae directamente, sen volver ao valor predeterminado incorporado. Para probas locais unicamente se pode empregar `--insecure-dev-secret`. Se unha chamada á biblioteca non establece `SyncConfig::session_key`, emite unha advertencia e utiliza a clave de desenvolvemento pública; nos entornos de produción é obrigatorio pasar unha clave de forma explícita.

Na capa de datos, a clave da sesión utilízase para derivar cifrado AES-256-GCM direccional, con verificación por paquete e protección contra repeticións. Os fotogramas de control manipulados ou falsificados rexeítanse xa na fase de descifrado. As claves ofuscanse nas saídas de `Debug` e limíanse ao liberarse.

A resolución das rutas de gravación toma como referencia o descritor de ficheiro do directorio raíz sincronizado: en Linux prioritariamente emprégase `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`; no resto dos sistemas Unix compróbase nivel por nivel con `O_NOFOLLOW` para impedir a fuga mediante ligazóns simbólicas. Entre a comprobación e a apertura posterior da ruta segue existindo unha xanela de substitución concurrente. Para eliminar por completo o risco TOCTOU, as operacións de lectura e escritura no disco deberían substituírse por operacións relativas a descritores de ficheiro completos; este é un obxectivo de transformación posterior.

## Almacenamento en caché do estado

O directorio `.msync/` situado no directorio raíz sincronizado garda os índices dos bloques e a referencia base da sincronización, o que permite omitir os ficheiros que non cambiaron. Os ficheiros de estado inclúen unha cola de verificación de 16 bytes; tras escribilos, síncronanse no disco e actualízase o directorio pai. Se se produce un corte de enerxía ou o ficheiro queda truncado, a caché descártase ao cargala e reconstrúese como na primeira sincronización.

Só se permite unha sesión de escritura simultánea no mesmo directorio: `.msync/state.lock` resérvaselle mediante `File::try_lock`, e un segundo intento de escritura provoca directamente un erro. O modo de simulación non crea este directorio.

## Parámetros

### Parámetros xerais

- `-a`, `--archive`: preconfiguración de sincronización en modo arquivo; marcador de compatibilidade que activa a recursión de directorios.
- `-r`, `--recursive`: escaneo recursivo dos directorios (activado por defecto).
- `-z`: activa a preconfiguración de compresión de transmisión con `zstd`.
- `-v`, `--verbose`: mostra detalles estatísticos da transmisión.
- `-q`, `--quiet`: suprime as saídas que non sexan erros.
- `-P`, `--progress`: mostra telemetría do progreso da transmisión.
- `-n`, `--dry-run`: simula o plan de sincronización sen escribir nin eliminar ficheiros no disco.
- `--stall-timeout <SECS>`: interrompe a operación se non se reciben bytes incrementais ou se a gravación no disco permanece inactiva durante o número de segundos especificado (predeterminado: `60`; `0` desactívalo).
- `--exclude <PATTERN>`: exclúe rutas segundo un patrón con comodíns; pódese especificar varias veces.
- `--subdir <PATH>`: limita o ámbito da sincronización a un subdirectorio relativo.
- `--no-gitignore`: non le o ficheiro `.gitignore`.
- `--ignore-file <PATH>`: especifica un ficheiro personalizado con regras de omisión.
- `--delete`: sincroniza as operacións de eliminación co destino.
- `--conflict <POLICY>`: política de resolución de conflitos; as opcións son `newest` (predeterminada) ou `keep-both`.
- `--watch`: supervisa continuamente os cambios no sistema de ficheiros e realiza sincronizacións incrementais.

### Transmisión e conexión

- `-p`, `--ssh-port <PORT>`: substitúe o porto da conexión SSH.
- `-i`, `--identity <KEY_PATH>`: especifica unha clave privada SSH; pódese indicar varias veces.
- `--remote-bin <BIN>`: ruta do `msync` que se executa no destino remoto; por defecto é `msync`.
- `--strict-host-key <POLICY>`: política para as claves de host SSH; as opcións son `accept-new` (predeterminada), `strict` ou `insecure`.
- `--tcp-only`: omite a perforación UDP e, coordinada mediante SSH, activa a agregación de múltiples conexións TCP de [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio).
- `--ports <N>`: número de portos UDP concurrentes para a agregación, no intervalo `1..=8`; por defecto é `4`.
- `--tcp-conns <N>`: número de conexións TCP concurrentes no modo de retroceso TCP ou con `--tcp-only`, no intervalo `1..=6`; por defecto é `3` e comparten un único porto de escucha aleatorio.
- `--workers <N>`: número de fíos de cálculo; `0` indica asignación automática.
- `--no-pin`: desactiva a afinidade de vinculación ao núcleo da CPU.
- `--cc <MODE>`: modo de control de congestión; as opcións son `highspeed` (predeterminado), `smooth` e `balanced`.
- `--compress <LEVEL>`: nivel de `zstd`; as opcións son `auto` (predeterminado), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong` e `high`.

### Autenticación e saída

- `--secret <TEXT>`: clave compartida para o modo de conexión directa.
- `--secret-ro`: autenticación con permisos de só lectura.
- `--secret-file <PATH>`: le a clave compartida desde un ficheiro.
- `--insecure-dev-secret`: permite a clave de desenvolvemento integrada, destinada unicamente a probas locais.
- `--json`: emite a telemetría de transferencia en formato JSON.
- `-V`, `--version`: mostra a información da versión.

### Subcomandos

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: escucha un directorio; `--once` equivale a `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: envía un directorio ou un único ficheiro.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: descarga o contido ao directorio local.
- `sync <LOCAL_DIR> <PEER>`: sincronización bidireccional.
- `probe`: mostra o perfil NAT e de interfaces do equipo local; pódese usar con `--json`.

## Detalles da avaliación de rendemento

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Benchmark micro de Criterion nunha soa máquina (macOS arm64): unha pasada con carga mixta de 64 MiB mediante FastCDC + BLAKE3 alcanza aproximadamente 966 MiB/s; a inserción de 100 000 entradas nun índice plano leva uns 21,1 ms (4,7 M de entradas/s).

${ ./bench/detail.md }
