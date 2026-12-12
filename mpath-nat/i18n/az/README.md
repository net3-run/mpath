# NAT davranışlarının təsnifatı və STUN kodlaşdırma/kodun açılması

`mpath-nat` I/O tələb etməyən NAT müəyyənləşdirmə kitabxanasıdır: STUN yoxlaması ilə əldə olunan maplama ünvanlarını 9 növ NAT davranışına təsnif edir, port ofsetinə əsasən isə simmetrik NAT-ın proqnozlaşdırıla bilib-bilmədiyini və birbaşa delininqin mümkün olub-olmadığını müəyyənləşdirir.

Eyni crate həmçinin RFC 5389 STUN bağlama paketlərinin kodlaşdırma/kodun açılmasını, NAT-PMP və PCP port maplama paketlərinin təhlilini, eləcə də paralel yoxlamalarda təkrar istifadə olunan EWMA və hesabaqatma gecikməsi hesablamalarını təmin edir.

## İstifadə və interfeys

```rust
//! STUN bağlama paketlərinin kodlaşdırma/kodun açılması və NAT davranışlarının təsnifatı nümunəsi.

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

  // Sorğunu kodlayıb geri oxuyaraq FINGERPRINT-in və sahələrin uyğunluğunu yoxlayın
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Maplama ünvanı daşıyan cavabı qurub kodun açın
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

  // Müşahidə nəticələrinə əsasən NAT davranışını müəyyənləşdirin: maplama dəyişmir və IP/port dəyişikliyi barədə cavab alınmayıb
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

Tam kod [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) ünvanında mövcuddur.

### `NatType`

9 dəyərli enum; RFC 5780-ə və proqnozlaşdırıla bilən addımlı simmetrik NAT-a uyğun:

- `OpenInternet`: yerli açıq internet ünvanı maplama ünvanı ilə eynidir.
- `NoPat`: açıq internet IP-si, lakin port 1:1 qaydada dəyişdirilib.
- `FullCone`, `Restricted`, `PortRestricted`: uç nöqtədən asılı olmayan maplamalı konus tipli NAT; fərqli daxilolma filtrləmə şərtlərinə görə.
- `Symmetric`: maplama portu məqsəd ünvanına görə dəyişir, ofset proqnozlaşdırıla bilmir.
- `SymUdpFirewall`: yalnız artıq çıxış qeydi olan məqsədlərə keçid icazə verir, maplama özü məqsədə görə dəyişmir.
- `SymmetricEasyInc`, `SymmetricEasyDec`: port sabit müsbət/mənfi addımla artır/açılır, proqnozlaşdırıla bilir və port səpələməsi üçün istifadə oluna bilər.

Müəyyənləşdirməyə köməkçi: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Serializasiya üçün `as_u8` / `from_u8` və `Encode` / `Decode` tətbiq olunub.

### `NatClassifier`

`NatProbeInput` bir yoxlamanın bütün ilkin müşahidələrini qəbul edir:

- `local_addr`: yerli bağlanma ünvanı.
- `mapped_primary`: əsas STUN ucunun bildirdiyi xarici ünvan.
- `mapped_other`: eyni yerli soketdən ikinci STUN ucuna sorğu ilə əldə olunan maplama.
- `mapped_stun_li`: sorğu ardıcıllığına görə qeydə alınan bir neçə müstəqil STUN maplaması.
- `recv_change_ip_port`, `recv_change_port`: RFC 5780-ə uyğun IP/port dəyişikliyi cavabı paketlərinin çatıb-çatmadığı.
- `port_sample_li`: ardıcıl bir neçə bağlanma ilə əldə olunan maplama portları; addımın təxmin edilməsi üçün.

`NatClassifier::classify(&input)` metodu `NatReport { nat, mapped, stride }` qaytarır. `stride` təxmin edilmiş port addımıdır; təxmin etmək mümkün deyilsə, 0 qaytarılır.

### STUN paketləri

`StunReq` Binding Request-i ifadə edir; sahələri 12 baytlıq `tx_id`, `change_ip`, `change_port` və `add_fingerprint`-dir. `encode_to(&mut buf)` paketi yazır və uzunluğunu qaytarır, `decode_from(pkt)` isə magic cookie və FINGERPRINT-i yoxlayır. `StunResp` `mapped` və `other` adlı iki seçmə ucu daşıyır; kodlaşdırma/kodun açma interfeysləri eynidir.

### Port maplaması

- `MapRequest` + `MapProtocol`: `encode_natpmp` NAT-PMP sorğusu yaradır, `encode_pcp` isə PCP sorğusu.
- `decode_natpmp_map` / `decode_pcp_map`: cavabları təhlil edərək `MapLease` və ya `PcpMapResponse` əldə edir.
- `renew_after_sec`: icarə müddətinə əsasən yeniləmə vaxtını göstərir.

### Gecikmə qiymətləndirməsi

`EwmaRtt` `record_ok(rtt_us)` ilə uğurlu nümunələri birləşdirir (alpha 1/4), `record_fail(now_ns)` ilə eksponensial geri çəkilmə yolu ilə soyudma rejiminə keçir, `in_cooldown` ilə hələ də soyudma rejimində olub-olmadığını yoxlayır.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` RTT-nin p75 qiymətini 1,5-ə vurur və nəticəni verilmiş intervala salaraq paralel sorğular üçün hesabaqatma gecikməsi kimi istifadə edir; nümunə olmadıqda `fallback` qaytarır.

### Əlaqəli crate-lar

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): ikili oxu-yazma və `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): təsnifat nəticələrindən istifadə edərək delininq strategiyasını seçir.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): 9 vəziyyətli NAT qovşağını simulyasiya edir.
