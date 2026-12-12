# मल्टीपाथ इंक्रीमेंटल फ़ाइल सिंक्रनाइज़ेशन

`msync` उच्च-लेटेंसी, रैंडम पैकेट लॉस और क्रॉस-नेटवर्क डायरेक्टरी डिस्ट्रिब्यूशन के लिए एक इंक्रीमेंटल सिंक्रनाइज़ेशन कमांड-लाइन टूल है, जिसे एम्बेडेड लाइब्रेरी के रूप में भी इस्तेमाल किया जा सकता है।

यह [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) के माध्यम से एक कंट्रोल चैनल स्थापित करता है और रिमोट साइड पर स्वचालित रूप से रिसीवर शुरू करता है, जिसके बाद डुअल-स्टैक पब्लिक नेटवर्क और ओवरलैप नेटवर्क के चार चैनलों पर समवर्ती टनलिंग ट्रांसमिशन होता है; टनलिंग विफल होने पर यह [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) के मल्टी-पाथ TCP एग्रीगेशन पर वापस आ जाता है और DPLPMTUD का उपयोग करके पाथ MTU का अनुकूली रूप से पता लगाता है।

डेटा प्लेन में FastCDC कंटेंट ब्लॉकिंग, रेंज समरी कंपैरिजन, ज़ीरो-RTT इंक्रीमेंटल डायरेक्ट पुश और ज़ीरो-कॉपी `Bytes` फ़्रेम स्ट्रीम का उपयोग किया जाता है, जो वास्तविक लाइन-स्पीड के अनुसार `zstd` को पारदर्शी रूप से एडाप्ट करता है। डायरेक्टरी इंडेक्स एक फ़्लैट सॉर्टेड टेबल और प्रीफ़िक्स समरी पर आधारित है; बड़ी फ़ाइलों की ब्लॉकिंग, BLAKE3 रूट हैश और ब्लॉक समरी सभी डिस्क के एक ही पास में पूरी हो जाती हैं।

## प्रदर्शन तुलना

${ ./bench/overview.md }

## इंस्टॉलेशन

क्लाइंट और रिमोट रिसीवर दोनों पर `msync` इंस्टॉल करना आवश्यक है। यदि रिमोट साइड पर यह इंस्टॉल नहीं है, तो कमांड-लाइन `127` एक्ज़िट कोड और इंस्टॉलेशन संकेत लौटाती है:

```bash
cargo install msync
```

यदि इसे केवल एसिंक्रनस इंक्रीमेंटल सिंक्रनाइज़ेशन लाइब्रेरी के रूप में इंटीग्रेट किया जाता है, तो `Cargo.toml` में डिफ़ॉल्ट `cli` फ़ीचर को बंद किया जा सकता है (`default-features = false`)।

## उपयोग

पोज़िशनल पैरामीटर का सिंटैक्स सामान्य डायरेक्टरी सिंक टूल्स के समान है। पहली बार SSH के माध्यम से कंट्रोल चैनल स्थापित होने के बाद, टनलिंग और समवर्ती ट्रांसमिशन स्वचालित रूप से पूरा हो जाता है:

```bash
# लोकल डायरेक्टरी को रिमोट साइड पर पुश करें
msync -avz ./src user@host:/srv/assets

# इंक्रीमेंटल प्लान का पूर्वावलोकन करें और लॉग तथा अस्थायी फ़ाइलों को बाहर रखें
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# रिमोट साइड से लोकल डायरेक्टरी में पुल करें
msync -avz user@host:/srv/assets ./dst
```

डायरेक्ट-कनेक्शन मोड में रिमोट साइड कई UDP पोर्ट्स पर लिसन करता है; क्लाइंट को केवल एक एंट्री एड्रेस की आवश्यकता होती है, और हैंडशेक चरण के दौरान यह स्वचालित रूप से सभी पोर्ट्स तक विस्तारित हो जाता है:

```bash
# रिमोट लिसनिंग; :0 सिस्टम को पोर्ट आवंटित करने देता है और सत्रों के बीच उसे स्थिर रखता है
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# पुश, पुल या द्विदिश सिंक्रनाइज़ेशन
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# लोकल NAT प्रकार और डुअल-स्टैक/ओवरलैप नेटवर्क के उम्मीदवार एड्रेस का पता लगाएँ
msync probe
msync probe --json
```

