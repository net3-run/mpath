# የተርሚናል ሁኔታ ማሽን፣ ሁኔታ አጣጣፊት እና አካባቢያዊ ግምት

`bbb-term` የመደብደብ ጊዜ ዜሮ፣ ውጫዊ I/O የሌለው የተርሚናል አንጂን ነው። በ VT500/xterm/OSC ማብቃሽዎች፣ በላሥክር ልዩነት አልጎሪዝም፣ በሁኔታ አጣጣፊት ፕሮቶኮል (SSP) እና በተስማሚ የክዩ ግምት ተገንባብሯል፤ ድግግሞሽ አስቀላልኛ ማዋቀሪያን [autozstd](https://crates.io/crates/autozstd) እና [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) በመጠቀም ያጭነ።

አገልጋዩ የተርሚናል ውጤቱን ወደ አቀማመጥ ሁኔታ ያሰላጣል፣ ላሥክር ልዩነት ስናፕሾቶችን ብቻ ያስተላልፋል፣ ደንበታው በፓኬት ማጣት፣ በሮሚንግ ወይም በከፍተኛ ቅዳራ መስክ ጊዜም ቢሁን ወደ አንደስተኛ ላሥክር ገጽ ይገናኛል።

## ፍጥነት

${ ./bench/overview.md }

## አጠቃቀም እና ኢንተርፊስ

```rust
//! `SspHost`፣ ወደ `SspClient` የፋጅ ማስተላለፊያ፣ ላሥክር ልዩነት እና አካባቢያዊ የግቤ ግምት ማሳያ።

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

  // ደንበታው ክዮችን በድርብ ያቀሳሰማል፣ ለጊዜውም በአካባቢያዊ ላሥክር ሥር ገጽ ተስማሚ ግምት ማጭነት ያካሂዳል
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // ወገናዊ PTY ፊደሎችን ይመልሳል፣ SSP ድግግሞሽ ማዋቀሪያ ሁኔታ ፋጆችን ያቅማማል
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // ደንበታው ሁኔታ ፋጆችን ዳግም ይገንባል፣ የተረጋገጠ አካባቢያዊ ግምቶችን ይገናኛል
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

  // ተጨማሪ ሁኔታ ፍሬሞችን ይጻፍና በአካባቢያ ይጫወታል፣ ከዚያም ANSI የመቆጣጠሪያ ቅደም ተከተል በመፍጠር ተርሚናሉን ይወስጣል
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

### የተርሚናል ማብቃሽ እና ላሥክር አቀማመጥ

- `VtParser::feed`፡ ASCII ቀጣዊ የሚቀመጥ ክፍሎችን እና CSI / OSC / SGR / DECRQM / Kitty የቁልፍ ፕሮቶኮል / `DECSCUSR` የኩርሰር ይዘት ቅደም ተከተሎችን ይሰላል እና `Screen`ን ያዘምናል። DEC የታብ አቃጣጥ፣ `IRM` የመግቢያ ዘዴ፣ ግላ-ተገልግሎ ያብረቁ የታብ ቦታዎች፣ በሙላት ክልል ውስጥ `CUU`/`CUD` የገደፍ መጠባበቅ፣ እንዲሁም `?5` ተገላቢጦሽ፣ `?1007` ተሰባሳቢ ላሥክር ሙላት፣ `?1048` የኩርሰር ማስቀመጫ ወዘተ ያሉ ዘዶችን ይሰራል።
- `Screen`፡ ዋና እና መከላከያ ባፈር እና ሙላት ክልልን ይጠብቃል፤ እያንዳንዱ `Cell` ቋሚ 8 ባይት ነው፣ ቀለሞች በላሥክር ላይ የተጋራ `StyleTable` ውስጥ ይቀመጣሉ፣ 200×60 ላሥክር ለጊዜ በግምት 96 KiB ነው።
- የፊደል ስብጥጥ፡ ሙሌ-ሙሌ ምልክቶች፣ `U+200D` ዜሮ ስፋት አገናኝ፣ `U+FE0F` ቅጽተኛ ምረጫ እና ክልላዊ ባራቶች በማብቃሽ፣ በልዩነት ጥበቃ እና በANSI ማብቃሽ ውስጥ ሙሉ ሆነው ይጠብቃሉ፤ ንጹህ ፊደላዊ ሥርወቶች ተጨማሪ ማስቀመጫ አይለካሉ።

### ሁኔታ ልዩነት እና የተርሚናል ቅደም ተከተል ማብቃሽ

- `encode_diff_to_vec` / `decode_apply_diff`፡ የሥርወት ደረጃ የተለወጠ ክፍሎች እና ዝቅተኛ ሙላት ትንሳኤት ያላቸው ተጨማሪ ፍሬሞችን ማዋቀርና ማፍታት።
- `render_ansi`፡ በቀጥታ ወደ `Vec<u8>` ይጻፋል፣ ትንሹን የኩርሰር አቀማመጥ፣ የቀለም መቀየሪያ፣ ሥርጭታዊ ማሽከርከሪያ እና የተደጋፈ ፊደል `REP` ቅደም ተከተሎችን ብቻ ያወጣል፤ `DECSCNM` ተገላቢጦሽ እና `?1007` ተሰባሳቢ ላሥክር ሙላት ከዘዴ ለውጥ ጋር ወደ ውጫዊ ተርሚናል ይጣጣማሉ።

### ሁኔታ አጣጣፊት ፕሮቶኮል እና የግቤ ግምት

- `SspHost` / `SspClient`፡ 8 ms የመጠቀሻ ክብብ፣ በስርወት ፍጥነት ላይ የተመሠረተ መልሶ-ማስተላለፊ የፍሬሞ ፋጆች፣ ማረጋገጫ ማጣጣም እና የተርሚናል መጠን አጣጣፊት ይቀርበታል፤ `DEC 2026` የአጣጣሚ ማስፍጠሪያ ጊዜ ሙሉ ፍሬሞዎችን ይከማቻል፣ ፍሬሞ ከጠፈ በኋላ በቅድመ-አግባረት ከተረጋገጠ ስናፕሾት ይልቀቅ።
- `PredictionEngine`፡ `Adaptive`፣ `Always`፣ `Never`፣ `Experimental` የሚል አራት ዘዶችን ይደግፋል። በሥርወት ውስጥ መግቡጥ እና መሳብ በኩርሰር ከኋላ ያሉን ፊደሎች በአጠቃላይ ወደ ቀኝ ወይም ወደ ቅኝ ይሰራጫሉ፤ ሰፊ ፊደሎች እና የፊደል ስብጥጥ ያሉባቸው ሥርወቶች ወደ መሽፈን ይቀየራሉ፤ አዳዲስ ፊደሎች የግራ በኩል የሴል ይዘት ይወርሳሉ፣ ከአገልጋዩ ማረጋገጫ በኋላ ትክክለኛ ይዘት ይሳተፋል። ስህተት በቅሌት ያጣመመ ግምት ዘው እና ከዚያ ያለቀ ዘዞችን ብቻ ያጥፋል፣ የፓስወር ሳጥን ያሉ ያለ ማጭነት ሁኔታዎች ምንም ጊዜ አይረጋገጡም፤ ከማረጋገጫ ጊዜ እስከ ጊዜ ግምት አይጠፋም (ሕሱር)፣ ረጅም ጊዜ ካልተረጋገጠ መታገጫን በመታገጫ ያሳያል። `StatusBanner` የማዋጋት እና ደካማ መስክ ግዴታ ማሳያዎችን ማብቃሽ ይችላል።

## የፍጥነት ምርምር

${ ./bench/detail.md }
