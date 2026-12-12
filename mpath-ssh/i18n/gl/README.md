# Transmisión da interface de control remoto

`mpath-ssh` implementa directamente a pila de protocolos SSHv2 sobre o tempo de execución asíncrono `hio`, sen depender de subprocesos externos de `ssh` nin de `tokio`. Pode iniciar o servidor no extremo remoto e transmitir a sinalización de control de [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) mediante a entrada e saída estándar.

Admite o intercambio de claves `curve25519-sha256`, a cifrado autenticado `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` e `aes128-gcm@openssh.com`, a configuración de OpenSSH e a verificación de hosts en `known_hosts`, así como `ssh-agent`, ficheiros de claves e autenticación por contrasinal.

## Uso e interfaces

```rust
//! Exemplo de análise do destino remoto, lectura das regras de configuración de OpenSSH, escape de comandos remotos e inicialización de `SshTarget`.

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

### Análise do destino remoto

`parse_remote_spec` analiza formatos como `user@host:path`, `[ipv6]:path` e `ssh://`. `SshTarget` combina `~/.ssh/config` (incluídos `ProxyJump` e `RequestTTY`) cos parámetros de substitución da liña de comandos para xerar o destino final da conexión.

### Cliente SSH e canles de execución

`SshClient` completa o acordo de transmisión mediante fluxos TCP asíncronos de `hio` e admite autenticación mediante ficheiros de claves, `ssh-agent` ou contrasinal (a saída de depuración de `SshAuthConfig` omite por completo os datos sensibles; ao destruír a sesión, limpanse as claves de AEAD, `Poly1305` e `PadRng`).

`SshExecChannel` abre unha canle de execución remota sobre unha única conexión e permite ler e escribir bidireccionalmente nos fluxos estándar mediante xanelas de bytes; admite saltos iterativos con `ProxyJump` (cun límite de profundidade de 8) e a renovación activa de claves KEX por parte do cliente ao alcanzar determinados volumes de bytes transmitidos ou duracións. En modo strict-KEX, reiníciase a numeración e desbloquean as tarefas pendentes. Ao activar a funcionalidade `test-util`, pódese exportar o substituto de proba reutilizable `MockSshServer`.

### Canle de control

- `SshControlChannel`: establece unha `ControlChannel` sobre unha `SshExecChannel` xa autenticada, lê o marco inicial `MPCTL1\n` e envía e recibe mensaxes de control de [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) precedidos pola súa lonxitude; se o ficheiro executábel non está dispoñíbel no extremo remoto (código de saída 127), devolve un erro con indicacións para a instalación.
- `StdioControlChannel`: implementación do servidor que envía e recibe mensaxes de control de [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) mediante canles de entrada e saída estándar, precedidos por un prefixo de lonxitude de 4 bytes en formato big-endian.

### Estratexia de claves de host

`HostKeyPolicy` controla o comportamento de verificación de sinaturas de `~/.ssh/known_hosts`: `Strict` esixe unha coincidencia exacta, `AcceptNew` confía na clave por primeira vez e engádella, e `Insecure` omite a verificación.
