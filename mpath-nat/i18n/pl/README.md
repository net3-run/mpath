# Klasyfikacja zachowań NAT i kodowanie/dekodowanie STUN

`mpath-nat` to biblioteka do określenia typu NAT, wolna od operacji I/O: porządkuje adresy mapowania uzyskane w testach STUN w 9 typów zachowań NAT i na podstawie przesunięcia portu ocenia, czy symetryczny NAT jest przewidywalny oraz czy można bezpośrednio otworzyć tunel.

Ta sama skrzynka oferuje również kodowanie/dekodowanie komunikatów wiązania STUN zgodnych z RFC 5389, analizę komunikatów mapowania portów NAT-PMP i PCP oraz obliczanie EWMA i opóźnienia buforującego współdzielone przez testy współbieżne.

## Użycie i interfejs

```rust
//! Demonstracja kodowania/dekodowania komunikatów wiązania STUN oraz klasyfikacji zachowań NAT.

use std::{error::Error, net::SocketAddr};

use mpath_nat::{NatClassifier, NatProbeInput, NatType, StunReq, StunResp};

fn main() -> Result<(), Box<dyn Error>> {
  let tx_id = [7u8; 12];
  let req = StunReq {
    tx_id,
    change_ip: true,
    change_port: false,
    add_fingerprint: true,
  };

  // Zakoduj żądanie i odczytaj z powrotem, aby zweryfikować zgodność FINGERPRINT z polami
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Skonstruuj odpowiedź zawierającą adres mapowania i zdekoduj ją
  let mapped: SocketAddr = "203.0.113.10:41000".parse()?;
  let resp = StunResp {
    tx_id,
    mapped: Some(mapped),
    other: None,
    add_fingerprint: true,
  };
  let rlen = resp.encode_to(&mut raw)?;
  let got = StunResp::decode_from(&raw[..rlen])?;
  assert_eq!(got.mapped, Some(mapped));

  // Na podstawie obserwacji określ zachowanie NAT: mapowanie się nie zmieniło i nie otrzymano odpowiedzi ze zmianą IP/portu
  let report = NatClassifier::classify(&NatProbeInput {
    local_addr: Some("192.168.1.2:5000".parse()?),
    mapped_primary: Some(mapped),
    mapped_other: Some(mapped),
    ..Default::default()
  });
  println!("{:?} stride={}", report.nat, report.stride);
  assert_eq!(report.nat, NatType::PortRestricted);
  Ok(())
}
```

Pełny kod znajduje się w [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Wyliczenie o 9 wartościach, zgodne z RFC 5780 oraz symetrycznym NAT o przewidywalnym kroku:

- `OpenInternet`: lokalny adres publiczny jest identyczny z adresem mapowania.
- `NoPat`: publiczny adres IP, ale port jest przepisywany 1:1.
- `FullCone`, `Restricted`, `PortRestricted`: stożkowy NAT z mapowaniem niezależnym od punktu końcowego; różnią się warunkami filtrowania ruchu przychodzącego.
- `Symmetric`: port mapowania zmienia się wraz z adresem docelowym, przesunięcie jest nieprzewidywalne.
- `SymUdpFirewall`: przepuszcza ruch tylko do celów, dla których istnieje już wpis wyjściowy; samo mapowanie nie zmienia się wraz z celem.
- `SymmetricEasyInc`, `SymmetricEasyDec`: port rośnie o stały krok dodatni/ujemny, jest przewidywalny i nadaje się do rozpylania portów.

Funkcje pomocnicze do klasyfikacji: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Serializacja za pomocą `as_u8` / `from_u8`, implementacja `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` przyjmuje wszystkie surowe obserwacje z jednego testu:

- `local_addr`: lokalny adres powiązania.
- `mapped_primary`: zewnętrzny adres zgłoszony przez główny punkt końcowy STUN.
- `mapped_other`: mapowanie uzyskane przez to samo lokalne gniazdo po żądaniu drugiego punktu końcowego STUN.
- `mapped_stun_li`: wiele niezależnych mapowań STUN zapisanych w kolejności zapytań.
- `recv_change_ip_port`, `recv_change_port`: informacja, czy dotarła odpowiedź RFC 5780 ze zmianą IP / ze zmianą portu.
- `port_sample_li`: porty mapowania uzyskane przy kolejnych powiązaniach, służące do wywnioskowania kroku.

`NatClassifier::classify(&input)` zwraca `NatReport { nat, mapped, stride }`. `stride` to wywnioskowany krok portu; jeśli nie można go wywnioskować, wynosi 0.

### Pakiet STUN

`StunReq` oznacza żądanie Binding Request; jego pola to 12-bajtowe `tx_id`, `change_ip`, `change_port` oraz `add_fingerprint`. `encode_to(&mut buf)` zapisuje pakiet i zwraca jego długość, a `decode_from(pkt)` weryfikuje magic cookie oraz FINGERPRINT. `StunResp` zawiera dwa opcjonalne punkty końcowe: `mapped` i `other`; interfejsy kodowania i dekodowania są takie same.

### Mapowanie portów

- `MapRequest` + `MapProtocol`: `encode_natpmp` generuje żądanie NAT-PMP, a `encode_pcp` generuje żądanie PCP.
- `decode_natpmp_map` / `decode_pcp_map`: analizują odpowiedź, zwracając `MapLease` lub `PcpMapResponse`.
- `renew_after_sec`: oblicza czas odnowienia na podstawie okresu dzierżawy.

### Estymacja opóźnienia

`EwmaRtt` za pomocą `record_ok(rtt_us)` włącza udane próbki (alpha wynosi 1/4), `record_fail(now_ns)` stosuje wykładnicze odsuwanie w czasie i przechodzi w stan chłodzenia, a `in_cooldown` sprawdza, czy nadal trwa chłodzenie.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` bierze p75 wartości RTT, mnoży je przez 1,5 i ogranicza do podanego przedziału, używając wyniku jako opóźnienia hedge dla żądań współbieżnych; gdy brakuje próbek, zwraca `fallback`.

### Powiązane crate'y

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): odczyt i zapis binarny oraz `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): wybiera strategię punchingu na podstawie wyników klasyfikacji.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): symuluje bramę NAT w 9 stanach.
