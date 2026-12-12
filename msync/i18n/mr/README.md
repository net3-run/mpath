# बहुमार्गी वर्धित फ़ाइल समन्वय

`msync` हा उच्च विलंबता, यादृच्छिक पॅकेट हानी आणि विविध नेटवर्कवरील डायरेक्टरी वितरणासाठी तयार केलेले वर्धित समन्वयाचे कमांड-लाइन साधन आहे; ते अंतःस्थापित लायब्ररी म्हणूनही वापरता येते.

तो [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) वापरून नियंत्रण चॅनेल स्थापित करतो आणि दूरस्थ यंत्रावर स्वयंचलितपणे स्वीकर्ता सुरू करतो; त्यानंतर दुहेरी-स्टॅक सार्वजनिक नेटवर्क आणि ओव्हरलॅक नेटवर्कमधील चार चॅनेलवर समकालिक पोर्ट-होलिंग प्रेषण करतो. पोर्ट-होलिंग अपयशी झाल्यास तो [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) मल्टीपाथ TCP एकत्रीकरणावर परततो आणि DPLPMTUD वापरून मार्गाचा MTU स्वयंचलितपणे तपासतो.

डेटा प्लेनमध्ये FastCDC कंटेंट-ब्लॉकिंग, रेंज समरी तुलना, शून्य RTT वर्धित थेट प्रेषण आणि झिरो-कॉपी `Bytes` फ्रेम स्ट्रीम वापरली जाते; तसेच वास्तविक लाइन-स्पीडनुसार `zstd` पारदर्शक प्रेषण स्वयंचलितपणे समायोजित केले जाते. डायरेक्टरी निर्देशिका ही समतल क्रमबद्ध तालिका आणि उपसर्ग समरीची रचना आहे; मोठ्या फ़ाइलींचे ब्लॉकिंग, BLAKE3 रूट हॅश आणि ब्लॉक समरी हे सर्व डिस्कवरील एकाच वाचन-पासमध्ये पूर्ण केले जाते.

## कार्यक्षमतेची तुलना

${ ./bench/overview.md }

## स्थापना

क्लायंट आणि दूरस्थ स्वीकर्ता या दोन्हींवर `msync` स्थापित असणे आवश्यक आहे. दूरस्थ यंत्रावर ते स्थापित नसल्यास, कमांड-लाइन `127` निवृत्ती कोड आणि स्थापना सूचना परत करते:

```bash
cargo install msync
```

केवळ असमकालिक वर्धित समन्वय लायब्ररी म्हणून एकत्रित करताना, `Cargo.toml` मध्ये डीफॉल्ट `cli` वैशिष्ट्य बंद करता येते (`default-features = false`).

## वापर

स्थानिक पॅरामीटरची सिंटॅक्स सामान्य डायरेक्टरी समन्वय साधनांसारखीच आहे. पहिल्यांदा SSH वरून नियंत्रण चॅनेल स्थापित झाल्यानंतर, पोर्ट-होलिंग आणि समकालिक प्रेषण स्वयंचलितपणे पूर्ण होते:

```bash
# स्थानिक डायरेक्टरी दूरस्थ यंत्रावर पुश करा
msync -avz ./src user@host:/srv/assets

# वर्धित योजनेचे पूर्वावलोकन करा आणि लॉग व तात्पुरत्या फ़ाइली वगळा
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# दूरस्थ यंत्रावरून स्थानिक डायरेक्टरीमध्ये पुल करा
msync -avz user@host:/srv/assets ./dst
```

डायरेक्ट-कनेक्शन मोडमध्ये दूरस्थ यंत्र अनेक UDP पोर्टवर लिसन करते; क्लायंटला केवळ एक प्रवेश पत्ता द्यावा लागतो आणि हँडशेकदरम्यान तो स्वयंचलितपणे सर्व पोर्टपर्यंत विस्तारित होतो:

```bash
# दूरस्थ लिसनिंग; :0 वर पोर्ट सिस्टमद्वारे नियत केले जाते आणि सत्रांमध्ये स्थिर राहते
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# पुश, पुल किंवा द्विदिश समन्वय
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# स्थानिक यंत्राचा NAT प्रकार आणि दुहेरी-स्टॅक/ओव्हरलॅक नेटवर्कचे उमेदवार पत्ते तपासा
msync probe
msync probe --json
```

### अंतःस्थापित लायब्ररी

