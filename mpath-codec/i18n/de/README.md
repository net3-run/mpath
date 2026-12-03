# Leichtgewichtiges Binär-Codec

`mpath-codec` stellt für Transportprotokolle handgeschriebene Big-Endian-Codier- und Entkodierprimitiven bereit: Festlängen-Ganzzahlen, kanonische LEB128-Variabel-Ganzzahlen, RFC-9000-QUIC-Variabel-Ganzzahlen mit zweibitigem Präfix sowie einen `Reader`, der Zero-Copy-Slicing ermöglicht.

Über die `Encode` / `Decode`-Traits lassen sich benutzerdefinierte Typen anbinden – ohne Abhängigkeit von Serialisierungsframeworks und ohne Zwischenspeicher zu allozieren.

## Verwendung und Schnittstellen

```rust
//! Demonstriert Writer/Reader Roundtrip-Codierung/Entkodierung und QUIC-Variabel-Ganzzahlen.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Kanonische LEB128-Variabel-Ganzzahl und Zeichenkette schreiben
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Aus demselben Puffer ohne Kopieren lesen
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC Variabel-Ganzzahl mit zweibitigem Präfix
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` und `Decode`

`Encode::encode(&self, w: &mut Writer)` schreibt in den Puffer des Aufrufers; `Decode::decode(&mut Reader)` liest aus einem Slice.

Implementiert für Festlängen-Ganzzahlen, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` und Tupel. Byte- und Zeichenketten sind mit einer LEB128-Länge vorangestellt; `Option` wird mit `0` / `1` markiert; Ganzzahlen sind stets Big-Endian.

`decode_exact` entkodiert das gesamte Slice und lehnt nachfolgende Bytes ab. Mit aktiviertem `bytes`-Feature wird zusätzlich `Bytes` unterstützt.

### `Writer` und `Reader`

`Writer::new(&mut [u8])` schreibt in einen festen Puffer; bei Überschreitung wird `BufferFull` zurückgegeben. `position` / `rewind` dienen zum Zurücksetzen oder Neu-Schreiben, `fill_u32_be` füllt eine vorab reservierte Position mit der Länge. `finish` liefert das geschriebene Slice zurück.

`Reader::new(&[u8])` liest ohne Kopieren. `take(n)` liefert ein ausgeliehenes Slice, `take_rest` nimmt den Rest, `array::<N>()` kopiert ein Festlängen-Array, `skip` springt vor. `position` / `remaining` / `is_empty` dienen der Grenzwertprüfung.

### Variabel-lange Ganzzahlen

`varint::encoded_len` berechnet die LEB128-Byteanzahl; `Writer::varint` und `Reader::varint` schreiben bzw. lesen, wobei die Entkodierung nicht kürzeste Kodierungen ablehnt.

`varint::encode_quic` / `decode_quic` behandelt das RFC-9000-Format mit zweibitigem Längenpräfix; `quic_len` liefert die erforderliche Byteanzahl (1, 2, 4 oder 8), `QUIC_MAX` ist der Maximalwert.

### Hilfsfunktionen

- `encode_vec` / `decode_vec`: Präfix-verschene Vektor-Codierung/Entkodierung ohne Obergrenze; die Entkodierungskapazität wird durch die verbleibenden Bytes begrenzt.
- `encode_slice` / `decode_vec_bounded`: Für Szenarien mit expliziter Obergrenze; die Entkodierung wird durch `max_len` und die verbleibenden Bytes begrenzt.
- `encode_to_vec`: Schreibt in einen neu allozierten Puffer; bei `BufferFull` wird automatisch verdoppelt.
- `encode_u32_framed`: Schreibt `[u32_be Länge | Payload]` in einem Zug.
- `encode_vec_uninit`: Schreibt direkt in nicht initialisierte Kapazität, um das Nullsetzen zu vermeiden.
