# Trasmissione del piano di controllo remoto

`mpath-ssh` implementa direttamente lo stack del protocollo SSHv2 sul runtime asincrono `hio`, senza dipendere da sottoprocessi `ssh` esterni o da `tokio`. Può avviare un server sul lato remoto e trasmettere i segnali di controllo di [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) tramite input e output standard.

Supporta lo scambio di chiavi `curve25519-sha256`, la cifratura autenticata `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` e `aes128-gcm@openssh.com`, la configurazione di OpenSSH e la verifica degli host in `known_hosts`, nonché l'autenticazione tramite `ssh-agent`, file di chiave e password.

## Utilizzo e interfacce

```rust
//! Dimostrazione di come analizzare un target remoto, leggere le regole di configurazione di OpenSSH, escapare i comandi remoti e inizializzare `SshTarget`.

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

### Analisi del target remoto

`parse_remote_spec` analizza le forme `user@host:path`, `[ipv6]:path` e `ssh://`. `SshTarget` combina `~/.ssh/config` (inclusi `ProxyJump` e `RequestTTY`) e i parametri sovrascritti da riga di comando per generare il target di connessione finale.

### Client SSH e canali di esecuzione

`SshClient` completa l'handshake di trasmissione tramite flussi TCP asincroni `hio` e supporta l'autenticazione tramite file di chiave, `ssh-agent` o password (l'output `Debug` di `SshAuthConfig` maschera completamente i dati sensibili; alla distruzione della sessione, le chiavi AEAD, `Poly1305` e `PadRng` vengono azzerate).

`SshExecChannel` apre un canale di esecuzione remoto su una singola connessione, leggendo e scrivendo bidirezionalmente i flussi standard in base a finestre di byte; supporta salti multipli iterativi tramite `ProxyJump` (limite di profondità 8) e la rotazione attiva delle chiavi KEX da parte del client, attivata in base ai byte trasmessi o alla durata; in modalità strict-KEX il contatore viene resettato e le attività in attesa vengono risvegliate. Abilitando la feature `test-util` è possibile esportare un mock riutilizzabile `MockSshServer` per i test.

### Canale di controllo

- `SshControlChannel`: stabilisce un `ControlChannel` su un `SshExecChannel` già autenticato, legge il frame di prefisso `MPCTL1\n` e invia/riceve messaggi di controllo [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) preceduti dalla loro lunghezza; se sul lato remoto manca il file eseguibile (codice di uscita 127), restituisce un errore con suggerimento per l'installazione.
- `StdioControlChannel`: implementazione lato server che, basandosi su pipe di input e output standard, invia e riceve messaggi di controllo [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) preceduti da un prefisso di lunghezza a 4 byte in formato big-endian.

### Politiche per le chiavi degli host

`HostKeyPolicy` controlla il comportamento di verifica delle firme in `~/.ssh/known_hosts`: `Strict` impone una corrispondenza rigorosa, `AcceptNew` concede la fiducia alla prima connessione e scrive la chiave, `Insecure` salta la verifica.
