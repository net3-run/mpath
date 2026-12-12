# ਰਨਟਾਈਮ-ਸੁਤੰਤਰ NAT ਪੰਚਿੰਗ ਕੋਆਰਡੀਨੇਸ਼ਨ

`mpath-punch` NAT ਤੱਤ ਦੋ ਰਾਹ ਬਣਾਉਣ ਜ਼ਿੰਮੇਵਾਰ ਹੈ: ਦੋਵਾਂ ਪੱਖਾਂ ਦੇ NAT ਟਾਈਪ ਅਤੇ ਕੈਂਡੀਡੇਟ ਪਤੇ ਵਟਾਉਣਾ, ਸਿੱਧਾ, ਕੋਨ, ਸਮਮਿਤ ਜਾਂ ਰਿਲੇ ਸਟਰੈਟਜੀ ਚੁਣਨਾ, ਅਤੇ ਪ੍ਰੋਬ ਸਫਲ ਹੋਣ ਤੋਂ ਬਾਅਦ ਸੈਸ਼ਨ ਲਈ ਤਿਆਰ ਲਿੰਕ ਸੌਂਪਣਾ; ਜਦੋਂ UDP ਉਪਲਬਧ ਨਾ ਹੋਵੇ ਤਾਂ TCP ਸਾਮ੍ਹਾਣੀ ਖੋਲ੍ਹਣਾ ਵੀ ਵਰਤਿਆ ਜਾ ਸਕਦਾ ਹੈ।

crate ਆਪਸੀਂ ਸਾਕੈਟ ਅਤੇ ਕਲੋਕ ਨਹੀਂ ਛੂਹਦੀ, ਸਾਰੀ I/O `PunchHost` ਰਾਹੀਂ ਅਤੇ ਸਾਰੀ ਸਿਗਨਲਿੰਗ `PunchSignal` ਰਾਹੀਂ ਦਿੱਤੀ ਜਾਂਦੀ ਹੈ, ਇਸ ਲਈ ਇੱਕੋ ਸਟਰੈਟਜੀ ਆਸਲ `hio` ਰਨਟਾਈਮ ਵਾਲੇ [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) 'ਤੇ ਚਲਾਈ ਜਾ ਸਕਦੀ ਹੈ, ਅਤੇ ਨਿਸ਼ਚਿਤ ਸਿਮੂਲੇਟਰ [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) ਵਿੱਚ ਵੀ।

## ਵਰਤੋਂ ਅਤੇ ਇੰਟਰਫੇਸ

```rust
//! ਦੋਵਾਂ ਪੱਖਾਂ ਦੇ NAT ਟਾਈਪ ਅਨੁਸਾਰ ਪੰਚਿੰਗ ਸਟਰੈਟਜੀ ਚੁਣਨਾ ਅਤੇ ਪੰਚਿੰਗ ਪ੍ਰੋਬ ਬਾਰਤ੍ਰਾ ਦੀ ਪ੍ਰਮਾਣਿਕਤਾ ਦਰਸਾਉਣੀ।

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // ਕੋਨ NAT, ਭਵਿੱਖ-ਅਨੁਮਾਨਿਤ ਸਮਮਿਤ NAT ਲਈ ਸਮਮਿਤ ਪਾਸੇ ਦੀ ਪੋਰਟ ਭਵਿੱਖਅਨੁਮਾਨ ਵਰਤਦਾ ਹੈ
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // ਪ੍ਰੋਬ ਪੈਕੇਟ ਤੈਅ 32 ਬਾਈਟ, ਮੈਜਿਕ ਅਤੇ CRC32 ਪ੍ਰਮਾਣਿਕਤਾ ਨਾਲ
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // ਦੂਜਾ ਪਾਸਾ ਆਪਣੀ nonce ਨਾਲ Pong ਭੇਜਦਾ ਹੈ
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

ਆਰੰਭਿਕ ਕੋਡ ਲਈ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) ਵੇਖੋ।

### ਸਟਰੈਟਜੀ ਚੋਣ

`select_punch_method(local, remote)` ਦੋਵਾਂ ਪੱਖਾਂ ਦੇ `NatType` ਨੂੰ `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) ਵਿੱਚ ਬਣਾਉਂਦਾ ਹੈ, ਫਿਰ ਫੈਸਲਾ ਸਾਰਣੀ ਤੋਂ `PunchMethod` ਪ੍ਰਾਪਤ ਕਰਦਾ ਹੈ:

