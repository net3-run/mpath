# بروتوكول النقل الموثوق متعدد المسارات

«MpSession» هي آلة حالة للنقل الموثوق متعدد المسارات دون I/O: يُدخِل المُستدعِي حزم البيانات المجمّعة المستلمة مع «Instant» ثم يستخرج حزم البيانات المنتظرة للإرسال. تُستكمَل المصافحة، ومساحة أرقام الحزم المستقلة لكل مسار، وإعادة الإرسال الانتقائية عبر المسارات، وجدولة التدفقات، والتحكم في الازدحام داخل آلة الحالة.

في نفس الجلسة، يمكن اختيار قناة الإرسال حسب التدفق من «Control» / «Highspeed» / «Smooth»، حيث يُصيغ كل مسار قناتَي تحكم في الازدحام: واحدة سريعة وواحدة سلسة. يمكن إضافة المسارات وتَقاعُدِها واستلامها في مكانها وإعادة ربطها، لأغراض تعدد واجهات الشبكة والتنقّل وتحويل الأعطال.

الأنوية لا تعتمد على وقت تشغيل غير متزامن. يَستخدِم تنسيق السلك [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ويعيد استخدام خوارزميات الازدحام [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc)، بينما يُرجَع للدفع غير المتزامن في [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) و [hio](https://atomgit.com/net3/hio).

## الأداء

${ ./bench/overview.md }

## الاستخدام والواجهة

```rust
//! تُستعرض كيفية إنشاء طرفَي «MpSession» خاليَين من وقت التشغيل على طابور حلقة في الذاكرة، وتبادل البيانات.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // استخرج حزم البيانات المنتظرة للإرسال في هذه الجولة، وأسلِم كل حزمة إلى الطرف المقابل
  let mut q = VecDeque::new();
  src.poll_transmit(now, &mut |_, buf| {
    q.push_back(buf.to_vec());
    buf.len()
  });
  while let Some(pkt) = q.pop_front() {
    if dst.path_cnt() == 0 && (dst.role() == Role::Server || dst.is_known_peer(src_addr)) {
      let _ = dst.add_path_with_caps(0, src_addr, LinkCaps::NONE, now);
    }
    let _ = dst.on_datagram(0, &pkt, now);
  }
}

fn main() -> aok::Result<()> {
  let mut now = Instant::now();
  let cli_addr = LinkAddr::loopback_v4(40001);
  let srv_addr = LinkAddr::loopback_v4(40002);

  // يَعيِّن الخادم المنفذَ المحلّي مسبقًا، ويضيف العميل مسار الخادم بنشاط
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // مصافحة ذهابًا وإيابًا حتى يدخل الطرفان حالة Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // افتح تدفقًا مرتّبًا عالي السرعة، واكتب ثم أكمِل
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // شغِّل إعادة تجميع الطرف المقابل، واستخرج الكتلة الكاملة
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if let Some(chunk) = server.poll_chunk() {
      assert_eq!(chunk.data.as_ref(), b"hello mp");
      break;
    }
    now += Duration::from_millis(2);
  }

  client.close(CloseReason::Normal, now);
  pump(&mut client, &mut server, cli_addr, now);
  Ok(())
}
```

### `MpSession`

«new(role, cfg, local_port_li, now)» تنشئ الجلسة؛ و«state» و«role» و«conv» و«is_active» و«is_closed» و«peer_caps» و«peer_mtu» تستعلم عن حالة الاتصال.

مداخل البيانات هي «on_datagram(path_id, &[u8], now)» و«on_datagram_bytes(path_id, Bytes, now)» بلا نسخ، حيث تُرجِع عدد البايتات المستهلكة. مخرَج البيانات هو «poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)»، أو استخدام «poll_transmit_into» في «TxSink» لكتابة مُباشرة في حوض مخازن المُستدعِي. تُرجِع «next_timer(now)» اللحظة التالية التي تحتاج إلى تشغيل.

واجهة التدفقات: «open_stream(class, ordered)» تنشئ تدفقًا، و«queue_send» / «queue_send_or_return» تكتب، و«finish_stream» تُنهي الإرسال، و«poll_chunk» تستخرج «Chunk { stream, data, fin }»، و«set_stream_class» يمكنها تبديل القناة في مكانها للتدفق النشط.

تُعالَج حزم البيانات غير الموثوقة على مستوى الجلسة عبر «max_datagram_payload» و«queue_datagram» و«poll_datagram».

### إدارة المسارات

تعتمد «add_path» / «add_path_with_caps» / «add_path_with_meta» على إضافة مسار وإرجاع رقم المسار. يختار «add_path_with_meta» قيمة MTU المبدئية وحد الاستطلاع حسب عائلة العناوين: IPv4 يبدأ من 1340 بايت وحد 1472، وIPv6 يبدأ من 1200 بايت وحد 1452، مع تلميح الجسيمات الكبيرة حتى 8972. عند وجود «MAY_FRAGMENT» يُتخطَّي الاستطلاع الصاعد؛ ودعم عدم التقطيع يسمح لـ«on_path_emsgsize» بتضييق الحدّ الأعلى بدون RTT، ثم الاستطلاع الصاعد حسب خطوة المنطقة والتوقف المبكر. إذا كانت الحزم الصغيرة طبيعية والحزم الكبيرة مفقودة باستمرار، يُحكَم بثقبة سوداء، فيُخفَّض إلى 1200 ثم يُعاد الاستطلاع بتراجع 3 و8 و15 و30 ثانية.

- «add_path_at» يستلم فتحة التقاعد في مكانها برابط جديد، مع الحفاظ على حالة أرقام الحزم على الخط.
- «retire_path» / «retire_stale_path» يُقَعِّدان مسارًا مُعيَّنًا أو مسارًا بدون استجابة لفترة طويلة، و«free_path_slot_cnt» تستعلم عن الفتحات القابلة للاسترجاع.
- «rebind_path» يعيد ربط الطرف المقابل بعد تغيُّر العنوان، و«find_rebind_path» يبحث عن مسار قابل لإعادة الربط.
- «on_path_lost» يعلَم فقدان المسار، و«drain_path» يُغلق بعد تفريغ الحزم العابرة.
- «register_peer_addr» / «is_known_peer» يحافظان على عناوين الأطراف المقابلة المقبولة، و«observed_addr» / «announce_observed_addr» يعالجان عناوين NAT المرصودة.

### التدفقات والازدحام وحزم البيانات

ينقسم «StreamClass» إلى «Control» (إشارات وقوائم) و«Highspeed» (دفعات أمامية) و«Smooth» (خلفية ومنخفضة التأخير)؛ ترتيب الجدولة هو «Control > Highspeed > Smooth»، مع الحفاظ على حدّ أدنى لـ«Smooth» ضدّ التجويع. يُبدِّل «set_congestion_mode(mode, now)» وضع «mpath-cc» على جميع المسارات غير الموثوقة.

تكون «PathState» من «Probe» و«Active» و«Standby» و«Draining» و«Closed»، ويحكم «is_live» ما إذا كان لا يزال بإمكانها تحمُّل حركة. يُميِّز «CloseReason» بين الإغلاق الطبيعي والتجاوز والانشغال وخطأ البروتوكول والرفض وعدم توافق الإصدار وعدم توافق الجلسة وغيرها.

### المراقبة

تُرجِع «stats()» قيمة «SessionStats»، تتضمن الحالة، رقم الجلسة، عدد المسارات، عدد المسارات النشطة، النافذة والبايتات العابرة، معدل التسليم ومعدل pacing، أدنى «srtt»، أقصى تأخير في الطابور، أسوأ نسبة فقدان الحزم، عدد حزم إعادة الإرسال، مخزَن الاستقبال وطابور الإرسال.

تُملئ «path_stat_into(&mut Vec<PathStat>)» لقطة لكل مسار، وتضم الحقول «link_idx» و«slot» و«state» و«reliable» و«ipv6» و«remote» و«srtt_us» و«loss_ppm» و«cwnd» و«inflight» و«delivered» و«rx_byte» و«mtu». توفر «path_bind» و«path_mtu» و«path_srtt» و«path_delivered» و«path_rx_byte» استعلامًا عن عنصر واحد.

### تنسيق السلك وFEC

تُصدِّر وحدة «wire» رأس حزمة من 11 بايت، وأطرًا قابلة للتكوين، وأنواع «AckFrame» / «SackRange» و«Hello» / «HelloAck» و«CloseReason» و«PacketKind»، ويمكن بناء حزم بيانات أو فحصها خارج الجلسة.

تُصدِّر وحدة «fec» كلا من «FecEncoder» و«FecDecoder» و«FecParityFrame»، وتوفِّر تصحيحًا استباقيًا مجمَّعًا خارج الجلسة؛ حيث تتحكم «fec_group_len» و«fec_parity_cnt» في «MpConfig» في النسبة الافتراضية داخل الجلسة.

### التهيئة

| الحقل                              | القيمة الافتراضية | المعنى                        |
| ---------------------------------- | -------------- | ------------------ |
| «mtu_base» / «mtu_max»             | 1340 / 1472       | MTU المبدئي والأقصى           |
| «init_wnd» / «max_wnd»             | 4 MiB / 64 MiB    | نافذة الجلسة                  |
| «path_max»                         | 32                | حدّ المسارات                  |
| «ack_delay» / «ack_every_pkt»      | 4 ms / 16         | تأخير التأكيد وتخفيف تردده    |
| «keepalive» / «idle_timeout»       | 15 s / 60 s       | إبقاء الحيّة وتجاوز الخمول    |
| «fec_group_len» / «fec_parity_cnt» | 8 / 0             | مجموعة FEC وعدد حزم التكافؤ   |
| «cc»                               | الافتراضي         | تهيئة تحكم الازدحام في المسار |

## تفاصيل تقييم الأداء

${ ./bench/detail.md }
