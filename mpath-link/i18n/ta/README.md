# இயக்கநேர-இல்லா டேட்டாகிராம் இணை

பரிமாற்று அடுக்கிற்கு சாக்கெட் அமைப்பிலிருந்து தனித்த இணை மாதிரியை வரையறுக்கிறது: `LinkAddr` / `LinkMeta` முகவரி, MTU மற்றும் திறன்களை விவரிக்கின்றன; `AsyncLink` / `OwnedBuf` சொந்த உரிமை திருப்பும் பாணி பின்தங்கி அனுப்பு/பெறுவதை விவரிக்கின்றன.

பன்மை பாதை இயந்திரம் `LinkAddr` அடிப்படையில் இணையைத் தேர்ந்தெடுத்து, `LinkCaps` அடிப்படையில் துண்டு செயல்முறை, GSO, ECN மற்றும் MTU ஆய்வைத் தீர்மானிக்கும்; அடிப்படை UDP, TCP, இடையாளம் அல்லது நினைவக லூப்ப்பேகானது என்று தெரியவது தேவையில்லை.

கம்பி வடிவம் [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) மூலம் செயல்படுத்தப்படுகிறது; பின்தங்கி ஓட்டுநர் [hio](https://atomgit.com/net3/hio) உடன் இணைக்க முடியும்.

## பயன்பாடு மற்றும் இடைமுகம்

```rust
//! `LinkAddr` மற்றும் `LinkMeta` ஆகியவற்றை உருவாக்கி போகும்-திரும்பு மொழிப்பரிவர்த்தனை செய்ய விளக்காட்டம்.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // குறியாக்கத்திற்குப் பிறகு அதே வெளையீட்டிலிருந்து மீட்டெடுக்கும்; முகவரி முழுமையாக மீட்கப்பட வேண்டும்
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // இணையை இணைக்கும்போது நிலையான உள்வகை தகவலை ஒருமுறை நிரப்புக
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

### `LinkAddr` மற்றும் `LinkMeta`

`LinkAddr` பல்வகை இணை முகவரிகளை ஒரே மாதிரி அமைப்பில் வெளிப்படுத்துகிறது: `kind`, `port_hint`, 16 பைட் `ip` (IPv4 இது `::ffff:a.b.c.d` என சேமிக்கப்படுகிறது) மற்றும் `scope_id`; நிலையான நீளம் குறியாக்கம் `ADDR_WIRE_LEN` பைட்களாக.

`unspec(kind)` இடப்பதற்றல் முகவரியை உருவாக்குகிறது; `loopback_v4(port)` `127.0.0.1` IPv4 லூப்ப்பேக் இணை முகவரியை உருவாக்குகிறது, தேவையோ மற்றும் லூப்ப்பேக் தரநிலைக்கு பயன்படுத்த; `from_socket_addr` / `from_tcp_addr` `SocketAddr` இலிருந்து உருவாக்குகிறது; `to_socket_addr` UDP/TCP முகவரிகளுக்கு மட்டுமே முடிவைத் தரும்; `is_v4_mapped` IPv4 முன்னுரு ஓட்டுதலை அடையாளம் காட்டுகிறது.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` முகவரி உலக அளவில் பாதைப்படுத்தக்கூடியதா என்பதைத் தீர்மானிக்கும், தனிப்பட்ட நெட்வொர்க் பிரிவுகள், CGNAT, Fake-IP, லூப்ப்பேக், இணை உள்ளூர் மற்றும் ஆவண முகவரிகளை நீக்கும்; `mpath-pubip` மற்றும் `mpath-doh` இந்தத் தீர்மானத்தை மீண்டும் பயன்படுத்துகின்றன.

`LinkMeta` இணைத்த பிறகு மாறாத விவரம்: இணை எண் `id`, வகை `kind`, திறன்கள் `caps`, ஒற்றை பேக்கெட் மேல்வரம்பு `mtu`, GSO அதிகபட்சப் பிரிவு எண்ணிக்கை `gso_max_seg` மற்றும் உள்ளூர் முகவரி `local`.

### விருப்பத்தேர்வு IP மொழிப்பரிவர்த்தனை

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` ஒரு பைட் குடும்பக் குறியீடு (`0` / `4` / `6`) + 4/16 பைட் முகவரியால் விருப்பத்தேர்வு IPv4/IPv6 முனைகளைக் குறியாக்கம் செய்கிறது, `bbb` மற்றும் `msync` கட்டுப்பாட்டு அடுக்கு செய்திகளில் மீண்டும் பயன்படுத்த.

### `LinkKind` மற்றும் `LinkCaps`

`LinkKind` `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` மற்றும் `Custom` ஆகியவற்றை உள்ளடக்கிறது; `is_udp` / `is_tcp` / `is_socket` கிளைக்காகப் பயன்படுத்தப்படுகின்றன.

`LinkCaps` ஒரு `u16` திறன் பிட்கள்:

- `BATCH_SEND` / `BATCH_RECV`: துண்டு அனுப்பு/பெறு.
- `GSO` / `GRO`: அனுப்பு பிரிவு தரநிலையமைப்பு மற்றும் பெறு கூட்டு.
- `ECN`: ECN குறியீட்டை படிக்கவும் எழுதவும்.
- `IPV6`: IPv6 இணை.
- `LOCAL_ONLY`: இயந்திரத்தில் மட்டுமே கிடைக்கும்.
- `RELIABLE_STREAM`: நம்பகமான வரிசைப்படுத்தப்பட்ட ஸ்ட்ரீம் தங்கு, பேக்கெட் நிலை மீண்டும் அனுப்பு மற்றும் நெரிசல் கட்டுப்பாட்டைத் தவிர்க்க.
- `MULTIPLEX_RELAY`: இடையாளம் மீண்டும் பயன்படுத்தல் ஃப்ரேம் வடிவம்.
- `MAY_FRAGMENT`: பாகங்களாகப் பிரிவது தவிர்க்கப்படாது, மேல்நோக்கிய MTU ஆய்வைத் தவிர்க்க.

### `RxMeta`

பெறு முடிவு உள்வகை தகவல்: `len` பயனுள்ள பைட் எண்ணிக்கை, `src` எதிர் முனை முகவரி, `gso_seg` கூட்டுப் பிரிவு எண்ணிக்கை, `ecn` ECN பிட்கள், `head` நேரடி உரை தொடக்க இடப்பிழை மற்றும் `buf_idx` துப்பாசணி எண். `plain` தரநிலையமைப்பு தகவலற்ற மதிப்பை உருவாக்குகிறது.

### `AsyncLink` மற்றும் `OwnedBuf`

`OwnedBuf` குளம் வெளையீட்டின் சொந்த உரிமை அபிலட்சணம்: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (தாங்கு திறன் போதாது `false` தரும்), `truncate`, `capacity`, மேலும் விருப்பத்தேர்வு `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` இந்த அம்சத்தைச் செயல்படுத்துகிறது.

`AsyncLink<B: OwnedBuf>` இயக்கநேரத்துடன் இணைக்காது, திரும்பும் தளர்வு `Send` கட்டுப்பாட்டில்லை:

- `meta`: `&LinkMeta` தரும்.
- `send_to(dst, buf)` / `recv_from(buf)`: அனுப்பு/பெறு பிறகு வெளையீட்டைத் திருப்பிக்கொடுக்கும், `(முடிவு, buf)` தரும்.
- `recv_meta_from(buf)`: `RxMeta` சேர்த்து; `recv_meta_bytes` நேரடியாக `BytesMut` இல் பெறும், ஆதரிக்கப்படாத பின்கட்டு `Unsupported` தரும்.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: தடை இல்லாத வேகப் பாதை, `None` என்பது `WouldBlock` அல்லது ஆதரிக்கப்படாததைக் குறிக்கும்.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: தலைப்பை முன்னரே ஒதுக்கு, இடத்தில் மூடல் மற்றும் தயார் வெளையீட்டை அனுப்பு.
