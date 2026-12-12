# ರನ್‌ಟೈಮ್‌ಗಳಿಂದ ಸ್ವತಂತ್ರವಾದ NAT ಹೋಲ್‌ಪಂಚ್ ನಿರ್ದೇಶನ

`mpath-punch` NAT ನಂತರ ಎರಡೂ ಹಾದಿಗಳನ್ನು ತೆರೆಯುವ ಜವಾಬ್ದಾರಿ ಹೊಂದಿದೆ: ಎರಡೂ ಕಡೆಗಳ NAT ಪ್ರಕಾರ ಮತ್ತು ಪರ್ಯಾಯ ವಿಳಾಸಗಳನ್ನು ಸಂವಹನಿಸುವುದು, ನೇರ, ಕೋನ್, ಸಮ್ಮಿತೀಯ ಅಥವಾ ರಿಲೆ ಯೋಜನೆಯ ಆಯ್ಕೆ, ಮತ್ತು ಪತ್ತೆ ಯಶಸ್ವಿಯಾದ ನಂತರ ಸೆಷನ್‌ಗೆ ನೇರವಾಗಿ ಕೊಡಬಹುದಾದ ಲಿಂಕ್‌ನನ್ನು ಒದಗಿಸುವುದು; UDP ಲಭ್ಯವಿಲ್ಲದಿದ್ದರೆ TCP ಒಟ್ಟಿಗೆ ತೆರೆಯುವಿಕೆಗೆ ಬದಲಾಯಿಸಬಹುದು.

ಕ್ರೇಟ್ ತಾನೇ ಸಾಕೆಟ್ ಅಥವಾ ಕ್ಲಾಕ್‌ಗಳನ್ನು ಸ್ಪರ್ಶಿಸುವುದಿಲ್ಲ; ಎಲ್ಲಾ I/O `PunchHost` ಮೂಲಕ ಮತ್ತು ಎಲ್ಲಾ ಸಿಗ್ನಲಿಂಗ್ `PunchSignal` ಮೂಲಕ ಇನ್‌ಜೆಕ್ಟ್ ಮಾಡಲ್ಪಡುತ್ತದೆ, ಆದ್ದರಿಂದ ಒಂದೇ ಯೋಜನೆ ನಿಜವಾದ `hio` ರನ್‌ಟೈಮ್‌ನಲ್ಲಿ [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ಮೇಲೂ, ನಿರ್ಧಾರಕ ಸಿಮ್ಯುಲೇಟರ್‌ನಲ್ಲಿ [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) ಮೇಲೂ ಕಾರ್ಯರತವಾಗಬಹುದು.

## ಬಳಕೆ ಮತ್ತು ಇಂಟರ್‌ಫೇಸ್

```rust
//! ಎರಡೂ ಕಡೆಗಳ NAT ಪ್ರಕಾರಗಳ ಆಧಾರದ ಮೇಲೆ ಹೋಲ್‌ಪಂಚಿಂಗ್ ಯೋಜನೆಯನ್ನು ಆಯ್ಕೆಮಾಡಿ, ಹೋಲ್‌ಪಂಚ್ ಪತ್ತೆ ಸಂದೇಶಗಳನ್ನು ಪರಿಶೀಲಿಸುತ್ತದೆ.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // ಕೋನ್ NAT ಗೆ ಪ್ರಾಜ್ಞಿಕ ಸಮ್ಮಿತೀಯ NAT ಇದ್ದಾಗ ಸಮ್ಮಿತೀಯ ಪಾರ್ಶ್ವದ ಪೋರ್ಟ್ ಮುನ್ಸೂಚನೆ ಬಳಸಲಾಗುತ್ತದೆ
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // ಪತ್ತೆ ಪ್ಯಾಕೆಟ್ 32 ಬೈಟ್‌ಗಳಲ್ಲಿ ಸ್ಥಿರ, magic ಮತ್ತು CRC32 ಪರಿಶೀಲನೆಯೊಂದಿಗೆ
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // ಎದುರಿನ ಕಡೆ ತನ್ನದೇ nonce ಬಳಸಿ Pong ಉತ್ತರಿಸುತ್ತದೆ
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

ಪೂರ್ಣ ಕೋಡ್ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) ನಲ್ಲಿ ಕಾಣಬಹುದು.

### ಯೋಜನೆ ಆಯ್ಕೆ

`select_punch_method(local, remote)` ಎರಡೂ ಕಡೆಗಳ `NatType` ಅನ್ನು `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) ಆಗಿ ಮಡುಗಿ, ನಂತರ ನಿರ್ಣಯ ಕೋಷ್ಟಕದಿಂದ `PunchMethod` ಪಡೆಯುತ್ತದೆ:

