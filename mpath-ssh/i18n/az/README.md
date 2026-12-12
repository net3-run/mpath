# Uzaqdan idarəetmə səthinin ötürülməsi

`mpath-ssh`, `hio` asinkron işləmə mühitində xarici `ssh` alt prosesi və ya `tokio`-ya arxalanmadan birbaşa SSHv2 protokol yığınını həyata keçirir. Uzaqda serveri işə salır və standart giriş-çıxış vasitəsilə [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) idarəetmə siqnallarını ötürür.

`curve25519-sha256` açar mübadiləsini, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` və `aes128-gcm@openssh.com` autentifikasiya şifrələməsini, OpenSSH konfiqurasiyası və `known_hosts` host yoxlamasını, eləcə də `ssh-agent`, açar faylları və parol autentifikasiyasını dəstəkləyir.

## İstifadə və interfeyslər

```rust
//! Uzaq məqsədin təhlilini, OpenSSH konfiqurasiya qaydalarının oxunmasını, uzaq əmrlərin qaçış simvolları ilə işlənməsini və `SshTarget`-ın ilkinləşdirilməsini nümayiş etdirir.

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

### Uzaq məqsədin təhlili

`parse_remote_spec` `user@host:path`, `[ipv6]:path` və `ssh://` formatlarını təhlil edir. `SshTarget` `~/.ssh/config` faylını (`ProxyJump` və `RequestTTY` daxil olmaqla) və komanda sətiri üstünəyazma parametrlərini birləşdirərək yekun bağlantı məqsədini yaradır.

### SSH müştərisi və icra kanalı

`SshClient` `hio` asinkron TCP axını əsasında ötürülmə əl sıxışmasını tamamlayır; açar faylları, `ssh-agent` və ya parol autentifikasiyasını dəstəkləyir (`SshAuthConfig`-in `Debug` çıxışı tamamilə maskalanır, sessiya məhv edilərkən AEAD, `Poly1305` və `PadRng` açar materialları sıfırlanır).

`SshExecChannel` bir bağlantı üzərində uzaq icra kanalı açır və bayt pəncərəsi əsasında standart axınları ikitərəfli oxuyub yazır; təkrarlanan çoxsəviyyəli `ProxyJump`-u (dərinlik limiti 8) və ötürülən baytlara və ya müddətə əsasən müştəri tərəfindən aktiv KEX açar yeniləməsini dəstəkləyir. strict-KEX rejimində ardıcıllıq nömrələri sıfırlanır və gözləyən tapşırıqlar işə salınır. `test-util` xüsusiyyəti aktivləşdirildikdə təkrar istifadə oluna bilən `MockSshServer` test stubu ixrac edilə bilər.

### İdarəetmə kanalı

- `SshControlChannel`: autentifikasiya olunmuş `SshExecChannel` üzərində `ControlChannel` yaradır, `MPCTL1\n` başlanğıc çərçivəsini oxuyur və uzunluğu prefikslə qeyd olunan [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) idarəetmə mesajlarını göndərib alır; uzaq sistemdə icra oluna bilən fayl olmadıqda (çıxış kodu 127) quraşdırma təlimatı ilə bağlı xəta qaytarır.
- `StdioControlChannel`: server tərəfində həyata keçirilir və standart giriş-çıxış boruları əsasında 4 baytlıq böyük-ender uzunluq prefiksi ilə [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) idarəetmə mesajlarını göndərib alır.

### Host açarı siyasəti

`HostKeyPolicy` `~/.ssh/known_hosts` faylındakı imza yoxlaması davranışını idarə edir: `Strict` ciddi uyğunlaşdırma, `AcceptNew` ilk dəfə etibar edib qeydi yazma, `Insecure` isə yoxlamadan keçmə.
