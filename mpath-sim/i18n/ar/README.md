# محاكي شبكات حتمية و NAT

`mpath-sim` يتيح بروتوكولات المسارات المتعددة بالعمل في الذاكرة الخالصة: ساعة افتراضية تدفع الأحداث المنفصلة، بوابة NAT من تسع حالات تقرر الإسقاط والتصفية، والروابط تُطبّق التأخير والفقد والحدّ المنصوص عليه حسب الإعدادات، والشفرة ذاتها قادرة على إكمال سيناريوهات WAN على مستوى الدقائق في غضون مليمترانية مع نتائج قابلة للتكرار.

لا يربط ببطاقة شبكة فعلية ولا يعتمد على وقت تشغيل غير متزامن، ويعرض عبر `SimWorld` العقد ووحدة المقابس والروابط ومضيفات الاختراق، لتستطيع حالات الاختبار الوحدي وحالات الانحدار سائقها مباشرة.

## الاستخدام والواجهات

```rust
//! يوضّح إتمام المصافحة ونقل تدفق واحد داخل شبكة افتراضية حتمية.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // البذرة الثابتة تجعل الفقد والتذبذب والترتيب الزمني قابلين للتكرار تمامًا
  let world = SimWorld::new(0x2026_1201);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(40),
    ..Default::default()
  };
  let cli_node = world.add_node(NatType::FullCone, Ipv4Addr::new(198, 51, 100, 1), profile);
  let srv_node = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 2),
    profile,
  );

  // اربط وحدة مقبس افتراضية، واجلب عنوان الشبكة العام للجهة الخادمة
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // كل مرة تُقدَّم 2 ms من الوقت الافتراضي حتى اكتمال المصافحة بين الطرفين
  let step = Duration::from_millis(2);
  while !cli.is_active() || !srv.is_active() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("handshake timeout").into());
    }
  }

  // أرسل تدفقًا واقرأه في الطرف الآخر، ثم أنهِه مع FIN
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from_static(b"hello mpath-sim"))?;
  cli.finish_stream(stream)?;

  let mut got = Vec::new();
  while got.is_empty() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    while let Some(chunk) = srv.poll_chunk() {
      got.extend_from_slice(&chunk.data);
    }
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("transfer timeout").into());
    }
  }
  println!("الوقت الافتراضي {:?} استُلم {} بايت", world.elapsed(), got.len());
  Ok(())
}
```

