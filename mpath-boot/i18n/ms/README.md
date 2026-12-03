# Penebukan lubang timbunan dwi dan pembutan berbilang laluan

`mpath-boot` mengabstrakkan proses penubuhan sambungan aplikasi berbilang laluan kepada lapisan pembutan bebas: refleksi STUN, penebukan lubang serentak melalui empat saluran rangkaian awam dan rangkaian tindanan/dalaman, perlumbaan UDP, pembukaan serentak TCP serta perayauan melalui penukaran port apabila rangkaian terputus, untuk dikongsi bersama oleh [msync](https://atomgit.com/net3/mpath/tree/main/msync) dan [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Lapisan asasnya menggunakan [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) dan [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Klien melaksanakan pengunduran serentak mengikut RFC 8305: 200 ms selepas penebukan lubang UDP bermula, semua calon TCP didail serentak; yang berjaya dahulu akan menang, dan apabila UDP disekat, klien tidak lagi menunggu sehingga seluruh tetingkap penebukan lubang tamat. Profil calon mengimbas antara muka mesin setempat dahulu dan melangkau STUN v6 jika tiada alamat IPv6 awam atau ULA.

## Penggunaan dan antara muka

```rust
//! Menunjukkan cara membina paparan port kongsi, profil calon timbunan dwi serta pembawa teks biasa/pengeliruan.

use std::net::{IpAddr, Ipv4Addr};

use hio::Runtime;
use mpath_boot::{
  BootPortSpec, CLIENT_GLARE_NONCE, ObfsCarrier, PlainCarrier, SharedBootPool, extract_tcp_addr_li,
  extract_udp_addr_li,
};
use mpath_obfs::ObfsKey;

fn main() -> aok::Result<()> {
  let rt = Runtime::new()?;
  rt.block_on(async {
    // Mengagregatkan port UDP empat lorong yang dikongsi serta port pendengaran TCP
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Membina profil calon penebukan lubang berdasarkan IP yang kelihatan oleh rakan sebaya, serta mengekstrak senarai alamat UDP/TCP
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Pembawa teks biasa atau pengeliruan tanpa konfigurasi untuk dipilih bagi penubuhan sambungan seterusnya
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Pembawa pengangkutan

- `PlainCarrier`: Menggunakan pengangkutan UDP/TCP teks biasa `HioLink` secara langsung.
- `ObfsCarrier`: Menerapkan `ObfsLink` pada setiap sublaluan UDP/TCP bagi menyokong penyahmultipleksan port kongsi.
- `AeadCarrier`: Pembawa AES-256-GCM berarah; kedua-dua jadual kunci hanya dikembangkan sekali dan dikongsi melalui `Rc` dengan semua soket penebukan lubang.

### Kumpulan port dan profil calon

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: Mengikat saluran serentak v4/v6 bagi rangkaian awam dan rangkaian tindanan, serta melengkapkan refleksi STUN.
- `SharedBootPool`: Menyimpan dalam cache pemetaan STUN daemon, paparan kad rangkaian setempat dan port pendengaran; `fetch_refresh` / `apply_refresh` menyokong penyegaran berinkremen di latar belakang tanpa kunci.
- Pemetaan port gerbang: Mengesan gerbang lalai sebaik sahaja dimulakan, memohon pajakan UDP/TCP mengikut RFC 6886 NAT-PMP / RFC 6887 PCP, memperbaharuinya di latar belakang mengikut tempoh pajakan dan melepaskannya semasa pemusnahan. Setiap permintaan mempunyai tamat masa yang singkat; ketiadaan gerbang atau persekitaran CI tidak akan menyekat pembutan.

### Penubuhan sambungan, pemultipleksan dan perayauan

- `boot_client_p2p` / `boot_server_p2p`: Penubuhan sambungan timbunan dwi rakan ke rakan untuk sesi tunggal serta penumpuan hangat melalui penebukan lubang di latar belakang.
- `boot_mux_client` / `mux_daemon_spray`: Penubuhan sambungan berbilang sesi dengan pengeliruan pada port daemon kongsi, semburan port terkoordinasi bagi NAT simetri dan pembukaan serentak TCP (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: Selepas menukar rangkaian, melakukan pengesanan menggunakan port UDP baharu dan memindahkan sesi berbilang laluan sedia ada.
