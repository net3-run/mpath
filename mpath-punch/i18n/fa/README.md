# هماهنگی سوراخ‌کاری NAT، مستقل از محیط اجرا

کریست `mpath-punch` مسئول برقراری دو مسیر پس از عبور از NAT است: تبادل نوع NAT و آدرس‌های نامزد هر دو طرف، انتخاب راهبرد مستقیم، مخروطی، متقارن یا واسطه‌ای، و پس از موفقیت‌آمیز بودن کاوش، پیوندی آمادهٔ تحویل به نشست ارائه می‌دهد؛ در صورت در دسترس نبودن UDP، می‌توان از باز همزمان TCP استفاده کرد.

خود کریست به سوکت و ساعت دست نمی‌زند؛ تمام I/O از طریق `PunchHost` و تمام سیگنالینگ از طریق `PunchSignal` تزریق می‌شود، بنابراین همان مجموعهٔ راهبردها هم بر `hio` واقعی در [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) و هم در شبیه‌ساز قطعی [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) اجرا می‌شود.

## استفاده و رابط

```rust
//! نمایش انتخاب راهبرد سوراخ‌کاری بر اساس نوع NAT هر دو طرف و اعتبارسنجی پیام کاوش سوراخ‌کاری.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // NAT مخروطی در برابر NAT متقارن قابل پیش‌بینی، از پیش‌بینی پورت سمت متقارن استفاده می‌کند
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // بستهٔ کاوش ۳۲ بایتی ثابت است و دارای magic و اعتبارسنجی CRC32
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // طرف مقابل با nonce خود Pong پاسخ می‌دهد
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

کد کامل را در [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) ببینید.

### انتخاب راهبرد

`select_punch_method(local, remote)` نوع `NatType` هر دو طرف را به `UdpNatClass` (`Open`، `Cone`، `EasySym`، `HardSym`، `Unknown`) کاهش می‌دهد، سپس جدول تصمیم را می‌بیند تا `PunchMethod` به دست آید:

- `Direct`: هر دو طرف در شبکهٔ عمومی هستند؛ اتصال مستقیم.
- `Cone`: هر طرفی باز باشد یا هر دو مخروطی.
- `SymToCone`: ترکیب مخروطی و متقارن.
- `BothEasySym`: هر دو طرف NAT متقارن با گام قابل پیش‌بینی هستند.
- `TcpSimOpen`: در صورت در دسترس نبودن مسیر UDP، فراخواننده به‌صورت جداگانه `TcpPuncher` را انتخاب می‌کند؛ جدول تصمیم آن را برنمی‌گرداند.
- `RelayOnly`: هر طرفی ناشناخته یا سخت متقارن باشد، فقط از واسطه استفاده می‌شود.

### `PunchProfile` و آدرس‌های نامزد

`PunchProfile` شامل `nat`، گام پیش‌بینی `stride`، `nonce` برای داوری تعارض و حداکثر `MAX_CANDIDATE_CNT` عدد `Candidate` است. هر `Candidate` از `LinkAddr`، اولویت و اینکه آدرس بازتابی است یا نه تشکیل شده است. `Encode` / `Decode` را پیاده‌سازی می‌کند و مستقیماً در بار پیام‌های کنترل قابل قرار دادن است.

### `PunchPacket`

بستهٔ کاوش ۳۲ بایتی ثابت: پس از magic و نسخه، به‌ترتیب `kind` (`Ping` / `Pong`)، `flag`، `session_token`، `sender_nonce`، `seq`، و ۴ بایت آخر CRC32 است.

- `ping(session_token, sender_nonce, seq)` کاوش را تولید می‌کند.
- `pong(local_nonce)` پاسخ را تولید می‌کند.
- `encode_to(buf)` می‌نویسد و طول را برمی‌گرداند.
- `decode_verify(pkt)` طول، magic، نسخه و CRC32 را بررسی می‌کند.

### `PunchCoordinator`

فرآیند کامل هماهنگی یک سوراخ‌کاری:

- `negotiate(signal, local, req_id)` تبادل `PunchProfile` را انجام می‌دهد، با مقایسهٔ مقدار `nonce` نقش `GlareRole` را تعیین می‌کند، و پروفایل دور، راهبرد انتخاب‌شده و نقش را برمی‌گرداند.
- `run_strategy(peer_key, role, ctx, strategy)` راهبرد را با حفاظت از پس‌رانش، سیاه‌فهرست و قفل متقابل سوراخ‌کاری متقارن اجرا می‌کند و `Vec<PunchedPath>` برمی‌گرداند.

`resolve_glare` داوری قطعی برای فراخوانی همزمان است. `PunchBackoff` به‌صورت نمایی بر اساس تعداد شکست‌ها پس می‌رود، `PunchBlacklist` پس از شکست‌های پیاپی طرف مقابل را موقتاً مسدود می‌کند، و `SymPunchLock` تضمین می‌کند که در هر لحظه فقط یک سوراخ‌کاری متقارن سنگین در حال اجرا باشد.

### راهبردهای داخلی

- `ConePuncher`: پس از تبادل آدرس‌های نامزد، کاوش دوطرفه ارسال می‌کند؛ مناسب برای NAT مخروطی.
- `SymPuncher`: `sym_to_cone()` برای مخروطی در برابر متقارن و `both_easy_sym()` برای هر دو متقارن قابل پیش‌بینی؛ درونی با `PortSpray` اطراف پورت‌های پیش‌بینی‌شده پاشش انجام می‌شود.
- `TcpPuncher`: همان پورت محلی را برای باز همزمان TCP استفاده می‌کند و اتصال را تأیید می‌کند.

همه آن‌ها `PunchStrategy` را پیاده‌سازی کرده‌اند و `method`، `signal_range`، `initiate` و `respond` را ارائه می‌دهند که توسط `PunchCoordinator` فراخوانی می‌شوند.

### `PunchHost` و `PunchSignal`

`PunchHost` I/O و ساعت را انتزاع می‌کند: تخصیص/بازیابی بافر، بایند UDP، بایند استخر پورت، باز همزمان TCP، خُپ، زمان جاری، آدرس بازتابی و تنظیم TTL. پیاده‌سازی واقعی را در `HioPunchHost` و `ObfsPunchHost` در `mpath-hio` و پیاده‌سازی شبیه‌سازی را در `SimPunchHost` ببینید.

`PunchSignal` فقط ارسال و دریافت `ControlMsg` را می‌طلبد. `CtlPunchSignal` هر `mpath_ctl::ControlChannel` را به کانال سیگنالینگ تطبیق می‌دهد.

### کریست‌های مرتبط

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): نوع NAT و گام.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): پیام‌های کنترل و کانال سیگنالینگ.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): انتزاع پیوند و آدرس.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): میزبان سوکت واقعی.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): میزبان قطعی و شبیه‌سازی NAT.
