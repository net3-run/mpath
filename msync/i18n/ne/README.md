# बहु-मार्ग बृद्धि फाइल सिंक

`msync` उच्च लेटन्सी, अनियमित पैकेट ह्रास र क्रस-नेटवर्क डाइरेक्टरी वितरणका लागि बृद्धि सिंक कमाण्ड-लाइन टुल हो, जुन एम्बेडेड लाइब्रेरीको रूपमा पनि प्रयोग गर्न सकिन्छ।

यो [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) मार्फत नियन्त्रण च्यानल स्थापना गरेर रिमोटमा रिसिभर आफैँ सञ्चालन गर्छ; डुअल-स्ट्याक पब्लिक र ओभरले नेटवर्क चार च्यानलमा समानान्तर होल-पन्चिङ ट्रान्समिशन गर्छ; होल-पन्चिङ असफल हुँदा [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) बहु-मार्ग TCP एग्रेगेशनमा फर्कन्छ र DPLPMTUD प्रयोग गरेर पथ MTU अनुकूलित रूपमा पत्ता लगाउँछ।

डेटा प्लेनमा FastCDC कन्टेन्ट चङ्किङ, रेन्ज समरी तुलना, शून्य RTT बृद्धि सिधे पुष् र शून्य-कपी `Bytes` फ्रेम स्ट्रिम प्रयोग हुन्छ, वास्तविक लाइन रेट अनुसार `zstd` प्रिथरु अनुकूलित गर्छ। डाइरेक्टरी इन्डेक्स सडिलो مرتब सूची र अगाडिको समरी हो; ठूला फाइल चङ्किङ, BLAKE3 रूट ह्यास र चङ्क समरी सबै एउटै रीड पासमा पूरा हुन्छ।

## प्रदर्शन तुलना

${ ./bench/overview.md }

## स्थापना

क्लाइन्ट र रिमोट रिसिभर दुवैमा `msync` स्थापित हुनुपर्छ। रिमोटमा नभएको अवस्थामा कमाण्ड-लाइनले एक्जिट कोड `127` र स्थापना सूचना फर्काउँछ:

```bash
cargo install msync
```

अशन्क्रोनस बृद्धि सिंक लाइब्रेरीको रूपमा मात्र एकीकरण गर्दा, `Cargo.toml` मा डिफल्ट `cli` फिचर बन्द गर्न सकिन्छ (`default-features = false`)।

## प्रयोग

पोजिसनल आर्गुमेन्ट सिNTAX सामान्य डाइरेक्टरी सिंक टुलसँग समान छ। पहिलोपटक SSH मार्फत नियन्त्रण च्यानल स्थापनापछि, होल-पन्चिङ र समानान्तर ट्रान्समिशन आफैँ पूरा हुन्छ:

```bash
# स्थानीय डाइरेक्टरी रिमोटमा पुष् गर्नुहोस्
msync -avz ./src user@host:/srv/assets

# बृद्धि योजना हेर्नुहोस् र लग तथा अन्तरकालीन फाइलहरू बाहेक राख्नुहोस्
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# रिमोटबाट स्थानीय डाइरेक्टरीमा पुल गर्नुहोस्
msync -avz user@host:/srv/assets ./dst
```

सिधे जोडन मोड रिमोटमा बहुरूपी UDP सुन्छ, क्लाइन्टले एउटा एन्ट्री एड्रेस मात्र चाहिन्छ; ह्यान्ड्शेक चरणमा सबै पोर्टमा आफैँ विस्तार हुन्छ:

```bash
# रिमोट सुनेको छ; :0 ले प्रणालीले पोर्ट दिन्छ र सेसनहरूबीच स्थिर राख्छ
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# पुष्, पुल वा द्विमार्गी सिंक
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# स्थानीय NAT प्रकार र डुअल-स्ट्याक/ओभरले नेटवर्क उम्मेदवार ठेगाना पत्ता लगाउनुहोस्
msync probe
msync probe --json
```

### एम्बेडेड लाइब्रेरी

