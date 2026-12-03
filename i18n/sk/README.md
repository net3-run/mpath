# Architektúra viaccestného prenosu cez viaceré nosiče

`mpath` je samostatný protokolový zásobník viaccestného prenosu pre multiplatformové uzly s vysokou latenciou, vysokou stratovosťou paketov a obmedzeným výkonom. Využíva jednotné asynchrónne ovládanie `hio` na báze dokončenia/pripravenosti a fond vyrovnávacích pamätí bez kopírovania, čím oddeľuje nadviazanie spojení v riadiacej rovine, prebíjanie otvorov cez NAT, odosielanie a prijímanie cez viaceré nosiče a riadenie zahlcenia podľa tokov do rodiny zameniteľných crate-ov.

## Hranice modulov a topológia závislostí

```mermaid
flowchart TD
  App["Nadradená aplikácia alebo virtuálna sieť"] --> Boot["mpath-boot (prebíjanie otvorov cez 4 kanály duálneho zásobníka, STUN, súčasné otváranie TCP a zavádzanie multiplexovania)"]
  Msync["msync (engine viaccestnej inkrementálnej synchronizácie a príkazový riadok)"] --> Boot
  Bbb["bbb (multiplatformový viaccestný terminál pre slabé siete, lokálna predikcia a nepostrehnuteľné opätovné pripojenie)"] --> Boot
  Bbb --> BbbTerm["bbb-term (čisto stavový automat, parsovanie VT, diferenciálna synchronizácia a lokálna predikcia)"]
  Boot --> Hio["mpath-hio (runtime hio bez kopírovania, nosiče UDP/TCP a montážna vrstva)"]
  Boot --> Obfs["mpath-obfs (obfuskácia tokov na základe ihash a demultiplexovanie relácií O(1))"]
  Boot --> Punch["mpath-punch (stratégie prebíjania otvorov v duálnom zásobníku, DualStackProfile a koordinátor)"]
  Boot --> PubIp["mpath-pubip (zisťovanie verejných adries v duálnom zásobníku, BT IPv6 DHT a monitorovanie siete)"]
  Boot --> Ssh["mpath-ssh (natívny riadiaci kanál hio SSHv2)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (multizdrojové rozlíšenie DoH a filtrácia proti otráveniu)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (stavový automat viaccestného prenosu sans-I/O)"]
  Hio --> Ctl["mpath-ctl (zavádzanie riadenia a jednotná signalizácia)"]
  Hio --> Punch
  Hio --> Link["mpath-link (adresy liniek a AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion a statický výčet viacerých stratégií)"]

  Sim["mpath-sim (publish=false simulácia diskrétnych udalostí v sieti a multiplexovaný relay)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Koordinácia riadiacej vrstvy a postup prebíjania otvorov

`mpath-ctl` závisí iba od `mpath-codec` a `thiserror` a nie je viazaný na klasifikáciu NAT, stratégie prebíjania otvorov ani dátovú rovinu. Jednotlivé druhy signalizácie používajú jednotnú obálku správ `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` na oddelenie smerovacích priestorov:

- `0x0000..=0x00FF`: inicializácia relácie a vyjednávanie metadát viaccestného prenosu
- `0x0100..=0x01FF`: výmena profilov schopností prebíjania otvorov a koordinácia ochrany proti kolíziám na oboch stranách
- `0x0200..=0x02FF`: signalizácia koordinovaného prebíjania otvorov Cone UDP cez viaceré porty
- `0x0300..=0x03FF`: signalizácia predikcie portov symetrického NAT a prebíjania otvorov prehľadávaním frekvencií
- `0x0400..=0x04FF`: koordinačná signalizácia súčasného otvárania TCP
- `0x8000..=0xFFFF`: vlastné rozšírenia riadenia pre nadradené aplikácie

```mermaid
sequenceDiagram
  participant A as Uzol A (mpath-hio / simulácia)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Uzol B

  A->>Ctl: Nadviazanie riadiaceho kanála (SSH stdio / relay / priame pripojenie)
  Ctl-->>B: Vytvorenie obojsmerného spoľahlivého riadiaceho kanála
  Note over A,B: Záložná cesta je pripravená; reláciu možno vytvoriť cez RelayLink bez čakania

  par Fáza 1: výmena profilov a rozhodnutie o rolách (0x0100)
    A->>B: PunchProfile (NatType, kandidátske adresy, local_nonce)
    B->>A: PunchProfile (NatType, kandidátske adresy, remote_nonce)
  end
  Note over A,B: Ak obe strany začnú prebíjanie otvorov súčasne, podmienka local_nonce > remote_nonce bezstavovo vyrieši patovú situáciu pri ochrane proti kolíziám

  alt Podmienky priameho pripojenia sú splnené
    Note over A,B: Výber stratégie podľa matice NAT 9x9 (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: Koordinovaná časovacia signalizácia PunchStrategy::initiate
    B-->>A: Odpoveď PunchStrategy::respond a naviazanie lokálneho socketu
    A<-->B: Súbežné sondovanie s rovnakým popisovačom a overovanie PunchPacket
    Note over A,B: Odovzdanie Vec<PunchedPath> do viaccestnej agregácie mpath-core bez prepínania fd
  else Blokovanie symetrickou stenou alebo ústup po vypršaní časového limitu cesty
    Note over A,B: Aktivuje sa ústup a ochrana čiernou listinou; RelayLink zostáva záložnou cestou
  end
```

## Asynchrónny návrh bez kopírovania

- Odovzdávanie vlastníctva pri dokončení: `AsyncLink<B: OwnedBuf>` vracia vlastníctvo vyrovnávacej pamäte pôvodnou cestou prostredníctvom `send_to(dst, buf)` a `recv_from(buf)`. V spojení so `SlabPage` a `LocalSlabPool` dosahuje v ustálenom stave nulové alokácie na halde, v Linuxe automaticky zapína dávkové odosielanie `UDP_SEGMENT` a vo Windows a macOS funguje bez problémov.
- Oddelenie riadiacej a dátovej roviny: `ControlBootstrap` a `ControlChannel` zaisťujú iba nadviazanie spojenia pre počiatočnú signalizáciu a distribúciu správ bez väzby. Podporujú SSH stdio, relay, vlastný prenos alebo zavádzanie priamym pripojením.
- Symetrické zameniteľné prebíjanie otvorov: `PunchStrategy<B, H>` jednotne zapúzdruje `initiate` aktívnej strany a `respond` pasívnej strany. Stratégie Cone, Sym (vrátane poľa 84/25 socketov EasyTier a rozprašovania portov LCG počas celého cyklu) a súčasného otvárania TCP sú zahrnuté v `mpath-punch`. `DualStackProfile` súbežne spúšťa preteky štyroch nezávislých kanálov: verejného IPv4, verejného IPv6, overlay/privátneho IPv4 (Tailscale / LAN) a overlay IPv6. Prvý úspešný kanál vytvorí reláciu a ostatné sa online agregujú za behu cez `HioMpPathAdder`. MTU cesty sa sondíva podľa rodín adries: IPv4 `1340->1472 B` a IPv6/overlay `1200->1452 B`. V kombinácii s ochranou `dont_frag_ok`, zužovaním hornej hranice cez `EMSGSIZE` s nulovým RTT a detekciou čiernych dier zmiešaných tokov sa podľa potreby znižuje úroveň a sondovanie opakuje.
- Asynchrónny neblokujúci viaccestný prenos a plánovanie zahlcenia podľa tokov: každú blokujúcu cestu asynchrónne vyprázdňuje samostatná úloha TX, čím sa odstraňuje blokovanie čela frontu pomalou cestou. `StreamClass` prideľuje `Highspeed` tokom s vysokou priepustnosťou a tokom na požiadanie (s oddelením gradientu latencie a náhodnej straty paketov a adaptívnym odblokovaním opätovného sondovania pri obmedzení rýchlosti trTCM) a `Smooth` tokom synchronizácie na pozadí. V kombinácii s plánovaním heterogénneho RTT ECF/BLEST zabraňuje tomu, aby spoločný beh cez verejnú sieť a tunely s nízkou latenciou spôsobil blokovanie po preusporiadaní. Podcesty TCP deklarované ako `RELIABLE_STREAM` preskakujú retransmisie na úrovni paketov a sekundárne riadenie zahlcenia.

## Výber sieťovej simulácie a vstavaný rámec

Porovnanie bežných riešení sieťovej simulácie v Ruste:

| Riešenie                 | Mechanizmus činnosti                                                                  | Vhodná úroveň                                                                 | Miera zladenia s `hio` a stavovým automatom prenosu                                                                                                                               |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Deterministické virtuálne hodiny a komponovateľné fronty                              | Protokolové zásobníky UDP / QUIC                                              | Koncepčne najbližšie, ale natívne nepodporuje `AsyncLink<OwnedBuf>` ani maticu viaccestného NAT                                                                                   |
| `turmoil`                | Zachytávanie `tokio::net` a vkladanie latencie a strát paketov                        | Distribuované služby Tokio                                                    | Viazaný na `tokio`, nevhodný pre sans-I/O a `hio`                                                                                                                                 |
| `madsim`                 | Nahradenie runtime Tokio a prevzatie kontroly nad hodinami a zdrojmi náhodnosti       | Deterministické testovanie klastrov Tokio                                     | Silná väzba na `tokio`, zavádza rozsiahlu väzbu na runtime                                                                                                                        |
| `Linkem`                 | Linux `netns` a virtuálne sieťové karty `netem` jadra                                 | Záťažové testovanie skutočných binárnych súborov ako čiernej skrinky v Linuxe | Vyžaduje oprávnenia root v Linuxe a neumožňuje lokálnu reprodukciu s milisekundovým rozlíšením v macOS                                                                            |
| [mpath-sim](./mpath-sim) | Deterministické hodiny diskrétnych udalostí, `LinkProfile` a virtuálny NAT s 9 stavmi | Jadro protokolu, automat prebíjania otvorov a ovládač `hio`                   | Žiadne externé runtime závislosti; do 10 s umožňuje reprodukciu strát paketov v WAN, obmedzovania rýchlosti token bucket ISP a prebíjania otvorov NAT s milisekundovým rozlíšením |

Simulačný balíček má v `Cargo.toml` nastavené `publish = false`. Problémy sa prednostne reprodukujú a opravujú offline v [mpath-sim](./mpath-sim) a až potom nasleduje testovanie na viacerých strojoch vo verejnej sieti.

## Zoznam modulov

Pracovný priestor obsahuje 17 vysoko koherentných balíčkov s plne povolenými statickými kontrolami, ktoré vylučujú `Arc` / `Mutex` / atomické premenné a vyžadujú výhradné používanie `ihash`:

### Základné rozhrania a vrstva protokolov

- [mpath-codec](./mpath-codec): binárny kodek, ktorý definuje `Reader`, `Writer`, `Encode` a `Decode`.
- [mpath-link](./mpath-link): model adries linky a bitov schopností bez väzby na runtime, ktorý definuje asynchrónne `AsyncLink<B: OwnedBuf>` bez kopírovania.
- [mpath-ctl](./mpath-ctl): abstrakcie oddeleného nadväzovania spojení v riadiacej rovine a signalizačných kanálov, ktoré definujú `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` a `ControlMsg` rozdelený podľa domén.
- [mpath-doh](./mpath-doh): multizdrojový resolver DoH RFC 8484 založený na `hio`, so vstavaným bielym zoznamom domácich a zahraničných bootstrap IP adries, súbežnými pretekmi s hedgingom a filtráciou otrávených odpovedí.
- [mpath-nat](./mpath-nat): model `NatType` s 9 stavmi, kodek STUN RFC 5389, `NatClassifier` a bezstavový kodek NAT-PMP (RFC 6886) / PCP (RFC 6887).
- [mpath-pubip](./mpath-pubip): zisťovanie verejných adries IPv4 / IPv6 v duálnom zásobníku, oddelená extrakcia adries overlay sietí (Tailscale/WireGuard), BT IPv6 Mainline DHT (BEP 32 / BEP 42) so studeným štartom z univerzitných zrkadiel, multiplatformové monitorovanie udalostí odpojenia a medzijadrová vyrovnávacia pamäť SPSC.
- [mpath-obfs](./mpath-obfs): podpora mimoriadne rýchlej obfuskačnej hlavičky `ihash` (20 bajtov) a jednopriechodového hardvérového AEAD `AES-128/256-GCM` / `AEGIS-128L` (32 bajtov) v kombinácii s demultiplexovaním relácií `O(1)` a ochranou proti prehrávaní pomocou kĺzavého okna s `2048` bitmi.

### Riadenie zahlcenia, jadro, prebíjanie otvorov a runtime vrstva

- [mpath-cc](./mpath-cc): engine riadenia zahlcenia so statickým výčtom viacerých stratégií (`Congestion` pozdvihuje zdieľaný `CoreState` a zahŕňa stratégie `Highspeed`, `Smooth`, `Balanced`, `Fixed` a ich prepínanie za behu).
- [mpath-core](./mpath-core): čisto sans-I/O stavový automat viaccestného ARQ, ktorý poskytuje nezávislé priestory čísel paketov, sledovanie prenášaných paketov pevne dlhým krúžkovým `FlightRing`, kĺzavú bitmapu `RecvBitmap`, 64-bitový `SNACK` naprieč cestami, redukciu frekvencie `ACK_FREQUENCY`, vyradovanie `SkipSeq`, režim obídenia `RELIABLE_STREAM`, mikroredundantné klonovanie koncových paketov a príjmovú cestu bez kopírovania `on_datagram_bytes`.
- [mpath-punch](./mpath-punch): koordinácia súbežného prebíjania otvorov v duálnom zásobníku a implementácie viacerých stratégií, so vstavanými `DualStackProfile`, `PunchCoordinator` a stratégiami Cone UDP (`0x0200`), predikcie a prehľadávania frekvencií pre symetrický NAT (`0x0300`) a súčasného otvárania TCP (`0x0400`).
- [mpath-hio](./mpath-hio): jednojádrový asynchrónny runtime a prenosové nosiče bez kopírovania na základe `hio`, ktoré poskytujú `SlabPage`, `LocalSlabPool`, dávkové odosielanie a prijímanie a offload `UDP_SEGMENT` / `ECN_ECT0`, 4-úrovňové bitmapové `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, dynamické pridávanie ciest za behu pomocou `HioMpPathAdder`, recykláciu slotov mŕtvych ciest a `MpShardHandle`.
- [mpath-boot](./mpath-boot): opakovane použiteľná zavádzacia vrstva pre prebíjanie otvorov cez 4 kanály duálneho zásobníka, preteky UDP, súčasné otváranie TCP, agregáciu za behu a roaming, do ktorej sa môžu nadradené nástroje ako `msync` a `bbb` priamo pripojiť.
- [mpath-ssh](./mpath-ssh): asynchrónny riadiaci kanál SSHv2 natívne implementovaný na `hio`, ktorý umožňuje prenášať `ControlMsg` cez štandardný stream bez spúšťania externého procesu `ssh`.

### Aplikačné terminály, synchronizačný engine a simulačný balíček

- [bbb-term](./bbb-term): stavový automat terminálu bez závislostí od runtime (parser VT, výpočet rozdielov mriežky Screen, inkrementálne vykresľovanie ANSI a engine lokálnej špekulatívnej ozveny).
- [bbb](./bbb): multiplatformový viaccestný interaktívny terminál pre slabé siete a nástroj na spúšťanie jednoriadkových príkazov, ktorý spája prebíjanie otvorov vo všetkých kanáloch `mpath-boot`, prediktívnu ozvenu `bbb-term` a plynulé automatické opätovné pripojenie.
- [msync](./msync): vysokorýchlostný engine viaccestnej inkrementálnej synchronizácie založený na chunkingu FastCDC, porovnávaní súhrnov rozsahov, priamom inkrementálnom odosielaní s nulovým RTT, `Rc<[ChunkMeta]>` a `ComputePool` SPSC na jadro, adaptívnom priamom prepustení `zstd`, zavádzaní riadenia cez SSH, fixnom viacportovom pooli náhodne generovanom operačným systémom a oddelenej súbežnosti UDP/TCP.
- [mpath-sim](./mpath-sim): deterministická simulácia siete diskrétnymi udalosťami, obmedzovanie rýchlosti token bucket ISP, multiplexovaný relay `RelayLink` pre `ChannelData`, virtuálny NAT s 9 stavmi a testovací balíček na vkladanie chýb medzi koncovými bodmi a prebíjanie otvorov NAT (`publish = false`).
