# Çalışma zamanından bağımsız NAT delme koordinasyonu

`mpath-punch`, NAT sonrasında iki yolu birbirine bağlamaktan sorumlu: tarafların NAT türlerini ve aday adreslerini değiştirir, doğrudan bağlantı, koni, simetrik veya röle stratejisini seçer ve tespit başarılı olduğunda doğrudan oturuma devredilebilecek bağlantıyı teslim eder; UDP kullanılamıyorsa TCP eşzamanlı bağlantıya geçilebilir.

crate'ın kendisi soketlere ve saate dokunmaz; tüm G/Ç işlemleri `PunchHost` üzerinden, tüm sinyalleşme ise `PunchSignal` üzerinden enjekte edilir. Bu nedenle aynı strateji seti, gerçek `hio` çalışma zamanındaki [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) üzerinde de, deterministik simülatör [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) içinde de çalıştırılabilir.

## Kullanım ve arayüz

```rust
//! Tarafların NAT türlerine göre delme stratejisi seçimini ve delme tespit paketlerinin doğrulanmasını gösterir.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Koni NAT, öngörülebilir simetrik NAT için simetrik tarafta port tahmini kullanır
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Tespit paketi sabit 32 bayttır, magic ve CRC32 doğrulaması içerir
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Karşı taraf kendi nonce'ı ile Pong yanıtı verir
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Tam kod için [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) adresine bakın.

### Strateji seçimi

`select_punch_method(local, remote)`, tarafların `NatType` değerlerini `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) olarak daraltır ve ardından karar tablosundan `PunchMethod` değerini elde eder:

- `Direct`: Her iki taraf da genel ağdadır, doğrudan bağlanır.
- `Cone`: Taraflardan biri açık veya her ikisi de koni tipindedir.
- `SymToCone`: Koni ile simetrik kombinasyonu.
- `BothEasySym`: Her iki taraf da öngörülebilir adımlı simetrik NAT'tır.
- `TcpSimOpen`: UDP yolu kullanılamadığında çağırıcı tarafından ayrıca bir `TcpPuncher` seçilir; karar tablosu bu değeri döndürmez.
- `RelayOnly`: Taraflardan biri bilinmiyor veya katı simetriktir, yalnızca röle kullanılabilir.

### `PunchProfile` ve aday adresler

`PunchProfile`, `nat`, tahmin adımı `stride`, çakışma çözümlemesi için kullanılan `nonce` ve en fazla `MAX_CANDIDATE_CNT` adet `Candidate` taşır. `Candidate`, `LinkAddr`, öncelik ve yansıtma adresi olup olmadığından oluşur. `Encode` / `Decode` işlevlerini uygular ve doğrudan kontrol mesajı yüküne konulabilir.

### `PunchPacket`

Sabit 32 baytlık tespit paketi; magic ve sürümden sonra sırasıyla `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq` gelir ve son 4 bayt CRC32'dir.

- `ping(session_token, sender_nonce, seq)` bir tespit paketi oluşturur.
- `pong(local_nonce)` bir yanıt paketi oluşturur.
- `encode_to(buf)` veriyı yazar ve uzunluğu döndürür.
- `decode_verify(pkt)` uzunluğu, magic'i, sürümü ve CRC32'yi doğrular.

### `PunchCoordinator`

Bir delme işleminin tam koordinasyon akışı:

- `negotiate(signal, local, req_id)`, `PunchProfile` değerlerini değiştirir, `nonce` büyüklüğüne göre `GlareRole` belirler ve uzak profil, seçilen yöntem ile rolü döndürür.
- `run_strategy(peer_key, role, ctx, strategy)`, geri çekilme, kara liste ve simetrik delme karşılıklı kilitlerinin koruması altında stratejiyi yürütür ve `Vec<PunchedPath>` döndürür.

`resolve_glare`, deterministik aynı anda başlatma çözümlemesidir. `PunchBackoff` başarısızlık sayısına göre üssel geri çekilme yapar; `PunchBlacklist` art arda başarısızlıklardan sonra karşı tarafı geçici olarak engeller; `SymPunchLock` aynı anda yalnızca bir adet ağır simetrik delme işleminin çalışmasını sağlar.

### Yerleşik stratejiler

- `ConePuncher`: Aday adresler değiştirildikten sonra her iki yönde tespit paketi gönderir; koni NAT için uygundur.
- `SymPuncher`: `sym_to_cone()` koni ile simetrik kombinasyonu, `both_easy_sym()` ise her iki tarafın da öngörülebilir simetrik olduğu durumu yönetir; içeride tahmin edilen portların etrafına port sıçraması yapmak için `PortSpray` kullanır.
- `TcpPuncher`: Aynı yerel portu yeniden kullanarak TCP eşzamanlı bağlantı kurar ve bağlantıyı doğrular.

Tüm bunlar `PunchStrategy` arayüzünü uygular; `method`, `signal_range`, `initiate` ve `respond` yöntemlerini sağlar ve `PunchCoordinator` tarafından çağrılır.

### `PunchHost` ve `PunchSignal`

`PunchHost`, G/Ç ve saati soyutlar: arabellek tahsisi/geri alımı, UDP bağlama, port havuzu bağlama, TCP eşzamanlı bağlantı kurma, uyuma, mevcut zaman, yansıtma adresi ve TTL ayarlamaları işlemlerini yürütür. Gerçek uygulamalar `mpath-hio` içindeki `HioPunchHost` ve `ObfsPunchHost`'ta, simülasyon uygulaması ise `SimPunchHost`'ta bulunur.

`PunchSignal` yalnızca `ControlMsg` gönderme ve alma işlemlerini gerektirir. `CtlPunchSignal`, herhangi bir `mpath_ctl::ControlChannel`'ı bir sinyalleşme kanalına uyarlayabilir.

### İlgili crate'lar

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT türleri ve adım değerleri.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): Kontrol mesajları ve sinyalleşme kanalları.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Bağlantı ve adres soyutlamaları.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): Gerçek socket konaklığı.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): Deterministik konak ve NAT simülasyonu.
