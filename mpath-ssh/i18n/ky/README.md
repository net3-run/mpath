# Алыскы башкаруу бетинин берилишин өткөрүү

`mpath-ssh` `hio` асинхрондуу иштөө чөйрөсүндө SSHv2 протоколдук стекти түздөн-түз ишке ашырып, сырткы `ssh` субпроцесине же `tokio`'го көз каранды эмес. Ал алыскы тарапта серверди иштетип, стандарттуу киргизүү-чыгаруу аркылуу [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) башкаруу сигналдарын өткөрө алат.

`curve25519-sha256` ачкыч алмашууну, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` жана `aes128-gcm@openssh.com` аутентификациялоочу шифрлөөнү, OpenSSH конфигурациясын жана `known_hosts` хостун текшерүүнү, ошондой эле `ssh-agent`, ачкыч файлдарын жана пароль аркылуу аутентификациялоону колдойт.

## Колдонуу жана интерфейс

```rust
//! Алыскы максатты талдоону, OpenSSH конфигурация эрежелерин окууну, алыскы буйрукту эске алуу белгилери менен иштетүүнү жана `SshTarget`'ту баштоону көрсөтөт.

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

### Алыскы максатты талдоо

`parse_remote_spec` `user@host:path`, `[ipv6]:path` жана `ssh://` формаларын талдайт. `SshTarget` `~/.ssh/config` файлын (`ProxyJump` жана `RequestTTY` камтылган) жана команданык сап аркылуу басып өтүүчү параметрлерди айкалыштырып, соңку туташуу максатын түзөт.

### SSH кардары жана аткаруу каналы

`SshClient` `hio` асинхрондуу TCP агымынын негизинде берилиш кол макулдашуусун аткарып, ачкыч файлдарын, `ssh-agent`'ту же пароль аркылуу аутентификациялоону колдойт (`SshAuthConfig`'тин `Debug` чыгарылышы бардык маанилүү маалыматтарды жашырат; сессия жок кылынганда AEAD, `Poly1305` жана `PadRng` ачкыч материалдары нөлгө келтирилет).

`SshExecChannel` бир туташууда алыскы аткаруу каналын ачып, байттык терезе боюнча стандарттуу агымдарды эки тараптуу окуйт жана жазат; итерациялык көп баскычтуу `ProxyJump`'ту (тереңдик чеги 8) жана берилген байттардын санына же убакытка жараша кардар тараптан демилгеленген KEX ачкычтарын алмаштырууну колдойт; strict-KEX режиминде номерлер кайра башталып, күтүп турган тапшырмалар ойготулат. `test-util` өзгөчөлүгүн иштетүү менен кайра колдонууга боло турган `MockSshServer` тесттик ордун басуучу компонентти экспорттоого болот.

### Башкаруу каналы

- `SshControlChannel`: аутентификацияланган `SshExecChannel`'де `ControlChannel`'ди түзүп, `MPCTL1\n` баштапкы кадрын окуп, узундугу алдынан белгиленген [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) башкаруу билдирүүлөрүн жөнөтөт жана кабыл алат; алыскы тарапта аткарылуучу файл жок болсо (чыгуу коду 127), орнотуу талабы тууралуу ката кайтарат.
- `StdioControlChannel`: сервер тараптын ишке ашырылышы; стандарттуу киргизүү-чыгаруу түтүктөрүнүн негизинде 4 байттык чоң-аяктуу узундук префикси менен берилген [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) башкаруу билдирүүлөрүн жөнөтөт жана кабыл алат.

### Хост ачкычынын саясаты

`HostKeyPolicy` `~/.ssh/known_hosts` файлындагы имзарды текшерүү жүрүшүн башкарат: `Strict` — катуу дал келтирүү, `AcceptNew` — биринчи жолу ишенип жазуу, `Insecure` — текшерүүнү өткөрүп жиберүү.
