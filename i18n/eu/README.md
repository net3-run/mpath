# Bide anitzeko euskarri anitzeko transmisio-arkitektura

`mpath` atzerpen handiko, pakete galera handiko eta konputazio-gaitasun ahulako plataforma arteko nodoentzako bide anitzeko transmisio protokolo-pila independentea da; `hio` osatze/prest jarduera asinkrono unitarioa eta kopiatu gabeko buffer-lurraila erabiltzen ditu, kontrol-azalak konexioa, NAT zeharkako isurtzea, euskarri anitzeko bidatu-jaso eta isuri-bidezko estaltze-kontrolea deskonexatuz, pluginak diren crate talde gisa antolatuz.

## Moduluen muga eta menpekotasunen topologia

```mermaid
flowchart TD
  App["Goiko mailako aplikazioa edo sarea birtuala"] --> Boot["mpath-boot (bi-stack 4 kanal isurtzea, STUN, TCP aldi berean irekita eta berrerabilerako gidatzailea)"]
  Msync["msync (bide anitzeko inkrementalki sinkronizazio-motorra eta komando-lerroa)"] --> Boot
  Bbb["bbb (plataforma arteko bide anitzeko sarea ahulako terminala, lokal aurreikusiera eta sentikortasun gabea berriz konpontzea)"] --> Boot
  Bbb --> BbbTerm["bbb-term (egoera-makina puruko VT analisian, aldea sinkronizazioa eta lokal aurreikusiera)"]
  Boot --> Hio["mpath-hio (hio kopiatu gabeko runtime, UDP/TCP euskarriak eta muntaketa maila)"]
  Boot --> Obfs["mpath-obfs (ihash-oinarritutako isuri-harrapena eta O(1) saio-desmultiplexioa)"]
  Boot --> Punch["mpath-punch (bi-stack isurtze-estrategia, DualStackProfile eta koordenatzailea)"]
  Boot --> PubIp["mpath-pubip (bi-stack sare publikoko detekzioa, BT IPv6 DHT eta sare-entzunezka)"]
  Boot --> Ssh["mpath-ssh (hio jatorrizko SSHv2 kontrol-kanala)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (iturri anitzeko DoH analisian eta poision aurkako iragazia)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O bide anitzeko egoera-makina)"]
  Hio --> Ctl["mpath-ctl (kontrol gidatzailea eta seinale unitarioa)"]
  Hio --> Punch
  Hio --> Link["mpath-link (esteka-helbidea eta AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion eta politika anitzeko zenbaketa estatikoa)"]

  Sim["mpath-sim (publish=false sare simulazio diskretua eta berrerabilerako errela)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Kontrol-mailako koordenazioa eta isurtze-fluxua

`mpath-ctl` `mpath-codec` eta `thiserror`-ren menpekotasuna besterik ez du, NAT sailketa, isurtze-estrategia edo datu-azalarekin ez du lotura; seinalaketa motak mezu estalki unitarioaren bidez isolatutako bide-tokia: `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }`:

- `0x0000..=0x00FF`: Saio hasierapena eta bide anitzeko metainformatuen negoziaketa
- `0x0100..=0x01FF`: Isurtze-gaitasun irudikapen trukea eta bi muturren talka aurkako koordenazioa
- `0x0200..=0x02FF`: Cone UDP portu anitzeko lankidetza isurtze-seinalaketa
- `0x0300..=0x03FF`: Simetrikoki NAT portu aurreikusiera eta maiztasun-eskanearazte isurtze-seinalaketa
- `0x0400..=0x04FF`: TCP aldi berean irekita koordenazio-seinalaketa
- `0x8000..=0xFFFF`: Goiko mailako zerbitzu pertsonalizatu kontrol-aztarrak

```mermaid
sequenceDiagram
  participant A as A nodoa (mpath-hio / simulazioa)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as B nodoa

  A->>Ctl: Kontrol-kanala eraikuntza (SSH stdio / errela / zuzeneko)
  Ctl-->>B: Bi norabideko fidagarriko kontrol-kanala eraikitzea
  Note over A,B: Segurtasun-bidea prest dago, RelayLink bidez itxaronik gabe saioa hasi daiteke

  par Lehen fasea: irudikapen trukea eta rola erabakitzea (0x0100)
    A->>B: PunchProfile (NatType, helbide aukerak, local_nonce)
    B->>A: PunchProfile (NatType, helbide aukerak, remote_nonce)
  end
  Note over A,B: Bi aldi berean isurtzea hasitzen dutenean, local_nonce > remote_nonce arauarekin egoerarik gabe talka aurkako egoera apur daiteke

  alt Zuzeneko baldintzak betetzen direnean
    Note over A,B: 9x9 NAT matrizearen arabera estrategia aukeratzen da (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate lankidetza-denboratze seinalaketa
    B-->>A: PunchStrategy::respond erantzuna eta lokal socket-a lotzea
    A<-->B: Esateki berarekin aldi bereko detekzioa eta PunchPacket egiaztapena
    Note over A,B: fd zeru aldaketarekin Vec<PunchedPath> mpath-core bide anitzeko agregazioari transferitzen da
  else Simetria-murra blokeatzean edo bide denbora-ugari atzeratzean
    Note over A,B: Atzeratze eta beltz zerrenda babera hasiarazten dira, RelayLink segurtasun-ibilbidea mantenduz
  end
```

## Diseinu asinkronoa eta kopiatu gabea

- Osazko jabetza transferentzia: `AsyncLink<B: OwnedBuf>` `send_to(dst, buf)` eta `recv_from(buf)` bidez buffer jabetza bide berean itzultzen du, `SlabPage` eta `LocalSlabPool` laguntzaz egonkortutako zeru hileta-asegura lortzen duena, Linux-en automatikoki `UDP_SEGMENT` parta-eremua aktibatzen duena, Windows-en eta macOS-en segada gabea exekutatzen duena.
- Kontrol-azalak eta datu-azalen deskonexazioa: `ControlBootstrap` eta `ControlChannel` hasierako seinalaketa konexioa eta deskonexatutako mezu banaketa soilik beren gain dituzte, SSH stdio, errela, transmisio pertsonalizatua edo zuzeneko gidatzaileari egokituz.
- Simetrikoki plugina isurtzea: `PunchStrategy<B, H>` aktiboki `initiate` eta pasiboki `respond` unitatean bildu egiten du; Cone, Sym (EasyTier 84/25 socket matrizeak eta ziklo-osoko LCG portu-jarioa barne) eta TCP aldi berean irekita estrategiak `mpath-punch`-ean bildu dira; `DualStackProfile` sare publikoko IPv4, sare publikoko IPv6, estaldura-sarea/bareko IPv4 (Tailscale / LAN) eta estaldura-sareko IPv6 bost bide independenteak aldi berean lehiatzen ditu, lehenena sakatzen duenean saioa eraikitzen da, gainerako bideak `HioMpPathAdder`-rek online bero-agregazioa egiten duena; bide MTU IPv4 `1340->1472 B` eta IPv6/estaldura-sarea `1200->1452 B` taldeen detekzio desberdina erabiltzen du, `dont_frag_ok` babesarekin, `EMSGSIZE` zeru RTT muga estueziarekin eta nahasita isuri zulo beltz detekzioarekin beharrezkoa den mailara jaitsi eta berriro detektatuz.
- Bide anitzeko asinkronoa eta blokeo gabea eta isuri-bidezko estaltze-ordainketa: Blokeatutako bide bakoitza TX zeregin asindetuak aldi berean husten du, bide lentoen buru-ila blokeoa ezabatuz; `StreamClass` trafiko handiko eta eskatzean-zerbitzatu isurietan `Highspeed` esleitzen du (atzerpen gradieneta eta pakete galera ausazkoa deskonexatua, trTCM muga autoegokitu desblokeatze berriko detekzioa), atzeko plano sinkronizazio-isurietan `Smooth`, eta ECF/BLEST heterogeneo RTT ordainketa sare publikoa eta atzerpen baxuko tunela nahasita exekuzioak berri-ordenamendu blokeoa eragin dezakeen aurka; `RELIABLE_STREAM` deklaratu duten TCP azpi-bideek pakete-mailako berr-bidatzea eta bigarren estaltze-kontrolea saltzatzen dute.

## Sare-simulazio hautaketa eta barne-markoa

Rust-en ohiko sare-simulazio proiektuen konparaketa honakoa da:

| Proiektua                | Funtsiomak modua                                                                | Eragin-maia                                                | `hio` eta transmisio-egoera-makinaren egokitasuna                                                                                                       |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Erloju birtual determinista eta konposatutako hilereiak                         | UDP / QUIC protokolo-pilak                                 | Ideia hurbilena da, baina ez du jatorrizko egokitasuna `AsyncLink<OwnedBuf>` eta bide anitzeko NAT matrizeri                                            |
| `turmoil`                | `tokio::net` blokeatzen eta atzerpena eta pakete galera injeztatzen             | Tokio zerbitzu banatuei                                    | `tokio`-ra lotua, ez da egokia sans-I/O eta `hio`-rako                                                                                                  |
| `madsim`                 | Tokio runtime ordezkatzen eta erlojuaren eta ausazko iturriaren erasoa          | Tokio cluster test deterministikoi                         | `tokio`-ra indarrez lotua, runtime menpekotasun handia sartzen du                                                                                       |
| `Linkem`                 | Linux `netns` eta kernel `netem` karta birtualak                                | Linux binario errealeko kaxa beltzeko karga-erresistentzia | Linux root baimena behar du, ezin da macOS-en lokal mailako milisegundean errepikatu                                                                    |
| [mpath-sim](./mpath-sim) | Gertaera diskretu determinista erlojua, `LinkProfile` eta 9-egoera NAT birtuala | Protokolo-kernela, isurtze-makina eta `hio` gidatzailea    | Kanpoko runtime menpekotasunik ez, 10s barruan milisegundeko mailan sare zabaliko pakete galera, ISP token-bucket muga eta NAT isurtzea errepikatzen du |

Simulazio paketa `Cargo.toml`-en `publish = false` ezarrita dago; arazoak lehenik [mpath-sim](./mpath-sim)-ean offline errepikatzen eta konpontzen dira, eta gero ordenagailu anitzeko sare publikoko probak egiten dira.

## Moduluen zerrenda

Lan-eremua 17 pakete koherente handiko ditu, guztiz zeru `Arc` / `Mutex` / aldagai atomikoak eta guztiz `ihash` muga estatikoak:

### Oinarrizko interfazeak eta protokolo-maila

- [mpath-codec](./mpath-codec): binario kodetza-deskodeztatzailea, `Reader`, `Writer`, `Encode` eta `Decode` definitzen dituena.
- [mpath-link](./mpath-link): runtime konexiorik gabeko esteka-helbidea eta gaitasun bit modeloa, kopiatu gabeko asinkrono `AsyncLink<B: OwnedBuf>` definitzen duena.
- [mpath-ctl](./mpath-ctl): deskonexatutako kontrol-azalak konexioa eta seinalaketa kanala abstrakzioa, `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` eta eremuka banatuta dagoen `ControlMsg` definitzen dituena.
- [mpath-doh](./mpath-doh): `hio`-n oinarritutako iturri anitzeko RFC 8484 DoH analisatzailea, barnean barne eta kanpoko gidatzaile IP zuri zerrenda, hedapena lasterketa eta poision iragazia.
- [mpath-nat](./mpath-nat): 9-egoera `NatType` modeloa, RFC 5389 STUN kodetza-deskodezatzea, `NatClassifier` eta NAT-PMP (RFC 6886) / PCP (RFC 6887) egoerarik gabeko kodetza-deskodezatzea.
- [mpath-pubip](./mpath-pubip): bi-stack sare publikoko IPv4 / IPv6 detekzioa, estaldura-sareak (Tailscale/WireGuard) helbide banaketa-ibilbideetako ateratzea, BT IPv6 Mainline DHT (BEP 32 / BEP 42) eta unibertsitate-irudikapen hasierako abioa, plataforma arteko deskonexio gertaera-entzunezka eta nukleo arteko SPSC cache.
- [mpath-obfs](./mpath-obfs): azkarraren `ihash` harrapen burua (20 byte) eta pasada bakarreko hardware `AES-128/256-GCM` / `AEGIS-128L` AEAD (32 byte) eusten dio, `O(1)` saio-desmultiplexioarekin eta `2048` bit etorri-leihoa bidezko berripieza aurkakoarekin.

### Estaltze-kontrola, kernela, isurtzea eta runtime maila

- [mpath-cc](./mpath-cc): politika anitzeko zenbaketa estatiko estaltze-kontrol motorra (`Congestion` partekatutako `CoreState` igoera, `Highspeed`, `Smooth`, `Balanced`, `Fixed` politikak eta bero-aldaketa barne).
- [mpath-core](./mpath-core): sans-I/O puru bide anitzeko ARQ egoera-makina, pakete-zenbaki toki independentea, `FlightRing` finko luzerako eraztunean ibilbide-errepikaketa, etorri-bit mapa `RecvBitmap`, bide arteko 64-bit `SNACK`, `ACK_FREQUENCY` maiztasun jaitsiera, `SkipSeq` erretiroa, `RELIABLE_STREAM` bypass-a, mikro-gehiegari azken paketeen kopiatzea eta `on_datagram_bytes` kopiatu gabeko jaso bidea ematen dituena.
- [mpath-punch](./mpath-punch): bi-stack aldi bereko isurtze-koordenazioa eta politika anitzeko implementazioa, barnean `DualStackProfile`, `PunchCoordinator` eta Cone UDP (`0x0200`), simetrikoki NAT aurreikusitako maiztasun-eskanearaztea (`0x0300`), TCP aldi berean irekita (`0x0400`) estrategiak.
- [mpath-hio](./mpath-hio): `hio`-n oinarritutako nukleo bakarreko kopiatu gabeko asinkrono runtime eta transmisio-euskarria, `SlabPage`, `LocalSlabPool`, parta-banaka bidatu-jaso eta `UDP_SEGMENT` / `ECN_ECT0` karga-entzarketa, 4 mailako bit mapa `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` dinamikoki berriz gehitu bideak eta hil bideen tokia berreskuratzea eta `MpShardHandle` ematen dituena.
- [mpath-boot](./mpath-boot): berriz erabil dezakeen bi-stack 4 kanal isurtzea, UDP lasterketa, TCP aldi berean irekita, bero-agregazioa eta bidaiako gidatzaile maila, `msync` eta `bbb` bezalako goiko mailako tresnen zuzeneko sarbidea emateko.
- [mpath-ssh](./mpath-ssh): `hio`-n jatorrizki inplementatutako asinkrono SSHv2 kontrol-kanala, kanpoko `ssh` prozesurik sortu gabe `ControlMsg` standard-fluxuan transmititzeko.

### Aplikazio terminala, sinkronizazio-motorra eta simulazio paketa

- [bbb-term](./bbb-term): runtime menpekotasunik gabeko terminal egoera-makina (VT analisatzailea, Screen sarearen aldea kalkulatzea, ANSI inkrementalko errendatzea eta lokal aurreikusitako erakusaldaren motorra).
- [bbb](./bbb): plataforma arteko bide anitzeko sarea ahulako interaktibo terminala eta komando bakarreko exekuzio tresna, `mpath-boot` bide guztietako isurtzea, `bbb-term` aurreikusitako erakusaldia eta segada gabea automatikoki berriz konpontzea konbinatuz.
- [msync](./msync): FastCDC blokatzean oinarritutako, eremuko laburbidura konparaketa, zeru RTT inkrementalko zuzeneko bultzaketa, `Rc<[ChunkMeta]>` eta nukleoko SPSC `ComputePool`, egokigarria `zstd` pasabidea, SSH kontrol gidatzailea, eragile-sistemaren ausazko finko portu anitzeko lurraila eta deskonexatutako UDP/TCP aldi bereko bide anitzeko abiadura handiko inkrementalki sinkronizazio-motorra.
- [mpath-sim](./mpath-sim): gertaera diskretuen sare simulazio determinista, ISP token-bucket muga, `ChannelData` berrerabilera-errela `RelayLink`, 9-egoera NAT birtuala eta mutur-tarteko akats injezioa eta NAT isurtze proba paketa (`publish = false`).
