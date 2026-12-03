# Hole Punching Dual-Stack dan Bootstrap Multipath

`mpath-boot` mengabstraksikan alur pembuatan koneksi aplikasi multipath menjadi lapisan bootstrap independen: refleksi STUN, hole punching konkuren empat kanal pada jaringan publik serta overlay/internal, UDP racing, pembukaan TCP simultan, dan roaming dengan pergantian port saat jaringan terputus, untuk digunakan bersama oleh [msync](https://atomgit.com/net3/mpath/tree/main/msync) dan [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Lapisan bawah menggunakan [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio), dan [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

Klien melakukan fallback konkuren sesuai RFC 8305: 200 ms setelah hole punching UDP dimulai, semua kandidat TCP dihubungi secara bersamaan, dan yang berhasil lebih dahulu menang; saat UDP diblokir, tidak perlu menunggu seluruh jendela hole punching berakhir. Profil kandidat pertama-tama memindai antarmuka lokal; jika tidak ada IPv6 publik atau ULA, STUN v6 dilewati.

## Penggunaan dan Antarmuka

```rust
//! Mendemonstrasikan pembuatan tampilan port bersama, profil kandidat dual-stack, serta carrier plaintext/terobfuskasi.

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
    // Merangkum empat jalur port UDP yang dipakai bersama serta port listening TCP
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Membangun profil kandidat hole punching berdasarkan IP yang terlihat oleh peer, serta mengekstrak daftar alamat UDP/TCP
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Carrier plaintext atau terobfuskasi tanpa konfigurasi yang dapat dipilih untuk pembuatan koneksi berikutnya
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Carrier Transmisi

- `PlainCarrier`: langsung menggunakan transmisi UDP/TCP plaintext dari `HioLink`.
- `ObfsCarrier`: menerapkan `ObfsLink` pada setiap subjalur UDP/TCP untuk mendukung demultipleksing port bersama.
- `AeadCarrier`: carrier AES-256-GCM berarah; kedua jadwal kunci hanya diekspansi satu kali dan dibagikan oleh `Rc` ke seluruh soket hole punching.

### Pool Port dan Profil Kandidat

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: mengikat kanal konkuren v4/v6 untuk jaringan publik dan overlay, serta menyelesaikan refleksi STUN.
- `SharedBootPool`: menyimpan cache pemetaan STUN daemon, tampilan kartu jaringan lokal, dan port listening; `fetch_refresh` / `apply_refresh` mendukung penyegaran inkremental di latar belakang tanpa penguncian.
- Pemetaan port gateway: mendeteksi gateway default segera saat startup, meminta lease UDP/TCP sesuai RFC 6886 NAT-PMP / RFC 6887 PCP, memperbaruinya di latar belakang berdasarkan masa lease, dan melepaskannya saat destruksi. Setiap permintaan memiliki timeout singkat; tidak adanya gateway atau penggunaan lingkungan CI tidak akan menghambat bootstrap.

### Pembuatan Koneksi, Multipleksing, dan Roaming

- `boot_client_p2p` / `boot_server_p2p`: pembuatan koneksi peer-to-peer dual-stack satu sesi dan konvergensi hole punching yang tetap aktif di latar belakang.
- `boot_mux_client` / `mux_daemon_spray`: pembuatan koneksi terobfuskasi multisesi pada port daemon bersama, spraying terkoordinasi untuk NAT simetris, dan pembukaan TCP simultan (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: setelah berpindah jaringan, melakukan probing melalui port UDP baru dan memigrasikan sesi multipath yang ada.
