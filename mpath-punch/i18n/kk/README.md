# Жұмыс уақытына байланысты емес NAT тесіп өту үйлестіруі

`mpath-punch` NAT-тан кейін екі жолды тесіп өтуге жауапты: екі тараптың NAT түрлері мен үміткер мекенжайларын алмастырады, тікелей қосылу, конустық, симметриялық немесе ретрансляциялық стратегияны таңдайды және анықтау сәтті болғаннан кейін сессияға тікелей беруге болатын арнаны ұсынады; UDP қолжетімсіз болса, сонымен қатар TCP арқылы қосқаны бірге ашуға ауысуға болады.

crate өзі сокет пен уақыт сағатына араласпайды: барлық I/O `PunchHost` арқылы, барлық сигналдар `PunchSignal` арқылы енгізіледі, сондықтан бірдей стратегияны нақты `hio` ортасындағы [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) жүйесінде де, детерминистік эмулятор [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) ішінде де орындауға болады.

## Пайдалану және интерфейс

```rust
//! Екі жақтың NAT түріне қарай тесік ашу стратегиясын таңдауды және тесік ашу анықтау хабарламаларын тексеруді көрсетеді.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Конустық NAT болжамды симметриялы NAT-ке қарсы симметриялы жақтағы портты болжайды
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Анықтау пакеті тұрақты 32 байт, magic және CRC32 тексеруін қамтиды
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Қарсы жақ өзінің nonce мәнімен Pong жауабын жібереді
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Толық кодты [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) файлынан қараңыз.

### Стратегияны таңдау

`select_punch_method(local, remote)` екі жақтың `NatType` мәндерін `UdpNatClass` санатына (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) ықшамдап, шешім кестесі арқылы `PunchMethod` мәнін алады:

- `Direct`: екі жақ та ашық желіде болса, тікелей қосылады.
- `Cone`: жақтардың кез келгені ашық болса немесе екеуі де конустық болса.
- `SymToCone`: конустық және симметриялы NAT комбинациясы.
- `BothEasySym`: екі жақ та қадам ұзақтығы болжамды симметриялы NAT болса.
- `TcpSimOpen`: UDP жолы қолжетімсіз болғанда, шақырушы жақ бөлек `TcpPuncher` таңдайды; шешім кестесі бұл әдісті қайтармайды.
- `RelayOnly`: жақтардың бірі белгісіз немесе қатты симметриялы болса, тек ретрансляция арқылы қосылады.

### `PunchProfile` және үміткер мекенжайлар

`PunchProfile` құрамына `nat`, болжам қадамы `stride`, қақтығыстарды шешу үшін қолданылатын `nonce` және ең көбі `MAX_CANDIDATE_CNT` дана `Candidate` кіреді. `Candidate` құрылымы `LinkAddr`, басымдық және рефлексивті мекенжай екенін көрсететін белгінен тұрады. Ол `Encode` / `Decode` әдістерін іске асырады және бақылау хабарламасының пайдалы жүгіне тікелей салына алады.

### `PunchPacket`

Тұрақты 32 байт анықтау пакетінде magic пен нұсқа мәнінен кейін кезекпен `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq` келеді, ал соңғы 4 байт CRC32 мәнін сақтайды.

- `ping(session_token, sender_nonce, seq)` анықтау хабарламасын жасайды.
- `pong(local_nonce)` жауап хабарламасын жасайды.
- `encode_to(buf)` деректерді буферге жазып, жазылған ұзындықты қайтарады.
- `decode_verify(pkt)` ұзындықты, magic, нұсқа және CRC32 мәндерін тексереді.

### `PunchCoordinator`

Бір тесік ашу процестінің толық үйлестіру реттілігі:

- `negotiate(signal, local, req_id)` `PunchProfile` мәндерін алмастырып, `nonce` мәндерінің шамасына қарай `GlareRole` рөлін анықтайды, содан кейін қашықтағы profile, таңдалған әдіс пен рөлді қайтарады.
- `run_strategy(peer_key, role, ctx, strategy)` шегіну, қара тізім және симметриялы тесік ашу өзара жабу құлпының қорғауымен стратегияны орындап, `Vec<PunchedPath>` қайтарады.

`resolve_glare` — детерминистік түрде бір мезгілде басталған іс-әрекетті шешу. `PunchBackoff` сәтсіздік санына қарай экспоненциалды шегіну қолданады, `PunchBlacklist` қатарынан сәтсіздіктер болғаннан кейін қарсы жақты уақытша бұғаттайды, ал `SymPunchLock` бір мезгілде бір ғана ауыр симметриялы тесік ашу процесінің жүруін қамтамасыз етеді.

### Ішкі стратегиялар

- `ConePuncher`: үміткер мекенжайлар алмасқаннан кейін екі бағытта анықтау хабарламаларын жібереді, конустық NAT жағдайларына арналған.
- `SymPuncher`: `sym_to_cone()` конустық NAT-тың симметриялы NAT-ке қарсы жұмыс істеуіне, ал `both_easy_sym()` екі жақ та болжамды симметриялы болған жағдайда қолданылады; ішінде болжанатын порттар маңайына порттарды тарату үшін `PortSpray` пайдаланылады.
- `TcpPuncher`: бірдей жергілікті портты қайта пайдаланып, TCP қосылыстарын бір мезгілде ашады және оларды тексереді.

Олардың барлығы `PunchStrategy` интерфейсін іске асырып, `method`, `signal_range`, `initiate` және `respond` әдістерін ұсынады; оларды `PunchCoordinator` шақырады.

### `PunchHost` және `PunchSignal`

`PunchHost` I/O мен уақыт сағатын абстракциялайды: буферлерді бөлу/қайтару, UDP-ді байлау, порттар пулын байлау, TCP-ді бір мезгілде ашу, ұйықтау, қазіргі уақыт, рефлексивті мекенжайлар мен TTL баптауларын орнату. Нақты іске асырылымдар `mpath-hio` жобасындағы `HioPunchHost` пен `ObfsPunchHost` ішінде, ал эмуляциялық іске асырылым `SimPunchHost` ішінде берілген.

`PunchSignal` тек `ControlMsg` хабарламаларын жіберуді және қабылдауды талап етеді. `CtlPunchSignal` кез келген `mpath_ctl::ControlChannel` арнасын сигнал беру арнасына бейімдей алады.

### Байланысты crate жобалары

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT түрлері мен қадам ұзақтығы.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): бақылау хабарламалары мен сигнал беру арналары.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): желілік байланыстар мен мекенжайлар абстракциясы.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Нақты socket хосты.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：Детерминисттік хост және NAT имитациясы.
