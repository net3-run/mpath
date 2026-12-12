# การส่งผ่านด้านการควบคุมระยะไกล

`mpath-ssh` นำโปรโตคอลสแต็ก SSHv2 ไปใช้งานโดยตรงบนรันไทม์อะซิงโครนัส `hio` โดยไม่ต้องพึ่งพาซับโพรเซส `ssh` ภายนอกหรือ `tokio` สามารถเรียกใช้เซิร์ฟเวอร์ที่ฝั่งไกลและส่งผ่านสัญญาณควบคุม [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) ผ่านทางอินพุตและเอาต์พุตมาตรฐานได้

รองรับ `curve25519-sha256` สำหรับการแลกเปลี่ยนคีย์ การเข้ารหัสยืนยันตัวตนแบบ `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` และ `aes128-gcm@openssh.com` การตรวจสอบโฮสต์ด้วยการตั้งค่า OpenSSH และ `known_hosts` รวมถึงการยืนยันตัวตนด้วย `ssh-agent` ไฟล์คีย์และรหัสผ่าน

## การใช้งานและอินเทอร์เฟซ

```rust
//! สาธิตการวิเคราะห์เป้าหมายระยะไกล การอ่านกฎการตั้งค่า OpenSSH การทำอักษรพิเศษในคำสั่งระยะไกลให้เป็นรูปแบบที่ปลอดภัย และการเริ่มต้น `SshTarget`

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

### การวิเคราะห์เป้าหมายระยะไกล

`parse_remote_spec` วิเคราะห์รูปแบบ `user@host:path`, `[ipv6]:path` และ `ssh://` โดย `SshTarget` จะนำข้อมูลจาก `~/.ssh/config` (รวมถึง `ProxyJump` และ `RequestTTY`) และพารามิเตอร์ที่เขียนทับจากบรรทัดคำสั่งมาสร้างเป้าหมายการเชื่อมต่อสุดท้าย

### ไคลเอนต์ SSH และช่องทางการดำเนินการ

`SshClient` ทำการจับมือการส่งผ่านโดยใช้สตรีม TCP อะซิงโครนัสของ `hio` รองรับการยืนยันตัวตนด้วยไฟล์คีย์ `ssh-agent` หรือรหัสผ่าน (เอาต์พุตแบบ `Debug` ของ `SshAuthConfig` จะลบข้อมูลที่ละเอียดอ่อนทั้งหมด และเมื่อเซสชันถูกทำลายจะล้างคีย์ของ AEAD, `Poly1305` และ `PadRng` ทิ้ง)

`SshExecChannel` เปิดช่องทางการดำเนินการระยะไกลบนการเชื่อมต่อเดียว และอ่านเขียนสตรีมมาตรฐานแบบสองทิศทางตามหน้าต่างไบต์ รองรับ `ProxyJump` แบบกระโดดผ่านหลายขั้นตอน (จำกัดความลึกสูงสุด 8) และการหมุนเวียนคีย์ KEX ที่ฝั่งไคลเอนต์ซึ่งทำงานตามจำนวนไบต์ที่ส่งผ่านหรือระยะเวลา นอกจากนี้ยังรีเซ็ตลำดับและปลุกงานที่รออยู่เมื่อใช้ strict-KEX หากเปิดใช้งานฟีเจอร์ `test-util` จะสามารถส่งออกตัวจำลองทดสอบ `MockSshServer` ที่นำกลับมาใช้ใหม่ได้

### ช่องทางควบคุม

- `SshControlChannel`: สร้าง `ControlChannel` บน `SshExecChannel` ที่ผ่านการยืนยันตัวตนแล้ว อ่านเฟรมนำหน้า `MPCTL1\n` และส่งรับข้อความควบคุม [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ที่มีความยาวนำหน้า เมื่อฝั่งไกลไม่มีไฟล์ที่รันได้ (รหัสการออก 127) จะคืนค่าข้อผิดพลาดพร้อมคำแนะนำให้ติดตั้ง
- `StdioControlChannel`: การนำไปใช้งานฝั่งเซิร์ฟเวอร์ ซึ่งส่งรับข้อความควบคุม [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ที่มีความยาว 4 ไบต์แบบ big-endian นำหน้าผ่านท่ออินพุตและเอาต์พุตมาตรฐาน

### นโยบายคีย์โฮสต์

`HostKeyPolicy` ควบคุมพฤติกรรมการตรวจสอบลายเซ็นของ `~/.ssh/known_hosts`: `Strict` ตรวจสอบให้ตรงกันอย่างเคร่งครัด, `AcceptNew` เชื่อถือครั้งแรกและบันทึกข้อมูล, `Insecure` ข้ามการตรวจสอบ
