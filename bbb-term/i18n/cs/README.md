# Terminálový stavový stroj, synchronizace stavu a lokální predikce

`bbb-term` je terminálový engine s nulovým runtime a bez externí I/O, složený z analyzátoru VT500/xterm/OSC, algoritmu pro rozdílování obrazovky, protokolu synchronizace stavu (SSP) a adaptivní predikce kláves; pro kompresní kódování využívá [autozstd](https://crates.io/crates/autozstd) a [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

Server analyzuje výstup terminálu do mřížkového stavu a přenáší pouze diferenční snímky obrazovky; klient tak i při ztrátě paketů, roamingu nebo vysoké latenci konverguje ke shodnému obrazu.

## Výkon

${ ./bench/overview.md }

## Použití a rozhraní

```rust
//! Demonstrace `SspHost`, synchronizace přes fragmenty do `SspClient`, rozdílování obrazovky a lokální predikce vstupu.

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

  // Klient frontuje klávesy a okamžitě provede adaptivní predikci zpětného zobrazení v lokální vrstvě obrazovky
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Vzdálená PTY vrací znaky zpětného zobrazení a balí je do komprimovaných stavových fragmentů SSP
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Klient rekonstruuje stavové fragmenty a konverguje potvrzené lokální predikce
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

  // Kóduje inkrementální stavové snímky a lokalně je přehrává, poté generuje ANSI ovládací sekvence pro obnovení terminálu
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

### Analyzování terminálu a mřížka obrazovky

- `VtParser::feed`: skenuje souvislé tisknutelné úseky ASCII i sekvence CSI / OSC / SGR / DECRQM / protokolu klávesnice Kitty / `DECSCUSR` pro styl kurzoru a aktualizuje `Screen`; zpracovává znakovou sadu DEC pro tabulátor, režim vkládání `IRM`, vlastni pozice tabulátoru, omezeni hranice `CUU`/`CUD` v scrollovaci oblasti, a režimy jako inverze `?5`, alternativni obrazovka `?1007` a uloženi kurzoru `?1048`.
- `Screen`: udržuje hlavní a záložní buffery a scrollovací oblasti; každý `Cell` má fixní velikost 8 bajtů, barvy se ukládají do pro celou obrazovku sdílené `StyleTable`, obrazovka 200×60 zabírá přibližně 96 KiB.
- Grafémové kláštery: kombinační diakritika, `U+200D` nulové propojení, `U+FE0F` selektor varianty a regionální vlajky zůstávají integritní v analýze, rozdílování i ANSI vykreslování; čistě textové řádky nealokují žádnou dodatečnou paměť.

### Rozdílování stavu a vykreslování terminálových sekvencí

- `encode_diff_to_vec` / `decode_apply_diff`: kódování a dekódování inkrementálních snímků s řádkovými špinavými oblastmi a minimálním scrollovacím upozorněním.
- `render_ansi`: zapisuje přímo do `Vec<u8>`, vystupuje pouze minimální pozicionování kurzoru, přepínání barev, lokální mazání a sekvence opakování znaků `REP`; inverze `DECSCNM` a alternativní obrazovka `?1007` se při změně režimu synchronizují do vnějšího terminálu.

### Protokol synchronizace stavu a predikce vstupu

- `SspHost` / `SspClient`: zajišťují 8 ms slušovací okno, retransmisi fragmentů snímků s ústupkem dle linkové rychlosti, potvrzenou konvergenci a synchronizaci velikosti terminálu; během synchronizovaného výstupu `DEC 2026` se agregují celkové snímky, po ztrátě snímku se upřednostňuje opakování z potvrzeného snímku.
- `PredictionEngine`: podporuje čtyři režimy `Adaptive`, `Always`, `Never`, `Experimental`. Vkládání a backspace v řádku posunou text za kurzorem celkově doprava nebo doleva; řádky s širokými znaky a grafémovými kláštery se degenerují do přepisu; nový znak dědí styl levé buňky, skutečný styl se šíří až po potvrzení serverem. Neshoda invaliduje pouze danou predikční generaci a novější generace; pole pro heslo bez zpětného zobrazení se nikdy nepotvrdí; predikce se před potvrzením nezavírá (hystereze), při dlouhém nepotvrzení se zobrazuje podtržení jako indikace zpoždění. `StatusBanner` umí vykreslit znakový řádek pro připojení i slabou síť.

## Detaily výkonových testů

${ ./bench/detail.md }
