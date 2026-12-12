# Masofaviy boshqaruv yuzasidan uzatish

`mpath-ssh` `hio` asinxron ish muhitiida SSHv2 protokol stekini bevosita amalga oshiradi, tashqi `ssh` subjarayonlari yoki `tokio` ga bogʻliq emas. U masofaviy tomonda serverni ishga tushirishi va standart kirish-chiqish orqali [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) boshqaruv signalini uzatishi mumkin.

`curve25519-sha256` kalit almashinuvini, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` va `aes128-gcm@openssh.com` autentifikatsion shifrlashni, OpenSSH konfiguratsiyasi hamda `known_hosts` host tekshiruvini, shuningdek `ssh-agent`, kalit fayllari va parol autentifikatsiyasini qoʻllab-quvvatlaydi.

## Ishlatish va interfeyslar

```rust
//! Masofaviy nishonni tahlil qilish, OpenSSH konfiguratsiya qoidalarini oʻqish, masofaviy buyruqlarni qayta yozish va `SshTarget` ni dasturlashni koʻrsatadi.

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

### Masofaviy nishonni tahlil qilish

`parse_remote_spec` `user@host:path`, `[ipv6]:path` va `ssh://` shakllarini tahlil qiladi. `SshTarget` `~/.ssh/config` fayli (`ProxyJump` va `RequestTTY` ni oʻz ichiga olgan) hamda komanda qatori ustidan yozish parametrlarini birlashtirib, yakuniy ulanish nishonini hosil qiladi.

### SSH mijoz va bajarish kanali

`SshClient` `hio` asinxron TCP oqimi asosida uzatish qoʻl berishini bajaradi, kalit fayllari, `ssh-agent` yoki parol autentifikatsiyasini qoʻllab-quvvatlaydi (`SshAuthConfig` ning `Debug` chiqishi toʻliq maʼlumotlarni yashiradi, sessiya tugatilganda AEAD, `Poly1305` va `PadRng` kalit materiallari nolga tenglanadi).

`SshExecChannel` bitta ulanishda masofaviy bajarish kanalini ochadi, bayt oynasi asosida standart oqimlarni ikki tomonlama oʻqiydi va yozadi; takroriy koʻp bosqichli `ProxyJump` ni (chuqurlik chegarasi 8) hamda uzatilgan baytlar soni yoki vaqtiga qarab mijoz tomonidan faol KEX kalit almashtirishini qoʻllab-quvvatlaydi; strict-KEX rejimida raqam qayta boshlanadi va kutayotgan vazifalar uygʻotiladi. `test-util` xususiyatini yoqish orqali qayta ishlatiladigan `MockSshServer` sinov analogini eksport qilish mumkin.

### Boshqaruv kanali

- `SshControlChannel`: autentifikatsiyadan oʻtgan `SshExecChannel` ustida `ControlChannel` ni barpo etadi, `MPCTL1\n` boshlangʻich ramkasini oʻqiydi va uzunligi prefiksi bilan belgilangan [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) boshqaruv xabarlari yuboradi-qabul qiladi; masofaviy tomonda bajariladigan fayl mavjud boʻlmasa (chiqish kodi 127), oʻrnatish koʻrsatmasi xatosi qaytariladi.
- `StdioControlChannel`: server tomonidagi amalga oshirish boʻlib, standart kirish-chiqish kanallari asosida 4 baytli katta-endian uzunlik prefiksi bilan [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) boshqaruv xabarlari yuboradi-qabul qiladi.

### Host kaliti siyosati

`HostKeyPolicy` `~/.ssh/known_hosts` faylidagi imzo tekshiruvi xatti-harakatini boshqaradi: `Strict` — qatʼiy moslik, `AcceptNew` — birinchi marta ishonib, faylga yozish, `Insecure` — tekshiruvni oʻtkazib yuborish.
