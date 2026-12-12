# Pengesanan alamat awam dwi-tindan dan topologi rangkaian

`mpath-pubip` menyediakan pengesanan IPv4 / IPv6 awam dwi-tindan secara asinkronus untuk penembusan NAT berbilang laluan, pengelasan tingkah laku STUN berbilang sumber, permulaan sejuk BitTorrent IPv6 Mainline DHT, serta pendengaran sambungan semula selepas terputus merentas platform.

Ia memisahkan alamat awam antara muka rangkaian fizikal, alamat maya rangkaian liputan, dan alamat persendirian LAN: penemuan awam diundi melalui konsensus kuorum oleh penyedia daripada pelbagai ASN untuk mengelakkan pemalsuan oleh nod tunggal; rangkaian liputan mengenal pasti Tailscale / WireGuard / ZeroTier secara automatik, serta mengecualikan `docker`, `clash` dan `198.18.0.0/15`.

## Penggunaan dan antara muka

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Mulakan perkhidmatan latar belakang untuk memantau alamat awam dan perubahan rangkaian sistem
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Tunggu sehingga pengesanan STUN dwi-tindan dan BT DHT yang pertama mencapai konsensus kuorum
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

Perkhidmatan pengesanan dwi-tindan dan kekaktifan yang berjalan dalam gelung peristiwa `hio`:

- IPv4 dan IPv6 masing-masing melakukan pengesanan secara serentak; kegagalan satu tindanan tidak akan menyekat tindanan yang lain;
- Pemecut perlumbaan lindung nilai berasaskan EWMA RTT dan penyejukan eksponen, dengan undian dikumpulkan mengikut penyedia (`ConsensusTally`);
- Bersepadu dengan `PlatformNetMonitor` (`AF_NETLINK` Linux, `PF_ROUTE` macOS, serta undian semula merentas platform), dan mencetuskan penyegaran selepas perubahan antara muka atau laluan melalui tetingkap debouncing.

### `DhtProber` dan permulaan sejuk imej cermin

Melalui [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh), ia terlebih dahulu menyemak rekod AAAA nod akar BitTorrent bagi DoH seperti Alibaba dan Tencent, serta menghantar permintaan BEP 32 / BEP 42 dengan `"want": ["n4", "n6"]`. Jika perlu, ia memuat turun fail `.torrent` rasmi Ubuntu daripada imej cermin TUNA Tsinghua dan Universiti Sains dan Teknologi China, lalu memulakan rangkaian DHT tempatan berlatensi rendah secara sejuk melalui Tracker IPv6 dan mesej `PORT` BT.

### Pembacaan petikan dan replikasi merentas teras

`current` menyediakan pembacaan petikan terkini yang bersifat tempatan bebenang dan tanpa peruntukan.

`replica_channel()` mencipta saluran SPSC; `add_replica_tx(tx)` menghubungkan penghantar kepada perkhidmatan dan serta-merta menolak salinan petikan semasa. `spawn_replica_listener(rx)` memulakan pendengar imej cermin pada teras pekerja, membolehkan perkongsian titik akhir awam tanpa bergantung pada kunci saling eksklusif atau pemboleh ubah atomik.

`trigger_refresh()` meminta latar belakang untuk memulakan satu pengesanan dengan serta-merta.

## Suis ciri

Kebergantungan berat tidak diaktifkan secara lalai, justeru `bbb` dan `msync` teras mengekalkan saiz tanpa TLS:

- `doh`: Penyelesaian DoH RFC 8484, memperkenalkan [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) serta tindanan TLS/permintaan `hio`;
- `dht`: Pengekodan dan penyahkodan BitTorrent Mainline DHT, yang boleh melakukan pengesanan dalam talian apabila digabungkan dengan `doh`;
- `mirror`: Permulaan sejuk imej cermin IPv6 DHT, secara tersirat merangkumi `doh` dan `dht`;
- `netmon`: Pendengaran peristiwa rangkaian asli `AF_NETLINK` Linux / `PF_ROUTE` macOS, dan beralih kepada undian semula jika tidak diaktifkan;
- `full`: Semua ciri di atas.

Pantulan STUN, imbasan kad rangkaian tempatan, undian konsensus dan jenis konfigurasi sentiasa tersedia.