### एम्बेडेड लाइब्रेरी

```rust
//! एकल-थ्रेड `hio` रनटाइम में `StandaloneSecretAuth`, `bind_listener`, `serve_conn` और `run_pull` का उपयोग करके लोकल लूपबैक पुल सिंक्रनाइज़ेशन करने का प्रदर्शन।

use std::{
  env::temp_dir,
  fs,
  net::SocketAddr,
  path::PathBuf,
  process,
  time::{SystemTime, UNIX_EPOCH},
};

use hio::{Runtime, spawn_local};
use msync::{SeedPolicy, StandaloneSecretAuth, SyncConfig, bind_listener, run_pull, serve_conn};

fn make_temp_dir(tag: &str) -> aok::Result<PathBuf> {
  let nanos = SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map_or(0, |d| d.as_nanos());
  let path = temp_dir().join(format!("msync-example-{tag}-{}-{nanos}", process::id()));
  fs::create_dir_all(&path)?;
  Ok(path)
}

fn main() -> aok::Result<()> {
  let srv_dir = make_temp_dir("srv")?;
  let cli_dir = make_temp_dir("cli")?;
  fs::write(srv_dir.join("hello.txt"), b"msync standalone sync\n")?;

  let mut srv_cfg = SyncConfig::new(srv_dir.clone());
  srv_cfg.pin_cpu = false;
  srv_cfg.seed_policy = SeedPolicy::Public;
  let srv_auth = StandaloneSecretAuth::with_node_seed(b"demo-secret", b"server-node");

  let mut cli_cfg = SyncConfig::new(cli_dir.clone());
  cli_cfg.pin_cpu = false;
  let cli_auth = StandaloneSecretAuth::with_node_seed(b"demo-secret", b"client-node");

  let cli_dir_chk = cli_dir.clone();
  Runtime::new()?.block_on(async move {
    let listen: SocketAddr = "127.0.0.1:0".parse()?;
    let listener = bind_listener(listen, &srv_cfg).await?;
    let peer_addr_li = listener.local_addr_li();

    let srv_task = spawn_local(async move { serve_conn(listener, srv_cfg, srv_auth).await });
    let cli_stats = run_pull(peer_addr_li, cli_cfg, cli_auth).await?;
    let _srv_stats = srv_task
      .await
      .map_err(|_| aok::anyhow!("server task panicked"))??;

    let synced = fs::read_to_string(cli_dir_chk.join("hello.txt"))?;
    assert_eq!(synced, "msync standalone sync\n");
    println!(
      "synced {} bytes over {} ports",
      cli_stats.logical_bytes, cli_stats.ports_used
    );
    aok::OK
  })?;

  let _ = fs::remove_dir_all(srv_dir);
  let _ = fs::remove_dir_all(cli_dir);
  Ok(())
}
```

## सुरक्षा

डायरेक्ट-कनेक्शन UDP/TCP मोड के लिए शेयर्ड सीक्रेट (`--secret` या `--secret-file`) प्रदान करना अनिवार्य है; इसके अभाव में सीधे त्रुटि के साथ प्रोग्राम बंद हो जाता है और बिल्ट-इन डिफ़ॉल्ट मान पर वापस नहीं आता। केवल लोकल परीक्षण के लिए `--insecure-dev-secret` का उपयोग किया जा सकता है। यदि लाइब्रेरी कॉल में `SyncConfig::session_key` सेट नहीं किया जाता है, तो एक चेतावनी जारी की जाती है और सार्वजनिक डेवलपमेंट सीक्रेट का उपयोग किया जाता है; प्रोडक्शन वातावरण में इसे स्पष्ट रूप से पास करना आवश्यक है।

डेटा प्लेन में सेशन की के आधार पर दिशात्मक AES-256-GCM एन्क्रिप्शन तैयार किया जाता है, जिसमें प्रत्येक पैकेट का सत्यापन और रिप्ले सुरक्षा शामिल है; छेड़छाड़ या नकली कंट्रोल फ़्रेम डिक्रिप्शन चरण में ही अस्वीकार कर दिए जाते हैं। `Debug` आउटपुट में की को सेंसर किया जाता है और रिलीज़ होने पर शून्य कर दिया जाता है।

