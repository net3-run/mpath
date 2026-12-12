# Sincronización incremental de archivos mediante múltiples rutas

`msync` es una herramienta de línea de comandos para sincronización incremental, diseñada para entornos con alta latencia, pérdida aleatoria de paquetes y distribución de directorios a través de redes. También puede integrarse como biblioteca.

Establece un canal de control mediante [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) y arranca automáticamente el receptor en el destino. Transmite datos de forma concurrente a través de cuatro canales, combinando redes públicas de doble pila y redes de superposición. Si la perforación de NAT falla, recurre a la agregación TCP multipuerto de [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) y utiliza DPLPMTUD para detectar de forma adaptativa el MTU de la ruta.

En la capa de datos, emplea fragmentación de contenido con FastCDC, comparación de resúmenes por rangos, envío directo incremental con cero RTT y flujos de marcos `Bytes` sin copia. Además, aplica transparencia con `zstd` de forma adaptativa a la velocidad real de la línea. El índice de directorios es una tabla plana ordenada con resúmenes de prefijos; la fragmentación de archivos grandes, el hash raíz BLAKE3 y los resúmenes de fragmentos se calculan todos en una única pasada por el disco.

## Comparación de rendimiento

${ ./bench/overview.md }

## Instalación

Tanto el cliente como el receptor remoto deben tener instalado `msync`. Si no está instalado en el destino, la línea de comandos devuelve el código de salida `127` y muestra un mensaje de instalación:

```bash
cargo install msync
```

Si solo se integra como biblioteca de sincronización incremental asíncrona, se puede desactivar la característica `cli` predeterminada en `Cargo.toml` mediante `default-features = false`.

## Uso

La sintaxis de los argumentos de posición es compatible con las herramientas habituales de sincronización de directorios. Tras establecer por primera vez el canal de control mediante SSH, se completa automáticamente la perforación de NAT y la transmisión concurrente:

```bash
# Enviar un directorio local al destino remoto
msync -avz ./src user@host:/srv/assets

# Previsualizar el plan incremental y excluir archivos de registro y temporales
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Descargar desde el destino remoto al directorio local
msync -avz user@host:/srv/assets ./dst
```

En modo de conexión directa, el destino escucha en múltiples puertos UDP. El cliente solo necesita una dirección de entrada; durante el saludo, se expande automáticamente a todos los puertos:

```bash
# Escuchar en el destino; :0 asigna un puerto al sistema y lo mantiene fijo entre sesiones
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Enviar, descargar o sincronizar en ambos sentidos
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Detectar el tipo de NAT local y las direcciones candidatas de doble pila o de red de superposición
msync probe
msync probe --json
```

### Biblioteca para integración

