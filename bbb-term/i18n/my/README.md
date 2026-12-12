# ထရမ္inal အခြေအနေမဟင်၊ အခြေအနေညှိနှိုင်းခြင်းနှင့် မြစ်ဆုံခန့်မှန်းခြင်း

`bbb-term` သည် runtime မရှိ၊ external I/O မရှိသော ထရမ္inal engine ဖြစ်ပြီး၊ VT500/xterm/OSC parser၊ screen diff algorithm၊ state sync protocol (SSP) နှင့် adaptive key prediction တို့ဖြင့် ဖွဲ့စည်းထားကာ [autozstd](https://crates.io/crates/autozstd) နှင့် [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ဖြင့် compression encoding ဆောင်ရွက်ပါသည်။

Server ဘက်တွင် ထရမ္inal output ကို grid state အဖြစ် parse လုပ်ပြီး၊ screen diff snapshot များသာ transfer လုပ်ကာ၊ client သည် packet loss, roaming သို့မဟုတ် high-latency network တွင်ရှိနေလည်း ကိုက်ညီသော display ပုံပေါ်အောင် converge လုပ်နိုင်ပါသည်။

## ကြွယ်ဝမှု

${ ./bench/overview.md }

## အသုံးပြုနည်းနှင့် API

```rust
//! `//! SspHost၊ SspClient သို့ chunked sync၊ screen diff နှင့် local input prediction ကို ပြသပါသည်။`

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

  // `// Client မှ keypress များကို queue ထားပြီး၊ local display layer တွင် adaptive prediction echo ချက်ချင်းလုပ်သည်`
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // `// Remote PTY မှ characters echo လုပ်ကာ，SSP compressed state chunks များကို pack လုပ်သည်`
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // `// Client မှ state chunks များကို reassemble လုပ်ပြီး，confirmed local predictions များကို converge လုပ်သည်`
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

  // `// Incremental state frames များကို encode လုပ်ပြီး local တွင် replay လုပ်ကာ，ထရမ္inal ကို refresh အောင် ANSI control sequences များ generate လုပ်သည်`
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

### ထရမ္inal parsing နှင့် screen grid

- `VtParser::feed` က ASCII contiguous printable segments နှင့် CSI / OSC / SGR / DECRQM / Kitty keyboard protocol / `DECSCUSR` cursor style sequences များကို scan လုပ်ပြီး `Screen` ကို update လုပ်သည်; DEC tab character sets၊ `IRM` insert mode၊ custom tab stops၊ scroll regions အတွင်း `CUU`/`CUD` boundary clamping၊ ထို့အပြင် `?5` reverse video၊ `?1007` alternate scroll၊ `?1048` cursor save စသည့် modes များကို handle လုပ်သည်။
- `Screen` က primary/secondary buffers နှင့် scroll regions များကို maintain လုပ်သည်; `Cell` တစ်ခုစီသည် 8 bytes တိကျပြီး၊ colors များကို screen-shared `StyleTable` တွင် store လုပ်ကာ，200×60 screen တစ်ခုသည် ခန့်မှန်း 96 KiB ဖြစ်သည်။
- Grapheme clusters များ: combining marks၊ `U+200D` zero-width joiner၊ `U+FE0F` variation selectors နှင့် regional flags များသည် parsing၊ diff calculation နှင့် ANSI rendering တွင် ပြည့်စုံစွာ maintain လုပ်ထားပြီး，plain text lines များတွင် အပို memory မ allocate လုပ်ပါ။

### State diff နှင့် terminal sequence rendering

- `encode_diff_to_vec` / `decode_apply_diff` ဟာ line-level dirty regions နှင့် minimal scroll hints အတွက် incremental frame encode/decode များဖြစ်သည်။
- `render_ansi` က `Vec<u8>` သို့ direct write လုပ်ပြီး，minimal cursor positioning၊ color switches၊ local erase နှင့် repeated character `REP` sequences များသာ output လုပ်သည်; `DECSCNM` reverse video နှင့် `?1007` alternate scroll များသည် mode ပြောင်းလဲမှုနှင့်အတူ outer terminal သို့ sync လုပ်သည်။

### State sync protocol နှင့် input prediction

- `SspHost` / `SspClient` မှ 8ms merge window၊ line-speed backoff retransmit frame chunks၊ ack convergence နှင့် terminal size sync များကို ပံ့ပိုးပေးသည်; `DEC 2026` sync output အတွင်း full frames များကို aggregate လုပ်ပြီး，frame loss ဖြစ်ပါက confirmed snapshot မှ retransmit လုပ်ရန် အဓိကထားသည်။
- `PredictionEngine` က `Adaptive`၊ `Always`၊ `Never`၊ `Experimental` ဆိုသည့် mode ၄ မျိုးကို support လုပ်သည်။ Inline insertion နှင့် backspace မှ cursor နောက်ပိုင်း text ကို ဘယ်/ညာသို့ shift လုပ်ပြီး，wide characters နှင့် grapheme clusters ရှိ lines များတွင် overwrite အဖြစ် degrade လုပ်သည်; သစ် characters များသည် ဘယ် cell style ကို follow လုပ်ပြီး，server confirm လုပ်မှ actual style ကို propagate လုပ်သည်။ Mismatch များသည် ထို prediction generation နှင့် နောက်ပိုင်း generations များကိုသာ invalidate လုပ်ပြီး，password fields စသည့် no-echo scenarios များတွင် ဘယ်တော့မှ confirm မလုပ်ပါ; confirm မပြီလျှင် prediction ကို မပိတ်ပါ (hysteresis)၊ extended time တွင် confirm မရပါက underscore ဖြင့် lag ကို ညွှန်ပြသည်။ `StatusBanner` က reconnect နှင့် weak network notification bars များကို render လုပ်နိုင်သည်။

## ကြွယ်ဝမှု benchmark details

${ ./bench/detail.md }
