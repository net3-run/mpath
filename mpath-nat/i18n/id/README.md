# Klasifikasi Perilaku NAT dan Pengodean/Penguraian STUN

`mpath-nat` adalah pustaka penentuan NAT tanpa I/O: menyusun alamat pemetaan yang diperoleh dari deteksi STUN menjadi 9 jenis perilaku NAT, lalu menentukan apakah NAT simetris dapat diprediksi dan dapat langsung ditembus berdasarkan offset port.

Crate yang sama juga menyediakan pengodean/penguraian pesan binding STUN RFC 5389, penguraian pesan pemetaan port NAT-PMP dan PCP, serta perhitungan EWMA dan penundaan lindung nilai yang dapat digunakan kembali untuk deteksi konkuren.

## Penggunaan dan Antarmuka

```rust
//! Menunjukkan pengodean/penguraian pesan binding STUN dan klasifikasi perilaku NAT.

use std::{error::Error, net::SocketAddr};

use mpath_nat::{NatClassifier, NatProbeInput, NatType, StunReq, StunResp};

fn main() -> Result<(), Box<dyn Error>> {
  let tx_id = [7u8; 12];
  let req = StunReq {
    tx_id,
    change_ip: true,
    change_port: false,
    add_fingerprint: true,
  };

  // Kodekan permintaan dan baca kembali untuk memverifikasi FINGERPRINT serta konsistensi field
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Buat respons yang membawa alamat pemetaan lalu uraikan
  let mapped: SocketAddr = "203.0.113.10:41000".parse()?;
  let resp = StunResp {
    tx_id,
    mapped: Some(mapped),
    other: None,
    add_fingerprint: true,
  };
  let rlen = resp.encode_to(&mut raw)?;
  let got = StunResp::decode_from(&raw[..rlen])?;
  assert_eq!(got.mapped, Some(mapped));

  // Tentukan perilaku NAT berdasarkan hasil pengamatan: pemetaan tidak berubah dan tidak ada respons perubahan IP/port yang diterima
  let report = NatClassifier::classify(&NatProbeInput {
    local_addr: Some("192.168.1.2:5000".parse()?),
    mapped_primary: Some(mapped),
    mapped_other: Some(mapped),
    ..Default::default()
  });
  println!("{:?} stride={}", report.nat, report.stride);
  assert_eq!(report.nat, NatType::PortRestricted);
  Ok(())
}
```

Kode lengkap tersedia di [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Enumerasi dengan 9 nilai, selaras dengan RFC 5780 dan NAT simetris dengan langkah yang dapat diprediksi:

- `OpenInternet`: alamat publik lokal sama dengan alamat pemetaan.
- `NoPat`: IP publik, tetapi port diubah secara 1:1.
- `FullCone`, `Restricted`, `PortRestricted`: NAT berbentuk kerucut dengan pemetaan yang tidak bergantung pada endpoint; perbedaannya terletak pada kondisi penyaringan masuk.
- `Symmetric`: port pemetaan berubah sesuai alamat tujuan, dan offset-nya tidak dapat diprediksi.
- `SymUdpFirewall`: hanya mengizinkan tujuan yang sudah memiliki catatan keluar; pemetaan itu sendiri tidak berubah sesuai tujuan.
- `SymmetricEasyInc`, `SymmetricEasyDec`: port bertambah dengan langkah tetap positif/negatif, sehingga dapat diprediksi dan digunakan untuk penyemprotan port.

Fungsi pendukung penentuan: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Untuk serialisasi, gunakan `as_u8` / `from_u8`, serta implementasikan `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` menerima semua pengamatan mentah dari satu kali deteksi:

- `local_addr`: alamat binding lokal.
- `mapped_primary`: alamat eksternal yang dilaporkan oleh endpoint STUN utama.
- `mapped_other`: pemetaan yang diperoleh saat socket lokal yang sama meminta endpoint STUN kedua.
- `mapped_stun_li`: beberapa pemetaan STUN independen yang dicatat sesuai urutan kueri.
- `recv_change_ip_port`, `recv_change_port`: apakah paket balasan perubahan IP/perubahan port RFC 5780 telah tiba.
- `port_sample_li`: port pemetaan yang diperoleh dari beberapa binding berurutan, digunakan untuk menyimpulkan langkah port.

`NatClassifier::classify(&input)` mengembalikan `NatReport { nat, mapped, stride }`. `stride` adalah langkah port yang disimpulkan; jika tidak dapat disimpulkan, nilainya 0.

### Pesan STUN

`StunReq` merepresentasikan Binding Request, dengan field `tx_id` 12 byte, `change_ip`, `change_port`, dan `add_fingerprint`. `encode_to(&mut buf)` menulis pesan ke buffer dan mengembalikan panjangnya, sedangkan `decode_from(pkt)` memvalidasi magic cookie dan FINGERPRINT. `StunResp` membawa dua endpoint opsional, `mapped` dan `other`, dengan antarmuka pengodean/penguraian yang sama.

### Pemetaan Port

- `MapRequest` + `MapProtocol`: `encode_natpmp` menghasilkan permintaan NAT-PMP, sedangkan `encode_pcp` menghasilkan permintaan PCP.
- `decode_natpmp_map` / `decode_pcp_map`: menguraikan respons untuk mendapatkan `MapLease` atau `PcpMapResponse`.
- `renew_after_sec`: menghitung waktu perpanjangan berdasarkan masa sewa.

### Estimasi Penundaan

`EwmaRtt` menggunakan `record_ok(rtt_us)` untuk menggabungkan sampel yang berhasil (alpha 1/4), `record_fail(now_ns)` untuk melakukan backoff eksponensial dan memasuki mode pendinginan, serta `in_cooldown` untuk memeriksa apakah masih dalam mode pendinginan.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` mengambil p75 dari RTT lalu mengalikannya dengan 1,5, dan membatasinya dalam rentang yang ditentukan sebagai penundaan lindung nilai untuk permintaan konkuren; jika tidak ada sampel, mengembalikan `fallback`.

### Crate Terkait

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): pembacaan/penulisan biner serta `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): menggunakan hasil klasifikasi untuk memilih strategi penembusan.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): menyimulasikan gateway NAT dengan 9 status.
