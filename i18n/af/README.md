# Multi-pad, multi-draer-oordragargitektuur

`mpath` is 'n onafhanklike multi-pad-oordragprotokolstapel wat vir hoë-latensie, hoë pakketsuivering en lae-rekenvermoë kruis-platform-knoppies ontwerp is; dit gebruik `hio` se voltooi-/klaarheid-gebaseerde unieke asinkrone driver en nul-kopie-bufferpoel, en ontkoppel beheervlak-vestiging, NAT-gatboring, multi-draer-ontvangstuur en per-stroom besorgbeheer in 'n instelbare crate-familie.

## Modulegrense en afhanklikheidstopologie

```mermaid
flowchart TD
  App["Bovenste toepassing of virtuele netwerk"] --> Boot["mpath-boot (dubbelstapel 4-kanal-gatboring, STUN, TCP-gelyktydige oopmaak en hergebruik-vestiging)"]
  Msync["msync (multi-pad inkrementele sinkronisasie-enjin en opdragstreek)"] --> Boot
  Bbb["bbb (kruis-platform multi-pad swak-netwerk-terminal, plaaslike voorspelling en naelose herverbinding)"] --> Boot
  Bbb --> BbbTerm["bbb-term (puur staatmasjiem VT-ontleeding, verskilsinkronisasie en plaaslike voorspelling)"]
  Boot --> Hio["mpath-hio (hio nul-kopie tydjelaaflaag, UDP/TCP-draers en opboulaag)"]
  Boot --> Obfs["mpath-obfs (ihash-gebaseerde stroomobfusering en O(1) sessie-demultiplexering)"]
  Boot --> Punch["mpath-punch (dubbelstapel-gatboringsstrategie, DualStackProfile en koördineerder)"]
  Boot --> PubIp["mpath-pubip (dubbelstapel openbare soek, BT IPv6 DHT en netwerkmonitoring)"]
  Boot --> Ssh["mpath-ssh (inheemse hio SSHv2-beheerkanaal)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (multi-bron DoH-oplossing en anti-vergiftigingsfiltering)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O multi-pad staatmasjiem)"]
  Hio --> Ctl["mpath-ctl (beheer-vestiging en uniforme seinering)"]
  Hio --> Punch
  Hio --> Link["mpath-link (skakeladres en AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion en multi-beleid statiese enum)"]

  Sim["mpath-sim (publish=false diskrete netwerksimulasie en hergebruik-reling)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Beheerlaag-koördinasie en gatboringsvloei

`mpath-ctl` hang slegs af van `mpath-codec` en `thiserror`, en is nie gekoppel aan NAT-klassifikasie, gatboringsstrategie of datavlak nie. Verskillende seineringstipes word deur 'n universele boodskap-envelop `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` in geïsoleerde routeringsruimtes gehanteer:

- `0x0000..=0x00FF`: Sessie-inisiasie en multi-pad meta-inligging-ondervraging
- `0x0100..=0x01FF`: Gatboringsvermoë-profielruil en dubbeleinde-antikollisie-koördinasie
- `0x0200..=0x02FF`: Cone UDP multi-poort-gekoördineerde gatboringsseinering
- `0x0300..=0x03FF`: Simmetriese NAT-poortvoorspelling en sweeppatroon-gatboringsseinering
- `0x0400..=0x04FF`: TCP-gelyktydige oopmaak-koördinasieseinering
- `0x8000..=0xFFFF`: Bovenste besigheidsaangepaste beheeruitbreiding

```mermaid
sequenceDiagram
  participant A as Knoppie A (mpath-hio / simulasie)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Knoppie B

  A->>Ctl: Vestig beheerkanaal (SSH stdio / reling / direk)
  Ctl-->>B: Vestig bidireksionele betroubare beheerkanaal
  Note over A,B: Terugvalpad klaar; sessie kan via RelayLink met nul wagtyd vestig word

  par Fase 1: Profielruil en rol-uitspraak (0x0100)
    A->>B: PunchProfile (NatType, kandidaat-adresse, local_nonce)
    B->>A: PunchProfile (NatType, kandidaat-adresse, remote_nonce)
  end
  Note over A,B: Wanneer beide kante gelyktydig gatboring inisieer, word antikollisie-stale stateless gebreek deur local_nonce > remote_nonce

  alt Direk-verbindingsvoldoendes
    Note over A,B: Kies strategie volgens 9x9 NAT-matriks (0x0200 Cone / 0x0300 Sim / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate gekoördineerde getyde seinering
    B-->>A: PunchStrategy::respond reageer en bind plaaslike sokkel
    A<-->B: Gelyktydige proe met dieselfde handvat en PunchPacket-verifikasie
    Note over A,B: Nul-fd-skakel-oordrag Vec<PunchedPath> na mpath-core multi-pad-aggregasie
  else Simmetriese muur geblokkeer of pad-time-out-terugvlug
    Note over A,B: Stap in terugvlug en swartlysbeskerming; behou RelayLink-terugvalpad
  end
```

## Asinkrone en nul-kopie-ontwerp

- Voltooi-styl eienaarskap-oordrag: `AsyncLink<B: OwnedBuf>` gee buffer-eienaarskap via `send_to(dst, buf)` en `recv_from(buf)` op die oorspronklike pad terug, en met `SlabPage` en `LocalSlabPool` word stabiliteitsnul-stapeltoewysing bereik; op Linux word `UDP_SEGMENT`-bondeloutomaties geaktiveer, en op Windows en macOS werk dit naelose.
- Beheervlak- en datavlak-ontkoppeling: `ControlBootstrap` en `ControlChannel` hanteer slegs aanvanklike seineringvestiging en ongekoppelde boodskapverspreiding, en pas aan by SSH stdio, reling, aangepaste oordrag of direkte vestiging.
- Simmetriese instelbare gatboring: `PunchStrategy<B, H>` omsluit aktiewe-kant `initiate` en passiewe-kant `respond` uniform; Cone, Sim (insluitend EasyTier 84/25 sokkel-array en volsiklus LCG poortspuiting) en TCP-gelyktydige oopmaak-strategieë word almal in `mpath-punch` geïntegreer; `DualStackProfile` wed gelyktydig oor openbare IPv4, openbare IPv6, oordrag/LAN IPv4 (Tailscale / LAN) en oordrag IPv6 se vier onafhanklike kanale, die eerste tref vestig die sessie, en die oor-blywende kanale word via `HioMpPathAdder` on-lyn warm-aggregaat; pad-MTU gebruik IPv4 `1340->1472 B` en IPv6/oordrag `1200->1452 B` familie-gedifferensieerde proe, gekombineer met `dont_frag_ok`-beskerming, `EMSGSIZE` nul-RTT inkrompbo-grens en gemengde stroom swartgat-opsporing vir soods-aansoek afgradeer her-proe.
- Asinkrone nie-blokkerende multi-pad en per-stroom besorgscheduling: Elke blokkerende pad word asinkroon gelee deur 'n onafhanklike TX-tak, en elimineer stadige-pad kop-van-lyn-blokkering; `StreamClass` wys `Highspeed` (latensiegradiënt en ewekansige pakketsuivering-ontkoppeling, trTCM tempo-beperking aanpassende ontgrendel her-proe) aan hoë-dwarsvoer en op-aanvraag strome, en wys `Smooth` aan agtergrond-sinkronisasie-strome, en kombineer met ECF/BLEST heterogeen RTT-scheduling om openbare netwerk en lae-latensietonnel gemengde werking wat herordening-blokkering kan aktiveer, te vermy; TCP-subpadde wat `RELIABLE_STREAM` verklaar, oor skakelvlak-herverstuur en sekondêre besorgbeheer oor.

## Netwerksimulasie-keuse en ingeboude raamwerk

Vergelyking van algemene Rust-netwerksimulasie-opsies is soos volg:

| Oplossing                | Werkmasjien                                                                     | Toepassingsvlak                                 | Geskiktheid met `hio` en oordraagmaatskappy                                                                                                                             |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Deterministiese virtuele klok en saamstelbare skakels                           | UDP / QUIC protokolstap                         | Nabyste denke, maar pas nie inheems `AsyncLink<OwnedBuf>` en multi-pad NAT-matriks aan nie                                                                              |
| `turmoil`                | Intercepteer `tokio::net` en spuit latensie en pakketsuivering in               | Tokio verspreide dienste                        | Gebondel aan `tokio`, nie van toepassing op sans-I/O en `hio` nie                                                                                                       |
| `madsim`                 | Vervang Tokio-runtime en beroof klok en ewekansig bron                          | Tokio kluster deterministiese toetse            | Sterk gebondel aan `tokio`, voer swaar runtime-koppeling in                                                                                                             |
| `Linkem`                 | Linux `netns` en kerno `netem` virtuele netwerkkarte                            | Linux werklike binêre swartkassie-stresstoetse  | Hang af van Linux root-regte, kan nie plaaslik op macOS millisekunde-nauwkeurigheid herhaal nie                                                                         |
| [mpath-sim](./mpath-sim) | Deterministiese diskrete-gebeurtenisklok, `LinkProfile` en 9-staat virtuele NAT | Protokolkern, gatboringsmasjiem en `hio`-driver | Nul buite-runtime-afhanklikhede, ondersteun 10s-binnen millisekunde-nauwkeurigheid breedvoer-netwerk pakketsuivering, ISP token-bucket tempo-beperking en NAT-gatboring |

Die simulasiepakkaat stel `publish = false` in `Cargo.toml`; probleme word prioritêr in [mpath-sim](./mpath-sim) aflyn herhaal en reggemaak, gevolg deur multi-maas openbare-netwerktoetse.

## Modulelys

Die werkruimte bevat 17 hoë-koherensie-pakkette, met volle nul `Arc` / `Mutex` / atomiese veranderlikes en volle `ihash` statiese poort:

### Basiese interfaces en protokolvlak

- [mpath-codec](./mpath-codec): Binêre kodeerder/ontkodeerder, definieer `Reader`, `Writer`, `Encode` en `Decode`.
- [mpath-link](./mpath-link): Lote-gekoppelde skakeladres- en vermoënsbit-model, definieer nul-kopie asinkrone `AsyncLink<B: OwnedBuf>`.
- [mpath-ctl](./mpath-ctl): Ontgekoppelde beheervlak-vestiging en seineringkanaal-afleiding, definieer `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` en gedomineerde `ControlMsg`.
- [mpath-doh](./mpath-doh): `hio`-gebaseerde multi-bron RFC 8484 DoH-oplosser, ingeboude plaaslike en buitelandse vestigings-IP-witslys, dek-ras en vergiftigingsfiltering.
- [mpath-nat](./mpath-nat): 9-staat `NatType`-model, RFC 5389 STUN kodeerder/ontkodeerder, `NatClassifier` en NAT-PMP (RFC 6886) / PCP (RFC 6887) stateless kodeerder/ontkodeerder.
- [mpath-pubip](./mpath-pubip): Dubbelstapel openbare IPv4 / IPv6-soek, oordrag (Tailscale/WireGuard) adres-aparte-spoor-ekstraksie, BT IPv6 Mainline DHT (BEP 32 / BEP 42) en universiteitspieël koue start, kruis-platform verbreek-gebeurtenis-monitoring en kruis-kern SPSC-kas.
- [mpath-obfs](./mpath-obfs): Ondersteun ultra-vinnige `ihash`-obfuseringskop (20 byte) en enkel-bestande hardware `AES-128/256-GCM` / `AEGIS-128L` AEAD (32 byte), gekombineer met `O(1)` sessie-demultiplexering en `2048`-bit skuifvenster anti-naspeel.

### Besorgbeheer, kern, gatboring en tydjelaaflaag

- [mpath-cc](./mpath-cc): Multi-beleid statiese enum besorgbeheer-enjin (`Congestion` bevorder gedeelde `CoreState`, dek `Highspeed`, `Smooth`, `Balanced`, `Fixed` strategieë en warm-skakeling).
- [mpath-core](./mpath-core): Puur sans-I/O multi-pad ARQ staatmasjiem, voer onafhanklike pakketnommer-ruimte, `FlightRing` vaslengte ring in-vlug-tracking, skuifbingo `RecvBitmap`, kruis-pad 64-bit `SNACK`, `ACK_FREQUENCY` frekwensievermindering, `SkipSeq` pensioen, `RELIABLE_STREAM` omgeby, mikro-redundante stertpakket-kloning en `on_datagram_bytes` nul-kopie ontvangpad.
- [mpath-punch](./mpath-punch): Dubbelstapel gelyktydige gatboring-koördinasie en multi-beleid-implementasie, ingebou `DualStackProfile`, `PunchCoordinator` asook Cone UDP (`0x0200`), simmetriese NAT voorspellingsweeppatroon (`0x0300`), TCP-gelyktydige oopmaak (`0x0400`) strategieë.
- [mpath-hio](./mpath-hio): `hio`-gebaseerde enkelkern nul-kopie asinkrone tydjelaaflaag en oordragdraer, voer `SlabPage`, `LocalSlabPool`, bondel stuur/ontvang en `UDP_SEGMENT` / `ECN_ECT0`-afset, 4-vlak bingo `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` dinamiese warm-padydding en doodpad-slotteruggewinning en `MpShardHandle`.
- [mpath-boot](./mpath-boot): Herbruikbare dubbelstapel 4-kanal-gatboring, UDP-ras, TCP-gelyktydige oopmaak, warm-aggregasie en rondstap-vestigingslaag, vir `msync` en `bbb` en ander bovenste gereedskappe om direk in te skakel.
- [mpath-ssh](./mpath-ssh): `hio`-gebaseerde inheems geïmplimenteerde asinkrone SSHv2-beheervlak-kanaal, sonder om 'n eksterne `ssh`-proses te genereer om `ControlMsg` via standaardstroom oordraai.

### Toepassingsterminal, sinkronisasie-enjin en simulasiepakkette

- [bbb-term](./bbb-term): Lote-afhanklikheidslose terminal staatmasjiem (VT-ontleeder, Screen-rooster verskilkalkulasi, ANSI-inkrementele rendering en plaaslike spekulatiewe na-echo-enjin).
- [bbb](./bbb): Kruis-platform multi-pad swak-netwerk interaktiewe terminal en enkelreg-opdraguitvoeringsgereedskap, kombineer `mpath-boot` volle-kanal-gatboring, `bbb-term` voorspellings-na-echo en naelose outomatiese herverbinding.
- [msync](./msync): FastCDC-gebaseerde blokking, reiksummaries vergelyking, nul-RTT inkrementele direk-druing, `Rc<[ChunkMeta]>` en per-kern SPSC `ComputePool`, aanpassende `zstd`-deurgang, SSH-beheer-vestiging, bedryfstelsel ewekansige vas multi-poortpoel en ongekoppelde UDP/TCP gelyktydige multi-pad hoëspoed-inkrementele sinkronisasie-enjin.
- [mpath-sim](./mpath-sim): Deterministiese diskrete-gebeurtenis netwerksimulasie, ISP token-bucket tempo-beperking, `ChannelData`-hergebruik reling `RelayLink`, 9-staat virtuele NAT en eind-na-eind foutinspuiting en NAT-gatborings-toetsepakket (`publish = false`).
