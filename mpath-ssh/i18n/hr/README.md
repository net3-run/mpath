# Prijenos preko upravljačke ravnine na daljinu

`mpath-ssh` izravno implementira stek protokola SSHv2 na asinkronom izvršnom okruženju `hio`, bez oslanjanja na vanjski podproces `ssh` ili `tokio`. Može pokrenuti poslužitelj na udaljenoj strani te putem standardnog ulaza i izlaza prenositi upravljačke signale [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl).

Podržava razmjenu ključeva `curve25519-sha256`, autentificirano šifriranje `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` i `aes128-gcm@openssh.com`, konfiguraciju OpenSSH-a i provjeru hostova iz `known_hosts`, kao i autentifikaciju putem `ssh-agent`, datoteka ključeva i zaporke.

## Upotreba i sučelja

```rust
//! Prikazuje parsiranje udaljenog cilja, čitanje pravila konfiguracije OpenSSH-a, escaping udaljenih naredbi i inicijalizaciju `SshTarget`.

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

### Parsiranje udaljenih ciljeva

`parse_remote_spec` parsira oblike `user@host:path`, `[ipv6]:path` i `ssh://`. `SshTarget` kombinira `~/.ssh/config` (uključujući `ProxyJump` i `RequestTTY`) s parametrima za nadjačavanje iz naredbenog retka te generira konačni cilj veze.

### SSH klijent i kanal za izvršavanje

`SshClient` na temelju asinkronih TCP tokova `hio` dovršava transportni handshake te podržava autentifikaciju datotekom ključa, putem `ssh-agent` ili zaporkom (`Debug` izlaz `SshAuthConfig` u potpunosti je maskiran, a pri uništenju sesije ključni materijal AEAD-a, `Poly1305` i `PadRng` briše se nuliranjem).

`SshExecChannel` na jednoj vezi otvara udaljeni izvršni kanal te dvosmjerno čita i piše standardne tokove prema bajtovnom prozoru; podržava iterativne višeskokovne `ProxyJump` (najveća dubina 8) i klijentsku aktivnu rotaciju KEX ključeva pokrenutu prema prenesenim bajtovima ili trajanju, pri čemu se u strict-KEX načinu redni brojevi resetiraju i bude zadaci koji čekaju. Aktiviranjem značajke `test-util` može se izvesti višekratno upotrebljiv testni dvojnik `MockSshServer`.

### Upravljački kanal

- `SshControlChannel`: na autentificiranom `SshExecChannel` uspostavlja `ControlChannel`, čita uvodni okvir `MPCTL1\n` te šalje i prima upravljačke poruke [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) s prefiksom duljine; kada na udaljenoj strani nedostaje izvršna datoteka (izlazni kod 127), vraća pogrešku s uputom za instalaciju.
- `StdioControlChannel`: implementacija na strani poslužitelja koja putem cijevi standardnog ulaza i izlaza šalje i prima upravljačke poruke [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) s 4-bajtnim big-endian prefiksom duljine.

### Politika ključeva hosta

`HostKeyPolicy` upravlja ponašanjem provjere potpisa u `~/.ssh/known_hosts`: `Strict` provodi strogo podudaranje, `AcceptNew` prvi put prihvaća i zapisuje, a `Insecure` preskače provjeru.
