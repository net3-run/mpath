# ການດັ່ນຫຼອຍສອງສະຕັກ ແລະ ການກະຕຸ້ນເສັ້ນທາງຫຼາຍທາງ

`mpath-boot` ແຍກຂະບວນການສ້າງການເຊື່ອມຕໍ່ຂອງແອັບພລິເຄຊັນເສັ້ນທາງຫຼາຍທາງອອກມາເປັນຊັ້ນກະຕຸ້ນແຍກໜ່າ: ການສະທ້ອນ STUN, ການດັ່ນຫຼອຍແບບພວກພາຣະລຸນ 4 ຊ່ອງທາງທັງໃນເຄເມນເທັດສາທາລະນະ ແລະ ເຄເມນເທັດປະກອບ/ພາຍໃນ, ການແຂ່ງຂັນ UDP, ການເປີດພ້ອມກັນ TCP ແລະ ການໂຣມຽງປ່ຽນປອຼດ້ານເມື່ອເຄເມນເທັດຕິ້ງຕັ້ງ, ສ່ວນປະໂຫຍດກັນລະຫວ່າງ [msync](https://atomgit.com/net3/mpath/tree/main/msync) ແລະ [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

ຊັ້ນລຸ່ມໃຊ້ [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ແລະ [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

ເຄື່ອງກູ້ຂໍຫັບຕັ້ງແບບພວກພາຣະລຸນຕາມ RFC 8305: ຫຼັງຈາກ UDP ດັ່ນຫຼອຍເລີ່ມຕົ້ນ 200 ms, ແຈງໂທຕົວທາງເລືອກ TCP ທັງໝົດພ້ອມກັນ, ຕົວທາງເລືອກໃດສຳເລັດກ່ອນຈະໄດ້ຮັບ; ຖ້າ UDP ຖືກຮັບກ່ຽງ, ບໍ່ຕ້ອງລໍຖ້າຖ້າທັງໝົດຊ່ວງດັ່ນຫຼອຍ. ໂປຣໄຟລ໌ຕົວທາງເລືອກຈະສວັກສອບອິນເຕີເຟສຂອງເຄື່ອງກ່ອນ, ຖ້າບໍ່ມີ IPv6 ເຄເມນເທັດສາທາລະນະ ຫຼື ULA, ຈະຂ້າມ v6 STUN.

## ການໃຊ້ ແລະ ອິນເຕີເຟສ

```rust
//! ສະແດງການສ້າງ view ປອຼດ້ານແບບສ່ວນປະໂຫຍດ, ໂປຣໄຟລ໌ຕົວທາງເລືອກສອງສະຕັກ ແລະ ຕົວຖ່າຍ plaintext/obfuscated.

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
    // ສະຫຼຸບປອຼດ້ານ UDP ຕາ 4 ທີ່ສ່ວນປະໂຫຍດກັນ ແລະ ປອຼດ້ານ TCP ຫຼັງ
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // ສ້າງໂປຣໄຟລ໌ຕົວທາງເລືອກດັ່ນຫຼອຍຕາມ IP ທີ່ເບື້ອງຕາຍເຫັນ, ແລະ ດຶ່ງອອກລາຍການ address UDP/TCP
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // ຕົວຖ່າຍ plaintext ຫຼື obfuscated ແບບບໍ່ຕ້ອງຕັ້ງຄ່າ, ສຳລັບເລືອກໃຊ້ໃນການສ້າງການເຊື່ອມຕໍ່ຕໍ່ໄປ
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### ຕົວຖ່າຍການຂົນສົ່ງ

- `PlainCarrier`: ໃຊ້ `HioLink` ຕົວຖ່າຍ UDP/TCP ແບບຂໍ້ຄວາມປົກກະຕິໂດຍກົງ.
- `ObfsCarrier`: ໃຊ້ `ObfsLink` ທັງແຕ່ລະຖ່າງລຸ່ມ UDP/TCP, ສະໜອງໃຫ້ແກ່ການແຍກ multiplexing ສ່ວນປະໂຫຍດປອຼດ້ານ.
- `AeadCarrier`: ຕົວຖ່າຍ AES-256-GCM ຕັ້ງທິດ, ການຕັ້ງແຜນ key ສອງຊຸດ ຂະຫຍາຍພຽງຄັ້ງດຽວ ແລະ ສ່ວນໃຫ້ທັງໝົດ socket ດັ່ນຫຼອຍຜ່ານ `Rc`.

### ເງົນປອຼດ້ານ ແລະ ໂປຣໄຟລ໌ຕົວທາງເລືອກ

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: ບາດປອຼດ້ານ v4/v6 ພວກພາຣະລຸນໃນເຄເມນເທັດສາທາລະນະ ແລະ ເຄເມນເທັດປະກອບ, ແລະ ເຮັດການສະທ້ອນ STUN ເຫັນ.
- `SharedBootPool`: ບັນທຶກການສະທ້ອນ STUN ຂອງ daemon, view ຮາງຂອງເຄື່ອງ local ແລະ ປອຼດ້ານຫຼັງ; `fetch_refresh` / `apply_refresh` ສະໜອງການລາຍງານພັນທະກາງໂດຍບໍ່ຕ້ອງ lock.
- ການແປງປອຼດ້ານ gateway: ເລີ່ມຕົ້ນສວັກສອບ gateway ດ້ວຍໆ, ຕາມ RFC 6886 NAT-PMP / RFC 6887 PCP ຮ້ອງຂໍ lease UDP/TCP, ພັນທະກາງຍືດຍອດຕາມໄລຍະ lease ແລະ ເລີ່ງເມື່ອ dispose. ແຕ່ລະຄັ້ງ request ມີ timeout ຕໍ່າ, ຖ້າບໍ່ມີ gateway ຫຼື CI environment ຈະບໍ່ຕັ້ງ lock.

### ການສ້າງການເຊື່ອມຕໍ່, ການໃຊ້ປຽບ ແລະ ການໂຣມຽງ

- `boot_client_p2p` / `boot_server_p2p`: ການສ້າງການເຊື່ອມຕໍ່ dual-stack ຈາກຈຸດໄປຈຸດສຳລັບ session ແປ, ແລະ ການດັ່ນຫຼອຍພັນທະກາງຮ້ອນ.
- `boot_mux_client` / `mux_daemon_spray`: ການສ້າງການເຊື່ອມຕໍ່ obfuscated ສຳລັບຫຼາຍ session ທີ່ປອຼດ້ານ daemon ສ່ວນປະໂຫຍດ, ການສີດປະສານກັນສຳລັບ symmetric NAT ແລະ ການເປີດພ້ອມກັນ TCP (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: ເມື່ອປ່ຽນເຄເມນເທັດ, ຕົກສອບໂດຍໃຊ້ປອຼດ້ານ UDP ໃໝ່ ແລະ ຍ້າຍ session ເສັ້ນທາງຫຼາຍທາງທີ່ມີຢູ່ແລ້ວ.
