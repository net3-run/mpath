# สถานะจักรเทอร์มินัล การซิงก์สถานะ และการทำนายระดับโลคอล

`bbb-term` เป็นเอนจินเทอร์มินัลแบบ zero-runtime โดยไม่มี I/O ภายนอก ประกอบด้วย parser ของ VT500/xterm/OSC อัลกอริทึม diff บนหน้าจอ โปรโตคอลซิงก์สถานะ (SSP) และการทำนายการกดปุ่มแบบปรับตนเอง ใช้ [autozstd](https://crates.io/crates/autozstd) และ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ในการบีบอัดและเข้ารหัส

เซิร์ฟเวอร์จะ parse ผลลัพธ์ของเทอร์มินัลเป็นสถานะกริด และส่งเฉพาะ snapshot ของ diff บนหน้าจอ ทำให้ไคลเอนต์สามารถบรรจบภาพที่สอดคล้องกันได้แม้ในสภาวะ packet loss, roaming หรือเครือข่ายที่มีความหน่วงสูง

## ประสิทธิภาพ

${ ./bench/overview.md }

## การใช้งานและอินเทอร์เฟซ

```rust
//! แสดงตัวอย่าง `SspHost` การซิงก์แบบแบ่งชิ้นส่วนไปยัง `SspClient` diff บนหน้าจอ และการทำนายอินพุตระดับโลคอล

use std::time::{Duration, Instant};

use bbb_term::{
  PredictMode, PredictionEngine, Screen, SspClient, SspHost, decode_apply_diff, encode_diff_to_vec,
  render_ansi,
};
use mpath_codec::Reader;

fn main() -> aok::Result<()> {
  let start = Instant::now();
  let mut host = SspHost::new(80, 24);
  let mut client = SspClient::new(80, 24);
  let mut pred = PredictionEngine::new(PredictMode::Adaptive);
  pred.update_srtt(Duration::from_millis(60));

  // ไคลเอนต์คิวปุ่มที่กด และทำ adaptive prediction echo บนเลเยอร์ภาพโลคอลทันที
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // PTY ฝั่งตรงข้าม echo ตัวอักษร และ pack ชิ้นส่วนสถานะที่บีบอัดด้วย SSP
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // ไคลเอนต์ประกอบชิ้นส่วนสถานะใหม่ และบรรจบการทำนายโลคอลที่ได้รับการยืนยันแล้ว
  let mut latest_ack = 0;
  for pkt in frag_li {
    if let Some(upd) = client.on_wire_fragment(&pkt)? {
      latest_ack = upd.echo_ack;
    }
  }
  pred.cull(
    client.screen(),
    latest_ack,
    start + Duration::from_millis(30),
  );

  // เข้ารหัสเฟรมสถานะแบบอินคริเมนต์และเล่นกลับบนโลคอล แล้วสร้าง ANSI control sequence เพื่อรีเฟรชเทอร์มินัล
  let mut wire = Vec::new();
  encode_diff_to_vec(Some(&prev), client.screen(), &mut wire)?;
  let mut synced = prev.clone();
  decode_apply_diff(&mut synced, &mut Reader::new(&wire))?;

  let mut ansi = Vec::new();
  render_ansi(Some(&prev), &synced, &mut ansi);
  assert!(!ansi.is_empty());
  Ok(())
}
```

### การ parse เทอร์มินัลและกริดหน้าจอ

- `VtParser::feed`: สแกนช่วง printable ต่อเนื่องของ ASCII และลำดับ CSI / OSC / SGR / DECRQM / โปรโตคอลคีย์บورد Kitty / ลำดับสไตล์เคอร์เซอร์ `DECSCUSR` แล้วอัปเดต `Screen`; จัดการ character set ของ DEC tab, โหมด `IRM` insert, ตำแหน่ง tab ที่กำหนดเอง, การ clamp ขอบเขตของ `CUU`/`CUD` ภายใน scroll region รวมถึงโหมด `?5` reverse video, `?1007` alternate screen, `?1048` save cursor เป็นต้น
- `Screen`: รักษา primary/secondary buffer และ scroll region; แต่ละ `Cell` มีขนาดคงที่ 8 ไบต์ สีถูกจัดเก็บใน `StyleTable` ที่แชร์ร่วมกันต่อหน้าจอ หน้าจอขนาด 200×60 ใช้พื้นที่ประมาณ 96 KiB
- Grapheme cluster: combining diacritics, `U+200D` Zero Width Joiner, `U+FE0F` Variation Selector และ flag emoji ของภูมิภาค จะถูกรักษาไว้ให้ครบถ้วนในขั้นตอน parse, diff และ ANSI rendering; บรรทัด text บริสุทธิ์ไม่จัดสรร memory เพิ่ม

### ความแตกต่างสถานะและการเรนเดอร์ลำดับเทอร์มินัล

- `encode_diff_to_vec` / `decode_apply_diff`: เข้ารหัส/ถอดรหัสเฟรมแบบอินคริเมนต์ของ dirty region ระดับบรรทัดและคำสั่ง scroll ขั้นต่ำ
- `render_ansi`: เขียนลง `Vec<u8>` โดยตรง output เฉพาะการกำหนดตำแหน่งเคอร์เซอร์ขั้นต่ำ การสลับสี การลบเฉพาะส่วน และลำดับ `REP` สำหรับตัวอักษรซ้ำ; `DECSCNM` reverse video และ `?1007` alternate screen จะซิงก์ไปยังเทอร์มินัลชั้นนอกเมื่อโหมดเปลี่ยน

### โปรโตคอลซิงก์สถานะและการทำนายอินพุต

- `SspHost` / `SspClient`: ให้หน้าต่างรวม 8 ms, ชิ้นส่วนเฟรมแบบ backoff ตาม line rate สำหรับส่งซ้ำ, การบรรจบ acknowledgment และซิงก์ขนาดเทอร์มินัล; ระหว่าง `DEC 2026` synchronous output จะรวมทั้งเฟรม หากเฟรมตกจะส่งซ้ำจาก snapshot ที่ได้รับการยืนยันก่อน
- `PredictionEngine`: รองรับ 4 โหมด ได้แก่ `Adaptive`, `Always`, `Never`, `Experimental`; การ insert และ backspace ในบรรทัดจะเลื่อนข้อความหลังเคอร์เซอร์ไปทางขวาหรือซ้ายทั้งหมด บรรทัดที่มี wide character หรือ grapheme cluster จะลดเหลือแบบ overwrite; ตัวอักษรใหม่จะรับสไตล์จากเซลล์ทางซ้ายก่อน แล้วค่อยแพร่สไตล์จริงเมื่อเซิร์ฟเวอร์ยืนยัน การ mismatch จะทำให้เฉพาะรุ่นทำนายนั้นและรุ่นที่ใหม่กว่าไม่ผ่านเท่านั้น กรณีเช่น password field ที่ไม่มี echo จะไม่ยืนยันตลอดไป; ไม่ปิดการทำนายก่อนได้รับการยืนยัน (hysteresis) และใช้ underscore แจ้งเตือนเมื่อค้างนานเกิน `StatusBanner` สามารถ render แถบแจ้งเตือนการ reconnect และเครือข่ายอ่อน

## รายละเอียดการทดสอบประสิทธิภาพ

${ ./bench/detail.md }
