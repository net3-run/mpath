# Ажиллагаас үл хамаарах NAT traversal зохицуулалт

`mpath-punch` нь NAT-ын цаадах хоёр чиглэлийг нээх үүрэгтэй: хоёр талын NAT-ын төрөл болон нэр дэвшигч хаягийг солилцож, шууд, конус, симметрик эсвэл ретрансляцийн бодлогыг сонгож, илрүүлэлт амжилттай болсон даруйд сессид шууд өгөх боломжтой холболтыг гаргаж өгнө; UDP ашиглах боломжгүй үед TCP-г ашиглан зэрэг нээлт хийж болно.

crate өөрөө socket болон цагийн зүйлээр шууд ажиллахгүй; бүх I/O-г `PunchHost`-оор, бүх сигналыг `PunchSignal`-аар дамжуулдаг тул ижил бодлогыг бодит `hio` орчинд ажилладаг [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) дээр ч, детерминист симулятор [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) дээр ч ажиллуулж болно.

## Ашиглалт ба интерфейс

```rust
//! Хоёр талын NAT-ын төрлөөр traversal бодлогыг сонгож, traversal-ын илрүүлэлтийн пакетыг шалгах жишээ.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Конус NAT нь таамаглах боломжтой симметрик NAT-тай харилцахдаа симметрик талын портын таамаглалыг ашиглана
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Илрүүлэлтийн пакет нь тогтмол 32 байттай бөгөөд magic болон CRC32 шалгалттай
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Хар тал өөрийн nonce-оор Pong хариу илгээнэ
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Бүрэн кодыг [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) дээрээс хараарай.

### Бодлого сонгох

`select_punch_method(local, remote)` нь хоёр талын `NatType`-ыг `UdpNatClass` болгон нэгтгэж (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), дараа нь шийдвэрийн хүснэгтээс `PunchMethod`-ыг олно:

- `Direct`: хоёр тал хоёулаа нийтийн сүлжээнд байгаа тул шууд холбогдоно.
- `Cone`: нэг тал нээлттэй эсвэл хоёр тал хоёулаа конус төрлийн байна.
- `SymToCone`: конус болон симметрик төрлийн хослол.
- `BothEasySym`: хоёр тал хоёулаа таамаглах боломжтой алхмын хэмжээтэй симметрик NAT байна.
- `TcpSimOpen`: UDP зам ашиглах боломжгүй үед дуудлагч тал `TcpPuncher`-ыг тусад нь сонгоно; шийдвэрийн хүснэгт үүнийг буцааж өгөхгүй.
- `RelayOnly`: нэг талын төрөл тодорхойгүй эсвэл хатуу симметрик байвал зөвхөн ретрансляцийн замаар ажиллана.

### `PunchProfile` болон нэр дэвшигч хаягууд

`PunchProfile` нь `nat`, таамаглалын алхмын хэмжээ `stride`, зөрчил шийдвэрлэхэд ашиглах `nonce`, мөн хамгийн ихдээ `MAX_CANDIDATE_CNT` ширхэг `Candidate` агуулна. `Candidate` нь `LinkAddr`, давуу эрэмбэ болон рефлекс хаяг эсэхээс бүрдэнэ. `Encode` / `Decode`-ыг хэрэгжүүлсэн тул хяналтын мессежийн ачаалалд шууд оруулж болно.

### `PunchPacket`

Илрүүлэлтийн пакет нь тогтмол 32 байттай бөгөөд magic болон хувилбарын дараа `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq` дараалан орно; эцсийн 4 байт нь CRC32 байна.

- `ping(session_token, sender_nonce, seq)` нь илрүүлэлт үүсгэнэ.
- `pong(local_nonce)` нь хариу үүсгэнэ.
- `encode_to(buf)` нь буферт бичиж, бичсэн уртыг буцаана.
- `decode_verify(pkt)` нь урт, magic, хувилбар болон CRC32-ыг шалгана.

### `PunchCoordinator`

Traversal-ыг нэг удаа зохицуулах бүрэн явц:

- `negotiate(signal, local, req_id)` нь `PunchProfile`-уудыг солилцож, `nonce`-ын утгаас `GlareRole`-ыг тодорхойлж, холбогдох талын profile, сонгосон арга болон дүрийг буцаана.
- `run_strategy(peer_key, role, ctx, strategy)` нь буцах хугацаа, хар жагсаалт болон симметрик traversal-ын харилцан хаалтын хамгаалалтаар бодлогыг гүйцэтгэж, `Vec<PunchedPath>` буцаана.

`resolve_glare` нь детерминист байдлаар зэрэгцэн эхлүүлэлтийг шийдвэрлэнэ. `PunchBackoff` нь бүтэлгүйтлийн тооноос хамааран экспоненциал хугацаагаар буцна, `PunchBlacklist` нь дараалсан бүтэлгүйтлийн дараа хар талыг түр хориглоно, `SymPunchLock` нь нэгэн үед зөвхөн нэг хүнд симметрик traversal ажиллахыг баталгаажуулна.

### Дотоод бодлогууд

- `ConePuncher`: нэр дэвшигч хаягуудыг солилцсоны дараа хоёр чиглэлд илрүүлэлт илгээнэ; конус NAT-д тохиромжтой.
- `SymPuncher`: `sym_to_cone()` нь конусыг симметриктэй харилцахад, `both_easy_sym()` нь хоёр тал таамаглах боломжтой симметрик байхад ашиглана; дотооддоо `PortSpray`-ыг ашиглан таамагдсан портын ойролцоо портууд руу тарьдаг.
- `TcpPuncher`: ижил локал портыг дахин ашиглан TCP зэрэг нээлт хийж, холболтыг баталгаажуулна.

Тэдгээр нь бүгд `PunchStrategy`-ыг хэрэгжүүлж, `method`, `signal_range`, `initiate` болон `respond`-ыг санал болгодог бөгөөд `PunchCoordinator`-оос дуудагдана.

### `PunchHost` болон `PunchSignal`

`PunchHost` нь I/O болон цагийг абстракцчилна: буфер хуваарилах/буцаан авах, UDP холбох, портын багцыг холбох, TCP зэрэг нээх, унтах, одоогийн цагийг авах, рефлекс хаяг болон TTL-ийн тохиргоог гүйцэтгэнэ. Бодит хэрэгжилтийг `mpath-hio` дахь `HioPunchHost` болон `ObfsPunchHost`-оос, симуляцийн хэрэгжилтийг `SimPunchHost`-оос хараарай.

`PunchSignal` нь зөвхөн `ControlMsg` илгээх болон хүлээн авах шаардлагатай. `CtlPunchSignal` нь аливаа `mpath_ctl::ControlChannel`-ыг сигналын сувгад хувиргаж болно.

### Холбогдох crate-ууд

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT-ын төрөл болон алхмын хэмжээ.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): Хяналтын мессеж болон сигналын сувгууд.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Холболт болон хаягийн абстракц.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Бодит socket хост.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：Тогтмол хост болон NAT загварчлалт.
