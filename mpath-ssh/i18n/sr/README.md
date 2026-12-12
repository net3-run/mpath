# Пренос преко интерфејса за удаљено управљање

`mpath-ssh` директно реализује стек протокола SSHv2 на асинхронском рунтајму `hio`, без ослањања на спољни подпроцес `ssh` или `tokio`. Може покренути сервер на удаљеној машини и преко стандардног улаза и излаза преносити контролне сигнале [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl).

Подржава размену кључева помоћу `curve25519-sha256`, аутентиковано шифровање помоћу `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` и `aes128-gcm@openssh.com`, проверу конфигурације OpenSSH и хостова из `known_hosts`, као и `ssh-agent`, датотеке кључева и аутентификацију лозинком.

## Употреба и интерфејси

```rust
//! Пример разбора удаљеног одредишта, читања правила конфигурације OpenSSH, екранирања удаљених команди и иницијализације `SshTarget`.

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

### Разбор удаљеног одредишта

`parse_remote_spec` разбира облике `user@host:path`, `[ipv6]:path` и `ssh://`. `SshTarget` обједињује податке из `~/.ssh/config` (укључујући `ProxyJump` и `RequestTTY`) и параметара командне линије који их преписују, како би одредио коначно одредиште везе.

### SSH клијент и канал за извршавање

`SshClient` преко асинхроних TCP токова `hio` обавља руковаку за пренос и подржава аутентификацију помоћу датотеке кључева, `ssh-agent` или лозинке (излаз `Debug` за `SshAuthConfig` потпуно је анонимизован, а при уништавању сесије бришу се кључни подаци за AEAD, `Poly1305` и `PadRng`).

`SshExecChannel` отвара удаљени канал за извршавање на једној вези и двосмерно чита и пише стандардне токове у оквирима одређеним величином прозора; подржава итеративне вишеструке прескоке преко `ProxyJump` (са ограничењем дубине од 8) и активну ротацију кључева KEX-а на клијентској страни, која се покреће након одређене количине пренетих бајтова или одређеног времена. У режиму strict-KEX поново се постављају редни бројеви и покрећу задаци који чекају. Активирањем функције `test-util` могу се извести реупотребљиви тестни заменци `MockSshServer`.

### Контролни канал

- `SshControlChannel`: на већ аутентикованом `SshExecChannel` успоставља `ControlChannel`, чита почетни оквир `MPCTL1\n` и шаље и прима контролне поруке [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) чија је дужина наведена пре самог садржаја; ако на удаљеној машини недостаје извршна датотека (код изласка 127), враћа грешку са упутством за инсталацију.
- `StdioControlChannel`: реализација на серверској страни која преко цеви стандардног улаза и излаза шаље и прима контролне поруке [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) са 4-бајтним великендским префиксом дужине.

### Политика хост кључева

`HostKeyPolicy` контролише поступак провере потписа у `~/.ssh/known_hosts`: `Strict` захтева строго подударање, `AcceptNew` први пут прихвата кључ и уписује га, док `Insecure` прескаче проверу.
