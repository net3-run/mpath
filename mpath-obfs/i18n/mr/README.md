# `ihash` वर आधारित पॅकेट ऑबफस्केशन आणि डीमल्टीप्लेक्सिंग

`mpath-obfs` हे मल्टीपाथ ट्रान्समिशनसाठी हलका स्ट्रीम ऑबफस्केशन, टॅग अखंडता प्रमाणीकरण आणि शेअर्ड पोर्टवर `O(1)` सेशन राउटिंग प्रदान करते; [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) सह वापरल्यास कोणत्याही झिरो-कॉपी असेंक्रोनस लिंकला थेट पॅकेज करता येते.

प्रोटोकॉलमध्ये दोन स्थिर पॅकेट-हेडर प्रकार आहेत: `ihash` स्ट्रीम ऑबफस्केशन मोड 20 बाइट्स (`wire_sid(8) | nonce(8) | tag(4)`) आणि AEAD मोड (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) 32 बाइट्स (अतिरिक्त 16 बाइट्स ऑथेंटिकेशन टॅगसह) असतो; दोन्ही शेअर्ड फिक्स्ड पोर्टखालील `O(1)` सेशन डीमल्टीप्लेक्सिंगला समर्थन देतात.

## कामगिरीची तुलना

${ ./bench/overview.md }

## वापर आणि इंटरफेस

```rust
//! `ObfsKey` च्या इन-प्लेस पॅकेजिंग, `O(1)` सेशन ओळखपत्रे आणि इन-प्लेस अनपॅकेजिंगचे प्रात्यक्षिक.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // इन-प्लेस प्लेनटेक्स्ट ऑबफस्केट करून पहिल्या 20 बाइट्समध्ये ऑबफस्केशन हेडर आणि व्हेरिफिकेशन टॅग लिहा
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // शेअर्ड पोर्ट मल्टीप्लेक्सरला संपूर्ण सेशन स्टेट धरून नसताही O(1) वेळेत सेशन आयडेंटीफायर काढता येतो
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // टॅगची पडताळणी करून इन-प्लेस प्लेनटेक्स्ट स्लाइस पुनर्स्थापित करा
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

संपूर्ण कोड [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs) मध्ये पाहा.

### `ObfsKey` आणि फ्रेम स्वरूप

- `ObfsKey::from_uuid(uuid)`: 16-बाइट सत्र UUID वरून सत्र रूटिंग ID, टॅग सीड आणि रँडम नंबर सॉल्ट तयार करते.
- `ObfsKey::peek_session_id(pkt)`: पेलोड डिक्रिप्ट न करता 20-बाइट पॅकेट हेडरमधून `session_id()` पुनर्स्थापित करते.
- `seal_in_place` / `seal_into`: `ihash` मोडमध्ये दिशा-विभेदक nonce, XOR की-स्ट्रीम आणि 32-बिट टॅग तयार करते; `ObfsMode` मध्ये AEAD सक्रिय असल्यास `seal_aead_in_place`, `seal_aead256_in_place` आणि `seal_aegis_in_place` देखील उपलब्ध असतात.
- `open_in_place` / `open_shift`: सत्र ID आणि 32-बिट टॅगची पडताळणी करून मूळ ठिकाणीच डी-कन्फ्यूज करते.
- `open_in_place_table`: वरील पडताळणीसोबत दिशा-बिट आणि अनेक पाठवणाऱ्यांसाठी रिप्ले टेबल जोडते; हे सर्व्हरने एकाच सत्रातील रोमिंग पथांसाठी एकच टेबल पुनर्वापर करण्यास अनुकूल आहे.

### `ObfsLink` लिंक पॅकर

[mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) मधील `AsyncLink<B>` ट्रेटची अंमलबजावणी:

- पाठवणी आणि प्राप्ती प्रक्रिया कॉलरने परत केलेल्या `OwnedBuf` मध्येच मूळ ठिकाणी संकलन व पडताळणी होते; अतिरिक्त हीप बफरची विनियोजनाची गरज नसते.
- `recv_meta_bytes` थेट `BytesMut` वर मूळ ठिकाणी अनपॅक होते आणि GRO विभाग एकच प्राप्ती मेमरी सामायिक करतात; `try_recv_mmsg` मूळ ठिकाणी पडताळणी केल्यानंतर `RxMeta::head` आणि `buf_idx` वापरून शून्य-स्थानांतरणात डेटा सुपूर्द करते.
- `new_aead`, `new_aead256`, `new_aead256_shared` आणि `new_aegis` वापरून AES-128-GCM, सामायिक रोटेटिंग की असलेली दिशात्मक AES-256-GCM किंवा AEGIS-128L सक्रिय करता येते; त्यानुसार `open_aead_in_place`, `open_aead256_in_place` आणि `open_aegis_in_place` उपलब्ध असतात.
- सर्व कंस्ट्रक्टर डीफॉल्टने दिशा-पडताळणी आणि 2048-बिट स्लाइडिंग रिप्ले विंडो सक्रिय करतात; रिप्ले टेबल 8 sender पासून आवश्यकतेनुसार वाढते आणि सर्व्हरचे मल्टीपाथ तसेच पोर्ट-होलिंग प्रोबिंग फैनआउट व्यापते. वरच्या स्तरावर आधीच अशीच पडताळणी केलेली असल्यासच `without_replay_guard` वापरून हे बंद करावे.
- सर्व कंस्ट्रक्टर `getrandom` वापरून प्रत्येक लिंकसाठी स्वतंत्र 23-बिट sender ID विनियोजित करतात, ज्यामुळे एकाच सत्रातील ब्रदर पथ nonce पुनर्वापर करत नाहीत; `with_tx_ctr` केवळ 40 सर्वांत कमी-क्रमांकी बिट्सचा पॅकेट क्रमांक ओव्हरराइट करते आणि तो संपल्यास `mpath_link::Error::NonceExhausted` परत करते.
- अंतर्निहित लिंकची `send_many` आणि Linux GSO बॅच-सेंड क्षमता पारदर्शकपणे पुढे पाठवते.

## कार्यक्षमता मूल्यमापनेचा तपशील

${ ./bench/detail.md }
