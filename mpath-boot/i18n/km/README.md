# ការវាយរន្ធចុះស្តីកម្រាលទ្វេ និងការដឹកនាំផ្លូវច្រើន

`mpath-boot` បំបែកដំណើរការបង្កើតការតភ្ជាប់សម្រាប់កម្មវិជ្ជាផ្លូវច្រើនទៅជាជាន់ boot ដាច់ដោយឡែក៖ STUN reflection, ការវាយរន្ធចុះឆានែល ៤ ស្របគ្នា (public internet និងបណ្ដាញ overlay/បណ្ដាញក្នុង), UDP ប្រកួតល្បឿន, TCP simultaneous open និងការផ្លាស់ប្ដូរ port នៅពេលបាត់បង់អ៊ីនធឺណិត, ប្រើរួមគ្នាដោយ [msync](https://atomgit.com/net3/mpath/tree/main/msync) និង [bbb](https://atomgit.com/net3/mpath/tree/main/bbb)។

ជាន់មូលដ្ឋានប្រើ [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) និង [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)។

Client កែទៅតាម RFC 8305 ការត្រឡប់រត់ស្របគ្នា៖ នៅពេលការវាយរន្ធចុះ UDP បានចាប់ផ្ដើម 200 ms រួច ក្នុងពេលនោះ dial គ្រប់ TCP ជម្រើស, ភាពជាមិត្តដែលជោគជ័យមុនឈរជំនួស, បើ UDP ត្រូវបានបិទជិត មិនរង់ចាំពេញ window វាយរន្ធចុះទេ។ Profile ជម្រើស មុនស្ទាស់ interfaces នៅម៉ាស៊ីន, បើគ្មាន public internet ឬ ULA IPv6 ក៏ skip v6 STUN។

## ការប្រើប្រាស់ និង interfaces

```rust
//! បង្ហាញការបង្កើត view port រួមគ្នា, profile ជម្រើស dual-stack និង carrier plaintext/obfuscation។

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
    // រៀបរាប់ port UDP 4 ឆានែល រួមគ្នា និង port TCP listen
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // បង្កើត profile ជម្រើសវាយរន្ធចុះសម្រាប់ IP ដែល peer មើលឃើញ, និងចេញជាបញ្ជី address UDP/TCP
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // carrier plaintext ឬ obfuscation គ្មាន config ដែលប្រើសម្រាប់ការតភ្ជាប់ក្នុងមុខតទៀត
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Carrier ផ្ទេរទិន្នន័យ

- `PlainCarrier`៖ ប្រើប្រាស់ការផ្ទេរ UDP/TCP plaintext តាមរយៈ `HioLink` ដោយផ្ទាល់។
- `ObfsCarrier`៖ ប្រើ `ObfsLink` គ្រប់ sub-path UDP/TCP, សមស្របសម្រាប់ demultiplexing port រួមគ្នា។
- `AeadCarrier`៖ carrier AES-256-GCM មានទិស, ការរៀបចំ keys ពីរគ្រួសារ ត្រូវបាន expand តែម្ដង និង shared តាមរយៈ `Rc` ទៅគ្រប់ socket វាយរន្ធចុះ។

### អាវលាន port និង profile ជម្រើស

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`៖ bind ឆានែលស្របគ្នា v4/v6 សម្រាប់ public internet និងបណ្ដាញ overlay, និងបញ្ចប់ STUN reflection។
- `SharedBootPool`៖ cache STUN mapping របស់ daemon process, view ប្រតិកម្ម (network interface) ក្នុងម៉ាស៊ីន និង port listen៖ `fetch_refresh` / `apply_refresh` គាំទ្រ refresh incremental ក្នុងផ្ទៃខាងក្រោយដោយមិនប្រើ lock។
- Mapping port តាមរយៈ gateway៖ នៅពេល boot ចាប់ផ្ដើម រក gateway default, តាម RFC 6886 NAT-PMP / RFC 6887 PCP ស្នើសុំ lease UDP/TCP, ក្នុងផ្ទៃខាងក្រោយ renew តាមពេលវេលា lease និង release នៅពេល destruct។ ជម្រើស foreach មាន short timeout, បើគ្មាន gateway ឬ CI ក៏មិន block boot ទេ។

### ការតភ្ជាប់, ការប្រើឡើងវិញ និងការ roam

- `boot_client_p2p` / `boot_server_p2p`៖ ការតភ្ជាប់ dual-stack point-to-point សម្រាប់ session តែមួយ និងការប្រមូលជម្រុះ hot punch ក្នុងផ្ទៃខាងក្រោយ។
- `boot_mux_client` / `mux_daemon_spray`៖ ការតភ្ជាប់ obfuscation សម្រាប់ sessions ច្រើនលើ port រួមគ្នារបស់ daemon, ការបង្ហុយ (spray) បញ្ចូលគ្នាសម្រាប់ symmetric NAT និង TCP simultaneous open (`obfs_tcp_sim_open`)។
- `roam_obfs_udp`៖ នៅពេលប្ដូរបណ្ដាញ ប្រើ port UDP ថ្មី probe និង migrate session ផ្លូវច្រើនបច្ចុប្បន្ន។
