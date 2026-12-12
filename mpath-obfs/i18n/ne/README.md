# `ihash` मा आधारित प्याकेट अराजकीकरण र अनमल्टिप्लेक्सन

`mpath-obfs` ले मल्टिपाथ ट्रान्समिसनका लागि हल्का प्रवाह अराजकीकरण, ट्याग अखण्डता जाँच र साझा पोर्टमा `O(1)` सत्ता राउटिङ प्रदान गर्छ; [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) सँग मिलेर यसले कुनै पनि जीरो-कपी एसिङ्क्रोनस लिङ्कलाई सिधै रैप गर्न सक्छ।

प्रोटोकलले दुईवटा निश्चित प्याकेट हेडर प्रदान गर्छ: `ihash` प्रवाह अराजकीकरण मोड 20 बाइट (`wire_sid(8) | nonce(8) | tag(4)`), र AEAD मोड (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) 32 बाइटको हुन्छ (थप 16 बाइटको प्रमाणीकरण ट्यागसहित); दुवैले साझा निश्चित पोर्टअन्तर्गत `O(1)` सत्ता अनमल्टिप्लेक्सन समर्थन गर्छन्।

## प्रदर्शन तुलना

${ ./bench/overview.md }

## प्रयोग र इन्टरफेस

```rust
//! `ObfsKey` को इन-प्लेस प्याकेटिङ, `O(1)` सत्ता पहिचान र इन-प्लेस अनप्याकेटिङको प्रदर्शन।

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // इन-प्लेस क्लियरटेक्स्टलाई अराजक बनाई पहिलो 20 बाइटमा अराजकीकरण हेडर र जाँच ट्याग लेख्नुहोस्
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // साझा पोर्ट रिउजरले पूर्ण सत्ता अवस्था राख्नुपर्दैन, `O(1)` मा सत्ता पहिचान निकाल्न सक्छ
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // ट्याग जाँच गरी इन-प्लेस क्लियरटेक्स्ट स्लाइस पुनःस्थापना गर्नुहोस्
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

पूर्ण कोड [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs) मा हेर्नुहोस्।

### `ObfsKey` र फ्रेम प्रारूप

- `ObfsKey::from_uuid(uuid)`：16 बाइटको सत्ता UUID बाट सत्ता राउटिङ ID, ट्याग सिड र र्यान्डम नम्बर साल्ट उत्पन्न गर्छ।
- `ObfsKey::peek_session_id(pkt)`：पेलोड डिक्रिप्ट नगरी 20 बाइटको प्याकेट हेडरबाट `session_id()` पुनःप्राप्त गर्छ।
- `seal_in_place` / `seal_into`：`ihash` मोडमा दिशा-विभेदित nonce, XOR कीस्ट्रिम र 32-बिट ट्याग उत्पन्न गर्छ; `ObfsMode` ले AEAD सक्रिय गर्दा थप `seal_aead_in_place`, `seal_aead256_in_place` र `seal_aegis_in_place` पनि उपलब्ध गराउँछ।
- `open_in_place` / `open_shift`：सत्ता ID र 32-बिट ट्याग जाँच गरी इन-प्लेस अराजकीकरण हटाउँछ।
- `open_in_place_table`：माथिका जाँचसँगै दिशा बिट र बहु-प्रेषक रिप्ले तालिका थप्छ; यो सेभरले एउटै सत्ताका रोमिङ पाथहरूका लागि एउटै तालिका पुनःप्रयोग गर्न उपयुक्त छ।

### `ObfsLink` लिङ्क रैपर

[mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) को `AsyncLink<B>` विशेषता कार्यान्वयन गर्छ:

- पठन र प्राप्ति प्रक्रिया कलरले फिर्ता गरेको `OwnedBuf` भित्रै इन-प्लेस सञ्चालन र जाँच गर्छ, थप हिप बफर आवंटन गर्दैन।
- `recv_meta_bytes` ले सिधै `BytesMut` मा इन-प्लेस अनप्याकेटिङ गर्छ, र GRO खण्डहरूले एउटै प्राप्ति मेमोरी साझा गर्छन्; `try_recv_mmsg` ले इन-प्लेस प्रमाणीकरणपछि `RxMeta::head` र `buf_idx` मार्फत जीरो-कपी डेलिभरी गर्छ।
- `new_aead`, `new_aead256`, `new_aead256_shared` र `new_aegis` मार्फत AES-128-GCM, साझा राउन्ड-की दिशात्मक AES-256-GCM वा AEGIS-128L सक्रिय गर्न सकिन्छ, र तिनका लागि क्रमशः `open_aead_in_place`, `open_aead256_in_place` र `open_aegis_in_place` उपलब्ध हुन्छन्।
- सबै कन्स्ट्रक्टरले डिफल्ट रूपमा दिशा जाँच र 2048-बिट स्लाइडिङ रिप्ले विन्डो सक्रिय गर्छन्; रिप्ले तालिका 8 जना sender बाट आवश्यकतानुसार बढ्छ, जसले सेभरका मल्टिपाथ र पोर्ट-होलिङ डिटेक्सन फैनआउट समावेश गर्छ। माथिल्लो तहमा समान जाँच भइसकेको अवस्थामा मात्र `without_replay_guard` प्रयोग गरी यसलाई निष्क्रिय गर्नुहोस्।
- सबै कन्स्ट्रक्टरले `getrandom` मार्फत प्रत्येक लिङ्कका लागि स्वतन्त्र 23-बिट sender ID आवंटन गर्छन्, जसले एउटै सत्ताका समानांतर पाथहरूले nonce पुनःप्रयोग नगर्ने सुनिश्चित गर्छ; `with_tx_ctr` ले केवल तल्ला 40 बिटको प्याकेट क्रमलाई ओभरराइट गर्छ, र क्रम सकिएपछि `mpath_link::Error::NonceExhausted` फिर्ता
- तल्लो तहको लिंकको `send_many` र Linux GSO को समूह पठाउने क्षमता पारदर्शी रूपमा अघि बढाउने।

## प्रदर्शन मूल्याङ्कन विवरण

${ ./bench/detail.md }