```rust
//! एकल-थ्रेड `hio` रनटाइममा `StandaloneSecretAuth`, `bind_listener`, `serve_conn` र `run_pull` प्रयोग गरेर स्थानीय लूपबैक पुल सिंक देखाउँछ।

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

सिधे UDP/TCP मोडमा साझा सिक्रिट दिनुपर्छ (`--secret` वा `--secret-file`); नभए सिधे त्रुटिमा बन्द हुन्छ, भित्रको डिफल्टमा फर्किँदैन। स्थानीय परीक्षणका लागि मात्र `--insecure-dev-secret` प्रयोग गर्न सकिन्छ। लाइब्रेरी कलमा `SyncConfig::session_key` सेट नभए चेतावनी दिन्छ र सार्वजनिक डभ सिक्रिट प्रयोग गर्छ; उत्पादन वातावरणमा स्पष्ट रूपमा पास गर्नुपर्छ।

डेटा प्लेनले सेसन सिक्रिटबाट दिशात्मक AES-256-GCM एन्क्रिप्शन निकाल्छ, प्याकेट-वार प्रमाणिकरण र रिप्ले संरक्षण गर्छ; हेर्नुभएको वा भुझ्नुभएको नियन्त्रण फ्रेम डिक्रिप्शन चरणमै अस्वीकार हुन्छ। सिक्रिट `Debug` आउटपुटमा मस्ड हुन्छ, रिलीज गर्दा शून्य गरिन्छ।

डाइस्कमा राख्ने पथ पार्सिङ सिंक रूट डाइरेक्टरीको फाइल डिस्क्रिप्टरमा आधारित छ: Linux मा `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)` प्राथमिकता, बाँकी Unix मा चरण-चरणको `O_NOFOLLOW` प्रमाणिकरण, सिम्बोलिक लिंक बहिष्करण रोक्छ। प्रमाणिकरण र पछिको पथ-आधारित खुल्ने बीच समानान्तर प्रतिस्थापन झ्याल छ; TOCTOU पूर्ण रूपमा हटायो डाइस्क रिड/राइट सबै fd-आधारित संव्युक्तमा बदल्नुपर्छ, यो पछिको पुनर्निर्माण कार्य हो।

## स्थिति क्यास

सिंक रूट डाइरेक्टरीमुन्दा `.msync/` ले चङ्क इन्डेक्स र सिंक आधार रेखा सुरक्षित राख्छ, परिवर्तन नभएको फाइलहरू टाक्नुको लागि। स्थिति फाइलमा 16 बाइट चेकसम टेल छ; लेख्नेपछि सिंकडाइस्कमा राख्छ र माथिल्लो डाइरेक्टरी रिफ्रेस गर्छ। बिजुली बन्द वा कट्ट फाइलको क्यास लोड गर्दा फ्याङ्किन्छ, पहिलो सिंकजस्तै पुनर्निर्माण हुन्छ।

एउटै डाइरेक्टरीमा एकै बेलामा एउटै लेखन सेसन मात्र सकिन्छ: `.msync/state.lock` लाई `File::try_lock` ले ग्रहण गर्छ, दोस्रो लेखकले सिधे त्रुटि लिन्छ। ड्राई-रन मोडले यो डाइरेक्टरी बनाउँदैन।

## प्यारामिटर

### सामान्य प्यारामिटर

- `-a`, `--archive`: अर्काइभ सिंक प्रिसेट, स्याम्प्याटिबिलिटी मोड मार्क, डाइरेक्टरी रिक्स्युशन चालू गर्छ।
- `-r`, `--recursive`: डाइरेक्टरी रिक्स्युशन स्क्यान (डिफल्ट चालू)।
- `-z`: `zstd` ट्रान्सफर कम्प्रेसन प्रिसेट चालू गर्छ।
- `-v`, `--verbose`: ट्रान्सफर इस्ट्याटिस्टिक्स विवरण प्रकट गर्छ।
- `-q`, `--quiet`: त्रुटिबाहेक आउटपुट बन्द गर्छ।
- `-P`, `--progress`: ट्रान्सफर प्रगती टेलिमेट्रि प्रकट गर्छ।
- `-n`, `--dry-run`: सिंक योजना ड्राई-रन गर्छ, डाइस्क फाइल लेख्ने वा मेटाउने होइन।
- `--stall-timeout <SECS>`: बृद्धि बाइट आउन वा डाइस्कमा राखिन निर्दिचित सेकेन्ड पुग्नामा बेर गर्छ (डिफल्ट `60`, `0` ले बन्द गर्छ)।
- `--exclude <PATTERN>`: वाइल्डक्याट प्याटर्न अनुसार पथ बाहेक राख्छ, पुनरावृत्ति गर्न सकिन्छ।
- `--subdir <PATH>`: सिंक दायरा सापेक्ष सबडाइरेक्टरीमा सीमित गर्छ।
- `--no-gitignore`: `.gitignore` पढ्दैन।
- `--ignore-file <PATH>`: कस्टम अइग्नोर नियम फाइल निर्दिष्ट गर्छ।
- `--delete`: मिट्टोमा हटाउने संयन्त्र सिंक गर्छ।
- `--conflict <POLICY>`: संघर्ष निर्णय, विकल्प `newest` (डिफल्ट) वा `keep-both`।
- `--watch`: फाइल सिस्टम परिवर्तन निरन्तर सुनेर बृद्धि सिंक गर्छ।

### ट्रान्सफर र कनेक्सन

- `-p`, `--ssh-port <PORT>`: SSH कनेक्सन पोर्ट ओभरराइड गर्छ।
- `-i`, `--identity <KEY_PATH>`: SSH प्रिभेट कि निर्दिष्ट गर्छ, पुनरावृत्ति गर्न सकिन्छ।
- `--remote-bin <BIN>`: रिमोटमा चल्ने `msync` पथ, डिफल्ट `msync`।
- `--strict-host-key <POLICY>`: SSH होस्ट कि नीति, विकल्प `accept-new` (डिफल्ट), `strict`, `insecure`।
- `--tcp-only`: UDP होल-पन्चिङ ढिला, SSH नियन्त्रणमार्फत [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) बहु-मार्ग TCP एग्रेगेशन चालू गर्छ।
- `--ports <N>`: एग्रेगेशनको समानान्तर UDP पोर्ट संख्या, दायरा `1..=8`, डिफल्ट `4`।
- `--tcp-conns <N>`: TCP फल्याभ्याक वा `--tcp-only` मा समानान्तर TCP कनेक्सन संख्या, दायरा `1..=6`, डिफल्ट `3`, एउटै र्यान्डम लिस्टनिङ पोर्ट साझा गर्छ।
- `--workers <N>`: गणना थ्रेड संख्या, `0` ले आफैँ असाइन गर्छ।
- `--no-pin`: CPU कोर एफिनिटी बन्द गर्छ।
- `--cc <MODE>` : कन्जेस्चन कन्ट्रोल मोड, विकल्पहरू `highspeed` (डिफोल्ट), `smooth`, `balanced`।
- `--compress <LEVEL>` : `zstd` स्तर, विकल्पहरू `auto` (डिफोल्ट), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`।