डिस्क पर लिखने के लिए पाथ रिज़ॉल्यूशन सिंक्रनाइज़ेशन रूट डायरेक्टरी के फ़ाइल डिस्क्रिप्टर को एंकर के रूप में उपयोग करता है: Linux में प्राथमिकता `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)` को दी जाती है, जबकि अन्य Unix सिस्टम क्रमिक रूप से `O_NOFOLLOW` से सत्यापन करते हैं, ताकि सिम्बोलिक लिंक एस्केप को रोका जा सके। सत्यापन और बाद में पाथ के अनुसार फ़ाइल खोलने के बीच अभी भी एक समवर्ती रिप्लेसमेंट विंडो रहती है; TOCTOU को पूरी तरह से समाप्त करने के लिए डिस्क रीड/राइट को पूर्ण fd-रिलेटिव ऑपरेशन में बदलना होगा, जो भविष्य का एक संशोधन है।

## स्टेटस कैश

सिंक्रनाइज़ेशन रूट डायरेक्टरी के अंतर्गत `.msync/` ब्लॉक इंडेक्स और सिंक्रनाइज़ेशन बेसलाइन को संग्रहीत करता है, ताकि अपरिवर्तित फ़ाइलों को छोड़ा जा सके। स्टेटस फ़ाइल में 16-बाइट का चेकसम टेलर होता है; लिखे जाने के बाद इसे सिंक्रनाइज़ करके डिस्क पर फ़्लश किया जाता है और पैरेंट डायरेक्टरी को अपडेट किया जाता है। बिजली कटौती या ट्रंकेटेड कैश को लोड करते समय त्याग दिया जाता है और पहले सिंक्रनाइज़ेशन के अनुसार फिर से बनाया जाता है।

एक ही डायरेक्टरी में एक समय में केवल एक राइटिंग सेशन की अनुमति है: `.msync/state.lock` को `File::try_lock` द्वारा प्रीएम्प्ट किया जाता है, और दूसरा राइटर सीधे त्रुटि लौटाता है। डेमो मोड में यह डायरेक्टरी नहीं बनाई जाती है।

## पैरामीटर

### सामान्य पैरामीटर

- `-a`, `--archive`: आर्काइव सिंक्रनाइज़ेशन प्रीसेट, संगतता मोड मार्कर, डायरेक्टरी रिकर्सिवनेस को सक्षम करता है।
- `-r`, `--recursive`: डायरेक्टरी को रिकर्सिव रूप से स्कैन करें (डिफ़ॉल्ट रूप से सक्षम)।
- `-z`: `zstd` ट्रांसमिशन कंप्रेशन प्रीसेट सक्षम करें।
- `-v`, `--verbose`: ट्रांसमिशन स्टैटिस्टिक्स का विस्तृत आउटपुट दिखाएँ।
- `-q`, `--quiet`: गैर-त्रुटि आउटपुट को दबाएँ।
- `-P`, `--progress`: ट्रांसमिशन प्रोग्रेस टेलीमेट्री आउटपुट करें।
- `-n`, `--dry-run`: सिंक्रनाइज़ेशन प्लान का डेमो चलाएँ, डिस्क पर कोई फ़ाइल न लिखें या डिलीट न करें।
- `--stall-timeout <SECS>`: यदि निर्दिष्ट सेकंड तक कोई इंक्रीमेंटल बाइट प्राप्त नहीं होता है या डिस्क पर लिखाई नहीं होती है, तो प्रक्रिया रद्द कर दें (डिफ़ॉल्ट `60`, `0` से अक्षम)।
- `--exclude <PATTERN>`: वाइल्डकार्ड पैटर्न के अनुसार पाथ को बाहर रखें, इसे कई बार निर्दिष्ट किया जा सकता है।
- `--subdir <PATH>`: सिंक्रनाइज़ेशन सीमा को एक सापेक्ष सबडायरेक्टरी तक सीमित करें।
- `--no-gitignore`: `.gitignore` को न पढ़ें।
- `--ignore-file <PATH>`: कस्टम इग्नोर नियमों की फ़ाइल निर्दिष्ट करें।
- `--delete`: विपरीत पक्ष पर डिलीशन ऑपरेशन को सिंक्रनाइज़ करें।
- `--conflict <POLICY>`: संघर्ष समाधान नीति, विकल्प `newest` (डिफ़ॉल्ट) या `keep-both`।
- `--watch`: फ़ाइल सिस्टम परिवर्तनों को लगातार लिसन करें और इंक्रीमेंटल सिंक्रनाइज़ेशन करें।