```rust
//! Ejemplo de sincronización de descarga en bucle local mediante `StandaloneSecretAuth`, `bind_listener`, `serve_conn` y `run_pull` dentro de un entorno de ejecución `hio` de un único hilo.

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

## Seguridad

Los modos UDP/TCP de conexión directa requieren obligatoriamente una clave compartida (`--secret` o `--secret-file`). Si no se proporciona, el programa termina directamente con un error, sin recurrir al valor predeterminado integrado. Para pruebas locales únicamente se puede usar `--insecure-dev-secret`. Si una llamada a la biblioteca no establece `SyncConfig::session_key`, emitirá una advertencia y utilizará la clave de desarrollo pública; en entornos de producción es obligatorio proporcionarla explícitamente.

La capa de datos cifra los datos con AES-256-GCM direccional, derivado de la clave de sesión, y verifica cada paquete para proteger contra reproducciones. Los marcos de control manipulados o falsificados se rechazan durante la fase de descifrado. Las claves se ofuscan en la salida `Debug` y se borran al liberarse.

La resolución de rutas de destino se ancla al descriptor de archivo del directorio raíz de sincronización: en Linux se prioriza `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`; en otros sistemas Unix se comprueba progresivamente con `O_NOFOLLOW` para evitar fugas mediante enlaces simbólicos. Entre la comprobación y la apertura posterior de la ruta sigue existiendo una ventana de sustitución concurrente. Para eliminar por completo el riesgo TOCTOU, las operaciones de lectura y escritura en disco deberán migrarse a operaciones relativas a descriptores de archivo completos; esta es una mejora pendiente.

## Almacenamiento en caché del estado

El directorio `.msync/` situado en el directorio raíz de sincronización almacena los índices de fragmentos y la base de referencia de la sincronización, lo que permite omitir los archivos que no han cambiado. Los archivos de estado incluyen un sufijo de verificación de 16 bytes; tras escribirlos, se sincronizan con el disco y se actualiza el directorio padre. Las cachés interrumpidas por un corte de energía o truncadas se descartan al cargarlas y se reconstruyen como en una sincronización inicial.

Solo se permite una sesión de escritura simultánea en un mismo directorio: `.msync/state.lock` se adquiere mediante `File::try_lock`, y un segundo intento de escritura genera un error inmediato. El modo de simulación no crea este directorio.

## Parámetros

### Parámetros generales

- `-a`, `--archive`: preajuste de sincronización de archivo; marcador de compatibilidad que activa la recursión de directorios.
- `-r`, `--recursive`: escaneo recursivo de directorios (activado por defecto).
- `-z`: activa el preajuste de compresión de transmisión con `zstd`.
- `-v`, `--verbose`: muestra estadísticas detalladas de la transmisión.
- `-q`, `--quiet`: suprime la salida que no sea de error.
- `-P`, `--progress`: muestra telemetría del progreso de la transmisión.
- `-n`, `--dry-run`: simula el plan de sincronización sin escribir ni eliminar archivos en el disco.
- `--stall-timeout <SECS>`: interrumpe la operación si no llegan bytes incrementales o si no se realizan escrituras en disco durante el número de segundos especificado (predeterminado: `60`; `0` lo desactiva).
- `--exclude <PATTERN>`: excluye rutas según un patrón comodín; se puede especificar varias veces.
- `--subdir <PATH>`: limita el alcance de la sincronización a un subdirectorio relativo.
- `--no-gitignore`: no lee `.gitignore`.
- `--ignore-file <PATH>`: especifica un archivo personalizado con reglas de exclusión.
- `--delete`: sincroniza las eliminaciones hacia el destino.
- `--conflict <POLICY>`: política para resolver conflictos; las opciones son `newest` (predeterminado) o `keep-both`.
- `--watch`: supervisa continuamente los cambios del sistema de archivos y los sincroniza de forma incremental.

### Transmisión y conexión

- `-p`, `--ssh-port <PORT>`: sobrescribe el puerto de conexión SSH.
- `-i`, `--identity <KEY_PATH>`: especifica una clave privada SSH; se puede indicar varias veces.
- `--remote-bin <BIN>`: ruta del `msync` que se ejecuta en el destino; por defecto es `msync`.
- `--strict-host-key <POLICY>`: política de claves de host SSH; las opciones son `accept-new` (predeterminado), `strict` o `insecure`.
- `--tcp-only`: omite la perforación UDP y, coordinado mediante SSH, activa la agregación TCP multipuerto de [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio).
- `--ports <N>`: número de puertos UDP concurrentes para la agregación, en el rango `1..=8`; por defecto es `4`.
- `--tcp-conns <N>`: número de conexiones TCP concurrentes en caso de retroceso a TCP o con `--tcp-only`; en el rango `1..=6`; por defecto es `3` y comparten un único puerto de escucha aleatorio.
- `--workers <N>`: número de hilos de cálculo; `0` indica asignación automática.
- `--no-pin`: desactiva la afinidad de vinculación a núcleos de CPU.
- `--cc <MODE>`: modo de control de congestión; opciones: `highspeed` (predeterminado), `smooth`, `balanced`.
- `--compress <LEVEL>`: nivel de `zstd`; opciones: `auto` (predeterminado), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`.

### Autenticación y salida

- `--secret <TEXT>`: clave compartida para el modo de conexión directa.
- `--secret-ro`: autenticación con permisos de solo lectura.
- `--secret-file <PATH>`: lectura de la clave compartida desde un archivo.
- `--insecure-dev-secret`: permite el uso de claves de desarrollo integradas, exclusivamente para pruebas locales.
- `--json`: salida de la telemetría de transferencia en formato JSON.
- `-V`, `--version`: muestra la información de la versión.

### Subcomandos

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: supervisa un directorio; `--once` equivale a `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: envía un directorio o un único archivo.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: descarga contenido a un directorio local.
- `sync <LOCAL_DIR> <PEER>`: sincronización bidireccional.
- `probe`: muestra el perfil de NAT y de interfaces del equipo; puede usarse junto con `--json`.

## Detalles de la evaluación de rendimiento

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Benchmark micro de Criterion en una sola máquina (macOS arm64): una pasada con carga mixta de 64 MiB mediante FastCDC + BLAKE3 alcanza aproximadamente 966 MiB/s; la inserción de 100 000 entradas en un índice plano tarda unos 21,1 ms (4,7 M de entradas/s).

${ ./bench/detail.md }
