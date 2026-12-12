# Transport al planului de control la distanță

`mpath-ssh` implementează direct stiva de protocol SSHv2 pe runtime-ul asincron `hio`, fără a depinde de un subprocess extern `ssh` sau de `tokio`. Poște porni un server la distanță și transmite semnalizarea de control [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) prin intrarea/ieșirea standard.

Suportă schimbul de chei `curve25519-sha256`, criptarea autenticată `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` și `aes128-gcm@openssh.com`, validarea gazdei prin configurația OpenSSH și `known_hosts`, precum și autentificarea prin `ssh-agent`, fișiere de chei și parole.

## Utilizare și interfață

```rust
//! Demonstrează analizarea țintei la distanță, citirea regulilor de configurare OpenSSH, echecarea comenzilor la distanță și inițializarea `SshTarget`.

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

### Analizarea țintei la distanță

`parse_remote_spec` analizează formele `user@host:path`, `[ipv6]:path` și `ssh://`. `SshTarget` combină `~/.ssh/config` (inclusiv `ProxyJump` și `RequestTTY`) cu parametrile de suprascriere din linia de comandă, generând ținta finală de conexiune.

### Client SSH și canal de execuție

`SshClient` îndeplinește handshake-ul transferului pe fluxul TCP asincron `hio`, suportând autentificarea prin fișiere de chei, `ssh-agent` sau parolă (ieșirea `Debug` a `SshAuthConfig` este complet mascată; la distrugerea sesiunii, materialele de chei AEAD, `Poly1305` și `PadRng` sunt zeroizate).

`SshExecChannel` deschide un canal de execuție la distanță pe o singură conexiune, citind/scriind pe fluxurile standard într-o fereastră de octeți bidirecțională; suportă `ProxyJump` iterativ în lanț (adâncime maximă 8) și rotirea cheilor KEX inițiată de client, declanșată de numărul de octeți transmiși sau de durata de sesizare, iar în mod strict-KEX numărătoarea de secvențe este resetată și task-urile în așteptare sunt trezite. Activarea funcției `test-util` permite exportarea unei dubluri de testare `MockSshServer` reutilizabile.

### Canal de control

- `SshControlChannel`: stabilește un `ControlChannel` pe un `SshExecChannel` autenticat, citind cadrul preambulatoriu `MPCTL1\n` și trimițând/recepționând mesaje de control cu prefază de lungime [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); când fișierul executabil lipsește la distanță (cod de ieșire 127), returnează o eroare cu instrucțiuni de instalare.
- `StdioControlChannel`: implementare pe partea de server, bazată pe pipe-uri standard de intrare și ieșire pentru trimiterea și primirea mesajelor de control [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) cu prefix de lungime de 4 octeți în big-endian.

### Politica privind cheile de gazdă

`HostKeyPolicy` controlează comportamentul de verificare a semnăturilor pentru `~/.ssh/known_hosts`: `Strict` potrivire strictă, `AcceptNew` încredere la prima utilizare și scriere, `Insecure` omiterea verificării.