- `Direct`: ਦੋਵੇਂ ਪੱਖ ਪਬਲਿਕ ਨੈੱਟਵਰਕ 'ਤੇ ਹਨ, ਸਿੱਧਾ ਜੋੜੋ।
- `Cone`: ਕਿਸੇ ਇੱਕ ਪਾਸੇ ਖੁੱਲ੍ਹਾ ਹੋਵੇ ਜਾਂ ਦੋਵੇਂ ਕੋਨ ਹੋਣ।
- `SymToCone`: ਕੋਨ ਅਤੇ ਸਮਮਿਤ ਦਾ ਜੋੜ।
- `BothEasySym`: ਦੋਵੇਂ ਭਵਿੱਖ-ਅਨੁਮਾਨਿਤ ਸਟ੍ਰੇਡ ਵਾਲੇ ਸਮਮਿਤ NAT ਹਨ।
- `TcpSimOpen`: ਕਾਲਰ ਘੱਟ UDP ਰਾਹ ਉਪਲਬਧ ਨਾ ਹੋਵੇ ਤਾਂ ਅੱਡੇ ਤੌਰ 'ਤੇ `TcpPuncher` ਚੁਣਦਾ ਹੈ, ਫੈਸਲਾ ਸਾਰਣੀ ਇਹ ਨਹੀਂ ਵਾਪਸ ਕਰਦੀ।
- `RelayOnly`: ਕਿਸੇ ਪਾਸੇ ਅਣਜਾਣ ਜਾਂ ਮਜ਼ਬੂਤ ਸਮਮਿਤ ਹੋਵੇ, ਤਾਂ ਸਿਰਫ਼ ਰਿਲੇ ਹੀ।

### `PunchProfile` ਅਤੇ ਕੈਂਡੀਡੇਟ ਪਤੇ

`PunchProfile` ਵਿੱਚ `nat`, ਭਵਿੱਖਅਨੁਮਾਨਿਤ ਸਟ੍ਰੇਡ `stride`, ਟੱਕਰ ਨਿੱਕਸਣ ਲਈ `nonce`, ਅਤੇ ਵੱਧ ਤੋਂ ਵੱਧ `MAX_CANDIDATE_CNT` `Candidate` ਹੁੰਦੇ ਹਨ। `Candidate` `LinkAddr`, ਪ੍ਰਾਧਾਨਿਕਤਾ ਅਤੇ ਪਰਾਵਰਤਿਤ ਪਤਾ ਹੋਣ ਦੀ ਸੰਭਾਵਨਾ ਨਾਲ ਬਣਦਾ ਹੈ। `Encode` / `Decode` ਅਪਨਾਇੰਦਾ ਹੈ, ਸਿੱਧਾ ਕੰਟਰੋਲ ਸੁਨੇਹੇ ਦੇ ਪੇਲੋਡ ਵਿੱਚ ਭਰਿਆ ਜਾ ਸਕਦਾ ਹੈ।

### `PunchPacket`

