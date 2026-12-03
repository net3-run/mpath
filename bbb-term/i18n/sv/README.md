# Terminaltilståndsmaskin, tillståndssynkronisering och lokal förutsägning

`bbb-term` är en terminalmotor utan runtimeberoenden och utan extern I/O, som består av en VT500/xterm/OSC-parser, en skärmskillnadsalgoritm, ett tillståndssynkroniseringsprotokoll (SSP) samt adaptiv tangentförutsägning, och använder [autozstd](https://crates.io/crates/autozstd) och [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) för komprimerad kodning.

Servern parserar terminalutmatningen till gridtillstånd och sänder endast skärmskillnadsminiatyrer, så att klienten konvergerar mot en enhetlig bild även vid paketförlust, roaming eller nätverk med hög fördröjning.

## Prestanda

${ ./bench/overview.md }

## Användning och gränssnitt

```rust
//! Demonstrerar `SspHost`, fragmentarierad synkronisering till `SspClient`, skärmskillnader och lokal inmatningsförutsägning.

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

  // Klienten köar tangenttryckningar och utför omedelbart adaptivt förutsägs-ekot på det lokala bildskiktet
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Fjärr-PTY:en ekot karaktärer, paketerar SSP-komprimerade tillståndsfragment
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Klienten rekonstruerar tillståndsfragment och konvergerar de bekräftade lokala förutsägningarna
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

  // Kodar inkrementella tillståndsramar och spelas lokalt, genererar sedan ANSI-styrsekvenser för att uppdatera terminalen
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

### Terminalparsning och skärmraster

- `VtParser::feed`: skannar ASCII-sekvenser med kontinuerligt skrivbara tecken samt CSI / OSC / SGR / DECRQM / Kitty tangentbordsprotokoll / `DECSCUSR` markörstilssekvenser och uppdaterar `Screen`; hanterar DEC tabulatorstillecken, `IRM` insättningläge, anpassade tabulatorpositioner, gränssättning av `CUU`/`CUD` inom rullningsområde samt lägen som `?5` omvänd video, `?1007` alternativa skärmbuffert och `?1048` markörbevarande.
- `Screen`: underhåller primär- och reservbuffert samt rullningsområde; varje `Cell` är fixerad till 8 byte, färger lagras i en skärmgemensam `StyleTable`, en 200×60-skärm kräver cirka 96 KiB.
- Grafemkluster: kombinerade diakritiska tecken, `U+200D` nollbreddskoppling, `U+FE0F` variantsymboler och regionala flaggor behålls hela under parsning, skillnadsberäkning och ANSI-rendering; ren textrad allokerar inget extra minne.

### Tillståndsskillnader och terminalsekvensrendering

- `encode_diff_to_vec` / `decode_apply_diff`: kodning/avkodning av inkrementella ramar för radnivåer markerade som ändrade samt minimirullningsindikatorer.
- `render_ansi`: skriver direkt till `Vec<u8>` och genererar endast minimal markörspositionering, färgväxling, lokal radering och upprepningsteckens-`REP`-sekvenser; `DECSCNM` omvänd video och `?1007` alternativ skärmbuffert synkroniseras till den omgivande terminalen vid lägesändring.

### Tillståndssynkroniseringsprotokoll och inmatningsförutsägning

- `SspHost` / `SspClient`: tillhandahåller ett 8 ms-sammanslagningsfönster, linjehastighetsanpassad avstående omsändning av ramfragment, bekräftelsekonvergens och terminalstörrelsessynkronisering; under `DEC 2026` synkroniserad utmatning aggregeras hela ramen, och vid ramförlust återuppsänds prioriterat från bekräftade snapshotar.
- `PredictionEngine`: stödjer fyra lägen – `Adaptive`, `Always`, `Never` och `Experimental`. Inlineinsättning och backspace flyttar texten efter markören helt till höger eller vänster; rader med breda tecken och grafemkluster nedgraderas till överskrivning; nya tecken återskapar stilen från vänstergranncellen och servern sprider den verkliga stilen efter bekräftelse. Omstämmande ogiltiggör endast berörd förutsägelsegeneration och senare; inskriftsfält utan ekot bekräftas aldrig; innan bekräftelse stängs inte förutsägningen (hysteres) och vid långvarig obekräftad fördröjning visas understrykning som indikation. `StatusBanner` kan rendera omkopplings- och svag

## Prestandautvärdering – detaljer

${ ./bench/detail.md }
