# Ерактан идарә өслеге тапшыруы

`mpath-ssh` `hio` асинхрон эшләү платформасында SSHv2 протокол стекасын турыдан-туры гамәлгә ашыра, тышкы `ssh` субпроцессына яки `tokio`-га бәйле түгел. Ул ерактагы серверны эшкә куеп, стандарт керү-чыгу аша [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) идарә сигналларын тапшыра ала.

`curve25519-sha256` ачлык алмашуын, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` һәм `aes128-gcm@openssh.com` аутентификацияле шифрлауны, OpenSSH көйләүләрен һәм `known_hosts` хостларын тикшерүне, шулай ук `ssh-agent`, ачлык файллары һәм пароль белән аутентификацияне хуплый.

## Куллану һәм интерфейс

```rust
//! Ерактагы максатны аңлату, OpenSSH көйләү кагыйдәләрен уку, ерактагы команданы кабатлау һәм `SshTarget`-ны башлап җибәрүне күрсәтә.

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

### Ерактагы максатны аңлату

`parse_remote_spec` `user@host:path`, `[ipv6]:path` һәм `ssh://` формаларын аңлата. `SshTarget` `~/.ssh/config` файлын (аның эчендә `ProxyJump` һәм `RequestTTY` бар) һәм командык юлы аша бирелгән өстенлекле параметрларны берләштереп, ахыргы тоташу максатын формалаштыра.

### SSH клиенты һәм башкару каналы

`SshClient` `hio` асинхрон TCP агымы нигезендә тапшыру кул селтәшүен башкара, ачлык файлларын, `ssh-agent` яки пароль белән аутентификацияне хуплый (`SshAuthConfig`-ның `Debug` чыгарылышы тулысынча сенситив мәгълүматтан арындырыла, ә сеанс юк ителгәндә AEAD, `Poly1305` һәм `PadRng` ачлык материаллары нульгә кайтарыла).

`SshExecChannel` бер генә тоташуда ерактагы башкару каналын ача һәм байтлар тәрәзәсе буенча стандарт агымнарга ике яклы уку-язуны тәэмин итә; ул катламлы күп сикерешле `ProxyJump`-ны (тирәнлек чиге — 8), шулай ук тапшырылган байтлар саны яки вакыт буенча активлаштырыла торган клиент тарафыннан KEX ачлыгын алмаштыруны хуплый. strict-KEX режимында санагыч нульгә кайтарыла һәм көтүче биремнәр эшкә кузгатыла. `test-util` үзенчәлеген кабызу белән кабат кулланып була торган `MockSshServer` тест аналогын чыгарып була.

### Идарә каналы

- `SshControlChannel`: аутентификацияләнгән `SshExecChannel` өстендә `ControlChannel` булдыра, `MPCTL1\n` башлангыч кадрын укый һәм озынлыгы алдан күрсәтелгән [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) идарә хәбәрләрен җибәрә-кабул итә; ерактагы җайланмада башкарыла торган файл булмаса (чыгу коды 127), урнаштыру күрсәтмәсе белән хата кайтара.
- `StdioControlChannel`: сервер ягындагы гамәлгә ашыру; ул стандарт керү-чыгу каналлары нигезендә 4 байтлы зур-тәртиптәге озынлык префиксы белән [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) идарә хәбәрләрен җибәрә-кабул итә.

### Хост ачлыгы стратегиясе

`HostKeyPolicy` `~/.ssh/known_hosts` файлындагы имза тикшерүен көйли: `Strict` — катгый туры килешү, `AcceptNew` — беренче тапкыр ышанып язмага өстәү, `Insecure` — тикшерүне үткәреп җибәрү.
