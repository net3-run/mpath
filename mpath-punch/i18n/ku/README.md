# Hevkariya vekirina çalê NAT-ê ya serbixwe ji dema xebitandinê

`mpath-punch` piştî NAT-ê berpirsiyar e ku du rêyan veke: cureyên NAT-ê û navnîşanên namzet ji her du aliyan diguherîne, stratejiya girêdana rasterast, konî, sîmetrîk an releyê hilbijêre, û piştî keşfkirina serkeftî lînkê ku rasterast dikare were dayîn rûniştinê radest dike; dema UDP neberdest be, dikare TCP-ya hevdem jî bikar bîne.

crate bi xwe dest bi socket û demzarê nade; hemû I/O bi rêya `PunchHost` û hemû sinyalkirin bi rêya `PunchSignal` têne xistin, ji ber vê yekê heman stratejî hem di xebitandina rastîn a `hio` ya [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) de, hem jî di simûleyatora diyarkirî ya [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) de dikare bixebite.

## Bikaranîn û navgîn

```rust
//! Nimûneya hilbijartina stratejiya çal-vekirinê li gorî cureyên NAT-ê yên her du aliyan û kontrolkirina peyamên keşfkirinê.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // NAT-a konî ji bo NAT-a sîmetrîk a pêşbînîbar, pêşbîniya porta aliyê sîmetrîk bi kar tîne
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Paketa keşfkirinê 32 byte sabît e, bi magic û kontrola CRC32
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Aliyê din bi nonce-a xwe Pong dide
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Koda temam li [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) ye.

### Hilbijartina stratejiyê

`select_punch_method(local, remote)` `NatType`-a her du aliyan dike `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), paşê bi lêkolîna tabloya biryarê `PunchMethod`-ê distîne:

- `Direct`: her du alî jî li ser tora giştî ne, rasterast tê girêdan.
- `Cone`: aliyekî vekirî ye an her du alî jî konî ne.
- `SymToCone`: kombînasyona konî û sîmetrîk.
- `BothEasySym`: her du alî jî NAT-ên sîmetrîk ên bi gavên pêşbînîbar in.
- `TcpSimOpen`: dema rêya UDP neberdest be, aliyê bangker `TcpPuncher`-ek cuda hilbijêre; tabloya biryarê wê nagere.
- `RelayOnly`: aliyekî nenas an sîmetrîka dijwar e, tenê bi releyê tê kirin.

### `PunchProfile` û navnîşanên namzet

`PunchProfile` `nat`, gava pêşbînîkirî `stride`, `nonce` ji bo çareserkirina pevçûnan, û herî zêde `MAX_CANDIDATE_CNT` `Candidate` dihewîne. `Candidate` ji `LinkAddr`, pêşengî û hebûna an nebûna navnîşana refleksiyonê pêk tê. `Encode` / `Decode` pêk tîne û dikare rasterast di barê peyama kontrolê de were danîn.

### `PunchPacket`

Paketa keşfkirinê ya 32 byte sabît e; piştî magic û guhertoyê, bi rêzê `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce` û `seq` tên, û 4 byte-ên dawî CRC32 ne.

- `ping(session_token, sender_nonce, seq)` paketa keşfkirinê diafirîne.
- `pong(local_nonce)` bersivê diafirîne.
- `encode_to(buf)` dinivîse û dirêjî vedigerîne.
- `decode_verify(pkt)` dirêjî, magic, guhertoy û CRC32 kontrol dike.

### `PunchCoordinator`

Pêvajoya temam a hevkariya yek çal-vekirinê:

- `negotiate(signal, local, req_id)` `PunchProfile` diguherîne, li gorî mezinahiya `nonce` `GlareRole`-ê destnîşan dike, û profile-a aliyê dûr, rêbaza hilbijartî û rola vedigerîne.
- `run_strategy(peer_key, role, ctx, strategy)` di bin parastina paşveçûnê, lîsteya reş û kilîka hevdu-derxistina çal-vekirina sîmetrîk de stratejiyê pêk tîne û `Vec<PunchedPath>` vedigerîne.

`resolve_glare` biryardana diyarkirî ya destpêka heman-demî ye. `PunchBackoff` li gorî hejmara têkçûnan bi awayekî eksponansiyel paşve diçe, `PunchBlacklist` piştî têkçûnên li pey hev aliyê din demkî qedexe dike, û `SymPunchLock` piştrast dike ku di heman demê de tenê yek çal-vekirina sîmetrîk a giran were xebitandin.

### Stratejiyên hundirîn

- `ConePuncher`: piştî guherandina navnîşanên namzet, ji her du aliyan ve paketên keşfkirinê dişîne; ji bo NAT-ên konî guncaw e.
- `SymPuncher`: `sym_to_cone()` ji bo konî li hember sîmetrîk, û `both_easy_sym()` ji bo her du aliyên sîmetrîk ên pêşbînîbar tê bikaranîn; di hundir de `PortSpray` li derdora portên pêşbînîkirî belav dike.
- `TcpPuncher`: heman porta herêmî ji bo vekirina TCP-ya hevdem bi kar tîne û girêdanê piştrast dike.

Hemû `PunchStrategy` pêk tînin û `method`, `signal_range`, `initiate` û `respond` peyda dikin; `PunchCoordinator` wan bang dike.

### `PunchHost` û `PunchSignal`

`PunchHost` I/O û demzarê abstrakte dike: tamponan veqetîne/vedigire, UDP girêdîne, komeke portan girêdîne, TCP-ya hevdem vedike, radizê, dema niha, navnîşana refleksiyonê û mîhengên TTL peyda dike. Pêkanîna rastîn di `HioPunchHost` û `ObfsPunchHost`-a `mpath-hio` de ye; pêkanîna simûlekirî jî `SimPunchHost` e.

`PunchSignal` tenê şandin û wergirtina `ControlMsg`-an dixwaze. `CtlPunchSignal` dikare her `mpath_ctl::ControlChannel`-ekê biguherîne navgînek sinyalkirinê.

### Crate-ên têkildar

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): cureyên NAT-ê û gavan.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): peyamên kontrolê û navgînên sinyalkirinê.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstraksiyona lînk û navnîşanan.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Mêvandara rastîn a socketê.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：Mêvandara diyarkirî û simulasyona NATê.
