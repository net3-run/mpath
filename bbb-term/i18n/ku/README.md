# Dînamîkîka Rewşa Termînal, Hevsengiya Rewş û Pêşbîniya Navxweyî

`bbb-term` motorêk termînalê ye ku bê baweriya dewlemend û bê I/O ya derve ye, ji parserên VT500/xterm/OSC, algorîtmaya ferqa peresteyê, protokola hevsengiya rewşê (SSP) û pêşbîniya adaptîv a tuşan pêk tê, û bi [autozstd](https://crates.io/crates/autozstd) û [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) kompresyon û kodkirinê temam dike.

Alîyê serwerê derana termînalê wekî rewşa tohê dinirxîne, tenê rûsperên ferqa peresteyê veguhastîne, û klijent di bandora windahîya pakê, guherîna cihê torê an tora hêdî de jî dibe ku dadikeve ser wêneyekî hevaheng.

## Lêzgînî

${ ./bench/overview.md }

## Bikaranîn û Rêyên Rêkûpêk

```rust
//! Dîndana `SspHost`, senkronîzasyona perçeyan bo `SspClient`, ferqa peresteyê û pêşbîniya navxweyî ya têketinê.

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

  // Klijent tuşan di rêzikê de dihewîne, û derhêl li ser persteya navxweyî pêşbîniya adaptîv a veguhestinê pêk tîne
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // PTY ya dûr tîpên veguhestinê vedigere, pakên rewşa SSP ya kompresyonkirî çêdike
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Klijent perçeyên rewşê vediguhêre, û pêşbîniyên navxweyî yên piştrastkirî dadikeve ser wan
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

  // Çerxên zêdekirîya rewşê kod dike û li cihê ve dixe, paşê rêzika kontrolê ANSI çêdike da ku termînalê nû bike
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

### Analîza Termînal û Toha Peresteyê

- `VtParser::feed`: beşên çapkirî yên domdar ên ASCII û rêzika CSI / OSC / SGR / DECRQM / protokolê tuşan a Kitty / rêzika `DECSCUSR` ya şêwaza kursorê skaner dike û `Screen` nû dike; çarçaveya taba DEC, modê veqetandina `IRM`, cihên taba xweş, sînorkirina `CUU`/`CUD` di nav herêma valakirinê de, û modên wekî `?5` veguherandina peresteyê, `?1007` peresteya guhêrbar, `?1048` paşguhkirina kursorê hldimeşe.
- `Screen`: herêma bufera sereke û piştgir û herêma valakirinê diparêze; her `Cell` 8 baytêk e, reng di `StyleTable` ya li ser peresteyê parêzdar de tê qeydkirin, peresteya 200×60 nêzîkî 96 KiB e.
- Koma karakteran: kombûna fonetîk, `U+200D` girêdana bê-rehew, `U+FE0F` hilbijêra veguherînê û prastiyên herêmî di analîzê, ferqkirinê û rêandina ANSI de temam dimînin; rêzika teksa safî bêyî bîndeke zêde nayê dayîn.

### Ferqa Rewşê û Rêandina Rêzika Termînalê

- `encode_diff_to_vec` / `decode_apply_diff`: kodkirin û vekodkirina çerxên zêdekirî yên herêma girîb a rêzî û agahdariya valakirina kêmîn.
- `render_ansi`: rasterast li ser `Vec<u8>` dinivîse, tenê cihgirtina kêmîn a kursorê, guhertina rengê, paşguhkirina herêmî û rêzika `REP` a dubarekirina tîpan derdixe; `DECSCNM` veguherandina peresteyê û `?1007` peresteya guhêrbar bi guherîna modê re li ser termînala derve hevseng dike.

### Protokolê Hevsengiya Rewşê û Pêşbîniya Têketinê

- `SspHost` / `SspClient`: pencereya heyvûhevkirina 8 ms, perçebûna çerxan bi vegerandina li gorî leza xêzê, piştrastkirina daketinê û hevsengiya mezinahiya termînalê peyda dike; dema `DEC 2026` derana hevsengkirî hevdigere, çerxa temam kom dike, piştî windahîya çerxê ji çavdêriya piştrastkirî ya berê vegerîne pêşbîn dike.
- `PredictionEngine`: çar modên `Adaptive`, `Always`, `Never`, `Experimental` piştgirî dike. Veqetandina nav-rêzî û paşguhkirin dê tevahî nivîsandina piştî kursorê rast an çep biguherîne; li ser rêzên ku tîpên fireh û komên karakteran li wan in, veguherîna paşguhkirinê dibe. Tîpên nû şêwaza xaneya çepê dişopînin, piştre piştrastkirina serwerê şêwaza rast belav dike. Tixûbûn tenê wî nêzîkê pêşbîniyê û nêzîkên paşê wî betal dike; deqên bê-vegustîn wekî qatê şîfrê heta dawî nayên piştrastkirin. Beriya piştrastkirinê pêşbînî nayê girtin (hêjmartin); dema dirêj bê piştrastkirinê bi xetên jêrîn astengiya lezê nîşan dide. `StatusBanner` dikare rêziya agahdariya veqetandinê û tora lawaz çê bike

## Hûrguliyên Testa Lêzgînî

${ ./bench/detail.md }
