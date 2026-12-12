# Alamat publik dual-stack dan deteksi topologi jaringan

`mpath-pubip` menyediakan deteksi IPv4/IPv6 publik dual-stack asinkron untuk penembusan NAT multipath, klasifikasi perilaku STUN multi-sumber, cold start BitTorrent IPv6 Mainline DHT, serta pendengaran penyambungan ulang lintas platform saat koneksi terputus.

Alat ini memisahkan alamat publik antarmuka fisik, alamat virtual jaringan overlay, dan alamat privat LAN: penemuan alamat publik diputuskan melalui pemungutan suara konsensus mayoritas dari penyedia dengan ASN berbeda, sehingga satu node tidak dapat memalsukan data; jaringan overlay secara otomatis mengenali Tailscale / WireGuard / ZeroTier, serta mengecualikan `docker`, `clash`, dan `198.18.0.0/15`.

## Penggunaan dan antarmuka

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Mulai layanan latar belakang untuk memantau alamat publik dan perubahan jaringan sistem
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Tunggu hingga deteksi STUN dual-stack dan BT DHT pertama mencapai konsensus mayoritas
    let snap = svc.wait_ready(Duration::from_secs(3)).await?;
    println!(
      "v4={:?} ({:?}) v6={:?} ({:?})",
      snap.v4, snap.nat_v4, snap.v6, snap.nat_v6
    );
    clear_default();
    OK
  })
}
```

### `PubIpService`

Layanan deteksi dual-stack dan keep-alive yang berjalan dalam event loop `hio`:

- IPv4 dan IPv6 dideteksi secara konkuren, sehingga kegagalan satu stack tidak menghalangi stack lainnya;
- Pemecah seri berbasis EWMA RTT dan pendinginan eksponensial, dengan pemungutan suara berdasarkan kelompok penyedia (`ConsensusTally`);
- Integrasi `PlatformNetMonitor` (`AF_NETLINK` pada Linux, `PF_ROUTE` pada macOS, serta fallback polling lintas platform); perubahan antarmuka atau rute memicu penyegaran setelah jendela debouncing.

### `DhtProber` dan cold start mirror

Melalui [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh), kueri terlebih dahulu catatan AAAA root node BitTorrent dari DoH Alibaba, Tencent, dan penyedia lainnya, lalu kirim permintaan BEP 32 / BEP 42 dengan `"want": ["n4", "n6"]`. Jika diperlukan, unduh file `.torrent` resmi Ubuntu dari mirror TUNA Tsinghua dan USTC, lalu lakukan cold start jaringan DHT lokal berlatensi rendah melalui Tracker IPv6 dan pesan BT `PORT`.

### Pembacaan snapshot dan replikasi lintas-core

`current` menyediakan pembacaan snapshot terbaru yang bersifat per-thread dan tanpa alokasi memori.

`replica_channel()` membuat saluran SPSC; `add_replica_tx(tx)` menghubungkan pengirim ke layanan dan segera mengirimkan salinan snapshot saat ini. `spawn_replica_listener(rx)` memulai pendengar mirror di core worker, memungkinkan berbagi endpoint publik tanpa memerlukan mutex atau variabel atomik.

`trigger_refresh()` meminta layanan latar belakang segera memulai satu kali deteksi.

## Sakelar fitur

Secara default, dependensi berat tidak diaktifkan, sehingga `bbb` dan `msync` inti tetap berukuran kecil tanpa TLS:

- `doh`: resolusi DoH RFC 8484, yang membawa [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) serta tumpukan TLS/permintaan `hio`;
- `dht`: pengodean dan penguraian BitTorrent Mainline DHT, yang dapat melakukan deteksi online jika dipadukan dengan `doh`;
- `mirror`: cold start mirror DHT IPv6, yang secara implisit mencakup `doh` dan `dht`;
- `netmon`: pendengaran peristiwa jaringan native `AF_NETLINK` Linux / `PF_ROUTE` macOS; jika tidak diaktifkan, fallback ke polling;
- `full`: semua fitur di atas.

Refleksi STUN, pemindaian kartu jaringan lokal, pemungutan suara konsensus, dan jenis konfigurasi selalu tersedia.