- `Direct`: ಎರಡೂ ಕಡೆಗಳು ಉಕ್ತ ಜಾಲದಲ್ಲಿವೆ, ನೇರ ಸಂಪರ್ಕ.
- `Cone`: ಯಾವುದೇ ಒಂದು ಕಡೆ ತೆರೆದ ಅಥವಾ ಎರಡೂ ಕಡೆ ಕೋನ್ ಆಗಿದೆ.
- `SymToCone`: ಕೋನ್ ಮತ್ತು ಸಮ್ಮಿತೀಯ ಮಿಶ್ರಣ.
- `BothEasySym`: ಎರಡೂ ಕಡೆ ಪ್ರಾಜ್ಞಿಕ ಹೆಜ್ಜೆಯ ಸಮ್ಮಿತೀಯ NAT.
- `TcpSimOpen`: UDP ಪಥ ಲಭ್ಯವಿಲ್ಲದಾಗ ಕರೆಯುವವರೇ `TcpPuncher` ಅನ್ನು ಪ್ರತ್ಯೇಕವಾಗಿ ಆಯ್ಕೆಮಾಡುತ್ತಾರೆ; ನಿರ್ಣಯ ಕೋಷ್ಟಕದಿಂದ ಇದು ಹಿಂತಿರುಗುವುದಿಲ್ಲ.
- `RelayOnly`: ಯಾವುದೇ ಒಂದು ಕಡೆ ಅಜ್ಞಾತ ಅಥವಾ ಕಠಿಣ ಸಮ್ಮಿತೀಯ, ರಿಲೆ ಮೂಲಕ ಮಾತ್ರ ಸಾಧ್ಯ.

### `PunchProfile` ಮತ್ತು ಪರ್ಯಾಯ ವಿಳಾಸಗಳು

`PunchProfile` `nat`, ಮುನ್ಸೂಚನೆ ಹೆಜ್ಜೆ `stride`, ಝಫ್ತು ನಿರ್ಣಯಕ್ಕೆ ಬಳಸುವ `nonce`, ಮತ್ತು ಗರಿಷ್ಠ `MAX_CANDIDATE_CNT` `Candidate` ಗಳನ್ನು ಹೊಂದಿದೆ. `Candidate` `LinkAddr`, ಆದ್ಯತೆ ಮತ್ತು ಪ್ರತಿಫಲ ವಿಳಾಸವಾಗಿದೆಯೇ ಎಂಬುದರ ಮೇಲೆ ರಚಿಸಲ್ಪಡುತ್ತದೆ. `Encode` / `Decode` ಅನ್ನು ಅನುಸರಿಸಿ, ನೇರವಾಗಿ ನಿಯಂತ್ರಣ ಸಂದೇಶದ ಪೇಲೋಡ್‌ನಲ್ಲಿ ಇಡಬಹುದು.

### `PunchPacket`

