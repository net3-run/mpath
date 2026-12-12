# Übertragung der Fernsteuerungsschnittstelle

`mpath-ssh` implementiert den SSHv2-Protokollstack direkt auf der asynchronen Laufzeitumgebung von `hio`, ohne externe `ssh`-Subprozesse oder `tokio` zu verwenden. Es kann den Server auf der Remote-Seite starten und über Standard-Ein- und -Ausgabe die Steuerungsmitteilungssignale von [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) übermitteln.

Unterstützt den Schlüsselaustausch `curve25519-sha256`, die authentische Verschlüsselung `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` und `aes128-gcm@openssh.com`, OpenSSH-Konfigurationen und die Hostüberprüfung über `known_hosts` sowie `ssh-agent`, Schlüsseldateien und Passwörter.

## Verwendung und Schnittstellen

```rust
//! Zeigt die Analyse des Remote-Ziels, das Laden der OpenSSH-Konfigurationsregeln, das Maskieren von Remote-Befehlen und die Initialisierung von `SshTarget`.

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

### Analyse des Remote-Ziels

`parse_remote_spec` analysiert die Formate `user@host:path`, `[ipv6]:path` und `ssh://`. `SshTarget` kombiniert `~/.ssh/config` (einschließlich `ProxyJump` und `RequestTTY`) mit überschreibenden Befehlszeilenparametern, um das endgültige Verbindungsziel zu ermitteln.

### SSH-Client und Ausführungskanal

`SshClient` führt den Übertragungs-Handshake über asynchrone TCP-Streams von `hio` durch und unterstützt Schlüsseldateien, `ssh-agent` oder Passwörter (die `Debug`-Ausgabe von `SshAuthConfig` maskiert sämtliche Daten vollständig; beim Zerstören der Sitzung werden die Schlüsselmaterialien von AEAD, `Poly1305` und `PadRng` zurückgesetzt).

`SshExecChannel` öffnet auf einer einzelnen Verbindung einen Remote-Ausführungskanal und liest bzw. schreibt bidirektional in Byte-Fenstern auf den Standardströmen. Unterstützt werden iterative Mehrsprung-`ProxyJump`-Weiterleitungen (Tiefengrenze 8) sowie eine vom Client initiierte KEX-Schlüsselrotation, die nach einer bestimmten Anzahl übertragener Bytes oder einer Zeitdauer ausgelöst wird. Bei aktivem strict-KEX wird die Sequenzzählung zurückgesetzt und wartende Aufgaben geweckt. Mit der Feature-Option `test-util` lässt sich ein wiederverwendbarer Test-Dummy `MockSshServer` exportieren.

### Steuerungskanal

- `SshControlChannel`: Erstellt auf einem authentifizierten `SshExecChannel` einen `ControlChannel`, liest den Präfixrahmen `MPCTL1\n` und sendet bzw. empfängt Längen-gepräfixte [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) Steuerungsmitteilungen; bei fehlender ausführbarer Datei auf der Remote-Seite (Exit-Code 127) wird ein Fehler mit Installationshinweis zurückgegeben.
- `StdioControlChannel`: Serverseitige Implementierung, die über Standard-Ein-/Ausgabe-Pipelines [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) Steuerungsmitteilungen mit 4-Byte-Big-Endian-Längenpräfix sendet und empfängt.

### Richtlinien für Host-Schlüssel

`HostKeyPolicy` steuert das Signaturprüfungsverhalten für `~/.ssh/known_hosts`: `Strict` erfordert exakte Übereinstimmung, `AcceptNew` gewährt beim ersten Mal Vertrauen und schreibt den Eintrag, `Insecure` überspringt die Überprüfung.
