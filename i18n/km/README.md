# ស្ថាបត្យកម្មដឹកជញ្ជូនច្រើនផ្លូវច្រើនសារមឺត

`mpath` ជាជួរកម្មវិធីស្តង់ប្រតិបត្តិការដឹកជញ្ជូនច្រើនផ្លូវឯករាជ្យ សម្រាប់គោលដ្ឋានឆ្លងទ្វារទ្វារដែលមានពេលយឺតខ្ពស់ ការបាត់បង់ហ្វ្រេមខ្ពស់ និងថាមពលគណនាទាប ប្រើប្រាស់ `hio` ជាមេកានិចអសំណាញ់សម្របសម្រួលរួមបញ្ចូលក្នុងរបៀប finish/ready និងអាងស៊ុបក្តាលសូន្យក្លូប ដើម្បីបំបែកការភ្ជាប់ផ្ទៃបញ្ជា ការបំបែក NAT ការបញ្ចេញច្បាប់បញ្ជាទទួលច្រើនសារមឺត និងការគ្រប់គ្រងការរាំងស្ទះតាមស្ត្រីម ទៅជាក្រុម crate ដែលអាចដកចេញបាន។

## ព្រំដែនម៉ូឌុល និង topology របស់ការពឹងផ្អែក

```mermaid
flowchart TD
  App["កម្មវិធីជាន់លើ ឬបណ្ដាញបិទសិប្បកម្ម"] --> Boot["mpath-boot (Dual-stack 4 ឆានែលបំបែក NAT, STUN, TCP បើកពេលតែមួយ និងដំណើរការ bootstrap)"]
  Msync["msync (ម៉ាស៊ីនសំយូតច្រើនផ្លូវបំបែកជាដំណាក់កាល និង command line)"] --> Boot
  Bbb["bbb (ឯកសារចុង បណ្ដាញខ្សោយច្រើនផ្លូវឆ្លងទ្វារទ្វារ, ការទស្សន៍ទាញក្នុងកន្លែង និងការភ្ជាប់ឡើងវិញដោយមិនដឹង)"] --> Boot
  Bbb --> BbbTerm["bbb-term (កម្មវិធីស្ថានភាពសុទ្ធសាធ VT ការបកស្រាយ, ការសំយូតភាពខុសគ្នា និងការទស្សន៍ទាញក្នុងកន្លែង)"]
  Boot --> Hio["mpath-hio (hio អាងស៊ុបក្តាលសូន្យក្លូប, ពេលប្រតិបត្តិការ UDP/TCP ឆានែល និងស្រទាប់ប្រមូលផ្ដុំ)"]
  Boot --> Obfs["mpath-obfs (ការលាយឡំស្ត្រីមផ្អែក ihash និងការដកចេញ session O(1))"]
  Boot --> Punch["mpath-punch (យុទ្សាសាយបំបែក NAT dual-stack, DualStackProfile និងក្រុមបញ្ជាសម្របសម្រួល)"]
  Boot --> PubIp["mpath-pubip (ការរកឃើញ public network dual-stack, BT IPv6 DHT និងការស្ដាប់បណ្ដាញ)"]
  Boot --> Ssh["mpath-ssh (ឆានែលបញ្ជា hio ដើមតម្រូវការ SSHv2)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (ការបកស្រាយ DoH ច្រើនប្រភព និងតម្រងការឧបត្ថម្ភពុិល)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (កម្មវិធីស្ថានភាពច្រើនផ្លូវ sans-I/O)"]
  Hio --> Ctl["mpath-ctl (ការដំណើរការ bootstrap បញ្ជា និងសញ្ញាសម្របសម្រួល)"]
  Hio --> Punch
  Hio --> Link["mpath-link (អាសយដ្ឋានឆានែល និង AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion និង static enum ច្រើនយុទ្សាសាយ)"]

  Sim["mpath-sim (publish=false សេមុលយ៉ាសបណ្ដាញពពូរ និង relay ប្រើប្រាស់វិញ)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## ការសម្របសម្រួលស្រទាប់បញ្ជា និងដំណើរការបំបែក NAT

`mpath-ctl` ពឹងផ្អែកតែលើ `mpath-codec` និង `thiserror` មិនភ្ជាប់ជាមួយ NAT ការរក្សាទុកប្រភេទ យុទ្សាសាយបំបែក NAT ឬ data plane។ សញ្ញាទាំងអស់ត្រូវបានដកចេញតាមរយៈកញ្ចប់សារសម្របសម្រួល `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` ដើម្បីបំបែកលំហ routing៖

- `0x0000..=0x00FF`៖ ការចាប់ផ្ដើម session និងការប្រកាសព័ត៌មាន meta ច្រើនផ្លូវ
- `0x0100..=0x01FF`៖ ការផ្លាស់ប្ដូរ profile សមត្ថភាពបំបែក NAT និងការសម្របសម្រួលការជៀសវាងប៉ះទង្គិចពីសងខ្លែង
- `0x0200..=0x02FF`៖ សញ្ញាបំបែក NAT Cone UDP ច្រើន port សហការ
- `0x0300..=0x03FF`៖ សញ្ញាទស្សន៍ទាញ port NAT ស៊ីមេទ្រី និងបំបែក NAT ដោយការ scan រេកម៉ែន
- `0x0400..=0x04FF`៖ សញ្ញាសម្របសម្រួល TCP បើកពេលតែមួយ
- `0x8000..=0xFFFF`៖ ការពង្រីកបញ្ជាតាមការកំណត់និរន្តរសេវាជាន់លើ

```mermaid
sequenceDiagram
  participant A as គោលដ្ឋាន A (mpath-hio / សេមុលយ៉ាស)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as គោលដ្ឋាន B

  A->>Ctl: បង្កើតឆានែលបញ្ជា (SSH stdio / relay / ភ្ជាប់ផ្ទាល់)
  Ctl-->>B: បង្កើតឆានែលបញ្ជាដែលអាចទុកចិត្តបានទ្វេវិទ្យុ
  Note over A,B: ផ្លូវជម្រៀងត្រៀមរួច អាចបង្កើត session តាម RelayLink ដោយមិនពេលរង់

  par ដំណាក់កាលទី១៖ ការផ្លាស់ប្ដូរ profile និងការកំណត់តួ (0x0100)
    A->>B: PunchProfile (NatType, អាសយដ្ឋានជ្រើសរើស, local_nonce)
    B->>A: PunchProfile (NatType, អាសយដ្ឋានជ្រើសរើស, remote_nonce)
  end
  Note over A,B: នៅពេលទ្វេភាគីចាប់ផ្ដើមបំបែក NAT ពេលតែមួយ ប្រើ local_nonce > remote_nonce ដើម្បីដោះស្រាយភាពជាប់ដោយគ្មាន state

  alt លក្ខខណ្ឌភ្ជាប់ផ្ទាល់ពេញលេញ
    Note over A,B: ជ្រើសយុទ្សាសាយតាម 9x9 NAT matrix (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate សញ្ញាសម្របសម្រួលតាមពេលវេលា
    B-->>A: PunchStrategy::respond ឆ្លើយតប និង bind socket ក្នុងកន្លែង
    A<-->B: ការរកឃើញពេលតែមួយស៊ាន់ឌល និងការពិនិត្យ PunchPacket
    Note over A,B: ប្តូរ fd សូន្យ បញ្ជូន Vec<PunchedPath> ទៅ mpath-core សម្រាប់ការប្រមូលផ្ដុំច្រើនផ្លូវ
  else ជញ្ជាំងស៊ីមេទ្រីទប់ស្កាត់ ឬ timeout ផ្លូវកន្លងទុក
    Note over A,B: ចូលដំណើរការកន្លងទុក និងការការពារ blacklist រក្សា RelayLink ជាផ្លូវជម្រៀង
  end
```

## រចនាបែបអសំណាញ់ និងសូន្យក្លូប

- ការបញ្ជូនកម្មវិធី finish ទទួលខុសត្រូវ៖ `AsyncLink<B: OwnedBuf>` តាមរយៈ `send_to(dst, buf)` និង `recv_from(buf)` ត្រឡប់វិញទៅដំណាក់កាលទទួលខុសត្រូវ ជាមួយ `SlabPage` និង `LocalSlabPool` ដើម្បីជំរុញការចែកបង្កើតស៊ុបក្តាលសូន្យក្នុងស្ថានភាពស្ថិរភាព លើ Linux បើកប្រើ `UDP_SEGMENT` ដោយស្វ័យប្រវែង លើ Windows និង macOS ប្រតិបត្តិការរលូន។
- ការបំបែកផ្ទៃបញ្ជា និងផ្ទៃទិន្នន័យ៖ `ControlBootstrap` និង `ControlChannel` មានតែការត្រៀមសញ្ញាដំបូង និងការចែកចាយសារដោយមិនភ្ជាប់ ដែលស្របនឹង SSH stdio, relay, ដឹកជញ្ជូនកំណត់តាមខ្លួន ឬដំណើរការ bootstrap ភ្ជាប់ផ្ទាល់។
- បំបែក NAT ដោយអាចដកចេញបានស៊ីមេទ្រី៖ `PunchStrategy<B, H>` រួមបញ្ចូលសកម្មភាព `initiate` ផ្នែកសកម្ម និង `respond` ផ្នែកធ្វើសកម្ម ដែល Cone, Sym (រួមទាំង EasyTier 84/25 socket array និង LCG port កំហុរពេញវដ្ត) និង TCP បើកពេលតែមួយ យុទ្សាសាយទាំងអស់ត្រូវបានរួមបញ្ចូលក្នុង `mpath-punch`៖ `DualStackProfile` ប្រកួតក្នុងពេលតែមួយ public IPv4, public IPv6, បណ្ដាញ cover/LAN IPv4 (Tailscale / LAN) និង cover IPv6 ច្រើនឆានែលឯករាជ្យ ផ្លូវដំបូងដែលរកឃើញភ្លាមបង្កើត session ឆានែលផ្សេងតាមរយៈ `HioMpPathAdder` បង្កើតផ្លូវពេលពិត MTU ផ្លូវប្រើ IPv4 `1340->1472 B` និង IPv6/cover `1200->1452 B` family ការសាកល្បង ប្រើ `dont_frag_ok` ការការពារ ការបង្រួបបង្រួមសរីដូន `EMSGSIZE` ពេលរង់សូន្យ RTT និងការរកឃើញការខូចប្រមាណបញ្ចូល ត្រូវបានគេចាត់ទុកដោយសកម្មកម្ម និងការសាកល្បងឡើងវិញ។
- ច្រើនផ្លូវអសំណាញ់មិនជ្រាប និងការកត់ត្រា congestion តាមស្ត្រីម៖ ផ្លូវជ្រាប foreach ត្រូវបាន TX កិច្ចការអសំណាញ់ឯករាជ្យ ដើម្បីលុបការជ្រាបបង្វែរនៅក្នុង head of line៖ `StreamClass` ចែក `Highspeed` (gradient ពេលយឺត និង random loss ដកចេញ, trTCM ការកំណត់ស្រទាប់ ដោះសោការសាកល្បងឡើងវិញ) សម្រាប់ high throughput និង on-demand ស្ត្រីម និង `Smooth` សម្រាប់ background sync ស្ត្រីម ជាមួយ ECF/BLEST heterogeneous RTT scheduling ដើម្បីជៀសវាងការជ្រាបបង្វែរពី public និង low latency tunnel ប្រមាណបញ្ចូល៖ TCP ក្រឡាផ្លូវដែលចុះបញ្ជា `RELIABLE_STREAM` កុំបង់ការបញ្ជូនឡើងវិញ និងការគ្រប់គ្រងការរាំងស្ទះជួរបួស។

## ការជ្រើសរើសសេមុលយ៉ាសបណ្ដាញ និង framework ក្នុងខ្លួន

ការប្រៀងធៀបដំណោះស្រាយសេមុលយ៉ាសបណ្ដាញធម្មតាក្នុង Rust ដូចខាងក្រោម៖

| ដំណោះស្រាយ               | របៀបដំណើរការ                                                          | ស្រទាប់ប្រើប្រាស់                               | ភាពសមហារមូរនឹង `hio` និង state machine ដឹកជញ្ជូន                                                                                                 |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | virtual clock ពិតប្រាកដ និង queue ដែលអាចរៀបចំ                         | UDP / QUIC ជួរកម្មវិធីស្តង់ប្រតិបត្តិការ        | គំនិតជិតជាងគេ ប៉ុន្តែមិនសមហារមូរដោយដើមតម្រូវការនឹង `AsyncLink<OwnedBuf>` និង NAT matrix ច្រើនផ្លូវ                                               |
| `turmoil`                | បាំង `tokio::net` ក្នុងការចូលពេលយឺត និងការបាត់បង់                     | Tokio distributed service                       | ភ្ជាប់នឹង `tokio` មិនសមស្របសម្រាប់ sans-I/O និង `hio`                                                                                            |
| `madsim`                 | ផ្ដាសវាយ Tokio runtime និងរំលោភ clock និង random source               | Tokio ក្លើត់ការតេសាពិតប្រាកដ                    | ភ្ជាប់ខ្លាំងនឹង `tokio` ធ្វើឱ្យ coupling ខ្លាំងនៅ runtime                                                                                        |
| `Linkem`                 | Linux `netns` និង kernel `netem` virtual NIC                          | Linux ការតេសា black box ពិត                     | ពឹងផ្អែក root permission Linux មិនអាចក្តារឡើងវិញ millisecond level លើ macOS ក្នុងកន្លែង                                                          |
| [mpath-sim](./mpath-sim) | discrete event clock ពិតប្រាកដ, `LinkProfile` និង 9-state virtual NAT | កម្លាំង protocol, NAT punching និង `hio` driver | ការពឹងផ្អែក runtime ខាងក្រៅសូន្យ គាំទ្រការក្តារឡើងវិញ millisecond level ក្នុង 10s សម្រាប់ WAN loss, ISP token bucket កំណត់អត្រា និង NAT punching |

Package សេមុលយ៉ាសកំណត់ `publish = false` ក្នុង `Cargo.toml` បញ្ហាអាចក្តារឡើងវិញ និងដាក់កែឡើងវិញ offline ក្នុង [mpath-sim](./mpath-sim) ជាដំបូង មុនពេលធ្វើការតេសា public network ពិតលើម៉ាស៊ីនច្រើន។

## បញ្ជីម៉ូឌុល

Workspace មាន 17 packages ដែលមាន cohesion ខ្ពស់ បើកប្រើសូន្យ `Arc` / `Mutex` / អថេរ atomic និង `ihash` ពេញលេញ static gate៖

### ស្រទាប់ interface មូលដ្ឋាន និង protocol

- [mpath-codec](./mpath-codec)៖ ក្បួនបកប្រែ binary កំណត់ `Reader`, `Writer`, `Encode` និង `Decode`។
- [mpath-link](./mpath-link)៖ ម៉ូឌែលអាសយដ្ឋានឆានែល និង capability bit ដោយគ្មាន coupling runtime កំណត់ zero-copy អសំណាញ់ `AsyncLink<B: OwnedBuf>`។
- [mpath-ctl](./mpath-ctl)៖ ការដកចេញផ្ទៃបញ្ជា ការភ្ជាប់ និង abstract ឆានែលសញ្ញា កំណត់ `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` និង domain-based `ControlMsg`។
- [mpath-doh](./mpath-doh)៖ ក្បួនបកស្រាយ RFC 8484 DoH ច្រើនប្រភពផ្អែក `hio` មាន whitelist bootstrap IP ក្នុង និងខាងក្រៅ, hedge race និងការតម្រងការឧបត្ថម្ភពុិល។
- [mpath-nat](./mpath-nat)៖ ម៉ូឌែល `NatType` 9-state, RFC 5389 STUN codec, `NatClassifier` និង NAT-PMP (RFC 6886) / PCP (RFC 6887) stateless codec។
- [mpath-pubip](./mpath-pubip)៖ ការរកឃើញ public IPv4 / IPv6 dual-stack, ការដកចេញ address បណ្ដាញ cover (Tailscale/WireGuard), BT IPv6 Mainline DHT (BEP 32 / BEP 42) និង cold start ការតំណាង mirror ក្រសួង, cross-platform ការចាប់សកម្មភាព offline event និង cross-core SPSC cache។
- [mpath-obfs](./mpath-obfs)៖ គាំទ្រ ultra-fast `ihash` obfuscation header (20 បៃ) និង single-pass hardware `AES-128/256-GCM` / `AEGIS-128L` AEAD (32 បៃ) រួមជាមួយ `O(1)` session demultiplexing និង `2048`-bit sliding window replay protection។

### ស្រទាប់ការគ្រប់គ្រងការរាំងស្ទះ, kernel, NAT punching និង runtime

- [mpath-cc](./mpath-cc)៖ ម៉ាស៊ីនការគ្រប់គ្រងការរាំងស្ទះ static enum ច្រើនយុទ្សាសាយ (`Congestion` ចែកចាយ `CoreState` រួមគ្នា រួមបញ្ចូល `Highspeed`, `Smooth`, `Balanced`, `Fixed` យុទ្សាសាយ និង hot switching)។
- [mpath-core](./mpath-core)៖ កម្មវិធីស្ថានភាពច្រើនផ្លូវ ARQ sans-I/O សុទ្ធសាធ ផ្ដល់ឱ្យ space លេខ package ឯករាជ្យ, `FlightRing` fixed-length ring in-flight tracking, រង្វង់ bit រត់ `RecvBitmap`, កាត់ផ្លូវ 64-bit `SNACK`, `ACK_FREQUENCY` ការកាត់បន្ថយពេលរត់, `SkipSeq` ចេញ, `RELIABLE_STREAM` bypass, micro-redundancy tail ក្លូប និង `on_datagram_bytes` zero-copy ទទួលផ្លូវ។
- [mpath-punch](./mpath-punch)៖ ការសម្របសម្រួល NAT punching dual-stack ក្នុងពេលតែមួយ និង ការអនុវត្តច្រើនយុទ្សាសាយ មាន `DualStackProfile`, `PunchCoordinator` និង Cone UDP (`0x0200`), ស៊ីមេទ្រី NAT ការទស្សន៍ទាញ scan ផ្ទុក (`0x0300`), TCP បើកពេលតែមួយ (`0x0400`) យុទ្សាសាយ។
- [mpath-hio](./mpath-hio)៖ អាងស៊ុបក្តាលសូន្យក្លូប single-core អសំណាញ់ runtime និង ឆានែលដឹកជញ្ជូនផ្អែក `hio` ផ្ដល់ `SlabPage`, `LocalSlabPool`, ការបញ្ចេញច្បាប់បញ្ជាទទួលដំណក់ និង `UDP_SEGMENT` / `ECN_ECT0` offload, 4-level bit `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` dynamic បង្កើតផ្លូវពេលពិត និង dead path slot រើសរើស និង `MpShardHandle`។
- [mpath-boot](./mpath-boot)៖ ឆានែល NAT punching dual-stack 4 ឆានែលដែលអាចប្រើប្រាស់វិញ, UDP ប្រកួត, TCP បើកពេលតែមួយ, hot ប្រមូលផ្ដុំ និង roaming ដំណើរការ bootstrap សម្រាប់ `msync` និង `bbb` កម្មវិធីជាន់លើភ្ជាប់ផ្ទាល់។
- [mpath-ssh](./mpath-ssh)៖ ឆានែលផ្ទៃបញ្ជា អសំណាញ់ SSHv2 ដើមតម្រូវការផ្អែក `hio` មិនចាំបាច់បង្កើត external `ssh` process អាចផ្ទាត់ `ControlMsg` តាម standard stream។

### ឯកសារចុង, ម៉ាស៊ីនសំយូត និង package សេមុលយ៉ាស

- [bbb-term](./bbb-term)៖ ម៉ាស៊ីនស្ថានភាពសម្អែងដែលមិនពឹងផ្អែកលើកម្មវិធីដំណើរការ (ម៉ាស៊ីនវិភាគ VT, ការគណនាភាពខុសគ្នានៃក្រឡា Screen, ការវាយសកម្មភាព ANSI បន្ត និងម៉ាស៊ីន echo ប៉ាន់ប្រមាណក្នុងមកយុត្តិធម៌)។
- [bbb](./bbb)៖ ឯកសារចុង អន្តរកម្ម បណ្ដាញខ្សោយច្រើនផ្លូវឆ្លងទ្វារទ្វារ និង ឧបករណ៍អនុវត្ត command line មួយរៀង រួមជាមួយ `mpath-boot` ពេញឆានែល NAT punching, `bbb-term` ការទស្សន៍ទាញ echo និង ការភ្ជាប់ឡើងវិញដោយស្វ័យប្រវែងរលូន។
- [msync](./msync)៖ ម៉ាស៊ីនសំយូតច្រើនផ្លូវលឿនខ្ពស់ បំបែកជាដំណាក់កាល ផ្អែក FastCDC កាត់, ការប្រៀងធៀប range ការរុំ, zero RTT ដំណាក់កាល straight push, `Rc<[ChunkMeta]>` និង cross-core SPSC `ComputePool`, កែសម្រួល `zstd` បញ្ជូនតាម, SSH ការដំណើរការ bootstrap បញ្ជា, OS random fixed ច្រើន port pool និង ការដកចេញ UDP/TCP concurrent ម៉ាស៊ីនសំយូតច្រើនផ្លូវលឿនខ្ពស់។
- [mpath-sim](./mpath-sim)៖ សេមុលយ៉ាសបណ្ដាញ discrete event ពិតប្រាកដ, ISP token bucket កំណត់អត្រា, `ChannelData` relay `RelayLink` ប្រើប្រាស់វិញ, 9-state virtual NAT និង end-to-end failure ចូល និង NAT punching ក្នុងតេសា package (`publish = false`)។
