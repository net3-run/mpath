# રનટાઇમ ડેટાગ્રામ લિંક વગર

ટ્રાન્સફર લેયર માટે સોકેટ ઈમ્પ્લિમેન્ટેશનથી અલગ કરેલ લિંક મોડેલ વ્યાખ્યાયિત: `LinkAddr` / `LinkMeta` સંબંધિત, MTU અને ક્ષમતા વર્ણવે છે, `AsyncLink` / `OwnedBuf` માલિકી-પરત-કરી એસિંક્રનસ સેન્ડ/રિસીવ વર્ણવે છે.

મલ્ટિ-પેથ એન્જિન `LinkAddr` પ્રમાણે લિંક પસંદ કરે છે, `LinkCaps` પ્રમાણે બેચ પ્રોસેસિંગ, GSO, ECN અને MTU પ્રોબિંગ નક્કી કરે છે, ટેકેલ હેઠળ UDP, TCP, રિલે કે મેમરી લૂપબેક છે એની જાણ લેવી પડતી નથી.

વાયર ફોર્મેટ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) દ્વારા અંદાજાયેલ છે; એસિંક્રનસ ડ્રાઇવ [hio](https://atomgit.com/net3/hio) સાથે જોડી શકાય છે.

## વાપરો અને ઇન્ટરફેસ

```rust
//! `LinkAddr` અને `LinkMeta` બનાવવા અને રાઉન્ડ-ટ્રિપ એન્કોડિંગ/ડિકોડિંગ નું ઉદાહરણ.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // એન્કોડિંગ પછી એ જ બફરથી ડિકોડ કરતાં, સંબંધિત સંપૂર્ણપણે પુનઃસ્થાપિત થવું જોઈએ
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // લિંક બાંધતાં સ્ટેટિક મેટા ડેટા એકવાર ભરો
  let meta = LinkMeta {
    id: LinkId(1),
    kind: LinkKind::UdpV4,
    caps: LinkCaps::BATCH_SEND | LinkCaps::BATCH_RECV,
    mtu: 1472,
    gso_max_seg: 1,
    local: addr,
  };
  assert!(meta.kind.is_udp());
  Ok(())
}
```

### `LinkAddr` અને `LinkMeta`

`LinkAddr` એકરૂપ લેઆઉટ વડે વિવિધ લિંક સંબંધિત દર્શાવે છે: `kind`, `port_hint`, 16 બાઇટ `ip` (IPv4 `::ffff:a.b.c.d` તરીકે સંગ્રહાય છે) અને `scope_id`, નિશ્ચિત-લંબાઈ એન્કોડિંગ `ADDR_WIRE_LEN` બાઇટ માં.

`unspec(kind)` પ્લેસહોલ્ડર સંબંધિત બનાવે છે; `loopback_v4(port)` `127.0.0.1` નો IPv4 લૂપબેક લિંક સંબંધિત બનાવે છે, ટેસ્ટિંગ અને લૂપબેક બેઝલાઇન માટે; `from_socket_addr` / `from_tcp_addr` `SocketAddr` થી બનાવે છે; `to_socket_addr` ફક્ત UDP/TCP સંબંધિત માટે પરિણામ પરત કરે છે; `is_v4_mapped` IPv4 મેપ્ડ પૂછકી શોધે છે.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` સંબંધિત વલય-રૌટેબલ છે કે નહીં તે તપાસે છે, પ્રાઇવેટ નેટવર્ક રેન્જ, CGNAT, Fake-IP, લૂપબેક, લિંક-લોકાલ અને દસ્તાવેજીકૃત સંબંધિત બાદ કરે છે; `mpath-pubip` અને `mpath-doh` આ જ ચકાસણી પુનઃવપરાસ કરે છે.

`LinkMeta` બાંધકામ પછી ફેરવતું નથી તેવું વર્ણન છે: લિંક નંબર `id`, પ્રકાર `kind`, ક્ષમતા `caps`, એકલ પેકેટ મર્યાદા `mtu`, GSO મહત્તમ સેગમેન્ટ સંખ્યા `gso_max_seg` અને લોકલ સંબંધિત `local`.

### વૈકલ્પિક IP એન્કોડિંગ/ડિકોડિંગ

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` 1 બાઇટ ફેમિલી માર્કર (`0` / `4` / `6`) + 4/16 બાઇટ સંબંધિત વડે વૈકલ્પિક IPv4/IPv6 એન્ડપોઇન્ટ એન્કોડ કરે છે, `bbb` અને `msync` ના કંટ્રોલ પ્લેન પેકેટ માટે પુનઃવપરાસ.

### `LinkKind` અને `LinkCaps`

`LinkKind` `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` અને `Custom` કવર કરે છે; `is_udp` / `is_tcp` / `is_socket` બ્રાંચિંગ માટે.

`LinkCaps` `u16` ક્ષમતા બિટ છે:

- `BATCH_SEND` / `BATCH_RECV`: બેચ સેન્ડ/રિસીવ.
- `GSO` / `GRO`: સેન્ડ સેગમેન્ટેશન ઓફલોડ અને રિસીવ એગ્રિગેશન.
- `ECN`: ECN માર્કર લખ/વાંચ સહાય.
- `IPV6`: IPv6 લિંક.
- `LOCAL_ONLY`: ફક્ત લોકલ મશીન ઉપલબ્ધ.
- `RELIABLE_STREAM`: વિશ્વસનીય ક્રમાંકિત સ્ટ્રીમ વહન, પેકેટ-સ્તર રિટ્રાન્સમિશન અને કન્જેસ્ટન કંટ્રોલ છોડે છે.
- `MULTIPLEX_RELAY`: રિલે મલ્ટિપ્લેક્સિંગ ફ્રેમ ફોર્મેટ.
- `MAY_FRAGMENT`: ફ્રેગમેન્ટેશન મુકતી ગેરંટી નથી, ઉપર MTU પ્રોબિંગ છોડે છે.

### `RxMeta`

રિસીવ પૂર્ણ મેટા ડેટા: `len` નિયમિત બાઇટ સંખ્યા, `src` કૉન્ટરપાર્ટી સંબંધિત, `gso_seg` એગ્રિગેટેડ સેગમેન્ટ સંખ્યા, `ecn` ECN બિટ, `head` પ્લેન્ટેક્સ્ટ શરૂઆત ઓફસેટ અને `buf_idx` સ્લોટ ઇન્ડેક્સ. `plain` ઓફલોડ-મુક્ત ડિફૉલ્ટ મૂલ્ય બનાવે છે.

### `AsyncLink` અને `OwnedBuf`

`OwnedBuf` પૂલ્ડ બફર ની માલિકી એબ્સ્ટ્રેક્શન છે: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (ક્ષમતા અપૂરતી હોય તો `false` પરત કરે છે), `truncate`, `capacity`, અને વૈકલ્પિક `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` આ ટ્રેઇટ અમલ કરે છે.

`AsyncLink<B: OwnedBuf>` રનટાઇમ સાથે બાંધેલ નથી, પરત કરવામાં આવેલું ફ્યૂચર `Send` સંકેત વગર:

- `meta`: `&LinkMeta` પરત કરે છે.
- `send_to(dst, buf)` / `recv_from(buf)`: સેન્ડ/રિસીવ પછી બફર પરત કરે છે, `(પરિણામ, buf)` પરત કરે છે.
- `recv_meta_from(buf)`: `RxMeta` સાથે; `recv_meta_bytes` સીધું `BytesMut` માં લે છે, અવિનિયોજિત બેકએન્ડ `Unsupported` પરત કરે છે.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: નોન-બ્લોકિંગ ફાસ્ટ પાથ, `None` `WouldBlock` અથવા અવિનિયોજિત દર્શાવે છે.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: હેડર રિઝર્વ, ટ્રેસ-પ્રેસ એન્કેપ્સ્યુલેશન અને તૈયાર બફર સેન્ડ કરવું.
