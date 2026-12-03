# Máquina de estados do terminal, sincronización de estado e predición local

`bbb-term` é un motor de terminal de zero tempo de execución, sen I/O externa, composto por analizadores VT500/xterm/OSC, un algoritmo de diferenza de pantalla, un protocolo de sincronización de estado (SSP) e unha predición adaptativa de teclas; usa [autozstd](https://crates.io/crates/autozstd) e [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) para a compresión e codificación.

O servidor analiza a saída do terminal como estado en grella e transmite só instantáneas diferenciais da pantalla; o cliente converxe nunha pantalla coherente aínda cunha perda de paquetes, movemento ou rede de alta latencia.

## Rendemento

${ ./bench/overview.md }

## Uso e interfaces

```rust
//! Demostra `SspHost`, sincronización por fragmentos a `SspClient`, diferenza de pantalla e predición local de entrada.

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

  // O cliente encola as teclas e fai de inmediato unha predición adaptativa de eco na capa local da pantalla
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // O PTY remoto ecoa caracteres e empaqueta fragmentos de estado SSP comprimidos
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // O cliente recompón os fragmentos de estado e converxe nas predicións locais xa confirmadas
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

  // Codifica marcos de estado incrementais e reprodúcelos localmente, xerando despois secuencias de control ANSI para refrescar o terminal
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

### Análise do terminal e grella de pantalla

- `VtParser::feed`: escanea segmentos contiguos imprimibles ASCII e secuencias CSI / OSC / SGR / DECRQM / protocolo de teclado Kitty / `DECSCUSR` de estilo de cursor, e actualiza `Screen`; xestiona o conxunto de caracteres de tabulación DEC, o modo de inserción `IRM`, os sitos de tabulación personalizados, o achique dos límites `CUU`/`CUD` dentro da zona de desprazamento, e modos como `?5` inversión, `?1007` pantalla alternativa, `?1048` garda do cursor, entre outros.
- `Screen`: mantén os búferes primario e alternativo e a zona de desprazamento; cada celda `Cell` ten 8 bytes fixos, as cores guárdanse nunha `StyleTable` compartida por pantalla; unha pantalla de 200×60 son aproximadamente 96 KiB.
- Cústeres de glifos: os diacríticos combinantes, `U+200D` conexión de ancho cero, `U+FE0F` selector de variante e bandeiras de rexión manteñen a súa integridade na análise, na diferenza e na renderización ANSI; as liñas de texto puro non asignan memoria adicional.

### Diferenza de estado e renderización de secuencias de terminal

- `encode_diff_to_vec` / `decode_apply_diff`: codificación e descodificación de marcos incrementais con zonas suertas por liña e indicación mínima de desprazamento.
- `render_ansi`: escribe directamente nun `Vec<u8>`, emite só a mínima posición de cursor, cambións de cor, borrado local e secuencias de repetición de caracteres `REP`; a inversión `DECSCNM` e a pantalla alternativa `?1007` síncronanse co terminal externo á medida que cambian os modos.

### Protocolo de sincronización de estado e predición de entrada

- `SspHost` / `SspClient`: proporcionan unha fiestra de fusión de 8 ms, fragmentos de marcos con retransmisión de cesión á velocidade da liña, confirmación de converxencia e sincronización de tamaño do terminal; durante a saída de sincronización `DEC 2026` agrégase o marco completo, e despois dunha perda de marcos rémptese prioritariamente desde a instantánea xa confirmada.
- `PredictionEngine`: soporta os catro modos `Adaptive`, `Always`, `Never` e `Experimental`. A inserción en liña e o retroceso desprazan todo o texto despois do cursor cara á dereita ou á esquerda; nas liñas con caracteres anchos e cústeres de glifos rédese ao cubrimento; os novos caracteres herdan o estilo da celda da esquerda, e o estilo real propágase só despois da confirmación do servidor. Unha coincidencia incorrecta só invalida esa xeración de predicións e as posteriores; en cenarios sen eco como campos de contrasinal non se confirma nunca; antes da confirmación non se pecha a predición (histérese), e cun tempo prolongado sen confirmar úsase un subliñado para sinalar o retardo. `StatusBanner` pode renderizar barras de aviso de reconexión e rede débil.

## Detalle das avaliacions de rendemento

${ ./bench/detail.md }