الكود الكامل في [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` ينشئ مقبض عالم قابل للنسخ، والبذرة وسلسلة العمليات المتطابقة تنتج نتائج متطابقة.

- `add_node` / `add_node_with_nat`: إضافة عقدة وسلوك NAT، تعيد معرّف العقدة.
- `bind_socket` / `bind_socket_with_mtu`: ربط وحدة مقبس افتراضية UDP أو TCP على العقدة.
- `node_pub_addr`: جلب عنوان الشبكة العام للعقدة بعد إسقاط NAT.
- `set_node_profile` / `set_socket_profile`: استبدال معطيات الرابط.
- `set_blackout` / `set_socket_blackout`: محاكاة انقطاع الرابط.
- `rebind_nat`: تغيير عنوان IP العام للعقدة، لتغطية سيناريوهات التجوال.
- `node_stat`: قراءة عدّادات الإرسال والاستقبال التراكمية وفقد الحزم وECN.
- `now` / `elapsed` / `advance_by` / `step`: تقدّم الوقت الافتراضي.
- `enable_pcap` / `take_pcap` و`enable_trace` / `take_trace`: التقاط الحزم وتتبع ترويسات كل حزمة.

### `LinkProfile`

يصف خصائص رابط أحادي الاتجاه من حيث الفيزياء ومزود الخدمة؛ القيم الافتراضية تعبر عن رابط نظيف بمدة 20 ms:

- `prop_delay` و`jitter`: زمن انتشار وتذبذب منتظم.
- `bw_bps` و`queue_byte_cap`: عرض قناة عنق زجاجة DropTail والسقف الأقصى للطابور.
- `policer_bps` و`policer_burst_byte` و`policer_peak_bps` و`policer_peak_burst_byte` و`policer_ecn`: دلو رموز أحادي أو ثنائي المعدل، مع إمكانية إسقاط الحزم أو وسم ECN.
- `loss_ppm` و`ge_enter_ppm` و`ge_stay_ppm`: فقد مستقل وفقد متقطع بنموذج Gilbert-Elliott.
- `reorder_ppm` و`reorder_delay` و`heavy_tail_ppm` و`heavy_tail_delay`: فوضى الترتيب وذروات تأخير ذي الذيل الثقيل.
- `ack_compress_span`: دمج حزم الإقرار الصغيرة.
- `blackout` و`block_udp` و`mtu`: قطع الرابط، حجب UDP فقط، وبئر سوداء لـ MTU المسار.
- `codel_target` و`codel_interval` و`codel_ecn`: إدارة طابور نشطة بنموذج CoDel.
- `tcp_rto`: انتظار إعادة الإرسال بعد فقدان مقطع في ناقل TCP الموثوق.

`SimLinkStat` يلخّص عدد البايتات/الحزم المرسل والمستقبل لكل اتجاه، إضافةً إلى أسباب الفقد (عشوائي، طابور، دلو رموز، NAT، MTU، CoDel، بئر سوداء) ووسم ECN وعدّاد إعادة إرسال TCP.

### `SimNat`

`SimNat` بوابة حالة حقيقية تُوجَّه حسب `NatType`: تحافظ على إسقاطات مستقلة عن الطرف النهائي للـ NAT المخروطي، وتُسنِد المنافذ حسب مجموعة الوجهة للـ NAT المتماثل، وتنفّذ تصفية واردة مستقلة عن الطرف النهائي، مرتبطة بالعنوان، ومرتبطة بالمنفذ على التوالي. يمكن لـ`with_port_range` تضييق أو توسيع فضاء منافذ الإسقاط لصناعة سيناريوهات تماثل صارم.

### دفع الجلسات

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: دفع إرسال واستقبال ومؤقتات زوج من الجلسات.
- `drive_flow_li(world, flow_li, step)`: دفع عدة مجموعات من `SimFlow` في آنٍ واحد، مع تقاسم عقدة عنق الزجاجة نفسها.
- `run_pair(world, future_a, future_b, max_sim_dur)`: استطلاع متزامن لمعياريين في الوقت الافتراضي، مناسب لعمليات غير متزامنة مثل الاختراق.

### الاختراق والترحيل

`world.host(node_id)` يعيد `SimPunchHost` وينفّذ `mpath_punch::PunchHost`، مما يتيح استراتيجيات الاختراق الحقيقية بالعمل على العقد المُحاكاة. `SimControlPair::new(world, ep_a, ep_b, one_way)` يولّد زوجًا من قنوات التحكم بزمن انتشار، وينفّذ كلًا من `ControlChannel` و`PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` يضيف رأس `ChannelData` بحجم 4 بايت على أي رابط، ويعيد استخدام مرور الترحيل حسب القناة؛ `RelayQueue::push_drop_oldest` و`PushOutcome` يوفران طابورًا مقيّدًا واستراتيجية إسقاط، بينما يتولى `ChannelDataHdr` ترميز وفك ترميز الرأس.

### التقاط الحزم والتتبع

`PcapWriter` يمكنه الكتابة بصيغة libpcap ليسهّل الفحص بـ Wireshark؛ `SimPacketTrace` يسجّل لكل حزمة مرسَلة العقدة ونوع الحزمة والترتيب والطول، للاستدلال على نسبة العبء وFEC.

### وحدات crate ذات الصلة

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：جلسة sans-I/O قيد الاختبار.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：تجريدات الروابط والمخازن المؤقتة.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：تعريفات أنواع NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：تشغيل استراتيجية الاختراق على المضيف المحاكي.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：تنفيذ نفس الجلسة على بيئة التشغيل الفعلية.
