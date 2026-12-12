# Transmisión de la interfaz de control remoto

`mpath-ssh` implementa directamente la pila de protocolos SSHv2 sobre el entorno de ejecución asíncrono `hio`, sin depender de subprocesos externos de `ssh` ni de `tokio`. Puede iniciar el servidor en el extremo remoto y transmitir la señalización de control de [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) a través de la entrada y salida estándar.

Admite el intercambio de claves `curve25519-sha256`, el cifrado autenticado `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` y `aes128-gcm@openssh.com`, la configuración de OpenSSH y la verificación de hosts en `known_hosts`, así como `ssh-agent`, archivos de claves y autenticación por contraseña.

## Uso e interfaces

```rust
//! Ejemplo: análisis del objetivo remoto, lectura de las reglas de configuración de OpenSSH, escape de comandos remotos e inicialización de `SshTarget`.

use mpath_ssh::{
  HostKeyPolicy, RemoteSpec, SshAuthConfig, SshTarget, parse_remote_spec, parse_ssh_config,
  shell_quote,
};

fn main() -> aok::Result<()> {
  let spec = parse_remote_spec("deploy@edge.example.com:/data/assets");
  let RemoteSpec::Remote {
    user,
    host,
    port,
    path,
  } = spec
  else {
    return Err(aok::anyhow!("expected remote SSH spec"));
  };

  let config_txt = "\
Host edge.example.com
  HostName 203.0.113.10
  User ops
  Port 2222
  StrictHostKeyChecking accept-new
";
  let rule_li = parse_ssh_config(config_txt);
  let target = SshTarget::resolve_with_rules(
    &host,
    user.as_deref(),
    port,
    None,
    Some(HostKeyPolicy::AcceptNew),
    &rule_li,
  );
  assert_eq!(target.user, "deploy");
  assert_eq!(target.hostname, "203.0.113.10");
  assert_eq!(target.port, 2222);

  let _auth = SshAuthConfig::default();
  let remote_cmd = format!(
    "{} --server --dir {}",
    shell_quote("msync"),
    shell_quote(&path)
  );
  println!("target={} remote_cmd={}", target.hostname, remote_cmd);
  aok::OK
}
```

### Análisis del objetivo remoto

`parse_remote_spec` analiza formatos como `user@host:path`, `[ipv6]:path` y `ssh://`. `SshTarget` combina `~/.ssh/config` (incluidos `ProxyJump` y `RequestTTY`) y los parámetros de anulación de línea de comandos para generar el objetivo final de conexión.

### Cliente SSH y canal de ejecución

`SshClient` completa el saludo de transmisión mediante flujos TCP asíncronos de `hio` y admite autenticación mediante archivos de claves, `ssh-agent` o contraseña (la salida de depuración de `SshAuthConfig` redacta íntegramente los datos sensibles; al destruir la sesión, se reinicia a cero el material de claves AEAD, `Poly1305` y `PadRng`).

`SshExecChannel` abre un canal de ejecución remoto sobre una única conexión y permite la lectura y escritura bidireccional de los flujos estándar por ventanas de bytes; admite saltos iterativos mediante `ProxyJump` (límite de profundidad 8) y la rotación activa de claves KEX por parte del cliente, activada por el número de bytes transmitidos o por duración. En modo strict-KEX, se reinician los números de secuencia y se reanudan las tareas en espera. Al activar la característica `test-util`, se puede exportar un sustituto de prueba reutilizable, `MockSshServer`.

### Canal de control

- `SshControlChannel`: establece un `ControlChannel` sobre un `SshExecChannel` ya autenticado, lee el prefijo de trama `MPCTL1\n` y envía y recibe mensajes de control de [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) con prefijo de longitud; si el archivo ejecutable no está presente en el extremo remoto (código de salida 127), devuelve un error con instrucciones de instalación.
- `StdioControlChannel`: implementación del servidor que, a través de los conductos de entrada y salida estándar, envía y recibe mensajes de control de [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) con prefijo de longitud de 4 bytes en formato big-endian.

### Política de claves de host

`HostKeyPolicy` controla el comportamiento de verificación de firmas de `~/.ssh/known_hosts`: `Strict` exige coincidencia estricta, `AcceptNew` concede confianza la primera vez y escribe la clave, e `Insecure` omite la verificación.
