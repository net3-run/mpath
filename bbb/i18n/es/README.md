# Terminal multipath para redes débiles multiplataforma

`bbb` es una terminal interactiva para redes débiles multiplataforma y una herramienta de ejecución de comandos en una sola línea. Utiliza [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) para completar la inicialización del plano de control SSH y crear automáticamente la sesión remota; a través de [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) intenta simultáneamente la perforación UDP en cuatro canales (IPv4 / IPv6 de Internet, overlay y LAN) junto con la agregación TCP compartida, y [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) proporciona la sincronización de estado, la transparencia del estilo de cursor y la predicción de pulsaciones locales.

Todas las sesiones comparten el mismo grupo de puertos del daemon en segundo plano. Tras un cambio entre Wi-Fi y red celular o una desconexión temporal, se perfora automáticamente de nuevo y se restaura la sesión original, sin necesidad de salir de la terminal remota ni recargar `tmux`.

## Comparación de rendimiento

${ ./bench/overview.md }

## Instalación

Ejecutar `bbb` en ambos extremos simultáneamente. Tras compilar en este repositorio, puede distribuirse según la configuración de `~/.config/action`, o simplemente compilarse localmente:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Uso

La sintaxis del inicio de sesión interactivo y de los comandos en una sola línea es idéntica a la de `ssh`; al encontrarse con TTY y comandos remotos, se asigna u omite la PTY automáticamente según las convenciones de SSH.

```bash
# Iniciar sesión interactiva en la terminal remota
bbb user@host

# Ejecución de comando remoto en una sola línea (sin asignar PTY)
bbb user@host ls -la

# Forzar la asignación de PTY para acceder a un programa interactivo remoto
bbb -t user@host tmux attach

# Conexión directa al puerto de daemon conocido y al UUID de sesión, sin pasar por SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Reiniciar el daemon remoto (ejecutar tras actualizar el bbb remoto)
bbb --restart user@host

# Reiniciar solo el daemon local
bbb --restart

# Ver el estado del proceso bbb local, las conexiones y el estado de perforación
bbb --status

# Ver también el estado del host remoto (obtener una instantánea a través de SSH)
bbb --status user@host

# Salida legible por máquina
bbb --status --json
```

Cuando el protocolo de inicialización entre el cliente y el `bbb` remoto no coincide, se informa directamente de una incompatibilidad de versión durante la fase de inicialización, sin degradación silenciosa. Tras actualizar los binarios en ambos extremos, usar `bbb --restart user@host` para que el daemon remoto adopte el nuevo binario; el reinicio terminará las sesiones en ejecución en ese daemon.

### Parámetros de línea de comandos

- `-t`, `--tty`: fuerza la asignación de una pseudo-terminal incluso si se especifica un comando remoto.
- `-T`, `--no-tty`: deshabilita la asignación de pseudo-terminal; no se puede combinar con `-t`.
- `-p`, `--port <PORT>`: sobrescribe el puerto SSH remoto.
- `-i`, `--identity <PATH>`: especifica la ruta de la clave privada SSH.
- `--ssh-host-key <POLICY>`: estrategia de clave de host SSH; opciones: `strict`, `accept-new` (predeterminado) o `no`.
- `--remote-bin <BIN>`: nombre del ejecutable `bbb` que se lanza en el remoto a través de SSH; predeterminado: `bbb`.
- `--predict <MODE>`: predicción de eco local; opciones: `always` (predeterminado), `adaptive`, `never`, `experimental`.
- `--ports <N>`: número de puertos UDP vinculados simultáneamente por familia de direcciones; rango: `1..=8`, predeterminado: `4`.
- `--tcp-only`: deshabilita la perforación UDP y usa directamente el canal TCP compartido.
- `--timeout <SEC>`: segundos sin comunicación (ni latido ni paquete de datos) antes de recuperar la PTY de la sesión remota; predeterminado: `86400`; `0` desactiva la recuperación.
- `--daemon-idle <SEC>`: segundos de inactividad (cero sesiones) antes de que el daemon finalice y elimine el socket; predeterminado: `60`; `0` mantiene el daemon en ejecución permanente.
- `--sock <PATH>`: sobrescribe la ruta del socket Unix del daemon de usuario local.
- `--restart`: reinicia el daemon de usuario; si se incluye `[user@]host`, reinicia ese host a través de SSH; si no, reinicia el local.
- `--direct <ADDR>`: conecta directamente al endpoint UDP/TCP del daemon en ejecución, sin pasar por SSH.
- `--uuid <HEX>`: clave de sesión de 32 caracteres en hexadecimal, usada junto con `--direct`.
- `--status`: muestra el estado del daemon local y de las sesiones; si se incluye `[user@]host`, también muestra el estado remoto.
- `--json`: produce la salida de `--status` o `--ls` en formato JSON.
- `--daemon`: inicia explícitamente en modo de daemon de puertos compartidos en segundo plano.
- `--serve-session`: realiza la inicialización de marcos `MPCTL1` a través de la entrada/salida estándar y delega la sesión individual en el daemon de usuario.
- `--ls`: lista las sesiones activas en el daemon de usuario local.
- `--attach <ID>`: vuelve a conectar a la PTY de una sesión activa local y sincroniza la pantalla a pantalla completa desde el marco 0; en TTY puede usarse `Ctrl-^ d` para mantener la sesión remota y separarse, o `Ctrl-^ .` para desconectar.
- `--kill <ID>`: finaliza la sesión activa con el ID de sesión hexadecimal de 32 caracteres especificado.

