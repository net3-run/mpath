# Innleachd staid teirminil, co-ionnanachd staid agus tuairme ionadail

'S e innleann teirminil gun-rathaid, gun I/O seachadaidh a tha ann an `bbb-term`, air a dhèanamh de pharsaichean VT500/xterm/OSC, algairm eadar-dhealachaidh sgrìn, pròtacal co-ionnanachd staid (SSP) agus tuairme gèillteach air briogaidhean, a' cleachdadh [autozstd](https://crates.io/crates/autozstd) is [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) airson cùlaide is codachd.

Tha an seirbheiseag a' parsachadh aotromachd teirminil gu staid ghreis, a' gluasad sguaban eadar-dhealachaidh sgrìn a-mhàin, agus faodaidh an neach-cleachdaidh a bhith a' cuairteachadh gu dealbh co-ionann fiù 's ann an lìonra le call-phasgan, siubhal, no dàil àrd.

## Coileanaidh

${ ./bench/overview.md }

## Cleachdadh is eadar-aghaidh

```rust
//! Comharraich `SspHost`, sioncronadh frèama gu `SspClient`, eadar-dhealachadh sgrìn agus tuairme ionnsaidh ionadail.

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

  // Tha an neach-cleachdaidh a' cur briogaidhean ann an sreang, agus a' dèanamh tuairme gèillteach air a' phlèana sgrìn ionadail sa bhad
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Tha an PTY fada a' freagairt caractaran, a' pacadh frèaman staid SSP chùlaite
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Tha an neach-cleachdaidh a' ath-dhèanamh frèaman staid, agus a' cuairteachadh tuairmean ionadail air an do dhearbhadh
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

  // Codich frèaman staid mhodach is cluich gu h-ionadail, an uair sin gine sreathan smachd ANSI airson an teirminil a shìoladh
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

### Parsachadh teirminil agus greis sgrìn

- `VtParser::feed`: Sganaich eanachd phrinteadaireachd leantainneach ASCII is sreathan CSI / OSC / SGR / DECRQM / pròtacal clàra Kitty / `DECSCUSR` stoidhle cuirsear, is nì e ùrachadh air `Screen`; làimhseach seata caractaran tabhaidh DEC, modh cuir a-steach `IRM`, stàidean tabhaidh gnàthaichte, claonadh crìochan `CUU`/`CUD` taobh a-staigh roinn-sgrolaidh, is modhan mar `?5` cùl-shoillseachd, `?1007` sgroladh eadar-dhèanta, `?1048` sàbhaladh cuirsear, msaa.
- `Screen`: Cùm còfar prìomh is còfar cùlaidh ri roinn-sgrolaidh; tha gach `Cell` cùis ri 8 bhiat, tha dathan ann an `StyleTable` air a roinn thar an sgrìn, sgrìn 200×60 mu 96 KiB.
- Clùisean gràfaim: tha comharran aonaidh, ceangal fann-làimh `U+200D`, taghadair eadar-dhealachaidh `U+FE0F` is brataichean roinneil air an cumail slàn tro pharsachadh, meud eadar-dhealachaidh is dealbhachd ANSI; chan eil sreacan teacsa glan a' toirt còrr chumhachd-inntinn.

### Eadar-dhealachd staid is dealbhachd sreathan teirminil

- `encode_diff_to_vec` / `decode_apply_diff`: Codachd is dì-chodachd frèaman modach airson raon salachd aon-sreath is comhairle sgrolaidh as lugha.
- `render_ansi`: Sgrìobh gu dìreach dhan `Vec<u8>`, a' toirt a-mach suidheachadh cuirsear as lugha, atharrachadh dathan, sguabadh pàirteach is sreathan `REP` caractar-dùblaidh; `DECSCNM` cùl-shoillseachd is `?1007` sgroladh eadar-dhèanta air an co-ionannachadh ris an teirminil a-muigh le atharrachadh modh.

### Pròtacal co-ionnanachd staid is tuairme ionnsaidh

- `SspHost` / `SspClient`: A' toirt seachad uinneag aonaidh 8 ms, frèaman sglèibhte a' fuasgladh aig astar-lìn a-rithist, co-ionnannachd dearbhadh is co-ionannachd meud teirminil; fad sheirbheis `DEC 2026`, a' cruinneachadh frèam slàn, agus air call frèam, a' putadh bho shguab dearbhte an toiseach.
- `PredictionEngine`: A' cur taic ri ceithir modhan: `Adaptive`, `Always`, `Never`, `Experimental`. Cuir a-steach is backspace ann an sreath a' cur an teacsa às dèidh a' chùrsa gu deas no gu clà gu lèir; sreacan le caractaran farsaing no clùisean gràfaim a' lughdachadh gu còmhdach; caractaran ùra a' leantainn stoidhle na ceille air an taobh chlì, is nuair a dhearbhas an seirbheiseag, sgaoil an stoidhle dhìreach. Milidh a' cur às do ghnìomh na tuairme is ginean nas fhaide air adhart; bogsa-fasgans is seòrsachan eile gun èighe nach eil air an dearbhadh a-riamh; chaidh tuairme a chuir dheth mus deach a dhearbhadh (hysteresis), nuair nach eil dearbhada air fad, cleachd line fo-thaobh airson call a chomharrachadh. Faodaidh `StatusBanner` a ràdh mu bhàr-aithris a' ceangal a-rithist no lìonra laide.

## Mion-fhiosrachadh coileanaidh

${ ./bench/detail.md }
