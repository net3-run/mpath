# Peiriant cyflwr terfynell, cysoni cyflwr a rhagfynegiad lleol

Mae `bbb-term` yn injan derfynell heb amser rhedeg ac heb I/O allanol, wedi'i chyfansoddi o ddosrannydd VT500/xterm/OSC, algorithm gwahaniaethau sgrin, protocol cysoni cyflwr (SSP) a rhagfynegiad allweddi addasol, ac mae'n defnyddio [autozstd](https://crates.io/crates/autozstd) a [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) i gwblhau amgodio cywasgu.

Mae'r gweinydd yn dosrannu allbwn y derfynell yn gyflwr grid, ac yn trosglwyddo cipluniau gwahaniaethol sgrin yn unig; mae'r cleient yn dal i allu cydgyfeirio at ddarlun cyson mewn rhwydweithiau sy'n colli pecynnau, yn crwydro neu ag oedi uchel.

## Perfformiad

${ ./bench/overview.md }

## Defnydd a rhyngwyneb

```rust
//! Yn dangos `SspHost`, cysoni darnau i `SspClient`, gwahaniaeth sgrin a rhagfynegiad mewnbwn lleol.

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

  // Mae'r cleient yn ciwio allweddi, ac ar unwaith yn gwneud adlais rhagfynegol addasol ar haen sgrin leol.
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Mae PTY pell yn adleisio nodau, ac yn pacio darnau cyflwr cywasgedig SSP.
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Mae'r cleient yn ailgynnull darnau cyflwr, ac yn cydgyfeirio rhagfynegiadau lleol a gadarnhawyd.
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

  // Amgodi fframiau cyflwr cynyddol a'u hailchwarae'n lleol, yna cynhyrchu dilyniannau rheoli ANSI i adnewyddu'r derfynell.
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

### Dosrannu terfynell a grid sgrin

- Mae `VtParser::feed` yn sganio rhediadau printadwy parhaus ASCII a dilyniannau CSI / OSC / SGR / DECRQM / protocol bysellfwrdd Kitty / arddull cyrchwr `DECSCUSR`, ac yn diweddaru `Screen`; mae'n trin set cymeriadau tab DEC, modd mewnosod `IRM`, stopiau tab wedi'u haddasu, clampio ffiniau `CUU`/`CUD` o fewn y rhanbarth sgrolio, ynghyd â moddau megis fideo gwrthdro `?5`, sgrôl bob yn ail `?1007`, a chadw'r cyrchwr `?1048`.
- Mae `Screen` yn cynnal byfferau cynradd/eilydd a'r rhanbarth sgrolio; mae pob `Cell` yn 8 beit sefydlog, mae lliwiau'n cael eu storio mewn `StyleTable` a rennir ar draws y sgrin, ac mae sgrin 200×60 oddeutu 96 KiB.
- Clwstwr graffem: mae marc seinegol cyfuno, cysylltydd lled sero `U+200D`, detholydd amrywiad `U+FE0F` a baneri rhanbarthol yn aros yn gyfan wrth ddosrannu, ym maint gwahaniaethol a rendro ANSI; nid yw llinellau testun plaen yn dyrannu cof ychwanegol.

### Gwahaniaeth cyflwr a rendro dilyniannau terfynell

- Mae `encode_diff_to_vec` / `decode_apply_diff` yn amgodi ac yn datgodi ffram gynyddrannol ar gyfer rhanbarthau budr ar lefel llinell a awgrymiadau sgrôl minimol.
- Mae `render_ansi` yn ysgrifennu'n uniongyrchol i `Vec<u8>`, ac yn allbynnu dim ond lleoli'r cyrchwr minimol, newid lliw, dileu lleol a dilyniannau `REP` ar gyfer nodau ailadroddus; mae fideo gwrthdro `DECSCNM` a sgrôl bob yn ail `?1007` yn cysoni â'r derfynell allanol wrth i'r moddau newid.

### Protocol cysoni cyflwr a rhagfynegiad mewnbwn

- Mae `SspHost` / `SspClient` yn darparu ffenestr gydgrynhoi o 8 ms, darnio fframiau sy'n cael eu haildrosglwyddo gyda chilio yn ôl cyflymder y llinell, cydgyfeirio cadarnhad a chysoni maint y derfynell; maent yn agregu fframiau cyfan yn ystod allbwn cydamserol `DEC 2026`, ac ar ôl colli ffram yn ail-anfon yn ffafriol o'r ciplun a gadarnhawyd.
- Mae `PredictionEngine` yn cefnogi pedwar modd: `Adaptive`, `Always`, `Never`, `Experimental`. Mae mewnosod o fewn y llinell a'r nod ôl yn symud y testun ar ôl y cyrchwr i'r dde neu i'r chwith yn gyfan; mae llinellau sy'n cynnwys nodau llydan a chlystyrau graffem yn dirywio i drosysgrifo; mae nodau newydd yn etifeddu arddull y gell ar y chwith, ac ar ôl i'r gweinydd gadarnhau, mae'r gwir arddull yn cael ei lledaenu. Mae camgymhariad yn dirymu'r genhedlaeth ragfynegi honno a chenedlaethau diweddarach yn unig; ni chaiff senarios heb adlais fel blychau cyfrinair eu cadarnhau byth; nid yw rhagfynegiad yn cau cyn cadarnhad (hysteresis), ac os bydd yn hir heb gadarnhad, defnyddir tanlinelliad i awgrymu oedi. Gall `StatusBanner` rendro bariau hysbysu ailgysylltu a rhwydwaith gwan.

## Manylion gwerthuso perfformiad

${ ./bench/detail.md }
