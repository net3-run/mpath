# Koʻp yoʻl koʻp tashuvchi transfer arxitekturasi

`mpath` — yuqori kechikish, yuqori paket yoʻqotish va past hisoblash quvvatiga ega xarita-platforma tugunlarga moʻljallangan mustaqil koʻp yoʻl transfer protokoli toʻpi; `hio` yakunlash/tayyorlik birlashtirilgan asinxron yurituvchisi va nol kopya bufer havuzidan foydalanadi; boshqaruv qatlami ulanishini, NAT kesib oʻtish teshiklarini, koʻp tashuvchi yuborish-qabul qilishni va oqim boʻyicha tutilish boshqaruvini pishiq `crate` oilasiga ajratadi.

## Modul chegaralari va bogʻliqlik topologiyasi

```mermaid
flowchart TD
  App["Yuqori qoʻllanma yoki virtual tarmoq"] --> Boot["mpath-boot (Ikki stekli 4 kanal teshik ochish, STUN, TCP bir vaqtda ochish va takrorlash yoʻnaltirishi)"]
  Msync["msync (Koʻp yoʻl inkremental sinxronlash dvigateli va buyruq qatori)"] --> Boot
  Bbb["bbb (Xarita-platforma koʻp yoʻl zaif tarmoq terminali, mahalliy prognoz va sezimsiz qayta ulanish)"] --> Boot
  Bbb --> BbbTerm["bbb-term (Toza holat mashinasi VT tahlili, farq sinxronlash va mahalliy prognoz)"]
  Boot --> Hio["mpath-hio (hio nol kopya runtime, UDP/TCP tashuvchisi va yigʻish qatlami)"]
  Boot --> Obfs["mpath-obfs (ihash asosidagi oqim chalkalash va O(1) sessiya demultipleksatsiyasi)"]
  Boot --> Punch["mpath-punch (Ikki stekli teshik ochish strategiyasi, DualStackProfile va kordinator)"]
  Boot --> PubIp["mpath-pubip (Ikki stekli umumiy tarmoq kuzatuvi, BT IPv6 DHT va tarmoq kuzatuvchisi)"]
  Boot --> Ssh["mpath-ssh (Tugʻma hio SSHv2 boshqaruv kanali)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (Koʻp manba DoH tahlili va zaharlanishdan himoya filtratsiyasi)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O koʻp yoʻl holat mashinasi)"]
  Hio --> Ctl["mpath-ctl (Boshqaruv yoʻnaltirishi va birlashtirilgan signalizatsiya)"]
  Hio --> Punch
  Hio --> Link["mpath-link (Kanal manzili va AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Tutilish va koʻp strategiyali statik enum)"]

  Sim["mpath-sim (publish=false diskret tarmoq simulyatsiyasi va takrorlash relay)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Boshqaruv qatlami kordinatsiyasi va teshik ochish jarayoni

`mpath-ctl` faqat `mpath-codec` va `thiserror` ga bogʻliq, NAT klassifikatsiyasi, teshik ochish strategiyasi yoki maʼlumotlar qatlami bilan bogʻlanmaydi. Har xil signalizatsiya birlashtirilgan xabar konvolopi `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` orqali yoʻnalishlar fazosini ajratadi:

- `0x0000..=0x00FF`: Sessiya tashlashi va koʻp yoʻl metamaʼlumot kelishuvi
- `0x0100..=0x01FF`: Teshik ochish imkoniyati profili almashinuvi va ikki tomon toʻqnashuvni oldini olish kordinatsiyasi
- `0x0200..=0x02FF`: Cone UDP koʻp port birgalikda teshik ochish signalizatsiyasi
- `0x0300..=0x03FF`: Simmetrik NAT port prognozi va chastota chiziq teshik ochish signalizatsiyasi
- `0x0400..=0x04FF`: TCP bir vaqtda ochish kordinatsiya signalizatsiyasi
- `0x8000..=0xFFFF`: Yuqori biznes moslashtirilgan boshqaruv kengaytmasi

```mermaid
sequenceDiagram
  participant A as Tugun A (mpath-hio / simulyatsiya)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Tugun B

  A->>Ctl: Boshqaruv kanalini oʻrnatish (SSH stdio / relay / toʻgʻridan-toʻgʻri)
  Ctl-->>B: Ikkitalovli ishonchli boshqaruv kanalini oʻrnatish
  Note over A,B: Zaxira yoʻl tayyor, RelayLink orqali nol kutilishda sessiya oʻrnatish mumkin

  par Bosqich 1: Profil almashinuvi va rol belgilash (0x0100)
    A->>B: PunchProfile (NatType, nomzod manzil, local_nonce)
    B->>A: PunchProfile (NatType, nomzod manzil, remote_nonce)
  end
  Note over A,B: Ikki tomon bir vaqtda teshik ochishni boshlaganda local_nonce > remote_nonce boʻyicha holatsiz toʻqnashuv hal qiladi

  alt Toʻgʻridan-toʻgʻri ulanish shartlari bajarilgan
    Note over A,B: 9x9 NAT matritsasi boʻyicha strategiya tanlash (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate birgalikda taymer signalizatsiyasi
    B-->>A: PunchStrategy::respond javob va mahalliy soketni bogʻlash
    A<-->B: Bir qoʻl konkurent kuzatish va PunchPacket tekshiruvi
    Note over A,B: Nol fd almashtirish orqali Vec<PunchedPath> ni mpath-core koʻp yoʻl yigʻindisiga topshirish
  else Simmetrik devor blokirovkasi yoki yoʻl vaqt oʻtishi boʻyicha chekinish
    Note over A,B: Chekinish va qora roʻyxat himoyasiga oʻtish, RelayLink zaxira yoʻlini saqlab qolish
  end
```

## Asinxron va nol kopya dizayni

- Yakunlash mulkiyati uzatish: `AsyncLink<B: OwnedBuf>` `send_to(dst, buf)` va `recv_from(buf)` orqali bufer mulkiyati qaytarib olinadi, `SlabPage` va `LocalSlabPool` yordamida barqaror nol yadrolarda taqsimot amalga oshiriladi, Linux'da `UDP_SEGMENT` optomal yuborish avtomatik faollashtiriladi, Windows va macOS'da mulays ishlaydi.
- Boshqaruv va maʼlumotlar qatlamlari ajratilgan: `ControlBootstrap` va `ControlChannel` faqat boshlangʻich signalizatsiya ulanishini va aloqa boʻlmagan xabar tarqatishini taʼminlaydi, SSH stdio, relay, moslashtirilgan transfer yoki toʻgʻridan-toʻgʻri yoʻnaltirishga moslashadi.
- Simmetrik pishiq teshik ochish: `PunchStrategy<B, H>` faol tomon `initiate` va passiv tomon `respond` ni birlashtiradi, Cone, Sym (EasyTier 84/25 soket massivi va toʻliq davr LCG port chiqarish) va TCP bir vaqtda ochish strategiyalari hammasi `mpath-punch` ga jamlanadi; `DualStackProfile` umumiy tarmoq IPv4, umumiy tarmoq IPv6, overlay/ichki tarmoq IPv4 (Tailscale / LAN) va overlay IPv6 toʻrtta mustaqil kanalni bir vaqtda raqobatlashtiradi, birinchi mos keluvchi kanal sessiyani oʻrnatadi, qolgan kanallar `HioMpPathAdder` orqali onlayn issiq yigʻish orqali qoʻshiladi; yoʻl MTU IPv4 `1340->1472 B` va IPv6/overlay `1200->1452 B` oilasi boʻyicha farqlangan kuzatuvdan foydalanadi, `dont_frag_ok` himoyasi, `EMSGSIZE` nol RTT qisqartirish yuqori chegarasi va aralash oqim qora chuqurlik kuzatuviga mos ravishda pasaytirib qayta kuzatadi.
- Asinxron, bloklanmagan koʻp yoʻl va oqim boʻyicha tutilish jadvali: har bir bloklovchi yoʻl mustaqil TX vazifasi asinxron boʻshatiladi, sekin yoʻl old qismini bloklash yoʻqotiladi; `StreamClass` yuqori oqim va video oqimlar uchun `Highspeed` (kechikish gradienti va tasodifiy paket yoʻqotishdan ajratilgan, trTCM cheklovi moslashuvchan chiqarish), fon sinxronlash oqimlari uchun `Smooth` belgilanadi, hamda ECF/BLEST geterogen RTT jadvali umumiy tarmoq va past kechikish tunnellari aralash ishlashida qayta tartiblash blokinlashini oldini olish uchun ishlatiladi; `RELIABLE_STREAM` eʼlon qilingan TCP boʻlim yoʻllari paket qayta yuborish va ikkinchi tutilish boshqaruvini oʻtkazib yuboradi.

## Tarmoq simulyatsiyasi tanlovi va ichki ramka

Rust'da keng tarqalgan tarmoq simulyatsiyasi yechimlarini taqqoslash quyidagicha:

| Yechim                   | Ishlash mexanizmi                                                 | Qoʻllash qatlami                                           | `hio` va transfer holat mashinasi mosligi                                                                                                                                     |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Aniq virtual soat va birlashtiruvchi navbathavi                   | UDP / QUIC protokol toʻpi                                  | Gʻoya eng yaqin, lekin `AsyncLink<OwnedBuf>` va koʻp yoʻl NAT matritsasi uchun tugʻma moslashmaydi                                                                            |
| `turmoil`                | `tokio::net` ni toʻsib kechikish va paket yoʻqotishni kiritadi    | Tokio taqsimotlangan xizmatlar                             | `tokio` ga bogʻlangan, sans-I/O va `hio` ga qoʻllanilmaydi                                                                                                                    |
| `madsim`                 | Tokio runtime'ni almashtirib soat va tasodifiy manbani oʻzlashadi | Tokio klaster aniq testlari                                | `tokio` ga kuchli bogʻlangan, ogʻir runtime bogʻliqligini kiritadi                                                                                                            |
| `Linkem`                 | Linux `netns` va yadro `netem` virtual karta                      | Linux haqiqiy binary qora quti yuk testi                   | Linux root huquqiga bogʻliq, macOS'da mahalliy millisekund darajasida qayta ishlab boʻlmaydi                                                                                  |
| [mpath-sim](./mpath-sim) | Aniq diskret hodisa soati, `LinkProfile` va 9 holatli virtual NAT | Protokol yadrosi, teshik ochish qurili va `hio` yurituvchi | Nul tashqi runtime bogʻliqligi, 10s ichida millisekund darajasida umum tarmoq paket yoʻqotish, ISP token bucket chastota cheklash va NAT teshik ochishni qayta ishlab chiqadi |

Simulyatsiya paketi `Cargo.toml` da `publish = false` oʻrnatilgan, muammolar avval [mpath-sim](./mpath-sim) da oflayn qayta ishlab tutilish va tuzatish orqali hal qilinadi, soʻngra koʻp tugunli umumiy tarmoqda amaliy tekshiriladi.

## Modul roʻyxati

Ish maydoni 17 ta yuqori yopishma paketdan iborat, toʻliq nol `Arc` / `Mutex` / atom oʻzgaruvchilar va toʻliq `ihash` statik darvoza faollashtirilgan:

### Asosiy interfeyslar va protokol qatlami

- [mpath-codec](./mpath-codec): Ikkinarilik kodlash-dekodlash kodlagichi, `Reader`, `Writer`, `Encode` va `Decode` ni taʼriflaydi.
- [mpath-link](./mpath-link): Runtime bilan bogʻlanmagan kanal manzili va qobiliyat bitlari modeli, nol kopya asinxron `AsyncLink<B: OwnedBuf>` ni taʼriflaydi.
- [mpath-ctl](./mpath-ctl): Boshqaruv qatlami ulanish va signalizatsiya kanali abstraksiyasi, alohida sohali `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` va sohaga ajratilgan `ControlMsg` ni taʼriflaydi.
- [mpath-doh](./mpath-doh): `hio` asosidagi koʻp manba RFC 8484 DoH tahlilchisi, ichki va tashqi yoʻnaltirish IP oq roʻyxati, hedj raqobat va zaharlanish filtratsiyasini oʻz ichiga oladi.
- [mpath-nat](./mpath-nat): 9 holatli `NatType` modeli, RFC 5389 STUN kodlash-dekodlash, `NatClassifier` va NAT-PMP (RFC 6886) / PCP (RFC 6887) holatsiz kodlash-dekodlash.
- [mpath-pubip](./mpath-pubip): Ikki stekli umumiy tarmoq IPv4 / IPv6 kuzatuvi, overlay tarmoq (Tailscale/WireGuard) manzil alohida yoʻl ajratib olish, BT IPv6 Mainline DHT (BEP 32 / BEP 42) va universitet aynali sovuq starti, xarita-platforma uzilish hodisani kuzatish va koʻp yadroli SPSC kesh.
- [mpath-obfs](./mpath-obfs): Tez `ihash` chalkalash sarlavhasi (20 bayt) va yagona oʻtishli qurilma `AES-128/256-GCM` / `AEGIS-128L` AEAD (32 bayt) ni qoʻllab-quvvatlaydi, `O(1)` sessiya demultipleksatsiyasi va `2048` bitli sirpanuvchi oynali qayta ishlatishdan himoyani biriktiradi.

### Tutilish boshqaruvi, yadro, teshik ochish va runtime qatlami

- [mpath-cc](./mpath-cc): Koʻp strategiyali statik enum tutilish boshqaruv dvigateli (`Congestion` umumiy `CoreState` ni oshiradi, `Highspeed`, `Smooth`, `Balanced`, `Fixed` strategiyalar va issiq almashtirishni oʻz ichiga oladi).
- [mpath-core](./mpath-core): Toza sans-I/O koʻp yoʻl ARQ holat mashinasi, mustaqil paket raqamlar fazosini, `FlightRing` oʻlchamli halqali yoʻlda boʻlish kuzatuvi, sirpanuvchi bitmap `RecvBitmap`, yoʻl orasidagi 64-bit `SNACK`, `ACK_FREQUENCY` chastota pasaytirish, `SkipSeq` pensiya, `RELIABLE_STREAM` tashlab oʻtish, mikro zaxira dumi paket klonlash va `on_datagram_bytes` nol kopya qabul qilish yoʻlini taʼminlaydi.
- [mpath-punch](./mpath-punch): Ikki stekli konkurent teshik ochish kordinatsiyasi va koʻp strategiyali amalga oshirish, ichki `DualStackProfile`, `PunchCoordinator` hamda Cone UDP (`0x0200`), simmetrik NAT prognoz chastota tahlili (`0x0300`), TCP bir vaqtda ochish (`0x0400`) strategiyalari mavjud.
- [mpath-hio](./mpath-hio): `hio` asosidagi yagona yadroli nol kopya asinxron runtime va transfer tashuvchisi, `SlabPage`, `LocalSlabPool`, optomal yuborish-qabul qilish va `UDP_SEGMENT` / `ECN_ECT0` yuklamani yengish, 4 darajali bitmap `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` dinamik issiq yoʻl qoʻshish va oʻlgan yoʻl slotlarni qayta ishlatish hamda `MpShardHandle` ni taʼminlaydi.
- [mpath-boot](./mpath-boot): Takrorlanchi ikki stekli 4 kanalli teshik ochish, UDP raqobat, TCP bir vaqtda ochish, issiq yigʻish va sayohat yoʻnaltirish qatlami, `msync` va `bbb` kabi yuqori qoʻllanmalar toʻgʻridan-toʻgʻri ulanishi uchun.
- [mpath-ssh](./mpath-ssh): `hio` asosidagi tugʻma asinxron SSHv2 boshqaruv qatlami kanali, tashqi `ssh` jarayonini tushirib yubormasdan standart oqim orqali `ControlMsg` ni yuboradi.

### Qoʻllanma terminali, sinxronlash dvigateli va simulyatsiya paketi

- [bbb-term](./bbb-term): Runtime bogʻliq boʻlmagan terminal holat mashinasi (VT tahlilchisi, Screen toʻri farqlarini hisoblash, ANSI inkremental render va mahalliy prognoz koʻrsatish dvigateli).
- [bbb](./bbb): Xarita-platforma koʻp yoʻl zaif tarmoq interfeys terminali va bir qatorli buyruq ishga tushiruvchi asbob, `mpath-boot` barcha kanalli teshik ochish, `bbb-term` prognoz koʻrsatish va mulays avtomatik qayta ulanishni birlashtiradi.
- [msync](./msync): FastCDC blok ajratish, diapazon xulosasi solishtirish, nol RTT inkremental toʻgʻridan-toʻgʻri yuborish, `Rc<[ChunkMeta]>` va yadro har biriga SPSC `ComputePool`, moslashuvchan `zstd` oʻtkazish, SSH boshqaruv yoʻnaltirish, operatsion tizim tasodifiy tashlab koʻp port havuzi va ajratilgan UDP/TCP konkurentsiya asosidagi koʻp yoʻl tezkor inkremental sinxronlash dvigateli.
- [mpath-sim](./mpath-sim): Aniq diskret hodisa tarmoq simulyatsiyasi, ISP token bucket chastota cheklash, `ChannelData` takrorlash relay `RelayLink`, 9 holatli virtual NAT va boshidan oxirigacha nosozlik kiritish hamda NAT teshik ochish test paketi (`publish = false`).