### ट्रांसमिशन और कनेक्शन

- `-p`, `--ssh-port <PORT>`: SSH कनेक्शन पोर्ट को ओवरराइड करें।
- `-i`, `--identity <KEY_PATH>`: SSH प्राइवेट की निर्दिष्ट करें, इसे कई बार निर्दिष्ट किया जा सकता है।
- `--remote-bin <BIN>`: रिमोट साइड पर चलने वाले `msync` का पाथ, डिफ़ॉल्ट `msync`।
- `--strict-host-key <POLICY>`: SSH होस्ट-की नीति, विकल्प `accept-new` (डिफ़ॉल्ट), `strict`, या `insecure`।
- `--tcp-only`: UDP टनलिंग को छोड़ें और SSH समन्वय के माध्यम से [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) मल्टी-पाथ TCP एग्रीगेशन सक्षम करें।
- `--ports <N>`: एग्रीगेटेड समवर्ती UDP पोर्ट्स की संख्या, सीमा `1..=8`, डिफ़ॉल्ट `4`।
- `--tcp-conns <N>`: TCP फ़ॉलबैक या `--tcp-only` के तहत समवर्ती TCP कनेक्शनों की संख्या, सीमा `1..=6`, डिफ़ॉल्ट `3`, जो एक ही रैंडम लिसनिंग पोर्ट साझा करते हैं।
- `--workers <N>`: कंप्यूटिंग थ्रेड्स की संख्या, `0` का अर्थ स्वचालित आवंटन है।
- `--no-pin`: CPU कोर-बाइंडिंग एफ़िनिटी को अक्षम करें।
- `--cc <MODE>`: कंजेशन कंट्रोल मोड, विकल्प `highspeed` (डिफ़ॉल्ट), `smooth`, `balanced`।
- `--compress <LEVEL>`: `zstd` स्तर, विकल्प `auto` (डिफ़ॉल्ट), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`।

### प्रमाणीकरण और आउटपुट

- `--secret <TEXT>`: डायरेक्ट कनेक्शन मोड का साझा सिक्रेट।
- `--secret-ro`: केवल-पढ़ने अधिकारों के साथ प्रमाणीकरण।
- `--secret-file <PATH>`: फ़ाइल से साझा सिक्रेट पढ़ें।
- `--insecure-dev-secret`: अंतर्निहित डेवलपमेंट सिक्रेट की अनुमति दें, केवल स्थानीय परीक्षण के लिए।
- `--json`: ट्रांसफ़र टेलीमेट्री को JSON में आउटपुट करें।
- `-V`, `--version`: संस्करण जानकारी दिखाएँ।

### सबकमांड

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: डायरेक्टरी पर लिसन करें; `--once` का अर्थ `--max-sessions 1` है।
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: डायरेक्टरी या एकल फ़ाइल पुश करें।
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: स्थानीय डायरेक्टरी में पुल करें।
- `sync <LOCAL_DIR> <PEER>`: द्वि-दिशीय सिंक।
- `probe`: स्थानीय NAT और इंटरफ़ेस प्रोफ़ाइल आउटपुट करें, `--json` के साथ उपयोग किया जा सकता है।

## प्रदर्शन मूल्यांकन विवरण

${ ./bench/pairwise.md }

${ ./bench/local.md }

> सिंगल-मशीन Criterion माइक्रो-बेंचमार्क (macOS arm64): 64 MiB मिश्रित लोड का एक पास FastCDC + BLAKE3 लगभग 966 MiB/s; 100,000 फ़्लैट इंडेक्स इन्सर्शन लगभग 21.1 ms (4.7 M इन्सर्शन/s)।

${ ./bench/detail.md }
