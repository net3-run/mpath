# ການສົ່ງຂໍ້ມູນໜ້າການຄວບຄຸມໄລຍະໄກ

`mpath-ssh` ສ້າງສະຫະຫຼັກໂປຣໂຕຄອລ SSHv2 ໂດຍກົງເທິງແຜ່ນວຽກແອຊິງໂຄຣນ `hio`, ໂດຍບໍ່ຂຶ້ນກັບໂປຣເຊສຍ່ອຍ `ssh` ຈາກພາຍນອກ ຫຼື `tokio`. ມັນສາມາດເລີ່ມໃຊ້ງານໂຕແຊບເວີຢູ່ຂ້າງໄກ ແລະ ສົ່ງສັນຍານຄວບຄຸມ [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) ຜ່ານອິນພຸດ-ເອົດພຸດມາດຕະຖານ.

ຮອງຮັບການແລກປ່ຽນກຸນແຈ `curve25519-sha256`, ການເຂົ້າລະຫັດແບບຢືນຢັນ `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` ກັບ `aes128-gcm@openssh.com`, ການຕັ້ງຄ່າ OpenSSH ແລະ ການກວດສອບໂຮສ `known_hosts`, ພ້ອມທັງການຢືນຢັນດ້ວຍ `ssh-agent`, ໄຟລ໌ກຸນແຈ ແລະ ລະຫັດຜ່ານ.

## ການໃຊ້ງານ ແລະ ອິນເຕີເຟສ

```rust
//! ສາທິດການແຍກວິເຄາະເປົ້າໝາຍທາງໄກ, ການອ່ານກົດລະບຽບການຕັ້ງຄ່າ OpenSSH, ການ escape ຄໍາສັ່ງທາງໄກ ແລະ ການເລີ່ມຕົ້ນ `SshTarget`.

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

### ການແຍກວິເຄາະເປົ້າໝາຍທາງໄກ

`parse_remote_spec` ແຍກວິເຄາະຮູບແບບ `user@host:path`, `[ipv6]:path` ແລະ `ssh://`. `SshTarget` ປະສົມປະສານ `~/.ssh/config` (ລວມທັງ `ProxyJump` ແລະ `RequestTTY`) ກັບພາລາມິເຕີການຂຽນທັບທາງ command line, ເພື່ອສ້າງເປົ້າໝາຍການເຊື່ອມຕໍ່ສຸດທ້າຍ.

### SSH ລູກຄ້າ ແລະ ຊ່ອງທາງການປະຕິບັດ

`SshClient` ອີງໃສ່ກະແສ TCP ແບບ asynchronous ຂອງ `hio` ເພື່ອສໍາເລັດການຈັບມືການສົ່ງຂໍ້ມູນ, ຮອງຮັບການຢືນຢັນດ້ວຍໄຟລ໌ກຸນແຈ, `ssh-agent` ຫຼື ລະຫັດຜ່ານ (ຜົນລັບ `Debug` ຂອງ `SshAuthConfig` ຖືກປົກປິດທັງໝົດ, ເມື່ອທໍາລາຍ session ແລ້ວຈະເຄລຍວັດຖຸດິບກຸນແຈ AEAD, `Poly1305` ແລະ `PadRng`).

`SshExecChannel` ເປີດຊ່ອງທາງການປະຕິບັດທາງໄກເທິງການເຊື່ອມຕໍ່ດຽວ, ອ່ານ/ຂຽນກະແສມາດຕະຖານສອງທິດຕາມໜ້າຕ່າງ byte; ຮອງຮັບການ `ProxyJump` ແບບຫຼາຍຂັ້ນຕອນແບບ iterate (ຂີດຈໍາກັດຄວາມເລິກ 8) ແລະ ການໝຸນກຸນແຈ KEX ໂດຍ client ເປັນຜູ້ເລີ່ມ ເຊິ່ງກະຕຸ້ນຕາມ byte ທີ່ສົ່ງ ຫຼື ໄລຍະເວລາ, ພາຍໃຕ້ strict-KEX ຈະຣີເຊັດໝາຍເລກລໍາດັບ ແລະ ປຸກວຽກທີ່ກໍາລັງລໍຖ້າ. ການເປີດໃຊ້ feature `test-util` ສາມາດ export `MockSshServer` ທີ່ເປັນ test double ແບບໃຊ້ຄືນໄດ້.

### ຊ່ອງທາງຄວບຄຸມ

- `SshControlChannel`: ສ້າງ `ControlChannel` ເທິງ `SshExecChannel` ທີ່ຢືນຢັນແລ້ວ, ອ່ານເຟຣມນໍາໜ້າ `MPCTL1\n`, ສົ່ງ ແລະ ຮັບຂໍ້ຄວາມຄວບຄຸມ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ທີ່ມີ prefix ຄວາມຍາວ; ເມື່ອທາງໄກຂາດໄຟລ໌ executable (ລະຫັດອອກ 127) ຈະສົ່ງຄືນຂໍ້ຜິດພາດແຈ້ງໃຫ້ຕິດຕັ້ງ.
- `StdioControlChannel`: ການຈັດຕັ້ງຝັ່ງ server, ອີງໃສ່ທໍ່ standard input/output ເພື່ອສົ່ງ ແລະ ຮັບຂໍ້ຄວາມຄວບຄຸມ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ທີ່ມີ prefix ຄວາມຍາວ 4 byte ແບບ big-endian.

### ນະໂຍບາຍກຸນແຈໂຮສ

`HostKeyPolicy` ຄວບຄຸມພຶດຕິກໍາການກວດສອບລາຍເຊັນຂອງ `~/.ssh/known_hosts`: `Strict` ຈັບຄູ່ແບບເຂັ້ມງວດ, `AcceptNew` ໄວ້ໃຈຄັ້ງທໍາອິດ ແລະ ຂຽນລົງ, `Insecure` ຂ້າມການກວດສອບ.
