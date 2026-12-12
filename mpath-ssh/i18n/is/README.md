# Miðlun á fjarstýringsyfirborði

`mpath-ssh` innleiðir SSHv2-protókollustakkinn beint á `hio`-asynkrona keyrslugrunum, án þess að treysta á ytri `ssh`-undirferli eða `tokio`. Það getur ræst þjón á fjarlægum búnaði og miðlað stýrimerkjum frá [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) í gegnum staðlað inntak og úttak.

Styður `curve25519-sha256`-lyklaskipti, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` og `aes128-gcm@openssh.com` fyrir dulkóðun með staðfestingu, OpenSSH-stillingar og `known_hosts`-hófstöðvavottun, auk `ssh-agent`, lyklaskráa og lykilorðsstöðfestingar.

## Notkun og viðmót

```rust
//! Sýnir hvernig greina má fjarlægan áfangastað, lesa OpenSSH-stillingar, flýja fjarlæg fyrirskip og upphafstilla `SshTarget`.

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

### Greining fjarlægra áfangastaða

`parse_remote_spec` greinir form eins og `user@host:path`, `[ipv6]:path` og `ssh://`. `SshTarget` sameinar `~/.ssh/config` (þar á meðal `ProxyJump` og `RequestTTY`) og yfirskrifandi færibreytur frá skipanalínunni til að mynda endanlegan tengingaráfangastað.

### SSH-viðskiptavinur og framkvæmdarrás

`SshClient` klárar miðlunarhandahnit á `hio`-asynkronum TCP-streymi og styður lyklaskrár, `ssh-agent` eða lykilorðsstöðfestingu (allt næmlegt efni í `Debug`-úttaki `SshAuthConfig` er fjarlægt; við eyðingu sessar eru AEAD-, `Poly1305`- og `PadRng`-lyklagagnir núllstilltar).

`SshExecChannel` opnar fjarlæga framkvæmdarrás á einni tengingu og les og skrifar í báðar áttir í staðlaðar streymar eftir bætum glugga; styður endurtekna margstiga `ProxyJump` (hámarksdýpt 8) og viðskiptavina virkjuð KEX-lyklaskipti, hvort sem virkjun er af miðluðum bætum eða tíma; við strict-KEX er raðtölum endurstillt og bíandi verkefnum vakið. Með `test-util`-eiginleikanum virkjað má flytja út endurnýjanlegt `MockSshServer`-prófunarfulltrúa.

### Stýrirás

- `SshControlChannel`: Uppsetur `ControlChannel` á staðfestri `SshExecChannel`, lesur `MPCTL1\n`-forskeyti og sendir og tekur við lengdarforskeyttum stýriskilaboðum frá [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); ef framkvæmanleg skrá vantar á fjarlægum búnaði (burtförarkóði 127) er villuskilaboð með uppsetningarábendingu skilað.
- `StdioControlChannel`: Þjónnunarsíða, byggist á staðlaðra inntaks- og úttaksstrikum til að senda og taka við stýriskilaboðum með 4-bæta stóra-endalengdarforskeyti frá [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

### Hófstöðvarlyklapolitíkur

`HostKeyPolicy` stjórnar merkjavottun í `~/.ssh/known_hosts`: `Strict` krefst nákvæmrar samsvörunar, `AcceptNew` treystir hófstöð í fyrsta sinn og skrifar hana inn, `Insecure` sleppir vottun.
