# ការសម្របសម្រួល NAT punch ដែលមិនអាស្រ័យលើ runtime

`mpath-punch` ទទួលខុសត្តូវក្នុងការបើកផ្លូវទាំងពីរឆ្លុះសង្កេតក្រោម NAT៖ ប្តូរ NAT type និង candidate address របស់ទាំងពីរ ជ្រើស strategy direct, cone, symmetric ឬ relay ហើយបន្ទាប់ពី probe ជោគជ័យ ផ្តល់ link ដែលអាចប្រើក្នុង session ភ្លាមៗ។ ពេល UDP មិនអាចប្រើបាន អាចប្តូរជា TCP simultaneous open បានផងដែរ។

crate មិនប៉ះ socket និង clock ផ្ទាល់ទេ ទាំងអស់ I/O ឆ្លងកាត់ `PunchHost` ទាំងអស់ signaling ឆ្លងកាត់ `PunchSignal` ដូច្នេះ strategy មួយស៊េរីដូចគ្នាអាច run លើ `hio` runtime ពិត ប្រហែល [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ឬ run ក្នុង deterministic simulator [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) បាន។

## ការប្រើប្រាស់ និង interface

```rust
//! បង្ហាញពីការជ្រើស punch strategy តាម NAT type របស់ទាំងពីរ និង verify punch probe ម៉សែត។

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Cone NAT ប្រើ symmetric-side port prediction លើ predictable symmetric NAT
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Probe packet ថេរ 32 bytes មាន magic និង CRC32 checksum
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Peer ចម្លើយ Pong ដោយ nonce របស់ខ្លួន
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

លើកទ្រង់មើល [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs)។

### ការជ្រើស strategy

`select_punch_method(local, remote)` ប្រមូលផ្តុំ `NatType` របស់ទាំងពីរ ទៅជា `UdpNatClass`（`Open`、`Cone`、`EasySym`、`HardSym`、`Unknown`） រួច query តារាងសម្រេចចិត្ត ទទួលបាន `PunchMethod`៖

- `Direct`៖ ទាំងពីរនៅ public network ភ្ជាប់ដោយផ្ទាល់។
- `Cone`៖ ម្ខាង open ឬទាំងពីរ cone។
- `SymToCone`៖ ការរួមបញ្ចូល cone និង symmetric។
- `BothEasySym`៖ ទាំងពីរជា symmetric NAT ដែលមាន predictable stride។
- `TcpSimOpen`៖ caller ជ្រើស `TcpPuncher` ពេល UDP path មិនអាចប្រើបាន តារាងសម្រេចចិត្តមិនត្រឡបញ្ជាវាទេ។
- `RelayOnly`៖ ម្ខាង unknown ឬ hard symmetric អាចដើរតាម relay តែមួយគត់។

### `PunchProfile` និង candidate address

`PunchProfile` រក្សា `nat` prediction stride `stride` `nonce` សម្រាប់ conflict arbitration និង `Candidate` ចំនួនរហូតដល់ `MAX_CANDIDATE_CNT`។ `Candidate` ផ្សះពង្រួមពី `LinkAddr` priority និង flag ថាជា reflection address ឬមិន។ អនុវត្ត `Encode` / `Decode` អាចដាក់ផ្ទាល់ក្នុង control message payload។

### `PunchPacket`

Probe packet ថេរ 32 bytes បន្ទាប់ពី magic និង version គឺ `kind`（`Ping` / `Pong`）、`flag`、`session_token`、`sender_nonce`、`seq` 4 bytes ចុងក្រោយជា CRC32។

- `ping(session_token, sender_nonce, seq)` បង្កើត probe។
- `pong(local_nonce)` បង្កើត response។
- `encode_to(buf)` សរសេរ ហើយត្រឡបញ្ជា length។
- `decode_verify(pkt)` verify length、magic、version និង CRC32។

### `PunchCoordinator`

ពហិគមនីយកម្ម punch ម្តងមួយទាំងស្រុង៖

- `negotiate(signal, local, req_id)` ប្តូរ `PunchProfile` ទំនាក់ទំនង `nonce` ទំហំ ទទួលបាន `GlareRole` និងត្រឡបញ្ជា remote profile វិធីដែលបានជ្រើស និង role។
- `run_strategy(peer_key, role, ctx, strategy)` អនុវត្ត strategy ក្រោមការពារដោយ backoff、blacklist និង symmetric punch mutex lock ត្រឡបញ្ជា `Vec<PunchedPath>`។

`resolve_glare` ជា deterministic simultaneous-initiation arbitration។ `PunchBackoff` ធ្វើ exponential backoff តាមចំនួន failure `PunchBlacklist` ឃាត់ peer ជាបណ្តោះអាសន្ន បន្ទាប់ពី continuous failure `SymPunchLock` ធានាថាម្តងមួយមាន heavy symmetric punch មួយគត់។

### Built-in strategy

- `ConePuncher`៖ បន្ទាប់ពីប្តូរ candidate address ផ្ញើ probe ទាំងពីរទិស ប្រើសម្រាប់ cone NAT។
- `SymPuncher`៖ `sym_to_cone()` សម្រាប់ cone ប្រឈម symmetric `both_easy_sym()` សម្រាប់ទាំងពីរ predictable symmetric៖ ក្នុង internal ប្រើ `PortSpray` spray នៅជិត predicted port។
- `TcpPuncher`៖ ប្រើ local port ដូចគ្នា ធ្វើ TCP simultaneous open និង verify connection។

វេទាំងអស់ implement `PunchStrategy` ផ្តល់ `method`、`signal_range`、`initiate` និង `respond` ត្រូវបាន `PunchCoordinator` ទំនាក់ទំនង។

### `PunchHost` និង `PunchSignal`

`PunchHost` abstract I/O និង clock៖ allocate/reclaim buffer、bind UDP、bind port pool、TCP simultaneous open、sleep、current time、reflection address និង TTL setting។ ឯកសារពិតមើល `HioPunchHost` និង `ObfsPunchHost` ក្នុង `mpath-hio` ឯកសារ simulation មើល `SimPunchHost`។

`PunchSignal` ទាមទារតែ send និង receive `ControlMsg`។ `CtlPunchSignal` អាច adapt គណិត `mpath_ctl::ControlChannel` ជា signaling channel បាន។

### crate ដែលពាក់ព័ន្ធ

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)៖ NAT type និង stride។
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl)៖ Control message និង signaling channel។
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)៖ Link និង address abstraction។
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：ម្ចាស់ socket ពិត។
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：ម្ចាស់ជាច្បាស់ និង NAT ស៊ីមុយលេស្យុង។
