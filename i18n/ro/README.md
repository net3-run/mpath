# Arhitectură de transmitere multicai și multipurtătoare

`mpath` este un stack de protocol de transmitere multicai independent, destinat nodurilor interplatforme cu latență mare, rată de pierdere ridicată și putere de calcul redusă, utilizând `hio` pentru un motor asincron unificat bazat pe complecție/pe pregătire și o poală de buffer zero-copy, decuplando stabilarea conexiunii în planul de control, perforarea NAT, transmiterea/primirea multipurtătoare și controlul de congestie pe flux în familii de crate-uri modulare.

## Margini de module și topologie de dependențe

```mermaid
flowchart TD
  App["Aplicație de nivel superior sau rețea virtuală"] --> Boot["mpath-boot (perforare dublu-stack pe 4 canale, STUN, deschidere simultană TCP și ghidare de reutilizare)"]
  Msync["msync (motor de sincronizare incrementală multicai și linie de comandă)"] --> Boot
  Bbb["bbb (terminal interactiv multicai pentru rețea slabă, interplatform, predicție locală și reconectare imperceptibilă)"] --> Boot
  Bbb --> BbbTerm["bbb-term (analizator VT pur bazat pe mașini de stări, sincronizare diferențială și predicție locală)"]
  Boot --> Hio["mpath-hio (runtime zero-copy hio, purtătoare UDP/TCP și strat de asamblare)"]
  Boot --> Obfs["mpath-obfs (confuziune de flux pe baza ihash și demultiplexare de sesiune O(1))"]
  Boot --> Punch["mpath-punch (strategii de perforare dublu-stack, DualStackProfile și coordonator)"]
  Boot --> PubIp["mpath-pubip (sondare publică dublu-stack, DHT BT IPv6 și monitorizare de rețea)"]
  Boot --> Ssh["mpath-ssh (canal de control SSHv2 nativ hio)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (rezolvare DoH multi-surse și filtrare anti-contaminare)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (mașină de stări multicai sans-I/O)"]
  Hio --> Ctl["mpath-ctl (ghidare de control și semnalizare unificată)"]
  Hio --> Punch
  Hio --> Link["mpath-link (adrese de legătură și AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion și enumerare statică multi-strategie)"]

  Sim["mpath-sim (simulare de rețea discretă publish=false și retransmitere de reutilizare)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Coordonare a stratului de control și flux de perforare

`mpath-ctl` depinde exclusiv de `mpath-codec` și `thiserror`, fără a fi acuplat la clasificarea NAT, strategiile de perforare sau planul de date. Diferite tipuri de semnalizare sunt izolate spațial printr-o anvelopă de mesaje unificată `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }`:

- `0x0000..=0x00FF`: Inițializarea sesiunii și negocierea metainformațiilor multicai
- `0x0100..=0x01FF`: Schimbul profilului de capacitate de perforare și coordonarea anti-coliziune la ambele capete
- `0x0200..=0x02FF`: Semnalizare de perforare cooperantă pe mai multe porturi Cone UDP
- `0x0300..=0x03FF`: Semnalizare de predicție a porturilor NAT simetric și perforare prin scanare de frecvență
- `0x0400..=0x04FF`: Semnalizare de coordonare pentru deschidere simultană TCP
- `0x8000..=0xFFFF`: Extensii de control definite de aplicațiile de nivel superior

```mermaid
sequenceDiagram
  participant A as Nod A (mpath-hio / simulare)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Nod B

  A->>Ctl: Stabilire canal de control (SSH stdio / retransmitere / direct)
  Ctl-->>B: Stabilire canal de control bidirecțional fiabil
  Note over A,B: Căile de rezervă sunt pregătite, sesiunea poate fi stabilită prin RelayLink cu zero așteptare

  par Faza 1: Schimb de profil și arbitraj de roluri (0x0100)
    A->>B: PunchProfile (NatType, adrese candidate, local_nonce)
    B->>A: PunchProfile (NatType, adrese candidate, remote_nonce)
  end
  Note over A,B: Când ambele părți inițiază perforarea simultan, blocajul anti-coliziune se sparge pe baza local_nonce > remote_nonce, fără stare

  alt Condițiile de conectare directă sunt îndeplinite
    Note over A,B: Se selectează strategia conform matricei NAT 9x9 (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate semnalizare de sincronizare temporală
    B-->>A: PunchStrategy::respond răspuns și legare pe socket local
    A<-->B: Sondare concurrentă pe același descriptor și verificare PunchPacket
    Note over A,B: Trecere zero-fd a lui Vec<PunchedPath> către agregarea multicai mpath-core
  else Blocare de zid simetric sau retragere la depășirea termenului de așteptare
    Note over A,B: Trecere în retragere și protecție cu listă neagră, menținând calea de rezervă RelayLink
  end
```

## Design asincron și zero-copy

- Transfer de proprietate bazat pe complecție: `AsyncLink<B: OwnedBuf>` restituie proprietatea bufferului pe aceeași rută prin `send_to(dst, buf)` și `recv_from(buf)`, combinat cu `SlabPage` și `LocalSlabPool` pentru a atinge zero alocări pe heap în regim staționar, activând automat lotul `UDP_SEGMENT` pe Linux și funcționând fără întrerupere pe Windows și macOS.
- Decuplarea planului de control și planului de date: `ControlBootstrap` și `ControlChannel` sunt responsabile exclusiv pentru stabilarea semnalizării inițiale și distribuirea decuplată de mesaje, adaptându-se la SSH stdio, retransmitere, transport custom sau ghidare de conectare directă.
- Perforare simetrică modulară: `PunchStrategy<B, H>` încapsulează uniform `initiate` pentru partea activă și `respond` pentru partea pasivă; strategiile Cone, Sym (inclusiv araică de 84/25 socket EasyTier și injecție de porturi LCG pe întregul ciclu) și deschiderea simultană TCP sunt integrate în `mpath-punch`; `DualStackProfile` concură simultan pe patru canale independente: IPv4 public, IPv6 public, IPv4 rețea de suprapunere/intranet (Tailscale / LAN) și IPv6 rețea de suprapunere; prima conexiune reușită stabilește sesiunea, iar canalele restante sunt agregate dinamic prin `HioMpPathAdder`; MTU-ul pe căi folosește detecție diferențiată pe familii: `1340->1472 B` pentru IPv4 și `1200->1452 B` pentru IPv6/rețea de suprapunere, combinată cu protecție `dont_frag_ok`, reducerea pragului superior prin `EMSGSIZE` cu zero RTT și detectare de blocaj pentru fluxuri mixte cu descădere la nevoie.
- Agendare multicai asincronă fără blocaje și control de congestie pe flux: fiecare cale blocantă este drenată asincron de o sarcină TX independentă, eliminând blocajul pe capul cozii pentru căile lente; `StreamClass` alocă `Highspeed` (decuplată latență și pierdere aleatorie de pașite, deblocare adaptivă trTCM) pentru fluxuri de throughput mare și video la cerere, `Smooth` pentru fluxuri de sincronizare în fundal, combinată cu agendare ECF/BLEST pentru RTT eterogene pentru a evita blocajele de reordonare cauzate de rulare mixtă pe rețea publică și tuneluri cu latență redusă; subcăile TCP care declară `RELIABLE_STREAM` sar peste retransmiterea la nivel de pachet și controlul secundar de congestie.

## Selecția cadrului de simulare de rețea

Următoarea este o comparație a soluțiilor comune de simulare de rețea în Rust:

| Soluție                  | Mecanism de funcționare                                                          | Nivel aplicabil                                          | Compatibilitate cu `hio` și mașina de stări de transmitere                                                                                                    |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Ceas virtual determinist și cozi componibile                                     | Stach de protocol UDP / QUIC                             | Abordarea cea mai apropiată, dar nu se adaptează nativ la `AsyncLink<OwnedBuf>` și matricea NAT multicai                                                      |
| `turmoil`                | Interceptează `tokio::net` și injectează latență și pierdere                     | Servicii distribuite Tokio                               | Legat de `tokio`, nu se aplică la sans-I/O și `hio`                                                                                                           |
| `madsim`                 | Înlocuiește runtime-ul Tokio și interceptează ceasul și sursa aleatorie          | Testare deterministă a clusterelor Tokio                 | Cuplat rigid la `tokio`, introduce cuplaj greu de runtime                                                                                                     |
| `Linkem`                 | `netns` Linux și interfață rețea virtuală `netem` de kernel                      | Testare de performanță pe binari reali Linux             | Depinde de permisiuni root Linux, nu poate reproduce la nivel de milisecunde local pe macOS                                                                   |
| [mpath-sim](./mpath-sim) | Ceas de evenimente discrete determinist, `LinkProfile` și NAT virtual cu 9 stări | Nucleu de protocol, mașină de perforare și runtime `hio` | Zero dependențe de runtime extern, suportă reproducere la nivel de milisecunde sub 10 s pentru pierderi pe WAN, limitare cu token bucket ISP și perforare NAT |

Pachetul de simulare are setat `publish = false` în `Cargo.toml`; problemele sunt reproduse și corectate în mod preferențial offline în [mpath-sim](./mpath-sim), apoi testate pe mai multe mașini în rețeaua publică.

## Listă de module

Spațiul de lucru conține 17 pachete cu coeziune ridicată, cu zero `Arc` / `Mutex` / variabile atomice și poartă statică integrală `ihash` activată:

### Interfețe de bază și strat de protocol

- [mpath-codec](./mpath-codec): Codificator/dezcodificator binar, definește `Reader`, `Writer`, `Encode` și `Decode`.
- [mpath-link](./mpath-link): Model de adresă de legătură și biți de capacitate fără cuplaj de runtime, definește `AsyncLink<B: OwnedBuf>` asincron zero-copy.
- [mpath-ctl](./mpath-ctl): Abstracție de stabilare a conexiunii în planul de control și canal de semnalizare decuplat, definește `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` și `ControlMsg` pe domenii.
- [mpath-doh](./mpath-doh): Rezolvator DoH RFC 8484 multi-surse bazat pe `hio`, cu listă albă de IP-uri de ghidare naționale și internaționale, cursă de hedge și filtrare anti-contaminare.
- [mpath-nat](./mpath-nat): Model `NatType` cu 9 stări, codificare/dezcodificare STUN RFC 5389, `NatClassifier` și codificare/dezcodificare fără stare NAT-PMP (RFC 6886) / PCP (RFC 6887).
- [mpath-pubip](./mpath-pubip): Sondare publică dublu-stack IPv4 / IPv6, extracție pe căi separate pentru adresele rețelei de suprapunere (Tailscale/WireGuard), DHT Mainline BT IPv6 (BEP 32 / BEP 42) și pornire rece prin mirror-uri universitare, monitorizare de evenimente de deconectare interplatformă și buffer SPSC inter-nuclear.
- [mpath-obfs](./mpath-obfs): Suport pentru antet de confuziune `ihash` ultra-rapidă (20 de octeți) și AEAD `AES-128/256-GCM` / `AEGIS-128L` single-pass pe hardware (32 de octeți), combinat cu demultiplexare de sesiune `O(1)` și fereastră glisantă de 2048 biți anti-replay.

### Control de congestie, nucleu, perforare și strat de runtime

- [mpath-cc](./mpath-cc): Motor de control de congestie multi-strategie pe enumerare statică (`Congestion` promovează `CoreState` partajat, cuprinzând strategiile `Highspeed`, `Smooth`, `Balanced`, `Fixed` și comutare caldă).
- [mpath-core](./mpath-core): Mașină de stări multicai ARQ pur sans-I/O, oferă spațiu de numere de pachet independent, urmărire pe ring circular de lungime fixă `FlightRing`, biți glisanți `RecvBitmap`, `SNACK` inter-cale de 64 biți, reducerea frecvenței `ACK_FREQUENCY`, retragere `SkipSeq`, ocolire `RELIABLE_STREAM`, clonare de micro-redundanță pentru pachetul final și cale de primire zero-copy `on_datagram_bytes`.
- [mpath-punch](./mpath-punch): Coordonare a perforării concurente dublu-stack și implementare multi-strategie, cu `DualStackProfile`, `PunchCoordinator` și strategii de Cone UDP (`0x0200`), predicție scanare de frecvență NAT simetric (`0x0300`), deschidere simultană TCP (`0x0400`).
- [mpath-hio](./mpath-hio): Runtime asincron zero-copy pe un singur nucleu bazat pe `hio` și purtătoare de transmitere, oferă `SlabPage`, `LocalSlabPool`, transmitere/primire în lot, offload `UDP_SEGMENT` / `ECN_ECT0`, `MuxTimerWheel` cu 4 niveluri de biți, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, adăugare dinamică caldă de căi `HioMpPathAdder` și recuperarea sloturilor de căi moarte și `MpShardHandle`.
- [mpath-boot](./mpath-boot): Strat de ghidare reutilizabil pentru perforare dublu-stack pe 4 canale, cursa UDP, deschidere simultană TCP, agregare caldă și roaming, pentru conectare directă din partea instrumentelor de nivel superior precum `msync` și `bbb`.
- [mpath-ssh](./mpath-ssh): Canal de control SSHv2 asincron implementat nativ pe `hio`, permițând transmiterea `ControlMsg` prin fluxuri standard fără a deriva un proces `ssh` extern.

### Terminale de aplicație, motor de sincronizare și pachet de simulare

- [bbb-term](./bbb-term): Mașină de stări de terminal fără dependențe de runtime (analizator VT, calcul diferențial pe grilă de ecran, randare incrementală ANSI și motor de ecou local speculativ).
- [bbb](./bbb): Terminal interactiv interplatformă multicai pentru rețea slabă și instrument de execuție a comenzilor pe o linie, combinat cu perforare pe toate canalele `mpath-boot`, ecou previzibil `bbb-term` și reconectare automată imperceptibilă.
- [msync](./msync): Motor de sincronizare incrementală de viteză ridicată multicai bazat pe spartuire FastCDC, comparare rezumată pe intervale, împingere incrementală zero RTT, `Rc<[ChunkMeta]>` și `ComputePool` SPSC pe nucleu, trecere transparentă adaptivă `zstd`, ghidare de control SSH, poală de mai multe porturi aleatorii fixate de sistem și concurență decuplată UDP/TCP.
- [mpath-sim](./mpath-sim): Pachet de simulare de rețea discretă deterministă, limitare cu token bucket ISP, `ChannelData` pentru retransmitere de reutilizare `RelayLink`, NAT virtual cu 9 stări și injecție de avarii end-to-end și testare a perforării NAT (`publish = false`).
