# ການກວດຫາທີ່ຢູ່ສາທາລະນະແບບສະແຕັກຄູ່ ແລະ ໂທໂພໂລຢີເຄືອຂ່າຍ

`mpath-pubip` ສະໜອງການກວດຫາທີ່ຢູ່ສາທາລະນະ IPv4 / IPv6 ແບບສະແຕັກຄູ່ແບບອະສິນຄະໂນມ ສຳລັບການເຈາະ NAT ແບບຫຼາຍເສັ້ນທາງ, ການຈັດປະເພດພຶຕິກຳ STUN ຈາກຫຼາຍແຫຼ່ງ, ການເລີ່ມເຢັນຂອງ BitTorrent IPv6 Mainline DHT ແລະ ການຕິດຕາມການເຊື່ອມຕໍ່ຄືນໃໝ່ເມື່ອຂາດການເຊື່ອມຕໍ່ຂ້າມແພລດຟອມ.

ມັນແຍກທີ່ຢູ່ສາທາລະນະຂອງພອດເຄືອຂ່າຍທາງກາຍ, ທີ່ຢູ່ສຳຜັດຂອງເຄືອຂ່າຍຊັ້ນຄຸມ ແລະ ທີ່ຢູ່ສ່ວນຕົວພາຍໃນ LAN ອອກຈາກກັນ: ການຄົ້ນພົບທີ່ຢູ່ສາທາລະນະໄດ້ຮັບການໂຫວດໂດຍຜູ້ໃຫ້ບໍລິການຈາກ ASN ທີ່ແຕກຕ່າງກັນຫຼາຍແຫ່ງ ຕາມມະຕິຂອງຈຳນວນຜູ້ມີສິດໂຫວດ, ເພື່ອຫຼີກລ່ຽງການປອມແປງຈາກໂນດດຽວ; ເຄືອຂ່າຍຊັ້ນຄຸມຈະຮັບຮູ້ Tailscale / WireGuard / ZeroTier ໂດຍອັດຕະໂນມັດ ແລະ ຍົກເວັ້ນ `docker`, `clash` ແລະ `198.18.0.0/15`.

## ການນຳໃຊ້ ແລະ ສ່ວນຕໍ່ປະສານ

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // ເລີ່ມບໍລິການຕິດຕາມທີ່ຢູ່ສາທາລະນະ ແລະ ການປ່ຽນແປງເຄືອຂ່າຍຂອງລະບົບຢູ່ເບື້ອງຫຼັງ
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // ລໍຖ້າໃຫ້ການກວດຫາ STUN ແບບສະແຕັກຄູ່ ແລະ BT DHT ຄັ້ງທຳອິດບັນລຸມະຕິຂອງຈຳນວນຜູ້ມີສິດໂຫວດ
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

ບໍລິການກວດຫາ ແລະ ຮັກສາການເຊື່ອມຕໍ່ແບບສະແຕັກຄູ່ ທີ່ເຮັດວຽກຢູ່ໃນ event loop `hio`:

- IPv4 ແລະ IPv6 ກວດຫາໄປພ້ອມກັນແຕ່ລະສະແຕັກ, ເມື່ອສະແຕັກໜຶ່ງໃຊ້ບໍ່ໄດ້ກໍຈະບໍ່ສະກັດກັ້ນອີກສະແຕັກໜຶ່ງ;
- ຕົວແຂ່ງຄວາມໄວແບບຊົດເຊີຍຄວາມສ່ຽງ ທີ່ອີງໃສ່ EWMA RTT ແລະ ການເຢັນລົງແບບເລກກຳລັງ, ໂຫວດໂດຍຈັດໝູ່ຕາມຜູ້ໃຫ້ບໍລິການ (`ConsensusTally`);
- ຮວມ `PlatformNetMonitor` (Linux `AF_NETLINK`, macOS `PF_ROUTE` ແລະ ການສອບຖາມສຳຮອງຂ້າມແພລດຟອມ), ເມື່ອພອດເຄືອຂ່າຍ ຫຼື ເສັ້ນທາງປ່ຽນແປງ ຈະກະຕຸ້ນການໂຫຼດຂໍ້ມູນຄືນໃໝ່ຫຼັງຜ່ານໜ້າຕ່າງກັນສັ່ນ (debounce).

