# Terminalni končni avtomat, sinhronizacija stanja in lokalna predikcija

`bbb-term` je terminalni gonilnik z ničelno izvršno obremenitvijo in brez zunanjega I/O, sestavljen iz razčlenjevalnika VT500/xterm/OSC, algoritma za zaslonске razlike, protokola za sinhronizacijo stanja (SSP) in prilagodljive predikcije tipkanja; za stiskanje in kodiranje uporablja [autozstd](https://crates.io/crates/autozstd) in [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

Strežnik razčlene terminalni izhod v mrežno stanje in prenaša samo diferencialne posnetke zaslona. Odjemalec v omrežjih z izgubo paketov, roamingom ali visoko zakasnitvijo še vedno konvergirajo k usklajenemu prikazu.

## Zmogljivost

${ ./bench/overview.md }

## Uporaba in vmesnik

```rust
//! Demonstracija `SspHost`, fragmentirane sinhronizacije na `SspClient`, zaslonskih razlik in lokalne predikcije vnosa.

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

  // Odjemalec vrstiči tipke in takoj na lokalni plasti prikaza izvede prilagodljivo predikcijsko ponovno prikazovanje
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Oddaljena PTY ponovno prikaže znake in spaketa stisnjene fragmente stanja SSP
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Odjemalec ponovno sestavi fragmente stanja in konvergira potrjene lokalne predikcije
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

  // Kodira inkrementalne okvirje stanja in jih lokalno predvaja, nato generira ANSI kontrolne sekvence za osvežitev terminala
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

### Razčlenjevanje terminala in mreža zaslona

- `VtParser::feed`: preiskuje neprekinjene tiskane ASCII odseke ter sekvence CSI / OSC / SGR / DECRQM / Kittyjevega klaviaturnega protokola / `DECSCUSR` za slog kazalke in posodobi `Screen`; obdeluje DEC znakovni nabor zavihov, način `IRM` vstavljanja, prilagojene zavihe, mejno stiskanje `CUU`/`CUD` v območju zavihanja ter načine kot so `?5` inverzija, `?1007` izmenični zaslon in `?1048` shranjevanje kazalke.
- `Screen`: vzdržuje primarni in sekundarni odprt ter območje zavihanja; vsaka celica `Cell` je fiksno 8 bajtov, barve so shranjene v `StyleTable` skupni za zaslon; zaslon 200×60 zavzame približno 96 KiB.
- Grafemske grupe: skupni diakritični znaki, `U+200D` neprikazani povezovalnik, `U+FE0F` izbor variante in zastave regij ostanejo nedotaknjene med razčlenjevanjem, računanjem razlik in ANSI izrisom; vrstice ravnega besedila ne dodelijo dodatnega pomnilnika.

### Stanjske razlike in izris terminalnih sekvenč

- `encode_diff_to_vec` / `decode_apply_diff`: kodiranje in razkodovanje inkrementalnih okvirjev z vrstično označenimi umazanimi območji in minimalnimi ukazi za zavihanje.
- `render_ansi`: neposredno piše v `Vec<u8>`, izpiše samo minimalno lociranje kazalke, preklop barv, lokalno brisanje in sekvence ponavljanja znakov `REP`; inverzija `DECSCNM` in izmenični zaslon `?1007` se pri spremembi načina sinhronizirata z zunanjo terminalno emulacijo.

### Protokol za sinhronizacijo stanja in predikcija vnosa

- `SspHost` / `SspClient`: zagotavlja 8-ms pogon za združevanje, fragmente okvirjev z odstopom pri hitrosti povezave za ponovni prenos, konvergenco potrjevanja in sinhronizacijo velikosti terminala; med sinhroniziranim izpisom `DEC 2026` se okvirji združujejo v celoto, po izgubi okvirja pa ima prednost ponovni prenos iz potrjenega posnetka.
- `PredictionEngine`: podpira štiri načine: `Adaptive`, `Always`, `Never`, `Experimental`. Vstavljanje in brišanje znakov v vrstici premakne besedilo desno ali levo za kazalko v celoti; vrstice z širokimi znaki in grafemskimi skupinami se razredujejo v prekrivanje; novi znaki prevzamejo slog leve celice, pravi slog se razširi šele po potrjitvi strežnika. Neusklajenost razveljavi samo trenutno in kasnejše generacije predikcije; pri scenarijih brez ponovnega prikaza, npr. vnosu gesla, se predikcija nikoli ne potrdi; pred potrditvijo se predikcija ne izklopi (histeriza), pri daljšem času brez potrditve pa poudarč opozori na zastoj. `StatusBanner` lahko izriše vrstice s opozorili o ponovni povezavi in šibkem omrežju.

## Podroben pregled zmogljivostnih preizkusov

${ ./bench/detail.md }
