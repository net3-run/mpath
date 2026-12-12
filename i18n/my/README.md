# မိုလိုအက်ပ်သွက် မိုလိုအယ်ကြီး အားလှပ်ဂဖ်ဒိုးရ

`mpath` သည် မြင့်လေးလျင်၊ မြင့်လျှော့၊ ငြိမ့်ရင်းစွမ်းအားရှိသော ကွဲပြားသောပလက်ဖုရမ် node များအတွက် ချွန်ဝင်း မိုလိုအက်ပ်သွက် အားလှပ် protocol stack ဖြစ်ပြီး၊ `hio` completion/ready ပုံစုံ unified async driver နှင့် သုညကူးပြောင်း buffer pool ကို အသုံးပြုကာ control plane ချိတ်ဆက်မှု၊ NAT ပေါက်ဖောက်ခြင်း၊ မိုလိုအယ်ကြီး send/recv နှင့် စတရီးမ်အလိုက် congestion control များကို ချွန်ဝင်း crate များအဖြစ် ခွဲခြားထားသည်။

## module ဘယ်အိုနယ် နှင့် dependency topology

```mermaid
flowchart TD
  App["မပိုတင်လျှောက်ခက် သို့မဟုတ် virtual network"] --> Boot["mpath-boot (dual-stack 4 လမ်းကြောင်း ပေါက်ဖောက်ခြင်း, STUN, TCP တစ်ပြိုင်နက် ဖွင့်ခြင်းနှင့် ပြန်သုံးမှု bootstrap)"]
  Msync["msync (မိုလိုအက်ပ်သွက် တိုးချဲ့ sync engine နှင့် command line)"] --> Boot
  Bbb["bbb (ကွဲပြားသောပလက်ဖုရမ် မိုလိုအက်ပ်သွက် ငြိမ့်ရင်း network terminal, ပြင်ပတွင် ခန့်မှန်းခြင်းနှင့် မသိရှိရသော ပြန်ချိတ်ဆက်မှု)"] --> Boot
  Bbb --> BbbTerm["bbb-term (pure state machine VT parse, ကွဲခြားမှု sync နှင့် ပြင်ပတွင် ခန့်မှန်းခြင်း)"]
  Boot --> Hio["mpath-hio (hio သုညကူးပြောင်း runtime, UDP/TCP carrier နှင့် assembly layer)"]
  Boot --> Obfs["mpath-obfs (ihash အခြေပြု stream obfuscation နှင့် O(1) session demultiplex)"]
  Boot --> Punch["mpath-punch (dual-stack ပေါက်ဖောက်ခြင်း strategy, DualStackProfile နှင့် coordinator)"]
  Boot --> PubIp["mpath-pubip (dual-stack public network probe, BT IPv6 DHT နှင့် network monitor)"]
  Boot --> Ssh["mpath-ssh (native hio SSHv2 control channel)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (မိုလိုအရင်း DoH resolve နှင့် ပိုးသိုးမှုကာကွယ် filter)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O မိုလိုအက်ပ်သွက် state machine)"]
  Hio --> Ctl["mpath-ctl (control bootstrap နှင့် unified signaling)"]
  Hio --> Punch
  Hio --> Link["mpath-link (link address နှင့် AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion နှင့် မိုလို strategy static enum)"]

  Sim["mpath-sim (publish=false discrete network simulation နှင့် reuse relay)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## control layer coordination နှင့် ပေါက်ဖောက်ခြင်း ဖြစ်စဉ်

`mpath-ctl` သည် `mpath-codec` နှင့် `thiserror` ကိုသာ dependency ထားပြီး NAT classification, ပေါက်ဖောက်ခြင်း strategy သို့မဟုတ် data plane နှင့် coupling မရှိပါ။ အမျိုးအစားစုံ signaling သည် unified message envelope `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` ကိုအသုံးပြု၍ routing space ကို ခွဲခြားထားသည်-

- `0x0000..=0x00FF`။ session initialize နှင့် မိုလိုအက်ပ်သွက် metadata ညှိနှိုင်းမှု
- `0x0100..=0x01FF`။ ပေါက်ဖောက်ခြင်း ability profile exchange နှင့် နှစ်ဖက် head-on collision ကာကွယ် coordination
- `0x0200..=0x02FF`။ Cone UDP မိုလို port coordinated punch-through signaling
- `0x0300..=0x03FF`။ symmetric NAT port prediction နှင့် frequency-sweep punch-through signaling
- `0x0400..=0x04FF`：TCP တစ်ပြိုင်နက်တည်း ဖွင့်ခြင်း ညှိနှိုင်းရေး အချက်ပြ
- `0x8000..=0xFFFF`- အပေါ်လွှာ လုပ်ငန်း စိတ်ကြိုက် ထိန်းချုပ်မှု တိုးချဲ့မှု

```mermaid
sequenceDiagram
  participant A as node A (mpath-hio / simulation)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as node B

  A->>Ctl: control channel ချိတ်ဆက်မှု (SSH stdio / relay / direct)
  Ctl-->>B: နှစ်လမ်းစွမ်း reliable control channel တည်ဆောက်ခြင်း
  Note over A,B: fallback path အသင့်ဖြစ်ပြီး RelayLink မှတစ်ဆင့် သုညလစော session တည်ဆောက်နိုင်

  par အဆင့် ၁။ profile exchange နှင့် role arbitration (0x0100)
    A->>B: PunchProfile (NatType, candidate address, local_nonce)
    B->>A: PunchProfile (NatType, candidate address, remote_nonce)
  end
  Note over A,B: နှစ်ဖက် တစ်ပြိုင်နက် punch-through ဖြစ်စေပါက local_nonce > remote_nonce အရ stateless ဖြင့် head-on collision deadlock ကို ဖြေလျှော့သည်

  alt direct connection condition ဖြည့်ဝပါက
    Note over A,B: 9x9 NAT matrix အရ strategy ရွေးချယ်ခြင်း (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate ပူးပေါင်းဆောင်ရွက်မှု အချိန်သတ်မှတ် အချက်ပြစနစ်
    B-->>A: PunchStrategy::respond ပြန်ကြားပြီး local socket ချိတ်ဆက်ခြင်း
    A<-->B: တစ်လုံးတည်း handle ဖြင့် concurrent probe နှင့် PunchPacket verify
    Note over A,B: သုည fd switch ဖြင့် Vec<PunchedPath> ကို mpath-core မိုလိုအက်ပ်သွက် aggregation သို့ handover
  else symmetric wall block သို့မဟုတ် path timeout backoff
    Note over A,B: backoff နှင့် blacklist protection သို့ ဝင်ရောက်၊ RelayLink fallback path ကို ထားရှိ
  end
```

## async နှင့် သုညကူးပြောင်း design

- Completion-style ownership transfer- `AsyncLink<B: OwnedBuf>` သည် `send_to(dst, buf)` နှင့် `recv_from(buf)` မှတစ်ဆင့် buffer ownership ကို မူလလမ်းကြောင်းအတိုင်း ပြန်သွင်းခြင်း၊ `SlabPage` နှင့် `LocalSlabPool` နှင့် ပေါင်းစပ်ကာ steady-state သုည heap allocation ကို ပြီးမြောက်အောင် ကျရောက်စေပြီး၊ Linux တွင် `UDP_SEGMENT` batch ကို auto-enable၊ Windows နှင့် macOS တွင် seamless ဖြင့် လည်ပတ်သည်။
- Control plane နှင့် data plane ခွဲခြားခြင်း- `ControlBootstrap` နှင့် `ControlChannel` သည် initial signaling ချိတ်ဆက်မှုနှင့် decoupled message dispatch ကိုသာ တာဝန်ယူပြီး SSH stdio, relay, custom transport သို့မဟုတ် direct bootstrap ကို adapt လုပ်သည်။
- Symmetric pluggable punch-through- `PunchStrategy<B, H>` တစ်ပြိုင်နက် wrap လုပ်ပြီး active-side `initiate` နှင့် passive-side `respond` ကို ပေါင်းစပ်ထားကာ Cone, Sym (EasyTier 84/25 socket array နှင့် full-period LCG port spray ပါဝင်) နှင့် TCP simultaneous open strategy များအားလုံး `mpath-punch` တွင် ပေါင်းစပ်ထားသည်။ `DualStackProfile` သည် public IPv4, public IPv6, overlay/LAN IPv4 (Tailscale / LAN) နှင့် overlay IPv6 စုစုပေါင်း 4 independent channel တွင် တစ်ပြိုင်နက် concurrent contend လုပ်ပြီး၊ ပထမ channel မှာ hit ဖြစ်သည်နှင့် session တည်ဆောက်၊ ကျန် channel များကို `HioMpPathAdder` မှတစ်ဆင့် online hot aggregation လုပ်သည်။ path MTU သည် IPv4 `1340->1472 B` နှင့် IPv6/overlay `1200->1452 B` ခွဲခြား probe လုပ်ကာ၊ `dont_frag_ok` protection, `EMSGSIZE` သုည RTT upper-bound narrowing နှင့် mixed-stream blackhole detection နှင့် ပေါင်းစပ်၍ on-demand downgrade re-probe လုပ်သည်။
- Async non-blocking multi-path နှင့် per-stream congestion scheduling- တစ်လမ်းကြောင်းချင်း blocking path သည် independent TX task ဖြင့် async drain လုပ်ကာ slow-path head-of-line blocking ကို ပြီးမြောက်အောင် ဖြေလျှော့သည်။ `StreamClass` သည် high-throughput နှင့် on-demand stream အတွက် `Highspeed` (latency gradient နှင့် random packet loss decoupled, trTCM rate-limit adaptive unlock re-probe) ကို assign လုပ်ပြီး၊ background sync stream အတွက် `Smooth` ကို assign၊ ECF/BLEST heterogeneous RTT scheduling နှင့် ပေါင်းစပ်ကာ public network နှင့် low-latency tunnel mixed-run မှ reordering block ကြောင့် ဖြစ်ပေါ်နိုင်ခြေကို ကာကွယ်သည်။ `RELIABLE_STREAM` declare လုပ်ထားသော TCP sub-path သည် packet-level retransmit နှင့် secondary congestion control ကို skip လုပ်သည်။

## network simulation selection နှင့် built-in framework

Rust တွင် ကိုယ်လက်ထံရှိ network simulation approach များကို အောက်ပါအတိုင်း နှိုင်းယှဉ်ထားသည်-

| approach                 | လည်ပတ်ပုံစုံ                                                                | သုံးစွဲသင့် layer                                       | `hio` နှင့် transmission state machine နှင့် compatibility                                                                                                  |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | deterministic virtual clock နှင့် composable queue                          | UDP / QUIC ပရိုတိုကိုယ်လပ်                              | approach အနီးစပ်ဆုံးဖြစ်သော်လည်း native ဖြင့် `AsyncLink<OwnedBuf>` နှင့် multi-path NAT matrix ကို adapt မလုပ်နိုင်                                        |
| `turmoil`                | `tokio::net` intercept လုပ်ကာ latency နှင့် packet loss inject              | Tokio မျှဝေဝန်ဆောင်မှု                                  | `tokio` နှင့် bind လုပ်ထားပြီး sans-I/O နှင့် `hio` အတွက် မသုံးနိုင်                                                                                        |
| `madsim`                 | Tokio runtime ကို replace လုပ်ပြီး clock နှင့် random source ကို hijack     | Tokio ကလပ်စ် သေချာစစ်ဆေးမှု                             | `tokio` နှင့် strong-bind၊ heavy runtime coupling ပါဝင်                                                                                                     |
| `Linkem`                 | Linux `netns` နှင့် kernel `netem` virtual NIC                              | Linux real binary black-box stress test                 | Linux root permission မှာ depend ပြီး macOS တွင် local millisecond-level reproduce မလုပ်နိုင်                                                               |
| [mpath-sim](./mpath-sim) | deterministic discrete-event clock, `LinkProfile` နှင့် 9-state virtual NAT | protocol core, punch-through machine နှင့် `hio` driver | external runtime dependency မရှိ၊ 10s အတွင်း millisecond-level WAN packet loss, ISP token-bucket rate-limit နှင့် NAT punch-through ကို reproduce လုပ်နိုင် |

Simulation package သည် `Cargo.toml` တွင် `publish = false` နှင့် set လုပ်ထားပြီး၊ issue များကို [mpath-sim](./mpath-sim) တွင် offline reproduce နှင့် fix လုပ်မှ နောက်ဆုံးတွင် multi-machine public network test ကို လုပ်သည်။

## module list

Workspace တွင် high-cohesion package 17 ခု ပါဝင်ပြီး၊ အားလုံးအတွက် သုည `Arc` / `Mutex` / atomic variable နှင့် full `ihash` static gate ကို enable လုပ်ထားသည်-

### basic interface နှင့် protocol layer

- [mpath-codec](./mpath-codec)။ binary codec၊ `Reader`, `Writer`, `Encode` နှင့် `Decode` ကို define လုပ်သည်။
- [mpath-link](./mpath-link)။ runtime coupling မရှိသော link address နှင့် capability bit model၊ သုညကူးပြောင်း async `AsyncLink<B: OwnedBuf>` ကို define လုပ်သည်။
- [mpath-ctl](./mpath-ctl)။ decoupled control plane ချိတ်ဆက်မှု နှင့် signaling channel abstraction၊ `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` နှင့် domain-separated `ControlMsg` ကို define လုပ်သည်။
- [mpath-doh](./mpath-doh)။ `hio` အခြေပြု multi-source RFC 8484 DoH resolver၊ built-in domestic/overseas bootstrap IP whitelist, hedging race နှင့် poisoning filter ပါဝင်သည်။
- [mpath-nat](./mpath-nat)။ 9-state `NatType` model, RFC 5389 STUN codec, `NatClassifier` နှင့် NAT-PMP (RFC 6886) / PCP (RFC 6887) stateless codec။
- [mpath-pubip](./mpath-pubip)။ dual-stack public IPv4 / IPv6 probe, overlay (Tailscale/WireGuard) address separate-track extract, BT IPv6 Mainline DHT (BEP 32 / BEP 42) နှင့် university mirror cold start, cross-platform disconnection event monitor နှင့် cross-core SPSC cache။
- [mpath-obfs](./mpath-obfs)။ ultra-fast `ihash` obfuscation header (20 byte) နှင့် single-pass hardware `AES-128/256-GCM` / `AEGIS-128L` AEAD (32 byte) ကို support လုပ်ပြီး၊ `O(1)` session demultiplex နှင့် `2048` bit sliding window replay protection နှင့် ပေါင်းစပ်ထားသည်။

### congestion control, kernel, ပေါက်ဖောက်ခြင်း နှင့် runtime layer

- [mpath-cc](./mpath-cc)။ multi-policy static enum congestion control engine (`Congestion` ဖြင့် shared `CoreState` ကို promote၊ `Highspeed`, `Smooth`, `Balanced`, `Fixed` policy များ နှင့် hot-switch ပါဝင်သည်)။
- [mpath-core](./mpath-core)။ pure sans-I/O multi-path ARQ state machine၊ independent sequence number space, `FlightRing` fixed-length ring in-flight tracking, sliding bitmap `RecvBitmap`, cross-path 64-bit `SNACK`, `ACK_FREQUENCY` frequency reduction, `SkipSeq` retirement, `RELIABLE_STREAM` bypass, micro-redundant tail packet clone နှင့် `on_datagram_bytes` သုညကူးပြောင်း receive path ကို ပံ့ပိုးပေးသည်။
- [mpath-punch](./mpath-punch)။ dual-stack concurrent punch-through coordination နှင့် multi-policy implementation၊ built-in `DualStackProfile`, `PunchCoordinator` နှင့် Cone UDP (`0x0200`), symmetric NAT prediction frequency-sweep (`0x0300`), TCP simultaneous open (`0x0400`) policy များ။
- [mpath-hio](./mpath-hio)။ `hio` အခြေပြု single-core သုညကူးပြောင်း async runtime နှင့် transmission carrier၊ `SlabPage`, `LocalSlabPool`, batch send/recv နှင့် `UDP_SEGMENT` / `ECN_ECT0` offload, 4-level bitmap `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` dynamic hot-add path နှင့် dead path slot reclaim နှင့် `MpShardHandle` ကို ပံ့ပိုးပေးသည်။
- [mpath-boot](./mpath-boot)။ reusable dual-stack 4-channel punch-through, UDP race, TCP simultaneous open, hot aggregation နှင့် roaming bootstrap layer၊ `msync` နှင့် `bbb` စသည့် upper-layer tool များအတွက် direct connect လုပ်နိုင်သည်။
- [mpath-ssh](./mpath-ssh)။ `hio` native implementation မှတစ်ဆင့် async SSHv2 control plane channel၊ external `ssh` process ကို spawn မလုပ်ဘဲ standard stream မှတစ်ဆင့် `ControlMsg` ကို transmit လုပ်နိုင်သည်။

### application terminal, sync engine နှင့် simulation package

- [bbb-term](./bbb-term)။ runtime dependency မရှိသော terminal state machine (VT parser, Screen grid diff computation, ANSI incremental render နှင့် local speculative echo engine)။
- [bbb](./bbb)။ cross-platform multi-path weak-network interactive terminal နှင့် single-line command execution tool၊ `mpath-boot` full-channel punch-through, `bbb-term` predictive echo နှင့် seamless auto-reconnect နှင့် ပေါင်းစပ်ထားသည်။
- [msync](./msync)။ FastCDC chunking, range digest comparison, သုည RTT incremental direct-push, `Rc<[ChunkMeta]>` နှင့် per-core SPSC `ComputePool`, adaptive `zstd` pass-through, SSH control bootstrap, OS random fixed multi-port pool နှင့် decoupled UDP/TCP concurrency ပေါင်းစပ်ထားသော multi-path high-speed incremental sync engine။
- [mpath-sim](./mpath-sim)။ deterministic discrete-event network simulation, ISP token-bucket rate-limit, `ChannelData` reuse relay `RelayLink`, 9-state virtual NAT နှင့် end-to-end fault injection နှင့် NAT punch-through test package (`publish = false`)။