ਤੈਅ 32 ਬਾਈਟ ਪ੍ਰੋਬ ਪੈਕੇਟ, ਮੈਜਿਕ ਅਤੇ ਵਰਜ਼ਨ ਤੋਂ ਬਾਅਦ ਕ੍ਰਮਵਾਰ `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, ਅਤੇ ਅੰਤ ਵਿੱਚ 4 ਬਾਈਟ CRC32।

- `ping(session_token, sender_nonce, seq)` ਪ੍ਰੋਬ ਬਣਾਉਂਦਾ ਹੈ।
- `pong(local_nonce)` ਜਵਾਬ ਬਣਾਉਂਦਾ ਹੈ।
- `encode_to(buf)` ਲਿਖਦਾ ਹੈ ਅਤੇ ਲੰਬਾਈ ਵਾਪਸ ਕਰਦਾ ਹੈ।
- `decode_verify(pkt)` ਲੰਬਾਈ, ਮੈਜਿਕ, ਵਰਜ਼ਨ ਅਤੇ CRC32 ਦੀ ਪ੍ਰਮਾਣਿਕਤਾ ਕਰਦਾ ਹੈ।

### `PunchCoordinator`

ਇੱਕ ਪੰਚਿੰਗ ਨੂੰ ਕੋਆਰਡੀਨੇਟ ਕਰਨ ਦਾ ਪੂਰਾ ਪ੍ਰਬੰਧ:

- `negotiate(signal, local, req_id)` `PunchProfile` ਵਟਾਉਂਦਾ ਹੈ, `nonce` ਦੇ ਮਾਪ ਤੋਂ `GlareRole` ਪ੍ਰਾਪਤ ਕਰਦਾ ਹੈ, ਅਤੇ ਦੂਰ profile, ਚੁਣੀ ਸਟਰੈਟਜੀ ਅਤੇ ਭੂਮਿਕਾ ਵਾਪਸ ਕਰਦਾ ਹੈ।
- `run_strategy(peer_key, role, ctx, strategy)` ਬੈਕਔਫ, ਬਲੈਕਲਿਸਟ ਅਤੇ ਸਮਮਿਤ ਪੰਚਿੰਗ ਮਿਊਟਿਊਕਸ ਰੱਖਿਆ ਹੇਠ ਸਟਰੈਟਜੀ ਚਲਾਉਂਦਾ ਹੈ, `Vec<PunchedPath>` ਵਾਪਸ ਕਰਦਾ ਹੈ।

`resolve_glare` ਨਿਸ਼ਚਿਤ ਇਕਸਾਰ-ਸ਼ੁਰੂਆਤ ਨਿੱਕਸਣ ਹੈ। `PunchBackoff` ਮਸਲਿਆਂ ਦੀ ਗਿਣਤੀ ਅਨੁਸਾਰ ਘਾਤਕ ਬੈਕਔਫ ਕਰਦਾ ਹੈ, `PunchBlacklist` ਲਗਾਤਾਰ ਮਸਲਿਆਂ ਤੋਂ ਬਾਅਦ ਦੂਜੇ ਪਾਸੇ ਨੂੰ ਸਮੇਂ ਲਈ ਰੋਕਦਾ ਹੈ, `SymPunchLock` ਨਿਸ਼ਚਿਤ ਕਰਦਾ ਹੈ ਕਿ ਇੱਕੋ ਸਮੇਂ ਸਿਰਫ਼ ਇੱਕ ਮਜ਼ਬੂਤ ਸਮਮਿਤ ਪੰਚਿੰਗ ਚਲੇ।

### ਆਵਾਹਿਤ ਸਟਰੈਟਜੀਆਂ

- `ConePuncher`: ਕੈਂਡੀਡੇਟ ਪਤੇ ਵਟਾਉਣ ਤੋਂ ਬਾਅਦ ਦੋ-ਦਿਸ਼ਾਤਮਕ ਪ੍ਰੋਬ ਭੇਜਦਾ ਹੈ, ਕੋਨ NAT ਲਈ ਢੁਕਵਾਂ।
- `SymPuncher`: `sym_to_cone()` ਕੋਨ-ਤੋਂ-ਸਮਮਿਤ ਲਈ, `both_easy_sym()` ਦੋਵੇਂ ਭਵਿੱਖ-ਅਨੁਮਾਨਿਤ ਸਮਮਿਤ ਲਈ; ਅੰਦਰੋਂ `PortSpray` ਭਵਿੱਖਅਨੁਮਾਨਿਤ ਪੋਰਟ ਦੇ ਨੇੜੇ ਸਪ੍ਰੇ ਕਰਦਾ ਹੈ।
- `TcpPuncher`: ਉਹੀ ਲੋਕਲ ਪੋਰਟ ਵਰਤ ਕੇ TCP ਸਾਮ੍ਹਾਣੀ ਖੋਲ੍ਹਣਾ ਅਤੇ ਕਨੈਕਸ਼ਨ ਪ੍ਰਮਾਣਿਤ ਕਰਨਾ।

ਸਾਰੇ `PunchStrategy` ਅਪਨਾਉਂਦੇ ਹਨ, `method`, `signal_range`, `initiate` ਅਤੇ `respond` ਪ੍ਰਦਾਨ ਕਰਦੇ ਹਨ, `PunchCoordinator` ਕਹਿੰਦਾ ਹੈ।

### `PunchHost` ਅਤੇ `PunchSignal`

`PunchHost` I/O ਅਤੇ ਕਲੋਕ ਨੂੰ ਮੂਲਵੇਂ ਬਣਾਉਂਦਾ ਹੈ: ਬਫਰ ਵੰਡਣਾ/ਮੁੜ-ਸੌਂਪਣਾ, UDP ਬਾਈਂਡ, ਪੋਰਟ ਪੂਲ ਬਾਈਂਡ, TCP ਸਾਮ੍ਹਾਣੀ ਖੋਲ੍ਹਣਾ, ਸੁਪਣਾ, ਮੌਜੂਦਾ ਸਮਾਂ, ਪਰਾਵਰਤਿਤ ਪਤਾ ਅਤੇ TTL ਸੈਟਿੰਗ। ਆਸਲ ਤੰਦੋਰ `mpath-hio` ਵਿੱਚ `HioPunchHost` ਅਤੇ `ObfsPunchHost` ਵੇਖੋ, ਸਿਮੂਲੇਸ਼ਨ ਲਈ `SimPunchHost`।

`PunchSignal` ਸਿਰਫ਼ `ControlMsg` ਭੇਜਣ ਅਤੇ ਲੈਣ ਦੀ ਡਿਮੰਡ ਕਰਦਾ ਹੈ। `CtlPunchSignal` ਕਿਸੇ ਵੀ `mpath_ctl::ControlChannel` ਨੂੰ ਸਿਗਨਲਿੰਗ ਚੈਨਲ ਵਿੱਚ ਬਦਲ ਸਕਦਾ ਹੈ।

### ਸੰਬੰਧਿਤ crates

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT ਟਾਈਪ ਅਤੇ ਸਟ੍ਰੇਡ।
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): ਕੰਟਰੋਲ ਸੁਨੇਹੇ ਅਤੇ ਸਿਗਨਲਿੰਗ ਚੈਨਲ।
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): ਲਿੰਕ ਅਤੇ ਪਤੇ ਦਾ ਮੂਲਵੇਂ।
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：ਅਸਲੀ socket ਹੋਸਟ।
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：ਨਿਰਧਾਰਤ ਹੋਸਟ ਅਤੇ NAT ਅਨੁਕਰਣ।
