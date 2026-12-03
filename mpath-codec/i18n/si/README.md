# සුළු ද්වීඵාඪික කේදන-විකේදනය

`mpath-codec` සංක්‍රමණ ප්‍රොටෝකෝලය සඳහා හඳි-ලියූ විශාල-අඛිරා කේදන-විකේදන මූලික ක්‍රියාමාර්ග සපයයි: නිර්ණායක ප්‍රමාණ නිඛුල, සම්මත LEB128 විචාරාත්මක දිග නිඛුල, RFC 9000 QUIC ද්වි-බිට් ප්‍රථමාගාමී විචාරාත්මක දිග නිඛුල, සහ ශුන්‍ය-පිටපත් කැපිරීමට හැකි `Reader`

`Encode` / `Decode` විශේෂණ හරහා ස්වයං-වර්ග එක් කරයි; ක්‍රියාකාරීත්ව රාමුව මත පරිත්‍යාගී නොවේ, මැදි පිරිපදේයකුත් නොබෙදේ.

## භාවිතය හා අතුරුමුහුණත

```rust
//! Writer/Reader වටා කේදන-විකේදනය සහ QUIC විචාරාත්මක දිග නිඛුල උදාහරණය.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // සම්මත LEB128 විචාරාත්මක දිග නිඛුල හා අකුරු දෙණක් ලියයි
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // එම පිරිපදේයෙන් ශුන්‍ය-පිටපත් වශයෙන් නැවත කියවයි
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC ද්වි-බිට් ප්‍රථමාගාමී විචාරාත්මක දිග නිඛුල
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` සහ `Decode`

`Encode::encode(&self, w: &mut Writer)` අයචකතා පිරිපදේයට ලියයි; `Decode::decode(&mut Reader)` කැපයෙන් කියවයි.

නිර්ණායක ප්‍රමාණ නිඛුල, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` සහ ද්වී-කෝඩිං සඳහා ක්‍රියාත්මකයි. බයිට දෙණ සහ අකුරු දෙණ LEB128 දිග ප්‍රථමාගාමී; `Option` `0` / `1` නිරූපිත; නිඛුල හැම විටම විශාල-අඛිරා.

`decode_exact` සම්පූර්ණ කැපය විකේද කර අනුපිටපත් බයිට ප්‍රතික්ෂේප කරයි. `bytes` විශේෂණ සක්‍රීය කළ විට අමතරව `Bytes` සහායයි.

### `Writer` සහ `Reader`

`Writer::new(&mut [u8])` නිර්ණායක පිරිපදේයෙන් ලියයි, පරිමා ඉක්මවූ විට `BufferFull` ආපසු; `position` / `rewind` පසු-පිටපත් හෝ නැවත ලියීම සඳහා, `fill_u32_be` කෑල්ලි ඉඩක දිග සම්පූර්ණ කරයි. `finish` ලියූ කැපය ආපසු දෙයි.

`Reader::new(&[u8])` ශුන්‍ය-පිටපත් කියවීම. `take(n)` භාවිත කැපය, `take_rest` ශේෂ භාගය, `array::<N>()` නිර්ණායක ප්‍රමාණ මාට්‍රික පිටපත, `skip` ඉදිරියට යයි. `position` / `remaining` / `is_empty` සීමා පරීක්ෂා සඳහා.

### විචාරාත්මක දිග නිඛුල

`varint::encoded_len` LEB128 බයිට සංඛ්‍යාව ගණනය; `Writer::varint` සහ `Reader::varint` ලිවීම/කියවීම, විකේදනය දැක්කුණු පෙරමීන කෝඩිං ප්‍රතික්ෂේපයි.

`varint::encode_quic` / `decode_quic` RFC 9000 හි ද්වි-බිට් දිග ප්‍රථමාගාමී ආකෘතිය සැකසයි, `quic_len` අවශ්‍ය බයිට සංඛ්‍යාව (1, 2, 4 හෝ 8) ආපසු දෙයි, `QUIC_MAX` උපරිම අගයයි.

### සහායක ක්‍රියාකාරක

- `encode_vec` / `decode_vec`: සංඛ්‍යා මිලිටුවක් නොමැති ප්‍රථමාගාමී සෛරිස් කේදන-විකේදනය; විකේදන ධාරිතාව ශේෂ බයිට අනුව සීමිත.
- `encode_slice` / `decode_vec_bounded`: විශේෂ උපරිම අවශ්‍ය අවස්ථා සඳහා, විකේදනය `max_len` සහ ශේෂ බයිට යන දෙකෙන්ම සීමිත.
- `encode_to_vec`: නව-බෙදූ පිරිපදේයකට ලියයි, `BufferFull` හමු වූ විට ස්වයං-ද්වී-ගුණිත.
- `encode_u32_framed`: එක වරමින් `[u32_be දිග | භාරගත]` ලියයි.
- `encode_vec_uninit`: අසම්පූර්ණ ධාරිතාවේ සෘජුව ලියයි, ශුන්‍යකරණය වළක්වයි.
