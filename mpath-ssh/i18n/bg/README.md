# Предаване през повърхността за отдалечен контрол

`mpath-ssh` реализира директно стека на протокола SSHv2 върху асинхронния runtime `hio`, без да разчита на външен подпроцес `ssh` или `tokio`. Той може да стартира сървър отдалечено и да предава управляващи сигнали на [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) чрез стандартните вход и изход.

Поддържа размяна на ключове чрез `curve25519-sha256`, аутентифицирано шифроване чрез `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` и `aes128-gcm@openssh.com`, конфигурация на OpenSSH и проверка на хостовете чрез `known_hosts`, както и `ssh-agent`, файлове с ключове и удостоверяване с парола.

## Използване и интерфейси

```rust
//! ! Демонстрация на разбора на отдалечената цел, четенето на правилата от конфигурацията на OpenSSH, екранирането на отдалечените команди и инициализирането на `SshTarget`.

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

### Разбор на отдалечената цел

`parse_remote_spec` разбира формати `user@host:path`, `[ipv6]:path` и `ssh://`. `SshTarget` комбинира `~/.ssh/config` (включително `ProxyJump` и `RequestTTY`) с параметрите от командния ред, за да определи крайната цел за свързване.

### SSH клиент и канал за изпълнение

`SshClient` осъществява ръкуването за предаване въз основа на асинхронен TCP поток на `hio` и поддържа удостоверяване чрез файл с ключове, `ssh-agent` или парола (пълният изход от `Debug` на `SshAuthConfig` обезличава всички данни, а при унищожаването на сесия се нулират ключовите материали на AEAD, `Poly1305` и `PadRng`).

`SshExecChannel` отваря отдалечен канал за изпълнение върху една връзка и двупосочно чете и записва стандартните потоци според прозореца от байтове; поддържа итеративни многоетапни прескачания чрез `ProxyJump` (с ограничение на дълбочината 8) и активно сменяне на ключовете KEX от клиента при достигане на определен брой предадени байтове или изтичане на зададено време. При strict-KEX номерата се нулират и се събуждат чакащите задачи. Активирането на функцията `test-util` позволява експортирането на повторно използваем тестов заместител `MockSshServer`.

### Управляващ канал

- `SshControlChannel`: създава `ControlChannel` върху вече удостоверения `SshExecChannel`, чете рамката с префикс `MPCTL1\n` и изпраща и приема управляващи съобщения на [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) с префикс за дължината; когато изпълнимият файл липсва от отдалечената страна (код за излизане 127), връща грешка с инструкции за инсталиране.
- `StdioControlChannel`: реализация на сървърната страна, която използва тръби на стандартния вход и изход за изпращане и приемане на управляващи съобщения на [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) с 4-байтов префикс за дължината в big-endian формат.

### Политика за ключовете на хоста

`HostKeyPolicy` контролира поведението при проверка на подписите в `~/.ssh/known_hosts`: `Strict` изисква строго съвпадение, `AcceptNew` приема ключа при първото използване и го записва, а `Insecure` пропуска проверката.
