# ម៉ាស៊ីនស្ថានភាពសម្រាប់ terminal ការធ្វើសមកាលកម្មស្ថានភាព និងការទស្សន៍ទាយក្នុងមូលដ្ឋាន

`bbb-term` គឺជា engine សម្រាប់ terminal ដែលគ្មាន runtime និងគ្មាន I/O ខាងក្រៅ មានសមាសភាពពី parser VT500/xterm/OSC ក្បួនដោះស្រាយភាពខុសគ្នានៃអេក្រង់ ពិធីការធ្វើសមកាលកម្មស្ថានភាព (SSP) និងការទស្សន៍ទាយការចុចគ្រាប់ចុចបែបស៊ាំញ៉ាំ ដោយប្រើ [autozstd](https://crates.io/crates/autozstd) និង [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) សម្រាប់ការអ៊ិនកូដបង្ហាប់។

ម៉ាស៊ីនមេវិភាគលទ្ធផល terminal ទៅជាស្ថានភាពក្រឡាចត្រង្គ ហើយបញ្ជូនតែ snapshot ភាពខុសគ្នានៃអេក្រង់ប៉ុណ្ណោះ ដោយម៉ាស៊ីនភ្ញៀវនៅតែអាចឈានទៅរករូបភាពដែលស៊ីគ្នាបាន ទោះក្នុងបណ្តាញដែលបាត់ packet roaming ឬមាន latency ខ្ពស់ក៏ដោយ។

## ប្រសិទ្ធភាព

${ ./bench/overview.md }

## ការប្រើប្រាស់ និងចំណុចប្រទាក់

```rust
//! បង្ហាញ `SspHost` ការធ្វើសមកាលកម្មជាបំណែកៗទៅ `SspClient` ភាពខុសគ្នានៃអេក្រង់ និងការទស្សន៍ទាយការបញ្ចូលក្នុងមូលដ្ឋាន។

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

  // ម៉ាស៊ីនភ្ញៀវដាក់ការចុចគ្រាប់ចុចចូលជួរ ហើយធ្វើការបង្ហាញត្រឡប់តាមការទស្សន៍ទាយបែបស៊ាំញ៉ាំនៅស្រទាប់រូបភាពក្នុងមូលដ្ឋានភ្លាមៗ
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // PTY ខាងឆ្ងាយបង្ហាញតួអក្សរត្រឡប់ ហើយវេចខ្ចប់បំណែកស្ថានភាពដែលបង្ហាប់ដោយ SSP
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // ម៉ាស៊ីនភ្ញៀវផ្គុំបំណែកស្ថានភាពឡើងវិញ ហើយធ្វើឱ្យការទស្សន៍ទាយក្នុងមូលដ្ឋានដែលបានបញ្ជាក់ឈានទៅរកភាពស៊ីគ្នា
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

  // អ៊ិនកូដ frame ស្ថានភាពបែប incremental និងលេងវាឡើងវិញក្នុងមូលដ្ឋាន បន្ទាប់មកបង្កើតលំដាប់បញ្ជា ANSI ដើម្បីធ្វើឱ្យ terminal ស្រស់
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

### ការវិភាគ terminal និងក្រឡាចត្រង្គអេក្រង់

- `VtParser::feed`: ស្កេនផ្នែកអក្សរដែលអាចបោះពុម្ពបានជាប់គ្នារបស់ ASCII និង CSI / OSC / SGR / DECRQM / ពិធីការក្តារចុច Kitty / លំដាប់រចនាបទ cursor `DECSCUSR` ហើយធ្វើបច្ចុប្បន្នភាព `Screen`; ដោះស្រាយសំណុំតួអក្សរគូសបន្ទាត់ DEC របៀបបញ្ចូល `IRM` ចំណុច tab កំណត់ផ្ទាល់ខ្លួន ការរឹត `CUU`/`CUD` ឱ្យនៅក្នុងព្រំដែនតំបន់រំកិល និងរបៀបដូចជា `?5` ការបង្ហាញបញ្ច្រាស `?1007` ការរំកិលជំនួស និង `?1048` ការរក្សាទុក cursor។
- `Screen`: ថែទាំ buffer មេនិងជំនួស និងតំបន់រំកិល; `Cell` នីមួយៗមានទំហំថេរ 8 byte ខណៈពណ៌ត្រូវបានរក្សាទុកក្នុង `StyleTable` ដែលចែករំលែកតាមអេក្រង់ ដោយអេក្រង់ 200×60 មានទំហំប្រហែល 96 KiB។
- ក្រុម grapheme: សញ្ញាផ្សំ សញ្ញាភ្ជាប់ទទឹងសូន្យ `U+200D` សញ្ញាជ្រើសរើសវេរយ៉ង់ `U+FE0F` និងទង់

### ភាពខុសគ្នានៃស្ថានភាព និងការបង្ហាញលំដាប់បញ្ជារបស់ terminal

- `encode_diff_to_vec` / `decode_apply_diff`: អ៊ិនកូដ និងឌីកូដ frame បែប incremental សម្រាប់តំបន់ដែលផ្លាស់ប្តូរកម្រិតជួរដេក និងព័ត៌មានជំនួយសម្រាប់ការរំកិលអប្បបរមា។
- `render_ansi`: សរសេរដោយផ្ទាល់ទៅក្នុង `Vec<u8>` ដោយបញ្ចេញតែលំដាប់អប្បបរមាសម្រាប់ការកំណត់ទីតាំង cursor ការប្តូរពណ៌ ការលុបជាផ្នែក និងលំដាប់ `REP` សម្រាប់តួអក្សរស្ទួនប៉ុណ្ណោះ; ការបង្ហាញបញ្ច្រាស `DECSCNM` និងការរំកិលជំនួស `?1007` នឹងធ្វើសមកាលកម្មទៅ terminal ខាងក្រៅនៅពេលរបៀបផ្លាស់ប្តូរ។

### ពិធីការធ្វើសមកាលកម្មស្ថានភាព និងការទស្សន៍ទាយការបញ្ចូល

- `SspHost` / `SspClient`: ផ្តល់បង្អួចបញ្ចូលរួម 8 ms ការបំបែក frame ជាបំណែកដែលមានការថយក្រោយក្នុងការផ្ញើឡើងវិញតាមល្បឿនខ្សែ ការឈានទៅរកភាពស៊ីគ្នាតាមការបញ្ជាក់ទទួល និងការធ្វើសមកាលកម្មទំហំ terminal; ក្នុងអំឡុងការបញ្ចេញទិន្នន័យដែលធ្វើសមកាលកម្មដោយ `DEC 2026` វានឹងប្រមូលផ្តុំជា frame ពេញ ហើយបន្ទាប់ពី frame បាត់ វានឹងផ្ញើឡើងវិញពី snapshot ដែលបានបញ្ជាក់ជាអាទិ៍។
- `PredictionEngine`: គាំទ្ររបៀបទាំងបួនគឺ `Adaptive` `Always` `Never` និង `Experimental`។ ការបញ្ចូលអក្សរ និងការលុបថយក្រោយក្នុងជួរដេក នឹងផ្លាស់ទីអត្ថបទទាំងមូលដែលនៅពីក្រោយ cursor ទៅខាងស្តាំ ឬខាងឆ្វេង; ជួរដេកដែលមានតួអក្សរទទឹងទូលាយ និងក្រុម grapheme នឹងថយទៅជាការសរសេរជាន់វិញ។ តួអក្សរថ្មីប្រើរចនាបទរបស់ cell ខាងឆ្វេងជាបន្ត ហើយរចនាបទពិតប្រាកដនឹងត្រូវផ្សព្វផ្សាយបន្ទាប់ពីម៉ាស៊ីនមេបញ្ជាក់។ ភាពមិនត្រូវគ្នានឹងលុបចោលតែជំនាន់ទស្សន៍ទាយនោះ និងជំនាន់ក្រោយៗប៉ុណ្ណោះ; ស្ថានភាពដែលគ្មានការបង្ហាញត្រឡប់ ដូចជាប្រអប់ពាក្យសម្ងាត់ នឹងមិនត្រូវបញ្ជាក់ទេ។ ការទស្សន៍ទាយនឹងមិនត្រូវបិទមុនពេលមានការបញ្ជាក់ទេ (hysteresis) ហើយប្រសិនបើមិនបានបញ្ជាក់អស់រយៈពេលយូរ វានឹងប្រើគូសបន្ទាត់ក្រោមដើម្បីបង្ហាញពីការជាប់គាំង។ `StatusBanner` អាចបង្ហាញរបារជូនដំណឹងអំពីការភ្ជាប់ឡើងវិញ និងបណ្តាញខ្សោយបាន។

## សេចក្តីលម្អិតនៃការវាយតម្លៃប្រសិទ្ធភាព

${ ./bench/detail.md }
