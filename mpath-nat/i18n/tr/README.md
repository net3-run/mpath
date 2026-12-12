# NAT davranış sınıflandırması ve STUN kodlama/çözme

`mpath-nat`, G/Ç gerektirmeyen bir NAT belirleme kütüphanesidir: STUN taramasıyla elde edilen eşleme adreslerini 9 NAT davranış türüne sınıflandırır ve port kaymasına göre simetrik NAT'ın öngörülebilir olup olmadığını ve doğrudan delme yapılabileceğini belirler.

Aynı crate ayrıca RFC 5389 STUN bağlama mesajlarının kodlama/çözme işlemlerini, NAT-PMP ve PCP port eşleme mesajlarının ayrıştırılmasını, ayrıca eşzamanlı taramalar için yeniden kullanılabilen EWMA ve gecikme dengesi hesaplamalarını da sunar.

## Kullanım ve arayüz

```rust
//! STUN bağlama mesajlarının kodlama/çözme ve NAT davranış sınıflandırmasını gösterir.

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

  // İstek kodlayıp geri okuyarak FINGERPRINT ve alanların tutarlılığını doğrular
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Eşleme adresi taşıyan bir yanıt oluşturup çözer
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

  // Gözlemlenen sonuçlara göre NAT davranışını belirler: eşleme değişmemiş ve IP/port değişikliği yanıtı alınmamış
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

Tam kod için [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) adresine bakın.

### `NatType`

RFC 5780 ve öngörülebilir adımlı simetrik NAT'a uyumlu, 9 değerli enum:

- `OpenInternet`: Yerel genel IP adresi ile eşleme adresi aynıdır.
- `NoPat`: Genel IP adresi, ancak port 1:1 olarak değiştirilmiştir.
- `FullCone`, `Restricted`, `PortRestricted`: Uç noktadan bağımsız koni NAT'ları; aralarındaki fark, gelen filtreleme koşullarıdır.
- `Symmetric`: Eşleme portu hedef adrese göre değişir ve kayma öngörülemezdir.
- `SymUdpFirewall`: Yalnızca mevcut giden kaydı olan hedeflere izin verir; eşlemenin kendisi hedefe göre değişmez.
- `SymmetricEasyInc`, `SymmetricEasyDec`: Port, sabit bir pozitif/negatif adımla artar; öngörülebilirdir ve port taraması için kullanılabilir.

Yardımcı belirleme yöntemleri: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Serileştirme için `as_u8` / `from_u8` kullanılır; `Encode` / `Decode` uygulanır.

### `NatClassifier`

`NatProbeInput`, bir taramadan elde edilen tüm ham gözlemleri alır:

- `local_addr`: Yerel bağlama adresi.
- `mapped_primary`: Ana STUN uç noktası tarafından bildirilen harici adres.
- `mapped_other`: Aynı yerel soketten ikinci bir STUN uç noktası istenerek elde edilen eşleme.
- `mapped_stun_li`: Sorgulama sırasına göre kaydedilen birden fazla bağımsız STUN eşlemesi.
- `recv_change_ip_port`, `recv_change_port`: RFC 5780 IP/port değişikliği yanıt paketlerinin ulaşıp ulaşmadığı.
- `port_sample_li`: Birkaç ardışık bağlamadan elde edilen eşleme portları; adım uzunluğunu tahmin etmek için kullanılır.

`NatClassifier::classify(&input)` metodu `NatReport { nat, mapped, stride }` döndürür. `stride`, tahmin edilen port adımıdır; tahmin edilemediğinde 0 olur.

### STUN Mesajları

`StunReq`, Binding Request'i temsil eder; alanları 12 baytlık `tx_id`, `change_ip`, `change_port` ve `add_fingerprint`'dir. `encode_to(&mut buf)` mesajı yazarak uzunluğu döndürür; `decode_from(pkt)` ise magic cookie ile FINGERPRINT'i doğrular. `StunResp`, `mapped` ve `other` olmak üzere iki isteğe bağlı uç nokta taşır; kodlama/çözme arayüzleri aynıdır.

### Port Eşlemesi

- `MapRequest` + `MapProtocol`: `encode_natpmp` NAT-PMP isteği oluştururken `encode_pcp` PCP isteği oluşturur.
- `decode_natpmp_map` / `decode_pcp_map`: Yanıtları ayrıştırarak `MapLease` veya `PcpMapResponse` elde eder.
- `renew_after_sec`: Kiralama süresine göre yenileme zamanını verir.

### Gecikme Tahmini

`EwmaRtt`, `record_ok(rtt_us)` ile başarılı örnekleri birleştirir (alpha 1/4'tür); `record_fail(now_ns)` ile üstel olarak geri çekilerek bekleme moduna girer; `in_cooldown` ise hâlâ bekleme modunda olup olmadığını sorgular.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)`, RTT'nin p75 değerini 1.5 ile çarpar, verilen aralığa sınırlar ve eşzamanlı istekler için tampon gecikmesi olarak kullanır; örnek yoksa `fallback` döndürür.

### İlgili Crate'ler

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): İkili okuma/yazma ile `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): Sınıflandırma sonuçlarını kullanarak delme stratejisi seçer.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): 9 durumlu NAT ağ geçidini simüle eder.