### Visualización de estado

`bbb --status` lee la instantánea versionada que cada proceso escribe en el directorio de ejecución, por defecto `<socket 目录>/bbb-stat/<pid>.stat`, actualizada cada segundo y limpia cuando el proceso finaliza o lleva 30 s sin comunicación. Por lo tanto:

- no hay nuevos mensajes IPC entre `--status` y el daemon, por lo que no existe acoplamiento de versión de protocolo;
- el estado sigue siendo legible incluso si el daemon está colgado o antes de que se restablezca la red;
- el tamaño de la instantánea tiene un límite fijo; la tabla de rutas admite un máximo de 32 entradas y no crece de forma lineal con el número de rutas.

La salida se divide en tres secciones: `daemon` enumera los puertos en escucha, el número de sesiones y la política de salida por inactividad; `client` enumera el extremo opuesto, la duración de la sesión, la fase, RTT/pérdida, total acumulado de envío/recepción y el número de rutas; `paths` enumera por slot el tipo de carril, estado, RTT, pérdida, ventana, tráfico en tránsito, total acumulado y las direcciones local/remota. En terminal se aplica color según el estado; en no terminal o con `--json` se produce texto plano o JSON.

### Recuperación en redes débiles

La recuperación está habilitada por defecto, sin configuración. Si el cliente no responde durante 600 ms, se declara la pérdida de contacto y se procede a recuperar en el siguiente orden:

1. perforar de nuevo con la última dirección candidata conocida (UDP, presupuesto de 2.5 s);
2. conectar simultáneamente al puerto TCP compartido del extremo opuesto; prevalece el primero en tener éxito;
3. si ambas fallan, reinicializar por SSH: lanzar `--serve-session` en el remoto, intercambiar los últimos perfiles de perforación de ambos extremos, que el servidor perfila de nuevo hacia la nueva dirección del cliente e incorpora el nuevo enlace en caliente a la misma sesión mpath (el uuid no cambia; se conserva la PTY remota y el estado del flujo).

El criterio para determinar la pérdida de contacto son los paquetes recibidos por el cliente. Para evitar que una sesión inactiva sea mal interpretada, el daemon envía forzosamente cada segundo una sincronización de estado (PTY) o un latido de 2 bytes (exec) cuando está inactivo, y responde de inmediato a cada latido del cliente; solo si hay silencio mutuo real se activa la recuperación. El paso 3 depende de la TCP saliente ordinaria de SSH para renegociar las direcciones candidatas; el servidor trata `CreateSession` con el mismo uuid de forma idempotente, perforando de nuevo sin reconstruir la sesión. El presupuesto total de una recuperación es de 60 s; tras un fallo se reintenta con retiro de 2/3/5/8/10 s.

Si la sesión del servidor ya no existe (por ejemplo, el `--timeout` remoto ha vencido o el daemon se ha reiniciado), la reinicialización creará una sesión nueva y el `conv_id` del antiguo enlace ya no coincidirá; la recuperación fallará. En ese caso, use `bbb --restart user@host` para limpiar y luego reconectar.

Interruptores de diagnóstico (no configurar en uso normal): `BBB_ROAM_TEST_SEC=<segundos>` fuerza una recuperación al alcanzar ese número de segundos en la sesión; `BBB_ROAM_TEST_SSH_ONLY=1` omite los dos primeros pasos y solo ejecuta la reinicialización por SSH.

### Daemon y seguridad

- Tras normalizar el directorio del socket, se verifica el propietario y los permisos `0700`; el propio socket tiene permisos `0600`.
- Antes del primer paquete, se bloquea a clientes con UID diferente mediante `SO_PEERCRED` (Linux) / `getpeereid` (macOS).
- El daemon solo toma posesión de sockets obsoletos cuya ruta coincida exactamente con `--sock` de la línea de comandos y cuyo extremo opuesto haya finalizado o no responda.
- En Linux se usa `pidfd_open` + `pidfd_send_signal`; en el resto de Unix se revalida la identidad en segundo plano, eliminando el TOCTOU provocado por la reutilización de PID.
- La entrada de PTY, el stdin de exec (Unix) y la cola de salida del daemon tienen un límite de retroceso de 4 MiB, para evitar bloqueos o saturar el sistema completo.

## Detalle de la evaluación de rendimiento

${ ./bench/detail.md }
