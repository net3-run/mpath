# Интиқоли сатҳи идоракунии дур

`mpath-ssh` дар муҳаррики асинхронии `hio` тӯдаи протоколи SSHv2-ро мустақиман амалӣ мекунад ва ба раванди зерии берунии `ssh` ё `tokio` такя намекунад. Он метавонад серверро дар ҷойи дур ба кор андозад ва тавассути вуруд ва баромади стандартӣ сигналҳои идоракунии [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl)-ро интиқол диҳад.

Иштироки ивазкунии калидии `curve25519-sha256`, шифркунии тасдиқшудаи `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` ва `aes128-gcm@openssh.com`, санҷиши конфигуратсияи OpenSSH ва мизбони `known_hosts`, инчунин тасдиқи `ssh-agent`, файлҳои калид ва рамзгузаро.

## Истифода ва интерфейс

```rust
//! Намунаи таҳлили ҳадафи дур, хондани қоидаҳои конфигуратсияи OpenSSH, эскейп кардани фармони дур ва ибтидогузории `SshTarget`.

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

### Таҳлили ҳадафи дур

`parse_remote_spec` шаклҳои `user@host:path`, `[ipv6]:path` ва `ssh://`-ро таҳлил мекунад. `SshTarget` бо истифода аз `~/.ssh/config` (аз ҷумла `ProxyJump` ва `RequestTTY`) ва параметрҳои ивазкунандаи хатти фармон ҳадафи ниҳоии пайвастшавиро тавлид мекунад.

### Муштарии SSH ва канали иҷро

`SshClient` дар асоси ҷараёни асинхронии TCP-и `hio` мувофиқаи интиқолро ба охир мерасонад ва файлҳои калид, `ssh-agent` ё рамзгузаро-ро барои тасдиқ дастгирӣ мекунад (баромади `Debug`-и `SshAuthConfig` ҳамаи маълумоти ҳассосро пинҳон мекунад ва ҳангоми нест кардани нишаст маводи калидии AEAD, `Poly1305` ва `PadRng`-ро сифр менамояд).

`SshExecChannel` дар як пайвастшавӣ канали иҷрои дурро мекушояд ва ҷараёнҳои стандартиро дар ҳар ду самт мутобиқи тирезаи байтӣ мехонаду менависад; `ProxyJump`-и такроршавандаи бисёрқаддам (максимум 8 қаддам) ва ивазкунии фаъоли калиди KEX-ро аз ҷониби муштарӣ бо асоси байтҳои интиқолшуда ё муддат дастгирӣ мекунад. Дар режими strict-KEX рақамҳои тартибӣ сифр шуда, вазифаҳои интизоршаванда фаъол карда мешаванд. Фаъол кардани хусусияти `test-util` имкон медиҳад, ки барои санҷишҳо алтернативаи такрорпазири `MockSshServer` содир карда шавад.

### Канали идоракунӣ

- `SshControlChannel`: дар `SshExecChannel`-и тасдиқшуда `ControlChannel`-ро таъсис медиҳад, чаҳорчӯбаи пешгузаштаи `MPCTL1\n`-ро мехонад ва паёмҳои идоракунии [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-ро бо префикси дарозӣ ирсолу қабул мекунад; агар дар ҷойи дур файли иҷрошаванда вуҷуд надошта бошад (рақами баромад 127), хатои пешниҳоди насбро бармегардонад.
- `StdioControlChannel`: татбиқи серверӣ, ки бар асоси қубурҳои вуруд ва баромади стандартӣ паёмҳои идоракунии [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-ро бо префикси 4-байтаи калон-эндӣ ирсолу қабул мекунад.

### Сиёсати калиди мизбон

`HostKeyPolicy` рафтори тасдиқи калидҳои `~/.ssh/known_hosts`-ро идора мекунад: `Strict` мутобиқати қатъӣ, `AcceptNew` дафъаи аввал эътимод карда сабт мекунад, `Insecure` санҷишро сарфи назар мекунад.
