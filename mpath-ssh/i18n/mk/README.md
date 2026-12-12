# Пренос на далечинската контролна рамнина

`mpath-ssh` директно го имплементира протоколскиот стек SSHv2 врз асинхроната извршна средина `hio`, без да зависи од надворешен подпроцес `ssh` или `tokio`. Може да подигне сервер на далечината и преку стандардниот влез и излез да пренесува контролни сигнали на [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl).

Поддржува размена на клучеви `curve25519-sha256`, автентификувано шифрирање `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` и `aes128-gcm@openssh.com`, конфигурација на OpenSSH и проверка на хостовите преку `known_hosts`, како и автентикација со `ssh-agent`, клучни датотеки и лозинка.

## Употреба и интерфејси

```rust
//! Демонстрација на парсирање на далечинска цел, читање на правилата од конфигурацијата на OpenSSH, екранирање на далечински команди и иницијализација на `SshTarget`.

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

### Парсирање на далечински цели

`parse_remote_spec` ги парсира облиците `user@host:path`, `[ipv6]:path` и `ssh://`. `SshTarget` ги комбинира `~/.ssh/config` (вклучувајќи `ProxyJump` и `RequestTTY`) и параметрите за препишување од командната линија за да ја генерира конечната цел на поврзување.

### SSH-клиент и канал за извршување

`SshClient` го завршува ракувањето при преносот врз асинхрон TCP-тек од `hio`, поддржува автентикација со клучна датотека, `ssh-agent` или лозинка (излезот од `Debug` на `SshAuthConfig` целосно се анонимизира, а при уништување на сесијата се бришат клучните материјали на AEAD, `Poly1305` и `PadRng`).

`SshExecChannel` отвора далечински канал за извршување врз една врска и двонасочно чита и пишува во стандардните текови според бајтен прозорец; поддржува итеративни повеќекратни скокови со `ProxyJump` (максимална длабочина 8) и активна ротација на клучевите KEX од страна на клиентот, предизвикана од пренесените бајти или времетраењето; во strict-KEX, редните броеви се ресетираат и се разбудуваат задачите што чекаат. Со вклучување на карактеристиката `test-util` може да се извезе повеќекратно употреблива тест-замена `MockSshServer`.

### Контролен канал

- `SshControlChannel`: воспоставува `ControlChannel` врз веќе автентификуван `SshExecChannel`, чита воведна рамка `MPCTL1\n` и испраќа и прима контролни пораки од [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) со префикс на должината; кога на далечината недостига извршната датотека (код на излез 127), враќа грешка со упатство за инсталација.
- `StdioControlChannel`: серверска имплементација која преку цевки на стандардниот влез и излез испраќа и прима контролни пораки од [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) со 4-бајтен големо-ендијански префикс на должината.

### Политика за клучеви на хостови

`HostKeyPolicy` го контролира однесувањето при проверка на потписите во `~/.ssh/known_hosts`: `Strict` строго совпаѓа, `AcceptNew` првиот пат доверува и запишува, `Insecure` ја прескокнува проверката.
