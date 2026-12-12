# Transmissió de la interfície de control remot

`mpath-ssh` implementa directament la pila de protocols SSHv2 sobre el temps d'execució asíncron `hio`, sense dependre de cap subprocés `ssh` extern ni de `tokio`. Pot iniciar el servidor a distància i transmetre la senyalització de control de [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) mitjançant l'entrada i la sortida estàndard.

Admet l'intercanvi de claus `curve25519-sha256`, el xifratge autenticat `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` i `aes128-gcm@openssh.com`, la configuració d'OpenSSH i la verificació d'amfitrions mitjançant `known_hosts`, així com `ssh-agent`, fitxers de claus i autenticació per contrasenya.

## Ús i interfícies

```rust
//! Exemple d'anàlisi d'un objectiu remot, lectura de les regles de configuració d'OpenSSH, escapament de comandes remotes i inicialització de `SshTarget`.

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

### Anàlisi d'objectius remots

`parse_remote_spec` analitza les formes `user@host:path`, `[ipv6]:path` i `ssh://`. `SshTarget` combina `~/.ssh/config` (inclosos `ProxyJump` i `RequestTTY`) amb els paràmetres de substitució de la línia d'ordres per generar l'objectiu final de connexió.

### Client SSH i canal d'execució

`SshClient` completa el protocol de mà de transmissió amb fluxos TCP asíncrons de `hio` i admet l'autenticació mitjançant fitxers de claus, `ssh-agent` o contrasenyes (la sortida `Debug` de `SshAuthConfig` redueix completament a mínim la informació sensible i, en destruir la sessió, esborra les claus d'AEAD, `Poly1305` i `PadRng`).

`SshExecChannel` obre un canal d'execució remot sobre una única connexió i llegeix i escriu de manera bidireccional els fluxos estàndard segons finestres de bytes; admet salts iteratius mitjançant `ProxyJump` (amb un límit de profunditat de 8) i la rotació activa de claus KEX pel client, activada pels bytes transferits o per la durada. En mode strict-KEX, es reinicialitza el comptador i es desperten les tasques pendents. L'habilitació de la característica `test-util` permet exportar un substitut de prova reutilitzable, `MockSshServer`.

### Canal de control

- `SshControlChannel`: estableix un `ControlChannel` sobre un `SshExecChannel` ja autenticat, llegeix el marc inicial `MPCTL1\n` i envia i rep missatges de control de [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) precedits per la seva longitud; si al remot falta el fitxer executable (codi de sortida 127), retorna un error amb instruccions d'instal·lació.
- `StdioControlChannel`: implementació del servidor que utilitza canonades d'entrada i sortida estàndard per enviar i rebre missatges de control de [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) precedits per un prefix de longitud de 4 bytes en format big-endian.

### Polítiques de claus d'amfitrió

`HostKeyPolicy` controla el comportament de verificació de signatures de `~/.ssh/known_hosts`: `Strict` imposa una coincidència estricta, `AcceptNew` concedeix confiança per primera vegada i escriu l'amfitrió, i `Insecure` omet la verificació.
