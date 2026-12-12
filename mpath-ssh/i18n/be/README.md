# Трансмісія аддалёнай кіравальнай пляніны

`mpath-ssh` непасрэдна рэалізуе стек пратаколу SSHv2 на аснове асінхроннага рунтайма `hio`, не залежачы ад знешняга падпрацэсу `ssh` або `tokio`. Ён можа запусціць сервер на аддаленым вузле і перадаваць кіроўныя сігналы [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) праз стандартныя ўвод і вывод.

Падтрымліваюцца абмен ключамі `curve25519-sha256`, аўтэнтыфікаванае шыфраванне `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` і `aes128-gcm@openssh.com`, праверка канфігурацыі OpenSSH і хостаў з `known_hosts`, а таксама `ssh-agent`, ключавыя файлы і аўтэнтыфікацыя паролем.

## Выкарыстанне і інтэрфейсы

```rust
//! Дэманстрацыя разборкі аддаленага пункта прызначэння, чытання правілаў канфігурацыі OpenSSH, экраниравання аддаленых каманд і ініцыялізацыі `SshTarget`.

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

### Разборка аддалёных пунктаў прызначэння

`parse_remote_spec` разбірае фарматы `user@host:path`, `[ipv6]:path` і `ssh://`. `SshTarget` улічвае `~/.ssh/config` (уключаючы `ProxyJump` і `RequestTTY`), а таксама параметры каманднага радка, якія перакрыжоўваюць канфігурацыю, і фарміруе канчатковы пункт падключэння.

### SSH-кліент і канал выканання

`SshClient` выконвае ўзгадненне транспартнага злучэння на аснове асінхроннага TCP-патоку `hio` і падтрымлівае аўтэнтыфікацыю праз ключавыя файлы, `ssh-agent` або пароль (`SshAuthConfig` пры вывадзе ў рэжыме `Debug` цалкам маскіруе ўсе сакрэтныя звесткі; пасля знішчэння сеансу ключавыя матэрыялы AEAD, `Poly1305` і `PadRng` абнуляюцца).

`SshExecChannel` адкрывае канал аддаленага выканання ў межах аднаго злучэння і забяспечвае двухбаковае чытанне і запіс стандартных патокаў па байтах з выкарыстаннем акна; падтрымліваюцца шматкрокавыя перахопы `ProxyJump` з максімальнай глыбінёй 8, а таксама ініцыяваны кліентам абнаўленне ключоў KEX паводле колькасці перададзеных байтаў або часу. У рэжыме strict-KEX нумары паслядоўнасці сцераюцца, а чакальныя задачы актывізуюцца. Уключэнне магчымасці `test-util` дазваляе экспартаваць паўторна выкарыстоўвальную тэставую заглушку `MockSshServer`.

### Кіравальны канал

- `SshControlChannel`: стварае `ControlChannel` на ўжо аўтэнтыфікаваным `SshExecChannel`, чытае пачатковы кадр `MPCTL1\n` і перадае або атрымлівае кіроўныя паведамленні [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) з 4-байтовым прэфіксам даўжыні; калі на аддаленым вузле адсутнічае выконвальны файл (код выхаду 127), вяртаецца памылка з падказкай аб неабходнасці ўсталявання.
- `StdioControlChannel`: рэалізацыя для сервера, якая перадае і атрымлівае кіроўныя паведамленні [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) праз каналы стандартнага ўводу і стандартнага вываду з 4-байтовым прэфіксам даўжыні ў вялікабайтовым фармаце.

### Стратэгія праверкі ключоў хоста

`HostKeyPolicy` кантралюе праверку подпісаў у `~/.ssh/known_hosts`: `Strict` забяспечвае строгае супадзенне, `AcceptNew` упершыню давярае хосту і запісвае яго ключ, а `Insecure` прапускае праверку.
