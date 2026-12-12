# Ikki stekli umumiy internet manzillari va tarmoq topologiyasini aniqlash

`mpath-pubip` ko'p yo'nalishli NAT orqali o'tish uchun asinkron ikki stekli umumiy internet IPv4 / IPv6 manzillarini aniqlash, ko'p manbli STUN xatti-harakatlarini tasniflash, BitTorrent IPv6 Mainline DHT sovuq ishga tushirish va platformalararo uzilishdan keyin qayta ulanishni kuzatish imkonini beradi.

U jismoniy tarmoq interfeysi umumiy internet manzillari, qoplama tarmog' virtual manzillari va mahalliy tarmoq xususiy manzillarini bir-biridan ajratadi: umumiy internet manzillarini aniqlash turli ASNlarga mansub bir nechta provayder tomonidan kvorum asosida konsensus ovoz berish orqali amalga oshiriladi, bu esa bitta tugun soxtalashtirishiga yo'l qo'ymaydi; qoplama tarmoq Tailscale / WireGuard / ZeroTier'ni avtomatik aniqlaydi hamda `docker`, `clash` va `198.18.0.0/15` manzillarni chiqarib tashlaydi.

## Ishlatish va interfeyslar

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Fonda umumiy internet manzillari va tizim tarmoq o'zgarishlarini kuzatish xizmatini ishga tushirish
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Dastlabki ikki stekli STUN va BT DHT aniqlashida kvorum konsensusiga erishilishini kutish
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

`hio` voqealar siklida ishlaydigan ikki stekli aniqlash va faollikni saqlash xizmati:

- IPv4 va IPv6 alohida-alohida parallel ravishda aniqlanadi, bitta stek ishlatib bo'lmay qolsa, ikkinchisiga to'siq bo'lmaydi;
- EWMA RTT va eksponensial sovishga asoslangan qarshi poyga mexanizmi provayderlar guruhlariga ko'ra ovoz beradi (`ConsensusTally`);
- `PlatformNetMonitor` (Linux `AF_NETLINK`, macOS `PF_ROUTE` va platformalararo polling zaxira rejimi) integratsiyasi tarmoq interfeysi yoki yo'nalish o'zgarganidan keyin debyuns oynasidan so'ng yangilanishni ishga tushiradi.

### `DhtProber` va aks-sado sovuq ishga tushirish

[mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) orqali avval Alibaba, Tencent va boshqa DoH xizmatlaridagi BitTorrent ildiz tugunlarining AAAA yozuvlari so'raladi, shuningdek, `"want": ["n4", "n6"]` belgisini o'z ichiga olgan BEP 32 / BEP 42 so'rovlar yuboriladi. Zarur bo'lsa, Tsinghua TUNA va Xitoy Fanlar akademiyasi aks-sadolaridan Ubuntu rasmiy `.torrent` fayllari olinadi, IPv6 Tracker va BT `PORT` xabarlari orqali mahalliy, kechikishi past DHT tarmog'i sovuq ishga tushiriladi.

### Snapshtlarni o'qish va yadro o'rtasida nusxalash

`current` ulanish-yo'l-yo'lakka xos, nol ajratishli eng so'nggi snapshtni o'qish imkonini beradi.

`replica_channel()` SPSC kanalini yaratadi; `add_replica_tx(tx)` yuboruvchini xizmatga ulaydi va joriy snapshtning bir nusxasini darhol yuboradi. `spawn_replica_listener(rx)` ishchi yadroda aks-sado kuzatuvchisini ishga tushiradi, umumiy internet tugunlarini o'zaro istisno kilitsi yoki atomik o'zgaruvchilarsiz ulashish imkonini beradi.

`trigger_refresh()` fondagi xizmatdan aniqlashni darhol boshlashni so'raydi.

## Xususiyatlar yorug'ligi

Standart ravishda og'ir bog'liqliklar yoqilmaydi, shu sababli `bbb` va asosiy `msync` TLSsiz hajmini saqlab qoladi:

- `doh`: RFC 8484 DoH tahlili, [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) va `hio` ning TLS/so'rov steklarini jalb qiladi;
- `dht`: BitTorrent Mainline DHT kodlash-dekodlash, `doh` bilan birgalikda onlayn aniqlash imkonini beradi;
- `mirror`: IPv6 DHT aks-sadosini sovuq ishga tushirish, `doh` va `dht` xususiyatlarini o'z ichiga oladi;
- `netmon`: Linux `AF_NETLINK` / macOS `PF_ROUTE` orqali tarmoq voqealarini asl holatda kuzatish, yoqilmaganda polling zaxira rejimiga o'tadi;
- `full`: Yuqoridagilarning barchasi.

STUN aks-sadolari, mahalliy tarmoq kartalarini skanerlash, konsensus asosida ovoz berish va konfiguratsiya turlari doimo mavjud.
