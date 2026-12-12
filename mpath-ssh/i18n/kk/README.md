# Қашықтан басқару бетінің берілімі

`mpath-ssh` модулі `hio` асинхронды орындау ортасында SSHv2 хаттамалық шоғырын тікелей іске асырады және сыртқы `ssh` қосалқы процесіне немесе `tokio`-ға тәуелді емес. Ол қашық жерде серверді іске қосып, стандартты кіріс-шығыс арқылы [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) басқару сигналдарын жібере алады.

`curve25519-sha256` кілт алмасуын, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` және `aes128-gcm@openssh.com` аутентификациялық шифрлауын, OpenSSH конфигурациясын және `known_hosts` хосттарын тексеруді, сондай-ақ `ssh-agent`, кілт файлдары мен пароль арқылы аутентификациялауды қолдайды.

## Пайдалану және интерфейстер

```rust
//! Қашық нысананы талдауды, OpenSSH конфигурация ережелерін оқуды, қашық пәрмендерді эскейп етуді және `SshTarget` нысанын бастапқы күйге келтіруді көрсетеді.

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

### Қашық нысананы талдау

`parse_remote_spec` функциясы `user@host:path`, `[ipv6]:path` және `ssh://` нысандарын талдайды. `SshTarget` нысаны `~/.ssh/config` файлының деректерін (`ProxyJump` және `RequestTTY` ережелерін қоса) мен командалық жол арқылы берілген ауыстыру параметрлерін біріктіріп, қосылуға арналған соңғы нысананы қалыптастырады.

### SSH клиенті және орындау арнасы

`SshClient` модулі `hio` асинхронды TCP ағыны негізінде беріліс қосылымын орнатады және кілт файлдарын, `ssh-agent` немесе пароль арқылы аутентификациялауды қолдайды (`SshAuthConfig` нысанының `Debug` шығысы толықтай деректері жасырылады, ал сессия жойылғанда AEAD, `Poly1305` және `PadRng` кілт материалдары нөлге теңестіріледі).

`SshExecChannel` бір қосылым арқылы қашық орындау арнасын ашып, стандартты ағындарды байттық терезе қағидасымен екіжақты оқиды және жазып отырады; ол қайталанатын көп сатылы `ProxyJump` өтуін (тереңдік шегі — 8), сондай-ақ берілген байт санына немесе уақыт аралығына байланысты клиент бастамасымен KEX кілттерін ауыстыруды қолдайды. strict-KEX режимінде реттік нөмірлер қайта басталып, күтуде тұрған тапсырмалар оятылады. `test-util` ерекшелігін қосқан кезде қайта пайдалануға болатын `MockSshServer` тестілік баламасын экспорттауға болады.

### Басқару арнасы

- `SshControlChannel`：аутентификацияланған `SshExecChannel` арнасында `ControlChannel` құрып, `MPCTL1\n` бастапқы фреймін оқиды және ұзындығы алдынан белгіленген [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) басқару хабарларын жіберіп-қабылдайды; қашық жерде орындалатын файл болмаса (шығу коды 127), орнату қажеттілігі туралы қате қайтарылады.
- `StdioControlChannel`：серверлік іске асыру; стандартты кіріс-шығыс құбырлары арқылы ұзындығы 4 байттың үлкен-басымен алдынан белгіленген [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) басқару хабарларын жіберіп-қабылдайды.

### Хост кілті саясаты

`HostKeyPolicy` саясаты `~/.ssh/known_hosts` файлындағы қолтаңбаны тексеру тәртібін басқарады: `Strict` — қатаң сәйкестік, `AcceptNew` — алғаш рет сенім білдіріп, жазу, `Insecure` — тексеруден өтпеу.
