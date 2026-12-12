# Pemindahan antara muka kawalan jauh

`mpath-ssh` melaksanakan timbunan protokol SSHv2 secara langsung pada masa jalan asinkron `hio`, tanpa bergantung pada subproses `ssh` luaran atau `tokio`. Ia boleh melancarkan pelayan di lokasi jauh dan menyampaikan isyarat kawalan [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) melalui input dan output standard.

Mendukung pertukaran kunci `curve25519-sha256`, penyulitan pengesahan `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` dan `aes128-gcm@openssh.com`, pengesahan hos melalui konfigurasi OpenSSH dan `known_hosts`, serta `ssh-agent`, fail kunci dan pengesahan kata laluan.

## Penggunaan dan antara muka

```rust
//! Demonstrasi menghuraikan sasaran jauh, membaca peraturan konfigurasi OpenSSH, mengasingkan perintah jauh dan memulakan `SshTarget`.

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

### Penghuraian sasaran jauh

`parse_remote_spec` menghuraikan format `user@host:path`, `[ipv6]:path` dan `ssh://`. `SshTarget` menggabungkan `~/.ssh/config` (termasuk `ProxyJump` dan `RequestTTY`) dengan parameter tindihan baris perintah untuk menjana sasaran sambungan akhir.

### Klien SSH dan saluran pelaksanaan

`SshClient` melengkapkan jabat tangan pemindahan berdasarkan aliran TCP asinkron `hio`, dan mendukung pengesahan fail kunci, `ssh-agent` atau kata laluan (output `Debug` bagi `SshAuthConfig` menyahsensitifkan semua maklumat; semasa musnahkan sesi, bahan kunci AEAD, `Poly1305` dan `PadRng` akan diosongkan).

`SshExecChannel` membuka saluran pelaksanaan jauh pada satu sambungan, dan melakukan bacaan serta penulisan dwiarah pada aliran standard mengikut tetingkap bait; ia mendukung `ProxyJump` berbilang lompatan secara berulang (had kedalaman 8) serta penukaran kunci KEX proaktif klien yang dicetuskan oleh bait yang dipindahkan atau tempoh masa. Dalam mod strict-KEX, nombor urut akan ditetapkan semula dan tugas yang menunggu akan diaktifkan. Mengaktifkan ciri `test-util` membolehkan eksport `MockSshServer` boleh guna semula sebagai pengganti ujian.

### Saluran kawalan

- `SshControlChannel`: Menubuhkan `ControlChannel` pada `SshExecChannel` yang telah disahkan, membaca bingkai awalan `MPCTL1\n`, dan menghantar serta menerima mesej kawalan [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) yang didahului panjang; jika fail boleh laksana tiada di lokasi jauh (kod keluar 127), ia mengembalikan ralat gesaan pemasangan.
- `StdioControlChannel`: Pelaksanaan pelayan yang menggunakan paip input dan output standard untuk menghantar serta menerima mesej kawalan [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) yang didahului panjang 4 bait format big-endian.

### Polisi kunci hos

`HostKeyPolicy` mengawal tindakan pengesahan tandatangan bagi `~/.ssh/known_hosts`: `Strict` untuk padanan ketat, `AcceptNew` untuk mempercayai buat kali pertama dan menulisnya, serta `Insecure` untuk melangkau pengesahan.
