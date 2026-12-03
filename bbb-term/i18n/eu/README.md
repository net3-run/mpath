# Terminalaren egoera-makina, egoera sinkronizazioa eta aurreikuspen lokala

`bbb-term` zero-exekuzio-denborako, kanpo I/Orik gabeko terminal-ekina da; VT500/xterm/OSC analizatzaileek, pantaila-desberdintasun algoritmoek, egoera sinkronizazio protokoloak (SSP) eta adaptibo tekla-aurreikuspenak osatzen dute, eta [autozstd](https://crates.io/crates/autozstd) eta [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) erabiliz konpresio-kodeketa betetzen du.

Zerbitzaileak terminalaren irteera sare-egoeratzat analizatzen du eta pantaila-desberdintasun argazkiak soilik bidaltzen ditu; beklariak pakete-galeran, roaming-ean edo atzeramen handiko sareetan ere irudi bateratu batera konbergatzen du.

## Errendimendua

${ ./bench/overview.md }

## Erabilerak eta interfazeak

```rust
//! `SspHost`-en erakustaldia, `SspClient`-ra zati-sinkronizazioa, pantaila-desberdintasuna eta sarrera lokalaren aurreikuspena.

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

  // Beclariak tekla-kolak apilean jartzen ditu eta berehala aurreikusi egiten du pantaila-geruza lokalean
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Urruneko PTY-ak karaktereak erakusten ditu, SSP konprimitutako egoera-zatiak paketezka bidaltzen ditu
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Beclariak egoera-zatiak berreraakitzen ditu eta berretsi diren aurreikuspen lokalak konbergatzen ditu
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

  // Egoera-incremental-markak kodeatzen eta lokalki erreproduzitzen, gero ANSI kontrol-sekuentziak sortzen terminala freskatzeko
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

### Terminalaren analisia eta pantaila-sarea

- `VtParser::feed`: ASCII ininterruptu inprimatuko atalak eta CSI / OSC / SGR / DECRQM / Kitty tekla-protokoloa / `DECSCUSR` kurbadura-estilo sekuentziak eskaneatzen ditu eta `Screen` eguneratzen du; DEC tabuladun karaktere-multzoak, `IRM` txertaketa-modua, tabulapostu pertsonalizatuak, txirrul-eremuko `CUU`/`CUD` muga-murrizketak, eta `?5` alderantzikatzea, `?1007` pantaila alternatiba, `?1048` kurbadura gordetzea bezalako moduak tratatzen ditu.
- `Screen`: bereizita eta ordezko buferak eta itzalmen-eremua kudeatzen ditu; hurrengo `Cell` bakoitza 8 byte finkoa da, koloreak pantailan partekatutako `StyleTable`-an gordetzen dira, 200×60 pantailak 96 KiB inguru hartzen du.
- Karaktere-klustruak: konposizio diakritikoak, `U+200D` zero zabalera konektorea, `U+FE0F` aldaketa-hautagaia eta eskualde-bandereak analisian, desberdintasun neurtzean eta ANSI errendatzean osotasunean mantentzen dira; testu garbiko lerroek ez dute gehiagoko memoria esleitzen.

### Egoera-desberdintasunak eta terminal-sekuentziaren errendatzea

- `encode_diff_to_vec` / `decode_apply_diff`: lerro-mailako labe-eremuen eta minimal itzulera-adierazpenen marka-incremental kodeketa-deskodeketa.
- `render_ansi`: zuzenean `Vec<u8>`-ra idotzen du, minimal kurbadura kokapena, kolore-aldaketa, zati-ebakitzea eta errepikatutako karaktereen `REP` sekuentziak soilik irten; `DECSCNM` alderantzikatzea eta `?1007` alderantzi-pantaila modu-aldaketen arabera kanpoko terminalera sinkronizatzen dira.

### Egoera sinkronizazio protokoloa eta sarrera-aurreikuspena

- `SspHost` / `SspClient`: 8 ms batzeketa-leihoa ematen du, abiaduan gorabeherak direla eta berridaztea, marketa zatiketa, berretasun konbergantzia eta terminal tamaina sinkronizazioa; `DEC 2026` sinkronizazio irteera unean marketa osoa bilduz, marketa galeran berretsi diren argazkitik lehenengoz berriztea.
- `PredictionEngine`: `Adaptive`, `Always`, `Never` eta `Experimental` lau modu onartzen ditu. Lerro-barneko txertaketak eta atzerapadak kurbadura ondoko testua osoa eskuinera edo ezkerrera mugituko du, zabal karaktereak eta karaktere-klustruak dituen lerroak gainidazketara doaz; karaktere berriek ezkerraldeko zelularen estiloa mantentzen dute, zerbitzaileak berretu eta gero benetako estiloa hedatzen da. Desadostasunek aurreikuspen belaunaldi hori eta berokoak baliogabea egin, pasahitz-lauketa bezalako erakuspenik gabeko egoeretan ez da inoiz berretzen; berretu aurretik aurreikuspena ez da itxiten (histeresia), luze berretu gabe azpimarradura erabiltzen da atzerakada adierazteko. `StatusBanner` berrkonektatze eta sare ahularen abisutxoak erakusten ditu.

## Errendimendu-ebaluazio xehetasunak

${ ./bench/detail.md }
