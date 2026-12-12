# `ihash` પર આધારિત પેકેટ અસ્પષ્ટીકરણ અને ડીમલ્ટિપ્લેક્સિંગ

`mpath-obfs` મલ્ટીપથ ટ્રાન્સમિશન માટે હળવા પ્રવાહ-અસ્પષ્ટીકરણ, ટૅગ અખંડિતતા ચકાસણી અને શેર કરેલા પોર્ટ પર `O(1)` સેશન રૂટિંગ પૂરું પાડે છે; [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) સાથે તે કોઈપણ ઝીરો-કોપી એસિંકરોનસ લિંકને સીધી જ વ્રાપ કરી શકે છે.

પ્રોટોકોલ બે પ્રકારના સ્થિર હેડર પૂરા પાડે છે: `ihash` પ્રવાહ-અસ્પષ્ટીકરણ મોડ 20 બાઇટનો છે (`wire_sid(8) | nonce(8) | tag(4)`), AEAD મોડ (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) 32 બાઇટનો છે (વધારામાં 16 બાઇટનું પ્રમાણપત્ર ટૅગ); બંને શેર કરેલા સ્થિર પોર્ટ હેઠળ `O(1)` સેશન ડીમલ્ટિપ્લેક્સિંગને સપોર્ટ કરે છે.

## પ્રદર્શનની તુલના

${ ./bench/overview.md }

## ઉપયોગ અને ઇન્ટરફેસ

```rust
//! `ObfsKey` ઇન-પ્લેસ પેકેટિંગ, `O(1)` સેશન ઓળખ અને ઇન-પ્લેસ અનપેકેટિંગનું પ્રદર્શન.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // ઇન-પ્લેસ પ્લેન્ટેક્સ્ટને અસ્પષ્ટ કરો અને પ્રથમ 20 બાઇટમાં અસ્પષ્ટીકરણ હેડર તથા ચકાસણી ટૅગ લખો
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // શેર કરેલા પોર્ટ રિયુઝર સંપૂર્ણ સેશન સ્ટેટ ધરાવ્યા વિના `O(1)` માં સેશન ઓળખ કાઢી શકે છે
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // ટૅગની ચકાસણી કરો અને ઇન-પ્લેસ પ્લેન્ટેક્સ્ટ સ્લાઇસ પુનઃસ્થાપિત કરો
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

સંપૂર્ણ કોડ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs) માં જુઓ.

### `ObfsKey` અને ફ્રેમ ફોર્મેટ

- `ObfsKey::from_uuid(uuid)`: 16 બાઇટના સેશન UUID માંથી સેશન રૂટિંગ ID, ટૅગ સીડ અને રેન્ડમ નંબર સોલ્ટ તૈયાર કરે છે.
- `ObfsKey::peek_session_id(pkt)`: લોડને ડિક્રિપ્ટ કર્યા વિના 20 બાઇટના હેડરમાંથી `session_id()` પુનઃપ્રાપ્ત કરે છે.
- `seal_in_place` / `seal_into`: `ihash` મોડમાં દિશા-વિભેદક nonce, XOR કી-સ્ટ્રીમ અને 32-બિટ ટૅગ ઉત્પન્ન કરે છે; `ObfsMode` દ્વારા AEAD સક્રિય કર્યું હોય ત્યારે `seal_aead_in_place`, `seal_aead256_in_place` અને `seal_aegis_in_place` પણ ઉપલબ્ધ છે.
- `open_in_place` / `open_shift`: સેશન ID અને 32-બિટ ટૅગની ચકાસણી કરીને ઇન-પ્લેસ ડિ-અસ્પષ્ટીકરણ કરે છે.
- `open_in_place_table`: ઉપરોક્ત ચકાસણી ઉપરાંત દિશા-બિટ અને મલ્ટી-સેન્ડર રીપ્લે ટેબલ ઉમેરે છે; સર્વરે સમાન સેશનના રોમિંગ પાથ માટે એક જ ટેબલ શેર કરવાનો ઉપયોગ કરવા યોગ્ય છે.

### `ObfsLink` લિંક વ્રાપર

[mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) નો `AsyncLink<B>` ટ્રેઇટ અમલ કરે છે:

- પ્રેષણ અને પ્રાપ્તિની પ્રક્રિયા કૉલરે પાછી આપેલા `OwnedBuf` માં ઇન-પ્લેસ પ્રક્રિયા અને ચકાસણી સાથે સંપૂર્ણ થાય છે; વધારાનું હીપ બફર ફાળવવામાં આવતું નથી.
- `recv_meta_bytes` સીધું જ `BytesMut` પર ઇન-પ્લેસ અનપેકેટિંગ કરે છે, GRO સેગમન્ટ સમાન રિસિવ મેમરી શેર કરે છે; `try_recv_mmsg` ઇન-પ્લેસ ચકાસણી પછી `RxMeta::head` અને `buf_idx` દ્વારા ઝીરો-કોપી ડિલિવરી કરે છે.
- `new_aead`, `new_aead256`, `new_aead256_shared` અને `new_aegis` દ્વારા AES-128-GCM, શેર કરેલા રાઉન્ડ કીવાળી દિશા-આધારિત AES-256-GCM અથવા AEGIS-128L સક્રિય કરી શકાય છે; તેના અનુરૂપ `open_aead_in_place`, `open_aead256_in_place` અને `open_aegis_in_place` પણ ઉપલબ્ધ છે.
- બધા કન્સ્ટ્રક્ટર ડિફોલ્ટ રીતે દિશા ચકાસણી અને 2048-બિટ સ્લાઇડિંગ રીપ્લે વિન્ડો સક્રિય કરે છે; રીપ્લે ટેબલ 8 sender માંથી શરૂ થઈ જરૂર પ્રમાણે વધે છે, જે સર્વરના મલ્ટીપાથ અને NAT હોલ-પંચિંગ પ્રોબ ફેન-આઉટને આવરી લે છે. માત્ર ઉપરના સ્તરે સમાન ચકાસણી પહેલેથી કરવામાં આવી હોય ત્યારે જ `without_replay_guard` દ્વારા તે નિષ્ક્રિય કરવું.
- બધા કન્સ્ટ્રક્ટર `getrandom` દ્વારા દરેક લિંક માટે સ્વતંત્ર 23-બિટ સેન્ડર ID ફાળવે છે, જેથી સમાન સેશનના સિસ્ટર-પાથ એક જ nonce નો પુનઃપ્રયોગ ન કરે; `with_tx_ctr` માત્ર નીચલા 40-બિટ પેકેટ સિક્વન્સ નંબરને ઓવરરાઇટ કરે છે, અને સમાપ્ત થવા પર `mpath_link::Error::NonceExhausted` પાછો આપે છે.
- નીચેની લિંકની `send_many` અને Linux GSO બેચ ટ્રાન્સમિશન ક્ષમતાને પારદર્શક રીતે આગળ પાસ કરે છે.

## પ્રદર્શન મૂલ્યાંકન વિગતો

${ ./bench/detail.md }
