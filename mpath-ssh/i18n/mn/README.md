# Алсын зайнаас удирдах талын дамжуулалт

`mpath-ssh` нь `hio` асинхрон ажиллагааны орчинд шууд SSHv2 протоколын багцыг хэрэгжүүлж, гадуур `ssh` дэд процесс эсвэл `tokio`-д түшиглэдэггүй. Энэ нь алсын талд серверийг ажиллуулж, стандарт оролт/гаралтаар [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) удирдлагын дохиог дамжуулж чадна.

`curve25519-sha256` түлхүүрийн солилцоо, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` болон `aes128-gcm@openssh.com` баталгаажуулалттай шифрлэлт, OpenSSH тохиргоо болон `known_hosts` хостын шалгалт, мөн `ssh-agent`, түлхүүрийн файл, нууц үгийн баталгаажуулалтыг дэмждэг.

## Хэрэглээ ба интерфейс

```rust
//! Алсын зорилтыг задлан, OpenSSH тохиргооны дүрмүүдийг уншиж, алсын командыг зохистой хэлбэрт хөрвүүлж `SshTarget`-ыг анхдагчлахыг үзүүлнэ.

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

### Алсын зорилтын задлан

`parse_remote_spec` нь `user@host:path`, `[ipv6]:path` болон `ssh://` хэлбэрийг задлана. `SshTarget` нь `~/.ssh/config` (үүнд `ProxyJump` болон `RequestTTY` багтана) болон командын мөрөөр өгөгдсөн давхардуулах параметрүүдийг нэгтгэж, эцсийн холбогдох зорилтыг үүсгэнэ.

### SSH клиент болон гүйцэтгэлийн сувгийн холбоо

`SshClient` нь `hio` асинхрон TCP урсгалд тулгуурлан дамжуулалтын гарын үсэг солилцоог гүйцэтгэж, түлхүүрийн файл, `ssh-agent` эсвэл нууц үгийн баталгаажуулалтыг дэмждэг (`SshAuthConfig`-ийн `Debug` гаралт бүх мэдээллийг нууцлагчлан гаргаж, сеанс устгах үед AEAD, `Poly1305` болон `PadRng` түлхүүрийн материалыг тэсвэрлэн ариулна).

`SshExecChannel` нь нэг холбогдол дээр алсын гүйцэтгэлийн сувгийг нээж, байтын цонхны зарчмаар стандарт урсгалыг хоёр чиглэлээр уншиж бичнэ. Олон үе шаттай `ProxyJump` (гүнний дээд хязгаар 8), мөн дамжуулсан байтын тоо эсвэл хугацаагаар идэвхждэг клиентийн KEX түлхүүрийн шинэчлэлтийг дэмждэг; strict-KEX дор дарааллын дугаарыг дахин тохируулж, хүлээж буй даалгаврыг сэргээнэ. `test-util` онцлогийг идэвхжүүлбэл дахин ашиглах боломжтой `MockSshServer` тестийн хуурамч серверийг гаргаж болно.

### Удирдлагын сувгийн холбоо

- `SshControlChannel`: Баталгаажсан `SshExecChannel` дээр `ControlChannel` байгуулж, `MPCTL1\n` урьдчилсан хүрээг уншиж, урт нь урьдчилан заасан [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) удирдлагын мессежий
- `StdioControlChannel`: Сервер талын хэрэгжилт бөгөөд стандарт оролт, гартын суваг дээр 4 байтегийн их эрэмбэтэй уртын урьдчилсан мөр бүхий [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) хяналтын мессежийг илгээж хүлээн авна.

### Дайварын түлхүүрийн бодлого

`HostKeyPolicy` нь `~/.ssh/known_hosts`-ийн гарын үсгийг баталгаажуулах ажиллагааг хянах үүрэгтэй: `Strict` — хатуу тохиргон шалгах, `AcceptNew` — анх удаа итгэж бичих, `Insecure` — баталгаажуулалтыг алгасах.