```rust
//! एका थ्रेडच्या `hio` रनटाइममध्ये `StandaloneSecretAuth`, `bind_listener`, `serve_conn` आणि `run_pull` वापरून स्थानिक लूपबॅक पुल समन्वय करण्याचे प्रदर्शन.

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

डायरेक्ट-कनेक्शन UDP/TCP मोडसाठी सामायिक कुंजी (`--secret` किंवा `--secret-file`) देणे अनिवार्य आहे; ती उपलब्ध नसल्यास थेट त्रुटी देऊन प्रक्रिया बंद होते आणि अंतर्निहित डीफॉल्ट मूल्यावर परतले जात नाही. केवळ स्थानिक चाचणीसाठी `--insecure-dev-secret` वापरता येते. लायब्ररी कॉलमध्ये `SyncConfig::session_key` सेट केलेले नसल्यास इशारा दिला जातो आणि सार्वजनिक विकास कुंजी वापरली जाते; उत्पादन वातावरणात ती स्पष्टपणे पास करणे अनिवार्य आहे.

डेटा प्लेनमध्ये सत्र कुंजीवरून दिशात्मक AES-256-GCM एन्क्रिप्शन तयार केले जाते; प्रत्येक पॅकेटची पडताळणी आणि रिप्ले संरक्षण केले जाते. छेडछाड किंवा बनावटी नियंत्रण फ्रेम डिक्रिप्शनच्या टप्प्यातच नाकारल्या जातात. `Debug` आउटपुटमध्ये कुंजीचे डेटा लपवले जाते आणि स्मृती मुक्त करताना ती शून्य केली जाते.

डिस्कवरील पथाचे विश्लेषण समन्वयाच्या रूट डायरेक्टरीच्या फ़ाइल डिस्क्रिप्टरला अँकर म्हणून वापरते: Linux प्राधान्याने `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)` वापरतो, तर इतर Unix प्रणालींमध्ये प्रत्येक स्तरावर `O_NOFOLLOW` वापरून पडताळणी केली जाते, ज्यामुळे सिम्बॉलिक लिंकद्वारे सीमा ओलांडणे रोखले जाते. पडताळणी आणि त्यानंतर पथानुसार फ़ाइल उघडण्याच्या प्रक्रिया यांमध्ये अजूनही समकालिक बदलांची कालावधी असते. TOCTOU पूर्णपणे दूर करण्यासाठी डिस्कवरील वाचन-लेखन पूर्णपणे fd-सापेक्ष ऑपरेशन्समध्ये बदलणे आवश्यक आहे; हे भावी सुधारणांमधील काम आहे.

## स्थिती कॅश

समन्वयाच्या रूट डायरेक्टरीमधील `.msync/` मध्ये ब्लॉक निर्देशिका आणि समन्वयाची आधाररेषा जतन केली जाते, ज्यामुळे न बदललेल्या फ़ाइली वगळता येतात. स्थिती फ़ाइलच्या शेवटी 16-बाइटची तपासणी-सदिश असते; लेखनानंतर ती डिस्कवर समन्वयित केली जाते आणि पालक डायरेक्टरी अद्ययावत केली जाते. विद्युतपूर्णता किंवा फ़ाइल कापल्यास कॅश लोड करताना तो वगळला जातो आणि पहिल्या समन्वयाप्रमाणे पुन्हा तयार केला जातो.

एकाच डायरेक्टरीमध्ये एकाच वेळी केवळ एक लेखन सत्र अनुमत आहे: `.msync/state.lock` फ़ाइल `File::try_lock` वापरून प्राधान्याने लॉक केली जाते आणि दुसरा लेखनकर्ता थेट त्रुटी मिळवतो. अनुकरण मोडमध्ये ही डायरेक्टरी तयार केली जात नाही.

## पॅरामीटर

### सार्वजनिक पॅरामीटर

- `-a`, `--archive`: आर्काइव्ह समन्वय पूर्वनिर्धारित; सुसंगतता मोड चिन्ह आणि डायरेक्टरी पुनरावर्तन सक्रिय करते.
- `-r`, `--recursive`: डायरेक्टरी पुनरावर्तीपणे स्कॅन करा (डीफॉल्ट सक्रिय).
- `-z`: `zstd` प्रेषण संपीडन पूर्वनिर्धारित सक्रिय करा.
- `-v`, `--verbose`: प्रेषणाची तपशीलवार आकडेवारी आउटपुट करा.
- `-q`, `--quiet`: त्रुटीव्यतिरिक्त आउटपुट दडपा.
- `-P`, `--progress`: प्रेषण प्रगतीचे टेलिमेट्री आउटपुट करा.
- `-n`, `--dry-run`: समन्वय योजनेचे अनुकरण करा; डिस्कवरील फ़ाइली लिहिणार किंवा हटवणार नाही.
- `--stall-timeout <SECS>`: वर्धित बाइट्स प्राप्त होणे किंवा डिस्कवर लेखन होणे निर्दिष्ट सेकंदांपेक्षा अधिक काळ थांबल्यास प्रक्रिया रद्द करा (डीफॉल्ट `60`, `0` म्हणजे निष्क्रिय).
- `--exclude <PATTERN>`: वाइल्डकार्ड नमुन्यानुसार पथ वगळा; अनेकदा निर्दिष्ट करता येते.
- `--subdir <PATH>`: समन्वयाची व्याप्ती सापेक्ष उपडायरेक्टरीपुरती मर्यादित करा.
- `--no-gitignore`: `.gitignore` वाचू नका.
- `--ignore-file <PATH>`: स्वतःचे दुर्लक्षण नियम फ़ाइल निर्दिष्ट करा.
- `--delete`: समन्वयाच्या दुसऱ्या बाजूला हटवण्याची क्रिया प्रतिबिंबित करा.
- `--conflict <POLICY>`: संघर्ष निर्णय धोरण; पर्याय `newest` (डीफॉल्ट) किंवा `keep-both`.
- `--watch`: फ़ाइल प्रणालीतील बदल सतत निगराणी करा आणि वर्धित समन्वय करा.

### प्रेषण आणि कनेक्शन

- `-p`, `--ssh-port <PORT>`: SSH कनेक्शन पोर्ट बदला.
- `-i`, `--identity <KEY_PATH>`: SSH खासगी कुंजी निर्दिष्ट करा; अनेकदा निर्दिष्ट करता येते.
- `--remote-bin <BIN>`: दूरस्थ यंत्रावर चालणाऱ्या `msync` चा पथ; डीफॉल्ट `msync`.
- `--strict-host-key <POLICY>`: SSH होस्ट-की धोरण; पर्याय `accept-new` (डीफॉल्ट), `strict` किंवा `insecure`.
- `--tcp-only`: UDP पोर्ट-होलिंग वगळा आणि SSH समन्वयातून [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) मल्टीपाथ TCP एकत्रीकरण सक्रिय करा.
- `--ports <N>`: एकत्रित समकालिक UDP पोर्टची संख्या, परास `1..=8`; डीफॉल्ट `4`.
- `--tcp-conns <N>`: TCP परतावा किंवा `--tcp-only` मोडमधील समकालिक TCP कनेक्शनची संख्या, परास `1..=6`; डीफॉल्ट `3`, सर्वांसाठी एकच यादृच्छिक लिसनिंग पोर्ट वापरले जाते.
- `--workers <N>`: संगणन थ्रेडची संख्या; `0` म्हणजे स्वयंचलित वितरण.
- `--no-pin`: CPU कोर-अफिनिटी बंधन बंद करा.
- `--cc <MODE>`: अव्यवस्था-नियंत्रण मोड; पर्याय `highspeed` (डिफॉल्ट), `smooth`, `balanced`।
- `--compress <LEVEL>`: `zstd` पातळी; पर्याय `auto` (डिफॉल्ट), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`।

