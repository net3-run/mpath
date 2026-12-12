# hio-യിൽ അധിഷ്ṭിതമായ മൾട്ടി-പാത്ത് ട്രാൻസ്ഫർ അഡാപ്റ്റർ മേളം

`mpath-hio` sans-I/O-യുടെ [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) സെഷനുകൾ [hio](https://atomgit.com/net3/hio) റണ്ടിംഗ്ടൈമിലേക്ക് സಂയോജിപ്പിക്കുന്നു.

ഒരു റിയാക്ടർ ടാസ്ക് സെഷൻ സ്ഥിതിയെ പിടിച്ചിരിക്കുന്നു; ചില അയക്കൽ/സ്വീകരണ ടാസ്കുകൾ അടിസ്ഥാന ലിങ്കുകൾ നിയന്ത്രിക്കുന്നു; ക്രോസ്-ത്‌ഗ്രെഡ് ഇക്വിറ്റേന്റുകൾ ബൗണ്ടഡ് ഷാർഡ് ഹാൻഡിലുകൾ വഴി റിയാക്ടറുമായി ആശയവിനിമയം നടത്തുന്നു. ഈ crate അഡാപ്റ്റേഷൻ മാത്രം ചെയ്യുന്നു: 제രോ-കോപ്പി പേജ് പൂൾ, UDP/TCP വാഹനങ്ങൾ, പങ്കിടുന്ന പോർട്ട് മൾട്ടിപ്ലെക്സിംഗും പഞ്ചിംഗ് ഹോസ്റ്റും; hio-യുടെ റണ്ടിംഗ്ടൈവും സ്കെഡുലിംഗും വീണ്ടും നടപ്പാക്കുന്നില്ല.

## പ്രകടന താരതമ്യം

${ ./bench/overview.md }

## ഉപയോഗവും ഇന്റർഫേസും

```rust
//! hio റണ്ടിംഗ്ടൈമിൽ ഇട്ടിൾ-ലിങ്ക് UDP മൾട്ടി-പാത്ത് സെഷൻ സ്ഥാപിച്ച് ഒരു റിപ്പോൾ ട്രാൻസ്ഫർ ചെയ്യുന്നതുകാണിക്കുന്നു.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // സർവർ പോർട്ട് 0-ൽ രണ്ട് UDP ലിങ്കുകൾ ബൈൻഡ് ചെയ്യുന്നു; accept-ന് ശേഷമേ യഥാർത്ഥ പോർട്ട് കൈവരിക്കൂ
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // ക്ലയന്റ് അതേ അഡ്രസിൽ രണ്ട് ലിങ്കുകൾ ബൈൻഡ് ചെയ്യുന്നു; സർവറിന്റെ യഥാർത്ഥ അഡ്രസ് ഉപയോഗിച്ച് സമമിത രണ്ട് പാതകൾ സ്ഥാപിക്കുന്നു
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // ഒരു ക്രമബദ്ധം ഉയർന്ന-വേഗത റിപ്പോൾ തുറക്കുന്നു; അയച്ച ഉടനെ FIN-മായി റൈറ്റിംഗ് ദിശ അടയ്ക്കുന്നു
    let stream = client
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    client
      .handle()
      .send(stream, Bytes::from_static(b"hello mpath-hio"), true)
      .await?;

    let chunk = server
      .handle()
      .recv()
      .await
      .ok_or_else(|| io::Error::other("no chunk"))?;
    println!("{} ബൈറ്റ് ലഭിച്ചു", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

പൂർണ്ണ കോഡ് [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs)-ൽ കാണാം.

### `SlabPage` ഉം `LocalSlabPool`-ഉം

`SlabPage` ത്രെഡ്-ലോക്കൽ ഏരിനയിൽ നിന്ന് വരുന്ന പുനർഘടന-യോഗ്യമായ പേജാണ്; `SLAB_CAP` 2 KiB ആണ്. ഇത് `mpath_link::OwnedBuf` നടപ്പാക്കുകയും ഹെഡ് കർസർ ഉപയോഗിച്ച് സംരക്ഷിത സ്പേസ് രേഖപ്പെടുത്തുകയും ചെയ്യുന്നു:

- `clear` / `copy_from` / `try_copy_from`: അതേ മെമ്മറി ബ്ലോക്കിൽ കണ്ടന്റ് പുനഃലേഖനം ചെയ്യുന്നു.
- `reserve_head` / `advance` / `unadvance`: ലിങ്കിൽ സ്ഥാനത്ത് ഹെഡ് ചേർക്കൽ, നീക്കം; പേഴ്ഡ് നീക്കൽ ഇല്ല.
- `prepare_for_rx` / `prepare_len`: സ്വീകരണത്തിന് മുമ്പ് നീളവും റൈറ്റ്-യോഗ്യ ഇടവേവലുകളും ക്രമീകരിക്കുന്നു.

`LocalSlabPool::new(prealloc)` റെന പ്രീആലോക്കേറ്റ് ചെയ്യുന്നു, `take` ഡിഫോൾട്ട് പേജ് എടുക്കുന്നു, `take_for(cap)` `cap` റെക്കൾപ്പെടുത്താൻ പത്തിയുള്ള ഏറ്റവും ചെറിയ പേജ് എടുക്കുന്നു, `SlabPage` `Drop` പ്രവർത്തിക്കുമ്പോൾ ഉടൻ പൂളിലേക്ക് തിരിച്ചു നൽകുന്നു, `trim_idle_rss` ഐഡിൾ സമയത്ത് ഫിസിക്കൽ പേജുകൾ സിസ്റ്റത്തിലേക്ക് തിരികെ നൽകുന്നു.

### UDP-യും TCP-യും വാഹനങ്ങൾ

`HioUdpLink` ട്യൂൺ ചെയ്ത ഒരു UDP സോക്കറ്റിനെ പൊതിയുന്നു; `AsyncLink<SlabPage>` നടപ്പാക്കുന്നു:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: ഏക സോക്കറ്റ് അല്ലെങ്കിൽ ക്രമ പോർട്ട് പൂൾ.
- `bind_reuse_port`: മൾട്ടികോർ വർക്കറുകൾക്ക് ഒരു പോർട്ട് പങ്കിടാൻ; കേണൽ ഫ്ലോ അനുസരിച്ച് വിതരണം ചെയ്തുകൊള്ളും.
- കൺസ്ട്രക്ഷനിൽ GSO-യും ലിനിക്സ് `UDP_GRO`-യും നിരീക്ഷിക്കുന്നു; `with_mtu` നോട്ടിഫൈ ചെയ്ത പാത്ത് MTU-യെ ഓവർറൈഡ് ചെയ്യുന്നു.
- `set_ttl` IPv4 TTL അല്ലെങ്കിൽ IPv6 ഹോപ്പ് കൗണ്ട് ഏർപ്പെടുത്തുന്നു; `set_ecn` ഔട്ട്ഗോയിംഗ് ECN ഫ്ലാഗ് ടോഗിൾ ചെയ്യുന്നു.

`TcpLink` `[u16_be നീളം | പേയ്‌ലോഡ്]` ഫ്രേമിംഗ് ഉപയോഗിച്ച് വിശ്വസ്ത സ്ട്രീം നൽകുന്നു, `LinkCaps::RELIABLE_STREAM` പ്രഖ്യാപിക്കുകയും 2 ബൈറ്റ് റിസർവ്ഡ് ഹെഡർ ഉം സീറോ-കോപ്പി `BytesMut` അഡാപ്റ്റർ ബഫറും ഉപയോഗിച്ച് ഫ്രെയ്ഡ് സെൻഡ/റിസീവ് സൗകര്യം നൽകുകയും ചെയ്യുന്നു (കൂടാതെ `recv_frame_bytes_mut` നേരിട്ട് നിയന്ത്രിക്കാവുന്ന `BytesMut` ഫ്രെയ്‌മുകൾ ഛേദിക്കുന്നു). `connect` ലിങ്ക് സ്ഥാപിക്കുന്നു; `connect_reuse` ഉം `sim_open_reuse` ടിസൈം TCP സിമുൾട്ടേനിയസ് ഓപ്പൻ പിന്തുണയ്ക്കുന്നു; `TcpListener::bind` ഉം `accept` കും കണക്ഷനുകൾ സ്വീകരിക്കുന്നു. `TcpError` ഉം `TcpResult` കും പിശകുകൾ തുകലാക്കുന്നു.

### `HioMpConn`-ഉം `HioMpListener`-ഉം

`HioMpConn` സിംഗിൾ-സെഷൻ കണക്ഷൻ ഹാൻഡിലാണ്; അടിസ്ഥാന റിയാക്ടർ അടച്ചില്ലെത്തോടും റൺ ചെയ്യുന്നു:

- `connect(link_li, peer_addr_li, cfg)`: ക്ലയന്റ് ഡയലിംഗ്; പാതകൾ `(link, peer_addr)` ജോഡികളായി സ്ഥാപിക്കുന്നു.
- `listen(link_li, cfg)`: സർവർ ബൈൻഡ് ചെയ്ത ലിങ്കിൽ സെഷൻ സ്ഥാപിക്കുന്നു.
- `from_punched(role, path_li, cfg)`: പഞ്ചിംഗ് ലഭിച്ച `PunchedPath` നേരിട്ട് ഉപയോഗിക്കുന്നു; ലോക്കൽ-ദൂരദർശനം ഓൺ-ടു-വൺ പെരിപാറ്റ്സ് നിലനിർത്തുന്നു.
- `handle()`: ക്രോസ്-കോർ വർക്കറിന്റെ `&MpShardHandle` ലഭിക്കുന്നു.
- `local_addr_li()`: അടിസ്ഥാന ലിങ്ക് ബൈൻഡിംഗ് അഡ്രസ്.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: റൺ ചെയ്യുന്ന സെഷനിൽ ഹോട്ട്-അഡ് പാത്ത്.
- `path_delivered_li()` / `path_rx_byte_li()`: പാത്ത് തോറും acked / RX ബൈറ്റുകൾ കണക്കാക്കുന്നു.
- `telemetry()`: ഓണിംഗ് തെലിമെട്രി റെഡിംഗ് ഹാൻഡിൾ.
- `into_handle()`: ഹാൻഡിൾ ഉപയോഗിച്ച്, `MpShardHandle` എടുത്ത് ക്രോസ്-ത്‌ഗ്രെഡ് മൂവ് ചെയ്യുന്നു.

`HioMpListener::plan(addr, port_cnt, cfg)` ബൈൻഡിംഗ് പ്ലാനുകൾ രേഖപ്പെടുത്തുക മാത്രം; `accept` സമയത്ത് hio റണ്ടിംഗ്ടൈം സീനേയ്ക്ക് പോർട്ടുകൾ ബൈൻഡ് ചെയ്ത് സർവർ `HioMpConn<HioUdpLink>` മടക്കി നൽകുന്നു; `plan_addr_li` നിർദ്ദിഷ്ട അഡ്രസ് പുനർഘടന ചെയ്യാൻ കഴിയും.

### പങ്കിടുന്ന സെഷൻ ഹാൻഡിൾ `MpSessionHandle`

`HioMpConn`-ഉം `MuxSessionHandle`-ഉം രണ്ടും `Deref` വഴി `MpSessionHandle` പുനർഘടന ചെയ്യുന്നു; റിപ്പോൾ, ഡേറ്റഗ്രാം, ഹാൻഡ്ഷേക്, സെൻഡ് ബോർഡ് മെറ്റോഡുകൾ ഒരിക്കൽ മാത്രം നടപ്പാക്കുന്നു:

- `open_stream` / `send` / `recv`: റിലിയബിൾ റിപ്പോൾ.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: അനന്തരീക്ഷ ഡേറ്റഗ്രാമുകൾ.
- `close`: ഗ്രേസ്ഫുൾ ക്ലോസ്.
- `wait_established` / `is_established`: ഹാൻഡ്ഷേക് പൂർത്തിയായേക്കിയേക്കുക അല്ലെങ്കിൽ പരിശോധിക്കുക.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: സെൻഡ് ബോർഡും പാത്ത് സ്നാപ്ഷറ്റുകളും.
- `handle()`: `MpShardHandle` ലഭിക്കുന്നു.

### `MpShardHandle`

ക്രോസ്-കോർ കൊറേറ്റിംഗുകൾക്കും റിയാക്ടറിനുമിടയിലുള്ള ബൗണ്ടഡ് ഹാൻഡിൾ; `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, ഡേറ്റഗ്രാം അയക്കൽ/സ്വീകരണവും `close`-ഉം പിന്തുണയ്ക്കുന്നു. ഇത് `Rc<RefCell<_>>` സെഷൻ സ്ഥിതി റിയാക്ടർ ത്രെഡിൽ നിന്ന് പുറത്തെടുക്കുന്നത് തടയുന്നു.

### `HioMpMux`-ഉം `MuxSessionHandle`-ഉം

`HioMpMux` ഓബ്ഫസ് സെഷൻ ID പ്രകാരം പങ്കിടുന്ന UDP പോർട്ടും ഒരു TCP ലിസ്നിംഗ് പോർട്ടും പുനർഘടന ചെയ്യുന്നു:

- `new(udp_li, tcp_listener_li)`: സിംഗിൾ-ത്‌ഗ്രെഡ് മൾട്ടിപ്ലക്സർ ആരംഭിക്കുന്നു.
- `register(key, cfg)`: `ObfsKey` വഴി സെഷൻ റജിസ്റ്റർ ചെയ്യുന്നു; `MuxSessionHandle` മടക്കി നൽകുന്നു.
- `attach_udp_link` / `attach_tcp_link`: റോമിംഗ് അല്ലെങ്കിൽ ഫാൾബാക്ക് വാഹനങ്ങൾ നിലവിലുള്ള സെഷനിൽ ഘടിപ്പിക്കുന്നു.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: മാനേജ്മെന്റ് പ്ലേൻ അന്വേഷണങ്ങൾ.
- `send_punch`: പങ്കിടുന്ന UDP സോക്കറ്റിൽ നിന്ന് ഓബ്ഫസ് ചെയ്ത പഞ്ച പ്രോബ് പാക്കറ്റുകൾ അയയ്ക്കുന്നു.
- `dial_mux_tcp`: എതിർവശം പങ്കിടുന്ന TCP ലിസ്നിംഗ് പോർട്ടിലേക്ക് ഡയലിംഗ് ചെയ്ത് ഓഥെന്റിഫിക്കേഷൻ പൂർത്തീക്കുന്നു.

`MuxSessionHandle` `HioMpMux`-ിനുള്ളിൽ റജിസ്റ്റർ ചെയ്ത സിംഗിൾ-സെഷൻ ഹാൻഡിലാണ്:

- `session_id()`: റജിസ്റ്റർ ചെയ്ത സെഷൻ നമ്പർ.
- `path_cnt()`: മൾട്ടിപ്ലക്സർ വഴി റജിസ്റ്റർ ചെയ്ത നിലവിലെ പാത്ത് എണ്ണം.
- ബാക്കി റിപ്പോൾ, ഡേറ്റഗ്രാം, ഹാൻഡ്ഷേക്, സെൻഡ് ബോർഡ് മെറ്റോഡുകൾ `Deref` വഴി `MpSessionHandle` പുനർഘടന ചെയ്യുന്നു.

`mux_driver_cfg`, `mux_runtime_builder` ഉം `tcp_rx_cap`-ഉം സർവർ പ്രോട്ടേസ്റ്റഡ് കോൺഫിഗറേഷൻ നൽകുന്നു.

### പഞ്ചിംഗ് ഹോസ്റ്റ്

`HioPunchHost` [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)-ലെ `PunchHost` നടപ്പാക്കുന്നു; UDP ബൈൻഡിംഗ്, പോർട്ട് പൂൾ, TCP സിംൾടേനിയസ് ഓപ്പൻ, സലിംഗ് ഉം ക്ലോക്ക്-ഉം നൽകുന്നു, പഞ്ചിംഗ് സ്‌ട്രേറ്റജികൾ നേരിട്ട് യഥാർത്ഥ സോക്കറ്റുകളിൽ പ്രവർത്തിക്കാൻ ഇടയാക്കുന്നു.

`ObfsPunchHost::new(key, dir_client)` അതിന് മുകളിൽ [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) ലേയർ വേറെ പൊതിക്കുന്നു, എല്ലാ പഞ്ചിംഗ് സ്‌ട്രേറ്റജികളും ഓബ്ഫസ് ലിങ്കിൽ ട്രാൻസ്‌പേറന്റ് ആയി പ്രവർത്തിക്കാൻ ഇടയാക്കുന്നു; `new_aead256` ഡയറക്ടണൽ AES-256-GCM കീ ഉപയോഗിക്കുന്നു.

### ബന്ധപ്പെട്ട crate-കൾ

- [hio](https://atomgit.com/net3/hio): അടിസ്ഥാന കമ്പ്ലീഷൻ-ബേസ്ഡ് അസിങ്ക്രണസ് റണ്ടിംഗ്ടൈവും സോക്കറ്റുകളും.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): മൾട്ടി-പാത്ത് പ്രോട്ടോക്കോൾ സ്റ്റേറ്റ് മെഷീൻ.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): ലിങ്ക് അബ്സ്ട്രാക്ഷൻ ഉം ബഫർ ട്രെയിറ്റും.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): ഓബ്ഫസക്കേഷൻ ഉം AEAD വാപ്പും.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): പഞ്ചിംഗ് സ്‌ട്രേറ്റജികളും കോർഡിനേഷനും.

## പ്രകടന മൂല്യനിർണയ വിവരണം

${ ./bench/detail.md }
