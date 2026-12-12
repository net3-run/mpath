# Trosglwyddo'r wyneb rheoli o bell

Mae `mpath-ssh` yn gweithredu stac protocol SSHv2 yn uniongyrchol ar fframwaith asincronaidd `hio`, heb ddibynnu ar is-broses `ssh` allanol na `tokio`. Gall lansio gwasanaeth ar y pelen a phasio signalau rheoli [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) trwy fewnbwn ac allbwn safonol.

Cefnogaeth ar gyfer cyfnewid allweddi `curve25519-sha256`, amgryptio dilysu `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` a `aes128-gcm@openssh.com`, cyflwyniadau OpenSSH a dilysu hostiau `known_hosts`, yn ogystal ag `ssh-agent`, ffeiliau allweddi a dilysu cyfrinair.

## Defnydd a rhyngwynebau

```rust
//! Dangosfa o ddehongli targed pell, darllen rheolau cyflwyniad OpenSSH, ymatal gorchmynion pell a chychwyn `SshTarget`.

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

### Dehongli targedau pell

Mae `parse_remote_spec` yn dehongli fformatau `user@host:path`, `[ipv6]:path` a `ssh://`. Mae `SshTarget` yn cyfuno `~/.ssh/config` (gan gynnwys `ProxyJump` a `RequestTTY`) â pharamedrau drosysgrif y llinell orchymyn i gynhyrchu'r targed cysylltu terfynol.

### Clien SSH a sianel gweithrediad

Mae `SshClient` yn cwblhau llawshaking trosglwyddo ar sail llif TCP asincronaidd `hio`, gan gefnogi dilysu ffeil allweddi, `ssh-agent` neu gyfrinair (mae allbwn `Debug` o `SshAuthConfig` yn dileu holl ddata sensitif, ac mae'n clirio deunyddiau allweddi AEAD, `Poly1305` a `PadRng` pan ddinystrir y sesiwn).

Mae `SshExecChannel` yn agor sianel gweithrediad pell ar un cysylltiad, gan ddarllen ac ysgrifennu llifau safonol yn ddeuol yn ôl ffenestr baitiau; mae'n cefnogi `ProxyJump` aml-hop ailadroddol (cyfyngiad dwylder o 8) a chylchdroi allweddi KEX yn weithredol gan y clien, wedi'i ysgogi gan nifer o Haitiau a drosglwyddwyd neu hyd amser. O dan strict-KEX, mae'r rhif trefn yn cael ei ailosod ac yn ysgogi tasgau a oedd yn aros. Galluogi nodwedd `test-util` i allforio arbrofwr `MockSshServer` aildefnyddiadwy.

### Sianel reoli

- `SshControlChannel`: yn sefydlu `ControlChannel` ar `SshExecChannel` wedi'i ddilysu, yn darllen ffrâm flaenoriaethol `MPCTL1\n` ac yn anfon a derbyn negeseuon rheoli [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) â rhagflas hyd; pan nad oes ffeil weithredadwy ar y pelen (cod allan 127), mae'n dychwelyd gwall cyfarwyddyd gosod.
- `StdioControlChannel`: gweithrediad gwasanaeth, yn seiliedig ar bibellau mewnbwn ac allbwn safonol i anfon a derbyn negeseuon rheoli [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) â rhagblas hyd 4 bait mawr-endian.

### Polisi allweddi host

Mae `HostKeyPolicy` yn rheoli ymddygiad dilysu `~/.ssh/known_hosts`: `Strict` yn cyfateb yn llym, `AcceptNew` yn ymddiried y tro cyntaf ac yn ysgrifennu, `Insecure` yn neilltuo dilysu.
