# Klasifikasi Tingkah Laku NAT dan Pengekodan/Penyahkodan STUN

`mpath-nat` ialah pustaka penentuan NAT tanpa I/O: ia menyusun alamat pemetaan yang diperoleh daripada ujian STUN kepada 9 jenis tingkah laku NAT, dan menentukan sama ada NAT simetri boleh diramal serta sama ada penembusan terus boleh dilakukan berdasarkan ofset port.

Crate yang sama juga menyediakan pengekodan/penyahkodan paket ikatan STUN RFC 5389, penghuraian paket pemetaan port NAT-PMP dan PCP, serta pengiraan EWMA dan penangguhan lindung nilai yang boleh dikongsi untuk ujian serentak.

## Penggunaan dan Antara Muka

```rust
//! Demonstrasi pengekodan/penyahkodan paket ikatan STUN dan klasifikasi tingkah laku NAT.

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

  // Kodkan permintaan dan baca semula untuk mengesahkan FINGERPRINT serta keserasian medan
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Bina respons yang mengandungi alamat pemetaan dan nyahkodkannya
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

  // Tentukan tingkah laku NAT berdasarkan pemerhatian: pemetaan tidak berubah dan tiada respons pertukaran IP/port diterima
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

Kod penuh boleh didapati di [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Enumerasi dengan 9 nilai, selaras dengan RFC 5780 dan NAT simetri dengan langkah yang boleh diramal:

- `OpenInternet`: alamat awam tempatan sama dengan alamat pemetaan.
- `NoPat`: IP awam, tetapi port diubah secara 1:1.
- `FullCone`, `Restricted`, `PortRestricted`: NAT kon dengan pemetaan bebas titik akhir; perbezaannya terletak pada syarat penapisan masuk.
- `Symmetric`: port pemetaan berubah mengikut alamat destinasi, dan ofsetnya tidak boleh diramal.
- `SymUdpFirewall`: hanya membenarkan destinasi yang mempunyai rekod keluar sedia ada; pemetaan itu sendiri tidak berubah mengikut destinasi.
- `SymmetricEasyInc`, `SymmetricEasyDec`: port meningkat mengikut langkah tetap positif/negatif, boleh diramal dan boleh digunakan untuk penyemburan port.

Fungsi pembantu penentuan: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Untuk penjujukan, gunakan `as_u8` / `from_u8`, dan laksanakan `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` menerima semua pemerhatian mentah daripada satu ujian:

- `local_addr`: alamat ikatan tempatan.
- `mapped_primary`: alamat luaran yang dilaporkan oleh titik akhir STUN utama.
- `mapped_other`: pemetaan yang diperoleh daripada permintaan ke titik akhir STUN kedua menggunakan soket tempatan yang sama.
- `mapped_stun_li`: beberapa pemetaan STUN bebas yang direkodkan mengikut urutan pertanyaan.
- `recv_change_ip_port`, `recv_change_port`: sama ada paket balas RFC 5780 untuk pertukaran IP/pertukaran port telah diterima.
- `port_sample_li`: port pemetaan yang diperoleh daripada beberapa ikatan berurutan, digunakan untuk menyimpulkan langkah.

`NatClassifier::classify(&input)` mengembalikan `NatReport { nat, mapped, stride }`. `stride` ialah langkah port yang disimpulkan; jika tidak dapat disimpulkan, nilainya ialah 0.

### Paket STUN

`StunReq` mewakili Binding Request, dengan medan `tx_id` 12 bait, `change_ip`, `change_port` dan `add_fingerprint`. `encode_to(&mut buf)` menulis paket dan mengembalikan panjangnya, manakala `decode_from(pkt)` mengesahkan magic cookie dan FINGERPRINT. `StunResp` mengandungi dua titik akhir pilihan, iaitu `mapped` dan `other`, dengan antara muka pengekodan/penyahkodan yang sama.

### Pemetaan Port

- `MapRequest` + `MapProtocol`: `encode_natpmp` menjana permintaan NAT-PMP, manakala `encode_pcp` menjana permintaan PCP.
- `decode_natpmp_map` / `decode_pcp_map`: menghuraikan respons untuk mendapatkan `MapLease` atau `PcpMapResponse`.
- `renew_after_sec`: memberikan masa pembaharuan berdasarkan tempoh pajakan.

### Anggaran Penangguhan

`EwmaRtt` menggunakan `record_ok(rtt_us)` untuk menggabungkan sampel yang berjaya (alpha ialah 1/4), `record_fail(now_ns)` untuk melaksanakan penangguhan eksponen dan memasuki mod rehat, serta `in_cooldown` untuk menyemak sama ada masih dalam mod rehat.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` mengambil p75 RTT dan mendarabkannya dengan 1.5, kemudian mengekalkannya dalam julat yang ditetapkan sebagai penangguhan lindung nilai untuk permintaan serentak; jika tiada sampel, ia mengembalikan `fallback`.

### Crate Berkaitan

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): bacaan/tulisan binari serta `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): menggunakan hasil klasifikasi untuk memilih strategi penembusan.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): mensimulasikan gerbang NAT dengan 9 keadaan.