### `DhtProber` ແລະ ການເລີ່ມເຢັນຈາກ mirror

ຜ່ານ [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) ເພື່ອສອບຖາມບັນທຶກ AAAA ຂອງໂນດຮາກ BitTorrent ຈາກ DoH ຂອງ Alibaba, Tencent ແລະ ອື່ນໆ ກ່ອນ, ແລະ ສົ່ງຄຳຮ້ອງຂໍ BEP 32 / BEP 42 ທີ່ມີ `"want": ["n4", "n6"]`. ເມື່ອຈຳເປັນ ຈະດຶງໄຟລ໌ `.torrent` ທາງການຂອງ Ubuntu ຈາກ mirror TUNA ຂອງມະຫາວິທະຍາໄລຊິງຮວາ ແລະ mirror ຂອງມະຫາວິທະຍາໄລວິທະຍາສາດ ແລະ ເຕັກໂນໂລຊີຈີນ, ແລ້ວເລີ່ມເຢັນເຄືອຂ່າຍ DHT ຄວາມໜ່ວງຕ່ຳໃນທ້ອງຖິ່ນ ຜ່ານ IPv6 Tracker ແລະ ແພັກເກັດ `PORT` ຂອງ BT.

### ການອ່ານ snapshot ແລະ ການສຳເນົາຂ້າມ core

`current` ສະໜອງການອ່ານ snapshot ລ່າສຸດແບບ thread-local ແລະ zero-allocation。

`replica_channel()` ສ້າງຊ່ອງທາງ SPSC；`add_replica_tx(tx)` ເອົາ sender ຕິດເຂົ້າກັບ service ແລະ push snapshot ປັດຈຸບັນໜຶ່ງຊຸດໄປທັນທີ。`spawn_replica_listener(rx)` ເລີ່ມ mirror listener ເທິງ worker core ໂດຍບໍ່ຕ້ອງອາໄສ mutex ຫຼື atomic ກໍສາມາດແບ່ງປັນ public endpoint ໄດ້。

`trigger_refresh()` ຮ້ອງຂໍໃຫ້ background ເລີ່ມການ probe ໜຶ່ງຄັ້ງທັນທີ。

## ສະວິດ feature

ໂດຍຄ່າເລີ່ມຕົ້ນຈະບໍ່ເປີດໃຊ້ dependency ໜັກ, ດັ່ງນັ້ນ `bbb` ແລະ `msync` ຫຼັກຈຶ່ງຮັກສາຂະໜາດທີ່ບໍ່ມີ TLS：

- `doh`：ການແກ້ໄຂ DoH ຕາມ RFC 8484, ນຳເຂົ້າ [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) ແລະ TLS/request stack ຂອງ `hio`；
- `dht`：ການ encode/decode BitTorrent Mainline DHT, ເມື່ອໃຊ້ຄູ່ກັບ `doh` ກໍສາມາດ probe ແບບ online ໄດ້；
- `mirror`：ການ cold start ຂອງ mirror IPv6 DHT, ເຊິ່ງລວມ `doh` ແລະ `dht` ໄວ້ນຳ；
- `netmon`：ການຮັບຟັງ network event ແບບ native ຂອງ Linux `AF_NETLINK` / macOS `PF_ROUTE`, ເມື່ອບໍ່ເປີດໃຊ້ຈະຫັນໄປໃຊ້ polling；
- `full`：ທັງໝົດຂ້າງເທິງ。

STUN reflection, ການສະແກນ NIC ທ້ອງຖິ່ນ, ການໂຫວດ consensus ແລະ config type ມີໃຫ້ໃຊ້ສະເໝີ。
