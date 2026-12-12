# Çıxarbağımsız NAT deşmə koordinasiyası

`mpath-punch` NAT-dan sonra iki yolu açmağı həyata keçirir: hər iki tərəfin NAT tipi və namizəd ünvanlarını mübadilə edir, birbaşa, koni, simmetrik və ya reley strategiyasını seçir və axtarış uğurlu olduqda sessiyaya birbaşa ötürülə bilən zənciri təhvil verir; UDP qaimə olduqda əvəzən TCP eyni vaxtda açılışdan da istifadə oluna bilər.

Crate özü heç vaxt socket və saatla işləmir; bütün I/O `PunchHost` vasitəsilə, bütün siqnallar isə `PunchSignal` vasitəsilə ötürülür. Buna görə də eyni strategiya dəsti həm real `hio` işlətməsində [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio), həm də dəqiq emulyasiyada [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) üzərində işləyə bilər.

## İstifadə və interfeys

```rust
//! Hər iki tərəfin NAT tipinə görə deşmə strategiyasının seçilməsi və deşmə axtarış mesajlarının yoxlanılması nümunəsi.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Koni NAT proqnozlaşdırıla bilən simmetrik NAT üçün simmetrik tərəfin porta proqnozlaşdırmasından istifadə edir
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Axtarış paketi sabit 32 baytdır, magic və CRC32 yoxlaması ilə
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Rəqib tərəf öz nonce-ı ilə Pong cavabı qaytarır
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Tam kod [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) faylında.

### Strategiya seçimi

`select_punch_method(local, remote)` hər iki tərəfin `NatType`-ini `UdpNatClass`-a (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) yığır, sonra qərar cədvəlindən `PunchMethod` əldə edilir:

- `Direct`: Hər iki tərəf ictimai şəbəkədədir, birbaşa bağlantı.
- `Cone`: İstənilən tərəf açıqdır və ya hər iki tərəf koni formasındadır.
- `SymToCone`: Koni və simmetrik birləşmə.
- `BothEasySym`: Hər iki tərəf proqnozlaşdırıla bilən addımlı simmetrik NAT-dır.
- `TcpSimOpen`: UDP yolu qaimə olduqda çağırıcı tərəfindən ayrıca `TcpPuncher` seçilir; qərar cədvəli bunu qaytarmır.
- `RelayOnly`: İstənilən tərəf naməlumdur və ya sərt simmetrikdir — yalnız reley yolu.

### `PunchProfile` və namizəd ünvanlar

`PunchProfile` `nat`, proqnoz addımı `stride`, münaqişə həlli üçün `nonce` və ən çox `MAX_CANDIDATE_CNT` sayda `Candidate` daşıyır. `Candidate` `LinkAddr`, əsaslılıq və reflektor ünvan olub-olmamasından ibarətdir. `Encode` / `Decode` tətbiq olunur, birbaşa idarəetmə mesajının yükləməsinə qoyula bilər.

### `PunchPacket`

Sabit 32 baytlıq axtarış paketi: magic və versiyadan sonra ardıcıl olaraq `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, sonda 4 bayt CRC32.

- `ping(session_token, sender_nonce, seq)` kəşf siqnalı yaradır.
- `pong(local_nonce)` cavab siqnalı yaradır.
- `encode_to(buf)` məlumatı yazır və uzunluğunu qaytarır.
- `decode_verify(pkt)` uzunluğunu, magic, versiyasını və CRC32-yi yoxlayır.

### `PunchCoordinator`

Bir pəncərə açma prosesi tam axınını koordinasiya edir:

- `negotiate(signal, local, req_id)` `PunchProfile`-i mübadilə edir, `nonce` ölçüsünə əsasən `GlareRole` təyin edir və uzaq profilini, seçilmiş üsul ilə rolu qaytarır.
- `run_strategy(peer_key, role, ctx, strategy)` geri çəkilmə, qara siyahı və simmetrik pəncərə açma qarşılıqlı istisna qalının qorxusu altında strategiyanı icra edir və `Vec<PunchedPath>` qaytarır.

`resolve_glare` eyni vaxtda təşkilatın deterministik qərar verməsidir. `PunchBackoff` uğursuzluq sayına görə eksponensial geri çəkilmə tətbiq edir, `PunchBlacklist` ardılı uğursuzluqdan sonra rəqibi müvəqqəti qadağaya alır, `SymPunchLock` isə eyni anda yalnız bir ağır simmetrik pəncərə açmanın icra olunduğunu təmin edir.

### Daxili strategiyalar

- `ConePuncher`: namizəd ünvanları mübadilə etdikdən sonra iki istiqamətdə kəşf siqnalı göndərir, konus NAT üçün uyğundur.
- `SymPuncher`: `sym_to_cone()` konusun simmetrikə qarşı istifadəsi, `both_easy_sym()` isə hər iki tərəf üçün proqnozlaşdırıla bilən simmetriya; daxili olaraq `PortSpray` proqnozlaşdırılan portun ətrafında səpir.
- `TcpPuncher`: eyni lokal portdan istifadə edərək TCP eyni vaxtda açılışını həyata keçirir və bağlantını doğrulayır.

Hələri `PunchStrategy`-ni həyata keçirir və `method`, `signal_range`, `initiate` ilə `respond` təqdim edir, `PunchCoordinator` tərəfindən çağırılır.

### `PunchHost` və `PunchSignal`

`PunchHost` I/O və vaxtı abstrakt edir: bufer təyinat/azad etmə, UDP bağlama, port havuzu bağlama, TCP eyni vaxtda açılış, yuxu, cari vaxt, əks olunmuş ünvan və TTL quraşdırması. Həqiqi tətbiqləri `mpath-hio`-da `HioPunchHost` və `ObfsPunchHost`, simulyasiya tətbiqi isə `SimPunchHost`-da görə bilərsiniz.

`PunchSignal` yalnız `ControlMsg` göndərmə və qəbətləməni tələb edir. `CtlPunchSignal` istənilən `mpath_ctl::ControlChannel`-i signal keçidinə uyğunlaşdıra bilər.

### Əlaqədar crate-lər

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT növləri və addımlar.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): idarəetmə mesajları və signal keçidləri.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): kanal və ünvan abstraksiyası.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): Gerçek socket qonağı.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): Deterministik qonaq və NAT simulyasiyası.