### प्रमाणीकरण आणि आउटपुट

- `--secret <TEXT>`: थेट कनेक्शन मोडसाठी सामायिक गुप्तकुंजी।
- `--secret-ro`: केवळ-वाचन अनुमतीने प्रमाणीकरण करा।
- `--secret-file <PATH>`: सामायिक गुप्तकुंजी फाइलमधून वाचा।
- `--insecure-dev-secret`: अंतर्निहित विकास गुप्तकुंजींना अनुमती द्या; केवळ स्थानिक चाचणीसाठी।
- `--json`: हस्तांतरण टेलिमेट्री JSON स्वरूपात आउटपुट करा।
- `-V`, `--version`: आवृत्तीची माहिती दाखवा।

### उपआदेश

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: डायरेक्टरीवर लसू; `--once` हा `--max-sessions 1` च्या समतुल्य आहे।
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: डायरेक्टरी किंवा एकल फाइल पुश करा।
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: स्थानिक डायरेक्टरीमध्ये पुल करा।
- `sync <LOCAL_DIR> <PEER>`: द्विदिशी समक्रमण करा।
- `probe`: स्थानिक यंत्राचे NAT व इंटरफेस प्रोफाइल आउटपुट करा; `--json` सोबत वापरता येते।

## कार्यक्षमता मूल्यमापनेचा तपशील

${ ./bench/pairwise.md }

${ ./bench/local.md }

> एकल-यंत्र Criterion मायक्रो-बेंचमार्क (macOS arm64): 64 MiB मिश्र भाराच्या एका पासमध्ये FastCDC + BLAKE3 सुमारे 966 MiB/s; 1 लाख सपाट निर्देशांक प्रविष्ट्यांसाठी सुमारे 21.1 ms (4.7 M प्रविष्टी/से.)।

${ ./bench/detail.md }
