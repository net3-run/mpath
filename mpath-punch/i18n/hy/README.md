# NAT ծակոցի գործարկման ժամանակից անկախ համակարգում

`mpath-punch`-ը NAT-ից հետո երկու ուղիները միացնում է. փոխանակում է երկու կողմերի NAT տեսակներն ու թեկնածու հասցեները, ընտրում է ուղիղ կապի, կոնային, համաչափ կամ միջնորդավորված քաղաքականություն և հայտնաբերումը հաջողվելուց հետո անմիջապես սեսիային փոխանցելի ունեցող կապ է տրամադրում. UDP անհասանելի էին, կարելի է փոխարինել TCP-ի միաժամանակյա բացմամբ։

Crate-ն ինքնին socket-ներին և ժամացույցին չի շփվում. բոլոր I/O-ն իրականացվում է `PunchHost`-ի միջոցով, իսկ բոլոր ազդանշանները ներարկվում են `PunchSignal`-ի միջոցով, ուստի նույն քաղաքականությունը կարող է աշխատել իրական `hio` ռունտայմում՝ [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)-ում, ինչպես նաև որոշիչական սիմուլյատորում՝ [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)-ում։

## Օգտագործում և ինտերֆեյսներ

```rust
//! Ցուցադրում է երկու կողմերի NAT տեսակների հիման վրա ծակոցի քաղաքականության ընտրությունը և ծակոցի հայտնաբերման պատկերների ստուգումը։

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Կոնային NAT-ը կանխատեսելի համաչափ NAT-ի դեպքում օգտագործում է համաչափ կողմի պորտի կանխատեսում
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Հայտնաբերման պատկերը հաստատուն՝ 32 բայթ է և պարունակում է magic ու CRC32 ստուգում
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Դիմացինը պատասխանում է Pong-ով՝ օգտագործելով իր nonce-ը
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Ամբողջական կոդը տեղադրված է [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs)։

### Քաղաքականության ընտրություն

`select_punch_method(local, remote)`-ը երկու կողմերի `NatType`-երը վերածում է `UdpNatClass`-ի (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), ապա որոշումների աղյուսակից ստանում է `PunchMethod`.

- `Direct`. Երկու կողմերն էլ հանրային ցանցում են. կապվում են ուղիղ։
- `Cone`. Կողմերից որևէ մեկը բաց է, կամ երկուսն էլ կոնային են։
- `SymToCone`. Կոնային և համաչափ NAT-ների համակցություն։
- `BothEasySym`. Երկու կողմերն էլ կանխատեսելի քայլով համաչափ NAT են։
- `TcpSimOpen`. Կանչող կողմը UDP ուղու անհասանելիության դեպքում առանձին ընտրում է `TcpPuncher`. Կարգադրումների աղյուսակը դա չի վերադարձնում։
- `RelayOnly`. Կողմերից որևէ մեկի տեսակն անհայտ է կամ դա կոշտ համաչափ NAT է. հնարավոր է միայն միջնորդավորված ուղի։

### `PunchProfile` և թեկնածու հասցեներ

`PunchProfile`-ը պարունակում է `nat`, կանխատեսման քայլը՝ `stride`, հակասությունների լուծման համար `nonce`-ը և առավելագույնը `MAX_CANDIDATE_CNT` `Candidate`։ `Candidate`-ը բաղկացած է `LinkAddr`-ից, առաջնահերթությունից և այն բանից, թե արդյոք այն արտացոլված հասցե է։ Քանի որ իրականացնում է `Encode` / `Decode`, այն կարող է անմիջապես տեղադրվել կառավարման հաղորդագրության բեռի մեջ։

### `PunchPacket`

Հաստատուն 32-բայթանոց հայտնաբերման պատկերում magic-ից և տարբերակից հետո հերթականությամբ գնում են `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce` և `seq`. Վերջին 4 բայթը CRC32 է։

- `ping(session_token, sender_nonce, seq)`-ը ստեղծում է հայտնաբերում։
- `pong(local_nonce)`-ը ստեղծում է պատասխան։
- `encode_to(buf)`-ը գրում է և վերադարձնում է երկարությունը։
- `decode_verify(pkt)`-ը ստուգում է երկարությունը, magic-ը, տարբերակը և CRC32-ը։

### `PunchCoordinator`

Մեկ ծակոցի համակարգման ամբողջական ընթացակարգը.

- `negotiate(signal, local, req_id)`-ը փոխանակում է `PunchProfile`-ները, `nonce`-ի մեծությունից որոշում է `GlareRole`-ը և վերադարձնում է հեռավոր կողմի profile-ը, ընտրված մեթոդը և դերը։
- `run_strategy(peer_key, role, ctx, strategy)`-ը կատարում է քաղաքականությունը՝ պահպանված հետքաշման, սև ցանկի և համաչափ ծակոցի փոխաբացառիչ կողպեքների պայմաններում, և վերադարձնում է `Vec<PunchedPath>`։

`resolve_glare`-ը որոշիչական միաժամանակյա հակասության լուծում է։ `PunchBackoff`-ը ձախողումների թվին համապատասխան ցուցչային կերպով հետքաշվում է, `PunchBlacklist`-ը շարունակական ձախողումներից հետո ժամանակավորապես արգելափակում է դիմացին կողմը, իսկ `SymPunchLock`-ը երաշխավորում է, որ նույն պահին կատարվում է միայն մեկ ծանր համաչափ ծակոց։

### Ներկառուցված քաղաքականություններ

- `ConePuncher`. Թեկնածու հասցեները փոխանակելուց հետո երկկողմանիորեն ուղարկում է հայտնաբերումներ. հարմար է կոնային NAT-ների համար։
- `SymPuncher`. `sym_to_cone()`-ը նախատեսված է կոնային NAT-ի և համաչափ NAT-ի համակցության համար, իսկ `both_easy_sym()`-ը՝ երկու կողմերի կանխատեսելի համաչափ NAT-ների համար. ներսում օգտագործվում է `PortSpray`՝ կանխատեսված պորտերի մոտակայքում պորտեր ցրելու համար։
- `TcpPuncher`. Նույն տեղային պորտը կրկնակի օգտագործում է TCP-ի միաժամանակյա բացման համար և ստուգում կապը։

Բոլորն իրականացնում են `PunchStrategy` և ապահովում են `method`, `signal_range`, `initiate` ու `respond`, որոնք կանչվում են `PunchCoordinator`-ի կողմից։

### `PunchHost` և `PunchSignal`

`PunchHost`-ը աբստրակտացնում է I/O-ն և ժամացույցը. հատկացնում/վերադարձնում է բուֆերներ, կապում UDP-ն ու պորտերի խմբերը, իրականացնում TCP-ի միաժամանակյա բացում, քնում, որոշում ընթացիկ ժամանակը, կարգավորում արտացոլված հասցեն և TTL-ը։ Իրական իրականացումները տեղադրված են `mpath-hio`-ի `HioPunchHost`-ում և `ObfsPunchHost`-ում, իսկ սիմուլյացիոն իրականացումը՝ `SimPunchHost`-ում։

`PunchSignal`-ը պահանջում է միայն `ControlMsg`-երի ուղարկում և ընդունում։ `CtlPunchSignal`-ը կարող է ցանկացած `mpath_ctl::ControlChannel`-ը հարմարեցնել որպես ազդանշանային ալիք։

### Առնչվող crate-ներ

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat). NAT տեսակներ և քայլեր։
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl). Կառավարման հաղորդագրություններ և ազդանշանային ալիքներ։
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link). Կապերի և հասցեների աբստրակցիաներ։
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)։ իրական socket հոսթ։
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)։ դետերմինիստիկ հոսթ և NAT էմուլյացիա։
