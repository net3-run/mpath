# Передача через управление удалённым уровнем

`mpath-ssh` напрямую реализует стек протокола SSHv2 на асинхронном рантайме `hio`, не полагаясь на внешний подпроцесс `ssh` или `tokio`. Он может запускать сервер на удалённой стороне и передавать управляющие сигналы [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) через стандартные потоки ввода и вывода.

Поддерживаются обмен ключами `curve25519-sha256`, аутентифицированное шифрование `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` и `aes128-gcm@openssh.com`, конфигурация OpenSSH и проверка хостов через `known_hosts`, а также `ssh-agent`, файлы ключей и аутентификация по паролю.

## Использование и интерфейсы

```rust
//! ! Демонстрация: разбор удалённой цели, чтение правил конфигурации OpenSSH, экранирование удалённых команд и инициализация `SshTarget`.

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

### Разбор удалённых целей

`parse_remote_spec` разбирает форматы `user@host:path`, `[ipv6]:path` и `ssh://`. `SshTarget` объединяет данные из `~/.ssh/config` (включая `ProxyJump` и `RequestTTY`) с параметрами командной строки, формируя итоговую цель подключения.

### SSH-клиент и канал выполнения

`SshClient` завершает согласование передачи на основе асинхронного TCP-потока `hio` и поддерживает аутентификацию по файлу ключа, `ssh-agent` или паролю (полный вывод `Debug` для `SshAuthConfig` обезличивается, а при уничтожении сессии ключи AEAD, `Poly1305` и `PadRng` обнуляются).

`SshExecChannel` открывает на одном соединении канал для удалённого выполнения и двунаправленно читает и записывает стандартные потоки с оконным управлением по байтам; поддерживаются многоуровневые переходы `ProxyJump` (глубина до 8) и активная ротация ключей KEX со стороны клиента по достижении определённого объёма переданных байтов или истечении времени. При включённом strict-KEX сбрасываются порядковые номера и пробуждаются ожидающие задачи. Включение фичи `test-util` позволяет экспортировать пригодную для тестов заглушку `MockSshServer`.

### Управляющий канал

- `SshControlChannel`: создаёт `ControlChannel` на уже аутентифицированном `SshExecChannel`, считывает заголовочный кадр `MPCTL1\n` и отправляет либо получает управляющие сообщения [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) с префиксом длины; если на удалённой стороне отсутствует исполняемый файл (код выхода 127), возвращается ошибка с предложением установить его.
- `StdioControlChannel`: реализация на стороне сервера, использующая конвейеры стандартного ввода и вывода для отправки и получения управляющих сообщений [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) с 4-байтовым префиксом длины в старшем байтовом порядке.

### Политика хостовых ключей

`HostKeyPolicy` управляет проверкой подписей в `~/.ssh/known_hosts`: `Strict` обеспечивает строгое совпадение, `AcceptNew` впервые доверяет хосту и записывает его ключ, а `Insecure` пропускает проверку.
