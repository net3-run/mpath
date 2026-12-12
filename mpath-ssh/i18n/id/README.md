# Transmisi antarmuka kendali jarak jauh

`mpath-ssh` mengimplementasikan tumpukan protokol SSHv2 secara langsung pada runtime asinkron `hio`, tanpa bergantung pada subproses `ssh` eksternal atau `tokio`. Alat ini dapat memulai server di sisi jarak jauh, lalu meneruskan sinyal kendali [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) melalui input dan output standar.

Mendukung pertukaran kunci `curve25519-sha256`, enkripsi autentikasi `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com`, dan `aes128-gcm@openssh.com`, konfigurasi OpenSSH serta verifikasi host `known_hosts`, dan juga autentikasi `ssh-agent`, file kunci, dan kata sandi.

## Penggunaan dan antarmuka

```rust
//! Menunjukkan cara mengurai target jarak jauh, membaca aturan konfigurasi OpenSSH, melakukan escaping pada perintah jarak jauh, dan menginisialisasi `SshTarget`.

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

### Penguraian target jarak jauh

`parse_remote_spec` mengurai format `user@host:path`, `[ipv6]:path`, dan `ssh://`. `SshTarget` menggabungkan `~/.ssh/config` (termasuk `ProxyJump` dan `RequestTTY`) dengan parameter penimpaan dari baris perintah untuk menghasilkan target koneksi akhir.

### Klien SSH dan saluran eksekusi

`SshClient` menyelesaikan jabat tangan transmisi berdasarkan aliran TCP asinkron `hio`, serta mendukung autentikasi melalui file kunci, `ssh-agent`, atau kata sandi (output `Debug` dari `SshAuthConfig` dilakukan sanitasi menyeluruh; saat sesi dihancurkan, materi kunci AEAD, `Poly1305`, dan `PadRng` akan dihapus).

`SshExecChannel` membuka saluran eksekusi jarak jauh pada satu koneksi, lalu membaca dan menulis aliran standar secara dua arah berdasarkan jendela byte; mendukung `ProxyJump` bertingkat hingga kedalaman 8, serta rotasi kunci KEX aktif dari klien yang dipicu oleh jumlah byte transmisi atau durasi. Dalam mode strict-KEX, nomor urut akan diatur ulang dan tugas yang tertunda akan dibangunkan. Mengaktifkan fitur `test-util` memungkinkan ekspor `MockSshServer` sebagai pengganti pengujian yang dapat digunakan kembali.

### Saluran kendali

- `SshControlChannel`: membangun `ControlChannel` pada `SshExecChannel` yang telah terautentikasi, membaca bingkai awalan `MPCTL1\n`, serta mengirim dan menerima pesan kendali [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) yang diawali panjangnya; jika file yang dapat dieksekusi tidak tersedia di sisi jarak jauh (kode keluar 127), pesan kesalahan berupa petunjuk instalasi akan dikembalikan.
- `StdioControlChannel`: implementasi sisi server yang menggunakan pipa input dan output standar untuk mengirim serta menerima pesan kendali [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) yang diawali panjang 4 byte big-endian.

### Kebijakan kunci host

`HostKeyPolicy` mengontrol perilaku verifikasi tanda tangan pada `~/.ssh/known_hosts`: `Strict` melakukan pencocokan secara ketat, `AcceptNew` memberikan kepercayaan pada kali pertama dan menuliskannya, sedangkan `Insecure` melewati verifikasi.
