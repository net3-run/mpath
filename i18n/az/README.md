# Çoxyollu, çoxdaşıyıcılı transfer arxitekturası

`mpath` yüksək gecikmə, ciddi paket itkisi və zəif hesablama qüvvəsinə malik platformalararası düyünlərə yönəlmiş müstəqil çoxyollu transfer protokol yığınadır; `hio`-nun tamamlanma/hazırlıq bərabərləşdirilmiş asinxron sürücüsü və sıfır kopyalamə buffer havuzundan istifadə edərək idarəetmə qatı qoşulmasını, NAT keçid dekapinqini, çoxdaşıyıcılı göndəriş/qəbulu və axına görə qıfıllanma idarəetməsini qoşulmağa uyğun paket (crate) ailəsinə parçalar.

## Modullar sərhədi və asılılıq topologiyası

```mermaid
flowchart TD
  App["Yuxarı səviyyə tətbiqi və ya virtual şəbəkə"] --> Boot["mpath-boot (İki stek 4 kanal dekapinq, STUN, TCP eyni vaxtda açıq və yenidən istifadə idarəetməsi)"]
  Msync["msync (Çoxyollu inkremental sinxronizasiya mühərriki və əmrlər satırı)"] --> Boot
  Bbb["bbb (Platformalararası çoxyollu zəif şəbəkə terminalı, lokal proqnoz və sezgisiz yenidən qoşulma)"] --> Boot
  Bbb --> BbbTerm["bbb-term (Təmiz durum maşını VT təhlili, fərq sinxronizasiyası və lokal proqnoz)"]
  Boot --> Hio["mpath-hio (hio sıfır kopyalamə işləmə mühiti, UDP/TCP daşıyıcı və yığın qatı)"]
  Boot --> Obfs["mpath-obfs (ihash əsaslı axın qarışdırması və O(1) sessiya demultipleksasiyası)"]
  Boot --> Punch["mpath-punch (İki stek dekapinq strategiyası, DualStackProfile və kordinator)"]
  Boot --> PubIp["mpath-pubip (İki stek ictimai şəbəkə aşkarlanması, BT IPv6 DHT və şəbəkə dinləməsi)"]
  Boot --> Ssh["mpath-ssh (Doğma hio SSHv2 idarəetmə kanalı)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (Çoxmənbəli DoH təhlili və zəhərlənməyə qarşı filtrləmə)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (I/O-sans çoxyollu durum maşını)"]
  Hio --> Ctl["mpath-ctl (İdarəetmə bootstrapping və bərabərləşdirilmiş siqnalvermə)"]
  Hio --> Punch
  Hio --> Link["mpath-link (Kanal ünvanı və AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion və çoxstrategiyalı statik enum)"]

  Sim["mpath-sim (publish=false diskret şəbəkə modeli və yenidən istifadə reləsi)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## İdarəetmə qatı koordinasiyası və dekapinq axını

`mpath-ctl` yalnız `mpath-codec` və `thiserror`-a asılıdır; NAT təsnifatı, dekapinq strategiyası və ya məlumat qatı ilə əlaqəli deyil. Müxtəlif siqnal növləri bərabərləşdirilmiş mesaj məzmunu `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` vasitəsilə ayrılan marşrutlaşdırma fəzasında ötürülür:

- `0x0000..=0x00FF`: Sessiya təşəkkülü və çoxyollu meta məlumat müzakirəsi
- `0x0100..=0x01FF`: Dekapinq qabiliyyət portreti mübadiləsi və iki tərəfli toqquşma qarşısını alma koordinasiyası
- `0x0200..=0x02FF`: Cone UDP çoxportlu əlaqəli dekapinq siqnalverməsi
- `0x0300..=0x03FF`: Simmetrik NAT port proqnozu və frekans taraması dekapinq siqnalverməsi
- `0x0400..=0x04FF`: TCP eyni vaxtda açma koordinasiya siqnalverməsi
- `0x8000..=0xFFFF`: Yuxarı səviyyə biznes üçün tənzimlənə bilən idarəetmə genişləndirməsi

```mermaid
sequenceDiagram
  participant A as Düyün A (mpath-hio / model)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Düyün B

  A->>Ctl: İdarəetmə kanalını qurma (SSH stdio / relə / birbaşa)
  Ctl-->>B: İstiqrarlı iki istiqamətli idarəetmə kanalı qurmaq
  Note over A,B: Zəmanət edən yol hazır, RelayLink vasitəsilə gözləməsiz sessiya yaradıla bilər

  par Birinci mərhələ: Portret mübadiləsi və rol qərarı (0x0100)
    A->>B: PunchProfile (NatType, namizəd ünvanlar, local_nonce)
    B->>A: PunchProfile (NatType, namizəd ünvanlar, remote_nonce)
  end
  Note over A,B: Hər iki tərəf eyni vaxtda dekapinq başladanda local_nonce > remote_nonce əsaslı hal-əhvalsız toqquşma qarşısını alma

  alt Birbaşa qoşulma şərtləri ödəndikdə
    Note over A,B: 9x9 NAT matrisinə əsasən strategiyanın seçimi (0x0200 Cone / 0x0300 Sim / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate əlaqəli zamanlaşdırılmış siqnalvermə
    B-->>A: PunchStrategy::respond cavab vermək və lokal soketi bağlamaq
    A<-->B: Eyni sapla paralel aşkarlama və PunchPacket yoxlaması
    Note over A,B: Sıfır fd dəyişdirilməsi ilə Vec<PunchedPath> mpath-core çoxyollu birləşməsinə ötürülür
  else Simmetrik divar blokajı və ya yol vaxt limiti ilə geri çəkilmə
    Note over A,B: Geri çəkilmə və qara siyahı müdafiəsinə keçid, RelayLink ehtiyat yolu qorunur
  end
```

## Asinxron və sıfır kopyalamə dizaynı

- Tamamlanma əsaslı mülkiyyət ötürmə: `AsyncLink<B: OwnedBuf>` `send_to(dst, buf)` və `recv_from(buf)` vasitəsilə buffer mülkiyyətini ilkin yol ilə qaytarır; `SlabPage` və `LocalSlabPool` ilə sabit halda sıfır yığın təyinatı əldə edilir, Linux-da `UDP_SEGMENT` toplu göndəriş avtomatik aktivləşir, Windows və macOS-da təksemsiz işləyir.
- İdarəetmə qatı ilə məlumat qatının ayrılması: `ControlBootstrap` və `ControlChannel` yalnız ilkin siqnal qoşulması və əlaqəsiz mesaj paylanması üçün məsuliyyət daşıyır; SSH stdio, relə, tənzimlənə bilən transfer və ya birbaşa qoşulma idarəetməsinə uyğunlaşdırılır.
- Simmetrik qoşulmağa uyğun dekapinq: `PunchStrategy<B, H>` aktiv tərəf `initiate` və pasiv tərəf `respond` üsullarını bərabərləşdirilmiş şəkildə qablaşdırır; Cone, Sim (EasyTier 84/25 socket massivləri və tam dövrlü LCG port püskürdilməsi daxil) və TCP eyni vaxtda açıq strategiyaları `mpath-punch`-a inteqrasiya edilmişdir; `DualStackProfile` eyni vaxtda ictimai IPv4, ictimai IPv6, örtük şəbəkə/internal IPv4 (Tailscale / LAN) və örtük şəbəkə IPv6 kimi dörd müstəqil kanalda paralel yarışır; birinci hit sessiya qurur, qalan kanallar `HioMpPathAdder` vasitəsilə onlayn dinamik birləşdirmədən istifadə edir; yol MTU-si IPv4 `1340->1472 B` və IPv6/örtük şəbəkə `1200->1452 B` ailəsi ilə fərqləndirilən aşkarlama aparılır, `dont_frag_ok` müdafiəsi, `EMSGSIZE` sıfır RTT daraldılan yuxarı sərhəd və qarışıq axın siyahı deteksiyası ehtiyacına görə aşağı səviyyəyə düşmə və yenidən aşkarlama qurulur.
- Asinxron, bloksuz çoxyollu və axına görə qıfıllanma planlaşdırması: Hər zədəli yol müstəqil TX tapşırığı ilə asinxron boşaldılır, tənbi yavaş yolun qıfıllanması aradan qaldırılır; `StreamClass` yüksək ötürmə qabiliyyəti və VOD axınları üçün `Highspeed`-i (gecikmə gradienti və təsadüfi paket itkisindən ayrılması, trTCM limitli adaptiv açma yenidən aşkarlaması), fon sinxronizasiya axınları üçün `Smooth`-u təyin edir, ECF/BLEST müxtəlif RTT planlaşdırması ilə ictimai şəbəkə ilə aşağı gecikmə tunellərinin qarışmasından yaranan yenidən düzülmə bloklanması qarşısını alır; `RELIABLE_STREAM` elan edilmiş TCP alt-yolları paket səviyyəli təkrar ötürmə və ikincil qıfıllanma idarəetməsini atlayır.

## Şəbəkə modeli seçimi və daxili çərçivə

Rust-da yaygın şəbəkə model təkliflərinin müqayisəsi aşağıdakı kimədir:

| Təklif                   | İşləmə mexanizmi                                                        | Tətbiq səviyyəsi                                    | `hio` və transfer durum maşını ilə uyğunluq                                                                                                                          |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Dəqiq virtual saat və birləşdirilə bilən növbələr                       | UDP / QUIC protokol yığını                          | Konsepti ən yaxın, lakin `AsyncLink<OwnedBuf>` və çoxyollu NAT matrisi üçün doğma uyğunlaşma yoxdur                                                                  |
| `turmoil`                | `tokio::net`-ə gecikmə və paket itkisi injeksiyası                      | Tokio daşınar xidmətləri                            | `tokio`-yə bağlıdır, I/O-sans və `hio` üçün uyğun deyil                                                                                                              |
| `madsim`                 | Tokio işləmə mühitini əvəz edərək saatı və təsadüfi mənbəni ələ keçirir | Tokio klaster dəqiq testləri                        | `tokio`-yə güclü bağlıdır, ciddi işləmə mühiti asılılığı yaradır                                                                                                     |
| `Linkem`                 | Linux `netns` və kernel `netem` virtual NIC                             | Linux real binar qarabəhs stress testi              | Linux root hüquqlarından asılıdır, macOS-da lokal millisaniyə səviyyəsində təkrarlamaq mümkün deyil                                                                  |
| [mpath-sim](./mpath-sim) | Dəqiq diskret hadisə saatı, `LinkProfile` və 9 hallı virtual NAT        | Protokol kerneli, dekapinq maşını və `hio` sürücüsü | Sıfır xarici işləmə mühiti asılılığı; 10s-ə qədər millisaniyə səviyyəsində geniş şəbəkə paket itkisi, ISP token bucket limitli və NAT dekapinq təkrarlanması dəstəyi |

Model paketi `Cargo.toml`-də `publish = false` olaraq qurulur; problemlər əvvəlcə [mpath-sim](./mpath-sim)-də offlayn şəkildə təkrarlanır və düzəldilir, sonra isə çoxdüyunlu ictimai şəbəkə testi aparılır.

## Modul siyahısı

İş sahəsi 17 yüksək uyğunluqlu paketdən ibarətdir; tam sıfır `Arc` / `Mutex` / atom dəyişən və tam `ihash` statik qapısı aktivdir:

### Əsas interfeys və protokol qatı

- [mpath-codec](./mpath-codec): Binari kodlaşdırma/dekodlaşdırma modulu; `Reader`, `Writer`, `Encode` və `Decode` təyin edir.
- [mpath-link](./mpath-link): İşləmə mühiti ilə əlaqəsiz kanal ünvanı və qabiliyyət bit modeli; sıfır kopyalamə asinxron `AsyncLink<B: OwnedBuf>` təyin edir.
- [mpath-ctl](./mpath-ctl): Ayrıla bilən idarəetmə qatı qoşulma və siqnalvermə kanalı abstraksiyası; `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` və sahəyə ayrılmış `ControlMsg` təyin edir.
- [mpath-doh](./mpath-doh): `hio` əsaslı çoxmənbəli RFC 8484 DoH təhlilçisi; daxili və xarici yönləndirici IP ağ siyahısı, hedcinq yarışı və zəhərlənmədən müdafiə filteri daxildir.
- [mpath-nat](./mpath-nat): 9 hallı `NatType` modeli, RFC 5389 STUN kodlaşdırma/dekodlaşdırma, `NatClassifier` və NAT-PMP (RFC 6886) / PCP (RFC 6887) hal-əhvalsız kodlaşdırma/dekodlaşdırma.
- [mpath-pubip](./mpath-pubip): İki stek ictimai IPv4 / IPv6 aşkarlanması, örtük şəbəkə (Tailscale/WireGuard) ünvan ayırdedici çıxarılması, BT IPv6 Mainline DHT (BEP 32 / BEP 42) və universitet aynası soyuq start, platformalararası bağlantı itkisi hadisə dinləməsi və çərçivəarası SPSC kəşfi.
- [mpath-obfs](./mpath-obfs): Çox sürətli `ihash` qarışdırma başlığı (20 bayt) və tək keçid donanım `AES-128/256-GCM` / `AEGIS-128L` AEAD (32 bayt) dəstəyi; `O(1)` sessiya demultipleksasiyası və `2048` bitlik sürüşən pəncərə yenidən oynatma qarşısını alması ilə birlikdə.

### Qıfıllanma idarəetməsi, kernel, dekapinq və işləmə mühiti qatı

- [mpath-cc](./mpath-cc): Çoxstrategiyalı statik enum qıfıllanma idarəetmə mühərriki (`Congestion` ümumi `CoreState`-ni yüksəldir; `Highspeed`, `Smooth`, `Balanced`, `Fixed` strategiyalarını və isti keçidi əhatə edir).
- [mpath-core](./mpath-core): Təmiz I/O-sans çoxyollu ARQ durum maşını; müstəqil paket nömrəsi fəzası, `FlightRing` sabit uzunluqlu halqəvi yoldakı izləmə, sürüşən bitmap `RecvBitmap`, yolboyu 64-bit `SNACK`, `ACK_FREQUENCY` tezlik azaldılması, `SkipSeq` pensiyaya çıxarma, `RELIABLE_STREAM` bypass, mikro-redundant son paket klonu və `on_datagram_bytes` sıfır kopyalamə qəbul yolu təklif edir.
- [mpath-punch](./mpath-punch): İki stek paralel dekapinq koordinasiyası və çoxstrategiyalı tətbiq; daxili `DualStackProfile`, `PunchCoordinator` və Cone UDP (`0x0200`), simmetrik NAT proqnoz frekans taraması (`0x0300`), TCP eyni vaxtda açıq (`0x0400`) strategiyaları.
- [mpath-hio](./mpath-hio): `hio` əsaslı tək çərçivəli sıfır kopyalamə asinxron işləmə mühiti və transfer daşıyıcısı; `SlabPage`, `LocalSlabPool`, toplu göndəriş/qəbul və `UDP_SEGMENT` / `ECN_ECT0` offload, 4 səviyyəli bitmap `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` dinamik isti yol əlavəsi, ölü yol slotlarının geri qaytarılması və `MpShardHandle` təklif edir.
- [mpath-boot](./mpath-boot): Yenidən istifadə edilə bilən iki stek 4 kanal dekapinq, UDP yarış, TCP eyni vaxtda açıq, isti birləşmə və rovinq idarəetmə qatı; `msync` və `bbb` kimi yuxarı səviyyə alətlərinin birbaşa qoşulması üçün.
- [mpath-ssh](./mpath-ssh): `hio` əsaslı doğma tətbiq edilmiş asinxron SSHv2 idarəetmə qatı kanalı; xarici `ssh` prosesinin törədilməsindən asılı olmadan standart axın vasitəsilə `ControlMsg` ötürür.

### Tətbiq terminalı, sinxronizasiya mühərriki və model paketi

- [bbb-term](./bbb-term): İşləmə mühiti asılılığı olmayan terminal durum maşını (VT təhlilçisi, Screen şəbəkə fərq hesablanması, ANSI inkremental renderinq və lokal spekulyativ echo mühərriki).
- [bbb](./bbb): Platformalararası çoxyollu zəif şəbəkə interaktiv terminalı və tək sətir əmr icra aləti; `mpath-boot` tam kanal dekapinqi, `bbb-term` proqnoz echo və təksemsiz avto yenidən qoşulma ilə birləşdirilmiş.
- [msync](./msync): FastCDC parçalama, diapazon xülasəsi müqayisəsi, sıfır RTT inkremental birbaşa ötürmə, `Rc<[ChunkMeta]>` və çərçivə başına SPSC `ComputePool`, adaptiv `zstd` şeffaf ötürmə, SSH idarəetmə bootstrapping, əməliyyat sistemi təsadüfi sabit çoxportlu havuz və ayrılmış UDP/TCP paralellik əsaslanan çoxyollu yüksək sürətli inkremental sinxronizasiya mühərriki.
- [mpath-sim](./mpath-sim): Dəqiq diskret hadisə şəbəkə modeli, ISP token bucket limitli, `ChannelData` yenidən istifadə reləsi `RelayLink`, 9 hallı virtual NAT və sonu-sona xəta injeksiyası və NAT dekapinq test paketi (`publish = false`).
