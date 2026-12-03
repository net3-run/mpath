# Terminal multiplataforma e de múltiples pasadas en redes débiles

`bbb` é unha ferramenta de terminal interactivo e execución de comandos dunha soa liña en redes débiles, multiplataforma. Emprega [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) para completar a configuración inicial do plano de control SSH e levantar sesións remotas automaticamente, usa [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) para intentar simultaneamente a perforación UDP en catro canles — IPv4 / IPv6 público, rede de superposición e LAN — e a agregación TCP compartida, e [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) proporciona a sincronización de estado, a transmisión transparente do estilo do cursor e a predición local de teclas.

Todas as sesións comparten a mesma pila de portos do proceso de demonio en segundo plano. Despois dun cambio entre Wi-Fi e rede celular ou dunha cortada temporal da rede, reperfórase e recupérase a sesión orixinal automaticamente, sen necesidade de sair do terminal remoto nin recargar `tmux`.

## Comparación de rendemento

${ ./bench/overview.md }

## Instalación

Execútase `bbb` en ambos os extremos simultaneamente. Despois de compilar neste repositorio, pode distribuírse segundo a configuración de `~/.config/action`, ou simplemente compilarse localmente:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Uso

A sintaxe para o inicio de sesión interactivo e para os comandos dunha soa liña é a mesma que en `ssh`; cando se enfrontan a un TTY e a comandos remotos, aségnase ou omítense os PTY automaticamente segundo as convencións de SSH.

```bash
# Iniciar sesión interactivamente no terminal remoto
bbb user@host

# Execución dun comando remoto dunha soa liña (sen asignar PTY)
bbb user@host ls -la

# Forzar a asignación dun PTY para entrar nun programa interactivo remoto
bbb -t user@host tmux attach

# Conexión directa a un porto de demonio coñecido e a un UUID de sesión sen pasar por SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Reiniciar o proceso de demonio remoto (execútese tras actualizar o bbb remoto)
bbb --restart user@host

# Reiniciar só o proceso de demonio local
bbb --restart

# Ver o estado do proceso bbb local, as conexións e a perforación
bbb --status

# Ver tamén o estado da máquina remota (obtense unha instantánea a través de SSH)
bbb --status user@host

# Saída legíbel por máquina
bbb --status --json
```

Cando o protocolo de configuración inicial do cliente e do `bbb` remoto non coincide, durante a fase de configuración inicial indícase directamente un desaxuste de versión, sen degradación en silencio. Despois de actualizar os binarios en ambos os extremos, úsase `bbb --restart user@host` para que o proceso de demonio remoto use o novo binario; o reinicio rematará as sesións en execución nese proceso de demonio.

### Parámetros da liña de comandos

- `-t`, `--tty`: forza a asignación dun terminal pseudo aínda que se especifique un comando remoto.
- `-T`, `--no-tty`: desactiva a asignación de terminal pseudo; non se pode usar xunto con `-t`.
- `-p`, `--port <PORT>`: sobrepón o porto SSH remoto.
- `-i`, `--identity <PATH>`: especifica a ruta da chave privada SSH.
- `--ssh-host-key <POLICY>`: política de chave de anfitrión SSH; opcionalmente `strict`, `accept-new` (predeterminado) ou `no`.
- `--remote-bin <BIN>`: nome do executable `bbb` que se lanza remotamente a través de SSH, predeterminado `bbb`.
- `--predict <MODE>`: predición de eco local; opcionalmente `always` (predeterminado), `adaptive`, `never`, `experimental`.
- `--ports <N>`: número de portos UDP agullados simultaneamente por familia de enderezos, rango `1..=8`, predeterminado `4`.
- `--tcp-only`: desactiva a perforación UDP e emprega directamente a canle TCP compartida.
- `--timeout <SEC>`: segundos sen latido nin paquetería antes de recuperar o PTY da sesión remota, predeterminado `86400`, `0` non recupera.
- `--daemon-idle <SEC>`: segundos tras os cales o proceso de demonio termina e elimina o soquete cando o número de sesións chega a cero, predeterminado `60`, `0` permanece residente.
- `--sock <PATH>`: sobrepón a ruta do soquete Unix do proceso de demonio a nivel de usuario local.
- `--restart`: reinicia o proceso de demonio a nivel de usuario; cando se inclúe `[user@]host`, reinicia esa máquina a través de SSH; sen el, reinicia a local.
- `--direct <ADDR>`: conecta directamente cos puntos finais UDP/TCP dun proceso de demonio en execución, sen pasar por SSH.
- `--uuid <HEX>`: chave de sesión en hexadecimal de 32 bits, para usar xunto con `--direct`.
- `--status`: mostra o estado do proceso de demonio e das sesións locais; cando se inclúe `[user@]host`, mostra tamén o estado remoto.
- `--json`: sae en formato JSON os resultados de `--status` ou `--ls`.
- `--daemon`: inicia explicitamente no modo de proceso de demonio en segundo plano con portos compartidos.
- `--serve-session`: executa a configuración inicial de tramas `MPCTL1` a través da entrada/saída estándar e entrega unha única sesión ao proceso de demonio a nivel de usuario.
- `--ls`: lista as sesións vivas no proceso de demonio a nivel de usuario local.
- `--attach <ID>`: reconecta co PTY dunha sesión viva local e sincroniza a imaxe a pantalla completa desde a trama 0; nun TTY pódese usar `Ctrl-^ d` para manter a sesión remota e desacoplarse, e `Ctrl-^ .` para desconectar.
- `--kill <ID>`: remata a sesión viva co ID de 32 bits en hexadecimal especificado.