32 ಬೈಟ್‌ಗಳ ಸ್ಥಿರ ಪತ್ತೆ ಪ್ಯಾಕೆಟ್, magic ಮತ್ತು ಆವೃತ್ತಿಯ ನಂತರ ಕ್ರಮವಾಗಿ `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, ಮತ್ತು ಅಂತ್ಯದ 4 ಬೈಟ್ CRC32.

- `ping(session_token, sender_nonce, seq)` ಪತ್ತೆಯನ್ನು ಉತ್ಪಾದಿಸುತ್ತದೆ.
- `pong(local_nonce)` ಉತ್ತರವನ್ನು ಉತ್ಪಾದಿಸುತ್ತದೆ.
- `encode_to(buf)` ಬರೆದು ಉದ್ದವನ್ನು ಹಿಂತಿರುಗಿಸುತ್ತದೆ.
- `decode_verify(pkt)` ಉದ್ದ, magic, ಆವೃತ್ತಿ ಮತ್ತು CRC32 ಪರಿಶೀಲಿಸುತ್ತದೆ.

### `PunchCoordinator`

ಹೋಲ್‌ಪಂಚ್ ಒಂದು ಬಾರಿ ನಿರ್ದೇಶನ ಮಾಡುವ ಪೂರ್ಣ ಪ್ರಕ್ರಿಯೆ:

- `negotiate(signal, local, req_id)` `PunchProfile` ಸಂವಹನ ಮಾಡಿ, `nonce` ಗಾತ್ರದ ಆಧಾರದ ಮೇಲೆ `GlareRole` ಪಡೆದು, ದೂರದ profile, ಆಯ್ಕೆಮಾಡಿದ ಯೋಜನೆ ಮತ್ತು ಪಾತ್ರವನ್ನು ಹಿಂತಿರುಗಿಸುತ್ತದೆ.
- `run_strategy(peer_key, role, ctx, strategy)` ಹಿಂದೆಸರಿಯುವಿಕೆ, ಕಪ್ಪು ಪಟ್ಟಿ ಮತ್ತು ಸಮ್ಮಿತೀಯ ಹೋಲ್‌ಪಂಚ್ ಮ್ಯುಟ್ಯುಯಾಲಿಟಿ ಲಾಕ್‌ನ ರಕ್ಷಣೆಯಡಿ ಯೋಜನೆಯನ್ನು ಚಾಲನೆ ಮಾಡಿ, `Vec<PunchedPath>` ಹಿಂತಿರುಗಿಸುತ್ತದೆ.

`resolve_glare` ನಿರ್ಧಾರಕ ಒಟ್ಟಿಗೆ ಪ್ರಾರಂಭಿಸುವಿಕೆ ನಿರ್ಣಯ. `PunchBackoff` ವಿಫಲತೆ ಸಂಖ್ಯೆ ಪ್ರಕಾರ ಸಮಾನಾಂತರ ಹಿಂದೆಸರಿಯುವಿಕೆ ಮಾಡುತ್ತದೆ, `PunchBlacklist` ಅನುಚ್ಛೇದ ವಿಫಲತೆಗಳ ನಂತರ ತಾತ್ಕಾಲಿಕವಾಗಿ ಎದುರಿನ ಕಡೆಯನ್ನು ಬ್ಲಾಕ್ ಮಾಡುತ್ತದೆ, `SymPunchLock` ಒಂದೇ ಸಮಯಕ್ಕೆ ಒಂದೇ ಭಾರೀ ಸಮ್ಮಿತೀಯ ಹೋಲ್‌ಪಂಚ್ ಕಾರ್ಯರತವಾಗುವಂತೆ ಖಚಿತಪಡಿಸುತ್ತದೆ.

### ಅನ್ವಿತ ಯೋಜನೆಗಳು

- `ConePuncher`: ಪರ್ಯಾಯ ವಿಳಾಸಗಳನ್ನು ಸಂವಹನಿಸಿದ ನಂತರ ಎರಡೂ ದಿಕ್ಕುಗಳಲ್ಲಿ ಪತ್ತೆ ಕಳುಹಿಸುತ್ತದೆ, ಕೋನ್ NAT ಗೆ ಸೂಕ್ತ.
- `SymPuncher`: `sym_to_cone()` ಕೋನ್‌ಗೆ ಸಮ್ಮಿತೀಯಕ್ಕೆ, `both_easy_sym()` ಎರಡೂ ಪ್ರಾಜ್ಞಿಕ ಸಮ್ಮಿತೀಯಕ್ಕೆ; ಒಳಗೆ `PortSpray` ಮುನ್ಸೂಚಿತ ಪೋರ್ಟ್‌ಗಳ ಸಮೀಪ ಸ್ಪ್ರೇ ಮಾಡುತ್ತದೆ.
- `TcpPuncher`: ಒಂದೇ ಸ್ಥಳೀಯ ಪೋರ್ಟ್‌ನನ್ನು ಪುನಃಬಳಸಿ TCP ಒಟ್ಟಿಗೆ ತೆರೆಯುವಿಕೆ ಮಾಡಿ ಸಂಪರ್ಕವನ್ನು ಪರಿಶೀಲಿಸುತ್ತದೆ.

ಇವೆಲ್ಲವೂ `PunchStrategy` ಅನ್ನು ಅನುಸರಿಸಿ, `method`, `signal_range`, `initiate` ಮತ್ತು `respond` ಅನ್ನು ಒದಗಿಸಿ, `PunchCoordinator` ಕರೆಯುತ್ತದೆ.

### `PunchHost` ಮತ್ತು `PunchSignal`

`PunchHost` I/O ಮತ್ತು ಕ್ಲಾಕ್‌ನ ಸಾರ್ವತ್ರಿಕೀಕರಣ: ಬಫರ್ ನೀಡುವಿಕೆ/ಮರುಗೊಳ್ಳಿಸುವಿಕೆ, UDP ಬಂಧಿಸುವಿಕೆ, ಪೋರ್ಟ್ ಸಂಗ್ರಹ ಬಂಧಿಸುವಿಕೆ, TCP ಒಟ್ಟಿಗೆ ತೆರೆಯುವಿಕೆ, ನಿದ್ದೆ, ಪ್ರಸ್ತುತ ಸಮಯ, ಪ್ರತಿಫಲ ವಿಳಾಸ ಮತ್ತು TTL ಬಳಕೆ. ನಿಜದ ಅಸ್ಥಿಪತಿ `mpath-hio` ನಲ್ಲಿ `HioPunchHost` ಮತ್ತು `ObfsPunchHost`, ಸಿಮ್ಯುಲೇಷನ್ ಅಸ್ಥಿಪತಿ `SimPunchHost`.

`PunchSignal` ಕೇವಲ `ControlMsg` ಕಳುಹಿಸುವಿಕೆ ಮತ್ತು ಗೆದ್ದುಕೊಳ್ಳುವಿಕೆ ಅಗತ್ಯತೆ ಇಡುತ್ತದೆ. `CtlPunchSignal` ಯಾವುದೇ `mpath_ctl::ControlChannel` ಅನ್ನು ಸಿಗ್ನಲಿಂಗ್ ಚಾನೆಲ್‌ಗೆ ಅಳವಡಿಸಬಲ್ಲದು.

### ಸಂಬಂಧಿತ ಕ್ರೇಟ್‌ಗಳು

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT ಪ್ರಕಾರ ಮತ್ತು ಹೆಜ್ಜೆ.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): ನಿಯಂತ್ರಣ ಸಂದೇಶ ಮತ್ತು ಸಿಗ್ನಲಿಂಗ್ ಚಾನೆಲ್.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): ಲಿಂಕ್ ಮತ್ತು ವಿಳಾಸ ಸಾರ್ವತ್ರಿಕೀಕರಣ.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：ನಿಜವಾದ socket ಹೋಸ್ಟ್.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：ನಿರ್ಧಾರೀಯ ಹೋಸ್ಟ್ ಮತ್ತು NAT ಸಿಮ್ಯುಲೇಶನ್.
