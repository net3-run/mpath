# Uzaktan kontrol yüzeyi aktarımı

`mpath-ssh`, `hio` asenkron çalışma zamanı üzerinde doğrudan SSHv2 protokol yığınını uygular; harici `ssh` alt süreçlerine veya `tokio`'ya bağımlı değildir. Uzak tarafta bir sunucu başlatabilir ve standart giriş/çıkış üzerinden [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) kontrol sinyallerini iletebilir.

`curve25519-sha256` anahtar değişimini, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` ve `aes128-gcm@openssh.com` kimlik doğrulamalı şifrelemeyi, OpenSSH yapılandırmasını ve `known_hosts` ana bilgisayar doğrulamasını, ayrıca `ssh-agent`, anahtar dosyaları ve parola kimlik doğrulamasını destekler.

## Kullanım ve arayüzler

```rust
//! Uzak hedefi ayrıştırma, OpenSSH yapılandırma kurallarını okuma, uzak komutları kaçış karakterli hale getirme ve `SshTarget`'ı başlatma örneği.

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

### Uzak hedef ayrıştırma

`parse_remote_spec`, `user@host:path`, `[ipv6]:path` ve `ssh://` biçimlerini ayrıştırır. `SshTarget`, `~/.ssh/config` dosyasını (`ProxyJump` ve `RequestTTY` dahil) ve komut satırı geçersiz kılma parametrelerini birleştirerek nihai bağlantı hedefini oluşturur.

### SSH istemcisi ve yürütme kanalı

`SshClient`, `hio` asenkron TCP akışına dayalı olarak aktarım el sıkışmasını tamamlar; anahtar dosyaları, `ssh-agent` veya parola kimlik doğrulamasını destekler (`SshAuthConfig`'in `Debug` çıktısı tamamen maskelenir, oturum sonlandırıldığında AEAD, `Poly1305` ve `PadRng` anahtar materyalleri sıfırlanır).

`SshExecChannel`, tek bir bağlantı üzerinde uzak yürütme kanalı açar ve bayt penceresi aracılığıyla standart akışları çift yönlü okur/yazar; yinelemeli çoklu atlama `ProxyJump`'u (derinlik sınırı 8) ve aktarılan bayt sayısına veya süreye göre tetiklenen istemci kaynaklı KEX anahtar rotasyonunu destekler. strict-KEX altında sıra numarası sıfırlanır ve bekleyen görevler uyarılır. `test-util` özelliği etkinleştirildiğinde yeniden kullanılabilir bir `MockSshServer` test ikamesi dışa aktarılabilir.

### Kontrol kanalı

- `SshControlChannel`: Kimliği doğrulanmış bir `SshExecChannel` üzerinde `ControlChannel` oluşturur, `MPCTL1\n` önek çerçevesini okur ve uzunluk önekli [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) kontrol mesajlarını gönderir/alır; uzak tarafta yürütülebilir dosya bulunmadığında (çıkış kodu 127) kurulum uyarısı hatası döndürür.
- `StdioControlChannel`: Sunucu tarafı uygulamasıdır; standart giriş/çıkış boru hatları üzerinden 4 baytlık büyük-endian uzunluk önekli [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) kontrol mesajlarını gönderir/alır.

### Ana bilgisayar anahtarı politikası

`HostKeyPolicy`, `~/.ssh/known_hosts` dosyasının imza doğrulama davranışını kontrol eder: `Strict` tam eşleşme, `AcceptNew` ilk kez güvenilip kaydedilme, `Insecure` ise doğrulamanın atlanması anlamına gelir.