### Visualización do estado

`bbb --status` le as instantáneas versionadas que cada proceso escribe no directorio de execución, predeterminado `<socket 目录>/bbb-stat/<pid>.stat`, actualizado cada segundo e limpo 30 segundos despois de que o proceso remate ou perda contacto. Polo tanto:

- `--status` non introduce novos mensaxes IPC co proceso de demonio, polo que non existe acoplamento de versións de protocolo;
- o estado segue sendo lexíbel mentres o proceso de demonio estea encolado ou antes da recuperación da rede;
- o tamaño da instantánea ten un tope fixo, a táboa de pasadas admite como máximo 32 entradas e non crece de forma lineal co número de pasadas.

A saída divídese en tres seccións: `daemon` lista os portos en escoita, o número de sesións e a política de saída por inactividade; `client` lista a outra parte, a duración da sesión, a fase, rtt/perda, acumulado de envío/recepción e número de pasadas; `paths` lista por ranura o tipo de canle, estado, rtt, perda, xanela, en tránsito, acumulado de envío/recepción e enderezos local/remoto. Nun terminal, colórase segundo o estado; fóra dun terminal ou con `--json`, sae en texto plano ou JSON.

### Recuperación en redes débiles

A recuperación actívase por defecto, sen necesidade de configuración. O cliente considera perdida a conexión tras 600 ms de silencio e recupera seguindo esta orde:

1. reforra co último enderezo candidato coñecido (UDP, presuposto de 2,5 segundos);
2. simultaneamente, intenta unha conexión directa co porto TCP compartido da outra parte; gaña a primeira que sexa exitosa;
3. se ambas as falan, vaise por SSH de novo: lánzase o `--serve-session` remoto, intercámanse os últimos ficheiros de perforación de ambos os extremos, o servidor perfóra de novo cara ao novo enderezo do cliente e a nova canle incorpórase en quente á mesma sesión mpath (o uuid non cambia, o PTY remoto e o estado do fluxo móvanse intactos).

O criterio para determinar a perda de contacto baséase nos mensaxes que o cliente recibe. Para evitar que as sesións inactivas se consideren perdidas por erro, o proceso de demonio forza un envío de sincronización de estado (PTY) ou de latido de 2 bytes (exec) cada segundo cando está inactivo, e responde de inmediato a cada latido do cliente; só un silencio real en dous sentidos activa a recuperación. O paso 3 depende desta TCP de saída ordinaria por SSH para renegociar os enderezos candidatos; o servidor é idempotente para `CreateSession` co mesmo uuid, e só reforra, sen reconstruír a sesión. O presuposto total dunha recuperación é de 60 segundos; en caso de fracaso, reintentase con receso de 2/3/5/8/10 segundos.

Cando a sesión do servidor xa non existe (por exemplo, cando o `--timeout` remoto caducou ou o proceso de demonio se reiniciou), a nova configuración inicial crea unha sesión nova e o `conv_id` da canle antiga xa non coincide, polo que a recuperación falla; nese caso, límpase con `bbb --restart user@host` e reconectase.

Interruptores de diagnóstico (non configúrense en uso normal): `BBB_ROAM_TEST_SEC=<segundos>` forza unha recuperación cando a sesión chega a ese segundo; `BBB_ROAM_TEST_SSH_ONLY=1` salta os dous primeiros pasos e vai só por SSH para renegociar.

### Proceso de demonio e seguridade

- Despois de normalizar o directorio de soquetes, vérficase o propietario e os permisos `0700`; o propio soquete é `0600`.
- Antes do primeiro paquete, bloquéanse clientes con UID distinto mediante `SO_PEERCRED` (Linux) / `getpeereid` (macOS).
- O proceso de demonio só toma sobre si soquetes obsoetos cuxa ruta coincida exactamente coa do `--sock` da liña de comandos e cuxa outra parte rematou ou non responde.
- En Linux úsase `pidfd_open` + `pidfd_send_signal`; no resto dos Unix verifícase a identidade en segundo plano, eliminando o TOCTOU derivado da reutilización de PIDs.
- A entrada do PTY, o stdin de exec (Unix) e a cola de saída do proceso de demonio teñen un tope de contrapresión de 4 MiB, para evitar bloqueos ou sobrecarga da máquina enteira.

## Detalle das probas de rendemento

${ ./bench/detail.md }
