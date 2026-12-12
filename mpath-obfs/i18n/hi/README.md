# `ihash` पर आधारित डेटा पैकेट कॉन्फ्यूज़न और डिमलक्सिंग

`mpath-obfs` मल्टी-पथ ट्रांसमिशन के लिए लाइटवेट स्ट्रीम कॉन्फ्यूज़न, टैग अखंडता सत्यापन और साझा पोर्ट `O(1)` सेशन राउटिंग प्रदान करता है; [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) के संयोजन में किसी भी ज़ीरो-कॉपी एसिंक्रनस लिंक को सीधे पैकेज किया जा सकता है।

प्रोटोकॉल दो प्रकार के निश्चित पैकेट हेडर प्रदान करता है: `ihash` स्ट्रीम कॉन्फ्यूज़न मोड 20 बाइट का होता है (`wire_sid(8) | nonce(8) | tag(4)`), AEAD मोड (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) 32 बाइट का (अतिरिक्त 16 बाइट प्रमाणन टैग सहित); दोनों साझा निश्चित पोर्ट के तहत `O(1)` सेशन डिमलक्सिंग का समर्थन करते हैं।

## प्रदर्शन तुलना

${ ./bench/overview.md }

## उपयोग और इंटरफ़ेस

```rust
//! `ObfsKey` के इन-प्लेस पैकेट सीलिंग, `O(1)` सेशन पहचान और इन-प्लेस अन-पैकेजिंग का प्रदर्शन।

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // इन-प्लेस में प्लेइनटेक्स्ट का कॉन्फ्यूज़न और पहले 20 बाइट में कॉन्फ्यूज़न हेडर तथा सत्यापन टैग का लेखन
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // साझा पोर्ट मल्टीप्लेक्सर को पूर्ण सेशन अवस्था धारण किए बिना O(1) में सेशन पहचान निकालना
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // टैग सत्यापन और इन-प्लेस में प्लेइनटेक्स्ट स्लाइस की पुनर्स्थापना
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

पूर्ण कोड [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs) में उपलब्ध है।

### `ObfsKey` और फ्रेम प्रारूप

- `ObfsKey::from_uuid(uuid)`: 16 बाइट सेशन UUID से सेशन राउटिंग ID, टैग बीज और रैंडम नंबर सॉल्ट व्युत्पन्न।
- `ObfsKey::peek_session_id(pkt)`: 20 बाइट पैकेट हेडर से `session_id()` पुनर्स्थापित करता है, बिना लोड
- `seal_in_place` / `seal_into`:`ihash` मोड में दिशा-विभेदक nonce, XOR की-स्ट्रीम और 32-बिट टैग उत्पन्न होता है; `ObfsMode` में AEAD सक्रिय होने पर `seal_aead_in_place`, `seal_aead256_in_place` और `seal_aegis_in_place` भी उपलब्ध होते हैं।
- `open_in_place` / `open_shift`: सत्र ID और 32-बिट टैग की सत्यापन करके इन-प्लेस डीकन्फ़्यूज़ करता है।
- `open_in_place_table`: उपरोक्त सत्यापन के अतिरिक्त दिशा-बिट और बहु-प्रेषक रिप्ले टाबल जोड़ता है, जो सर्वर को एक ही सत्र के रोमिंग पथों के लिए एक ही टाबल पुनः उपयोग करने में सक्षम बनाता है।

### `ObfsLink` लिंक रैपर

[mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) का `AsyncLink<B>` ट्रेट क्रियान्वित करता है:

- प्रेषण-प्राप्ति प्रक्रिया कॉलर द्वारा वापस किए गए `OwnedBuf` में ही इन-प्लेस प्रोसेसिंग और सत्यापन के साथ पूर्ण होती है; अतिरिक्त हीप बफ़र का आवंटन नहीं किया जाता।
- `recv_meta_bytes` सीधे `BytesMut` पर इन-प्लेस अनपैक करता है, GRO खंड एक ही रिसीव मेमोरी साझा करते हैं; `try_recv_mmsg` इन-प्लेस सत्यापन के बाद `RxMeta::head` और `buf_idx` के माध्यम से शून्य-मुविहा डिलीवरी करता है।
- `new_aead`, `new_aead256`, `new_aead256_shared` और `new_aegis` के ज़रिए AES-128-GCM, साझा रोटेशन-की के साथ दिशीय AES-256-GCM या AEGIS-128L सक्रिय किया जा सकता है, और संगत `open_aead_in_place`, `open_aead256_in_place` तथा `open_aegis_in_place` उपलब्ध हैं।
- सभी कंस्ट्रक्टर डिफ़ॉल्ट रूप से दिशा-सत्यापन और 2048-बिट स्लाइडिंग रिप्ले विंडो सक्रिय करते हैं; रिप्ले टाबल 8 sender से प्रारंभ होकर आवश्यकता अनुसार बढ़ती है, जो सर्वर के मल्टी-पथ और पोर्ट-होलिंग प्रोबिंग फैन-आउट को कवर करती है। केवल तभी `without_replay_guard` से बंद किया जाए जब ऊपरी स्तर पर तुल्य सत्यापन पहले से कर लिया गया हो।
- सभी कंस्ट्रक्टर `getrandom` के ज़रिए प्रत्येक लिंक के लिए स्वतंत्र 23-बिट प्रेषक ID आवंटित करते हैं, जिससे एक ही सत्र के ब्रदर-पथ nonce का पुनः उपयोग नहीं करते; `with_tx_ctr` केवल निचले 40-बिट पैकेट क्रमांक को ओवरराइट करता है, और समाप्ति पर `mpath_link::Error::NonceExhausted` लौटता है।
- निचली स्तर के लिंक का `send_many` और Linux GSO बैच-सेंड क्षमता को पारदर्शी रूप से आगे भेजता है।

## प्रदर्शन मूल्यांकन विवरण

${ ./bench/detail.md }
