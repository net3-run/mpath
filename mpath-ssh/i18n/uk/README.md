# Передача через поверхню віддаленого керування

`mpath-ssh` безпосередньо реалізує стек протоколу SSHv2 на асинхронному виконавчому середовищі `hio`, не покладаючись на зовнішній підпроцес `ssh` чи `tokio`. Він може запускати сервер на віддаленій стороні та передавати керувальні сигнали [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) через стандартні вхід і вихід.

Підтримує обмін ключами `curve25519-sha256`, аутентифіковане шифрування `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` та `aes128-gcm@openssh.com`, перевірку хостів за конфігурацією OpenSSH і файлом `known_hosts`, а також аутентифікацію через `ssh-agent`, файли ключів і паролі.

## Використання та інтерфейси

```rust
//! Демонструє розбір віддаленої цілі, читання правил конфігурації OpenSSH, екранування віддалених команд та ініціалізацію `SshTarget`.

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

### Розбір віддалених цілей

`parse_remote_spec` розбирає формати `user@host:path`, `[ipv6]:path` та `ssh://`. `SshTarget` поєднує конфігурацію з `~/.ssh/config` (включно з `ProxyJump` і `RequestTTY`) із параметрами командного рядка, що переписують її, і формує остаточну ціль підключення.

### SSH-клієнт і канали виконання

`SshClient` завершує узгодження передачі на основі асинхронних TCP-потоків `hio` та підтримує аутентифікацію за файлом ключа, `ssh-agent` або паролем (повний вивід `Debug` для `SshAuthConfig` повністю маскує конфіденційні дані, а під час знищення сесії обнулює ключові матеріали AEAD, `Poly1305` і `PadRng`).

`SshExecChannel` відкриває канал віддаленого виконання в межах єдиного з'єднання та забезпечує двостороннє читання й запис стандартних потоків порціями за байтовим вікном; підтримує багатокрокові переходи `ProxyJump` (глибина не перевищує 8) і активне клієнтське оновлення ключів KEX за кількістю переданих байтів або тривалістю. У режимі strict-KEX номери послідовності скидаються, а очікувальні завдання пробуджуються. Увімкнення можливості `test-util` дозволяє експортувати повторно використовуваного тестового замінника `MockSshServer`.

### Керувальні канали

- `SshControlChannel`: створює `ControlChannel` на вже автентифікованому `SshExecChannel`, читає початковий кадр `MPCTL1\n` та надсилає й отримує керувальні повідомлення [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) із префіксом довжини; якщо на віддаленій стороні відсутній виконуваний файл (код виходу 127), повертається помилка з інструкцією з інсталяції.
- `StdioControlChannel`: реалізація на стороні сервера, яка надсилає й отримує керувальні повідомлення [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) через канали стандартного входу й виходу з 4-байтовим старшим-байтовим префіксом довжини.

### Політика хостових ключів

`HostKeyPolicy` керує перевіркою підписів у `~/.ssh/known_hosts`: `Strict` забезпечує точне збігання, `AcceptNew` надає довіру під час першого підключення й записує ключ, а `Insecure` пропускає перевірку.
