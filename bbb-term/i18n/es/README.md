# Máquina de estados del terminal, sincronización de estado y predicción local

`bbb-term` es un motor de terminal de cero tiempo de ejecución y sin E/S externa, compuesto por un analizador VT500/xterm/OSC, un algoritmo de diferencias de pantalla, un protocolo de sincronización de estado (SSP) y una predicción adaptativa de pulsaciones de tecla; utiliza [autozstd](https://crates.io/crates/autozstd) y [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) para la compresión y codificación.

El servidor analiza la salida del terminal en un estado de rejilla y solo transmite instantáneas de diferencias de pantalla; el cliente converge a una imagen consistente incluso ante pérdida de paquetes, roaming o redes de alta latencia.

## Rendimiento

${ ./bench/overview.md }

## Uso e interfaces

```rust
//! Demonstra `SspHost`, la sincronización por fragmentos a `SspClient`, las diferencias de pantalla y la predicción local de entrada.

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

  // El cliente encola las pulsaciones de tecla y realiza de inmediato un reflejo adaptativo en la capa de imagen local
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // El PTY remoto refleja los caracteres y empaqueta los fragmentos de estado SSP comprimidos
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // El cliente reensambla los fragmentos de estado y converge las predicciones locales confirmadas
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

  // Codifica los cuadros de estado incrementales y los reproduce localmente, luego genera secuencias de control ANSI para actualizar el terminal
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

### Análisis del terminal y rejilla de pantalla

- `VtParser::feed`: escanea tramos de ASCII imprimibles continuos y las secuencias CSI / OSC / SGR / DECRQM / protocolo de teclado Kitty / `DECSCUSR` de estilo de cursor para actualizar `Screen`; procesa el conjunto de caracteres de tabulación DEC, el modo de inserción `IRM`, las posiciones de tabulación personalizadas, la restricción de límites de `CUU`/`CUD` dentro del área de desplazamiento, así como los modos `?5` (video inverso), `?1007` (pantalla alternativa) y `?1048` (guardado de cursor).
- `Screen`: mantiene los búferes primario y secundario y el área de desplazamiento; cada `Cell` ocupa 8 bytes fijos, los colores se almacenan en una `StyleTable` compartida por pantalla; una pantalla de 200×60 ocupa aproximadamente 96 KiB.
- Clústeres de grafemas: los diacríticos compuestos, `U+200D` (conector de ancho cero), `U+FE0F` (selector de variante) y las banderas regionales se mantienen íntegros durante el análisis, el cálculo de diferencias y el renderizado ANSI; las líneas de texto plano no asignan memoria adicional.

### Diferenciación de estado y renderizado de secuencias de terminal

- `encode_diff_to_vec` / `decode_apply_diff`: codificación y decodificación de cuadros incrementales con zonas sucias a nivel de línea y el menor indicio de desplazamiento posible.
- `render_ansi`: escribe directamente en `Vec<u8>`, emitiendo solo la mínima posición de cursor, cambios de color, borrado parcial y secuencias de `REP` para caracteres repetidos; el video inverso `DECSCNM` y la pantalla alternativa `?1007` se sincronizan con el terminal externo a medida que cambian los modos.

### Protocolo de sincronización de estado y predicción de entrada

- `SspHost` / `SspClient`: ofrecen una ventana de fusión de 8 ms, fragmentos de cuadro con retransmisión por retiro según la velocidad de línea, convergencia por confirmación y sincronización del tamaño del terminal; durante la salida síncrona `DEC 2026` se agrupa el cuadro completo y, tras una pérdida de cuadro, se prioriza el reenvío desde la instantánea confirmada.
- `PredictionEngine`: admite cuatro modos: `Adaptive`, `Always`, `Never` y `Experimental`. La inserción en línea y el retroceso desplazan el texto posterior al cursor hacia la derecha o la izquierda; en las líneas con caracteres de doble ancho o clústeres de grafemas, el desplazamiento se degrada a superposición; los nuevos caracteres heredan el estilo de la celda izquierda y el estilo real se propaga

## Detalle de la evaluación de rendimiento

${ ./bench/detail.md }
