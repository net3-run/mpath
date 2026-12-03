# Stavový automat terminálu, synchronizácia stavu a lokálna predikcia

`bbb-term` je terminálový engine, ktorý nevyžaduje behové prostredie ani externé I/O. Pozostáva z analyzátora VT500/xterm/OSC, algoritmu rozdielov obrazovky, protokolu synchronizácie stavu (SSP) a adaptívnej predikcie stlačení klávesov; na kompresiu a kódovanie používa [autozstd](https://crates.io/crates/autozstd) a [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec).

Server analyzuje výstup terminálu do stavu mriežky a prenáša iba rozdielové snímky obrazovky, vďaka čomu klient aj pri strate paketov, roamingu alebo v sieťach s vysokou latenciou konverguje k rovnakému zobrazeniu.

## Výkon

${ ./bench/overview.md }

## Použitie a rozhrania

```rust
//! Ukážka `SspHost`, synchronizácie fragmentov s `SspClient`, rozdielov obrazovky a lokálnej predikcie vstupu.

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

  // Klient zaradí stlačenia klávesov do frontu a okamžite v lokálnej vrstve obrazovky vykoná adaptívnu predikciu odozvy
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Vzdialený PTY vygeneruje odozvu znakov a zabalí komprimované fragmenty stavu SSP
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Klient zloží fragmenty stavu a vykoná konvergenciu potvrdených lokálnych predikcií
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

  // Zakóduje inkrementálny stavový rámec a lokálne ho prehrá, potom vygeneruje riadiace sekvencie ANSI na obnovenie zobrazenia terminálu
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

### Analýza terminálu a mriežka obrazovky

- `VtParser::feed`: vyhľadáva súvislé tlačiteľné úseky ASCII a sekvencie CSI / OSC / SGR / DECRQM, protokol klávesnice Kitty a sekvencie štýlu kurzora `DECSCUSR` a aktualizuje `Screen`; spracúva znakovú sadu DEC na kreslenie čiar, režim vkladania `IRM`, vlastné tabulačné zarážky, obmedzenie `CUU`/`CUD` na hranice posuvnej oblasti a režimy ako inverzné zobrazenie `?5`, alternatívne posúvanie `?1007` či uloženie kurzora `?1048`.
- `Screen`: spravuje hlavný a alternatívny buffer a posuvné oblasti; každá bunka `Cell` má pevnú veľkosť 8 bajtov, farby sa ukladajú do `StyleTable` zdieľanej v rámci obrazovky a obrazovka s rozmermi 200×60 zaberá približne 96 KiB.
- Zhluky grafém: kombinovateľné diakritické znamienka, spojovač nulovej šírky `U+200D`, selektor variantu `U+FE0F` a regionálne vlajky zostávajú počas analýzy, výpočtu rozdielov a vykresľovania ANSI neporušené; riadky s čistým textom nealokujú dodatočnú pamäť.

### Rozdiely stavu a vykresľovanie terminálových sekvencií

- `encode_diff_to_vec` / `decode_apply_diff`: kódovanie a dekódovanie inkrementálnych rámcov pre zmenené oblasti na úrovni riadkov
- `render_ansi`: zapisuje priamo do `Vec<u8>` a generuje iba minimálne potrebné sekvencie na polohovanie kurzora, prepínanie farieb a čiastočné mazanie, ako aj sekvencie `REP` na opakovanie znakov; inverzné zobrazenie `DECSCNM` a alternatívne posúvanie `?1007` sa pri zmene režimu synchronizujú s vonkajším terminálom.

### Protokol synchronizácie stavu a predikcia vstupu

- `SspHost` / `SspClient`: poskytujú 8 ms okno zlučovania, fragmenty rámcov s odovzdávaním a prenosom podľa rýchlosti linky, konvergenciu potvrdení a synchronizáciu veľkosti terminálu; počas synchronizovaného výstupu `DEC 2026` sa celé rámy agregujú, po strate rámu sa prioritne preoslovia z potvrdeného snímkou.
- `PredictionEngine`: podporuje štyri režimy: `Adaptive`, `Always`, `Never`, `Experimental`. Vkladanie do riadku a stlačenie Backspace posúvajú text za kurzorom ako celý doprava alebo doľava; riadky s širokými znakmi a zhlukmi grafémov sa degradujú na prepísanie. Nové znaky prevzímajú štýl bunky vľavo, skutočný štýl sa šíri až po potvrdení serverom. Nzhoda zneplatňuje iba danú generáciu predikcie a novšie; scény bez odozvy, napr. polia hesla, sa nikdy nepotvrďujú. Pred potvrdením sa predikcia nevyškáltuje (hystérza), pri dlhom nepotvrdení sa pomliažkovou čiarkou signalizuje zaseknutie. `StatusBanner` dokáže vykresliť oznamovaciu pásku pre pripájanie a slabú sieť.

## Podrobnosti merania výkonu

${ ./bench/detail.md }