### प्रमाणीकरण र आउटपुट

- `--secret <TEXT>` : डाइरेक्ट कनेक्सन मोडको साझा सिक्रिट।
- `--secret-ro` : केवल-पढ्ने अनुमतिमा प्रमाणीकरण गर्नुहोस्।
- `--secret-file <PATH>` : फाइलबाट साझा सिक्रिट पढ्नुहोस्।
- `--insecure-dev-secret` : अन्तर्निहित डेभलपमेन्ट सिक्रिट अनुमति गर्नुहोस्, केवल स्थानीय परीक्षणका लागि।
- `--json` : ट्रान्सफर टेलिमेट्री JSON मा आउटपुट गर्नुहोस्।
- `-V`, `--version` : संस्करण जानकारी देखाउनुहोस्।

### उप-आदेशहरू

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>` : डाइरेक्टरी लिसन गर्नुहोस्; `--once` ले `--max-sessions 1` को तुल्य हो।
- `push <SRC> <PEER> [REMOTE_SUBDIR]` : डाइरेक्टरी वा एकल फाइल पस गर्नुहोस्।
- `pull <PEER> <DST> [REMOTE_SUBDIR]` : स्थानीय डाइरेक्टरीमा पुल गर्नुहोस्।
- `sync <LOCAL_DIR> <PEER>` : द्वि-दिशात्मक सिङ्क गर्नुहोस्।
- `probe` : स्थानीय NAT र इन्टरफेस प्रोफाइल आउटपुट गर्नुहोस्, `--json` सँग प्रयोग गर्न सकिन्छ।

## प्रदर्शन मूल्याङ्कन विवरण

${ ./bench/pairwise.md }

${ ./bench/local.md }

> सिङ्गल-मेसिन Criterion माइक्रो-बेन्चमार्क (macOS arm64): 64 MiB मिश्रित लोडको एक-प्यास FastCDC + BLAKE3 लगभग 966 MiB/s; १ लाख फ्ल्याट इन्डेक्स इनसेर्शन लगभग 21.1 ms (4.7 M इनसेर्सन/सेक.)।

${ ./bench/detail.md }
