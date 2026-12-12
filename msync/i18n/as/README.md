# বহু-পথ ইনক্ৰিমেণ্টেল ফাইল সমন্বয়

`msync` হৈছে উচ্চ লেটেন্সি, যাদৃচ্ছিক পেকেট হ্ৰাস আৰু বহু-নেটৱৰ্ক ডাইৰেক্টৰি বিতৰণৰ বাবে ডিজাইন কৰা ইনক্ৰিমেণ্টেল সমন্বয় কমাণ্ড-লাইন সঁজুলি; ইয়াক এম্বেডেড লাইব্ৰেৰী হিচাপেও ব্যৱহাৰ কৰিব পাৰি।

ই [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) ৰ জৰিয়তে নিয়ন্ত্ৰণ চেনেল স্থাপন কৰে আৰু দূৰৱৰ্তী প্ৰান্তত স্বয়ংক্ৰিয়ভাৱে গ্ৰহণকাৰী প্ৰক্ৰিয়া আৰম্ভ কৰে; তাৰ পিছত ডুয়েল-ষ্টেক পাব্লিক নেটৱৰ্ক আৰু অভাৰলে নেটৱৰ্কৰ চাৰিটা চেনেলৰ জৰিয়তে সমান্তৰালভাৱে নেটৱৰ্ক-পাঞ্চিং তথ্য প্ৰেৰণ কৰে। নেটৱৰ্ক-পাঞ্চিং ব্যৰ্থ হ’লে ই [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) বহু-পথ TCP সংযোজনলৈ ঘূৰি যায় আৰু DPLPMTUD ৰ জৰিয়তে পথৰ MTU অনুকূলভাৱে অন্বেষণ কৰে।

ডেটা প্লেনে FastCDC ৰ ভিত্তিত বিষয়বস্তু খণ্ডীকৰণ, ৰেঞ্জ ডাইজেছ্ট তুলনা, শূন্য RTT ইনক্ৰিমেণ্টেল প্ৰত্যক্ষ পুশ আৰু শূন্য-কপি `Bytes` ফ্ৰেম স্ট্ৰীম ব্যৱহাৰ কৰে; প্ৰকৃত লাইন-স্পীড অনুসৰি `zstd` ট্ৰান্সপেৰেণ্ট কম্প্ৰেছন অনুকূলভাৱে প্ৰয়োগ কৰে। ডাইৰেক্টৰি সূচীকৰণ হৈছে সমতল ক্ৰমবদ্ধ তালিকা আৰু উপসৰ্গ ডাইজেছ্ট; ডাঙৰ ফাইলৰ খণ্ডীকৰণ, BLAKE3 ৰুট হেছ আৰু খণ্ড ডাইজেছ্ট সকলো একে বাৰ ডিস্ক পঢ়াৰ ভিতৰতে সম্পন্ন কৰা হয়।

## কাৰ্যক্ষমতাৰ তুলনা

${ ./bench/overview.md }

## ইনষ্টলেচন

ক্লায়েণ্ট আৰু দূৰৱৰ্তী গ্ৰহণকাৰী দুয়োটাতে একে সময়তে `msync` ইনষ্টল কৰিব লাগিব। দূৰৱৰ্তী প্ৰান্তত ইনষ্টল নথকা হ’লে কমাণ্ড-লাইনে `127` এক্সিট ক’ড আৰু ইনষ্টলেচন নিৰ্দেশ ঘূৰাই দিয়ে:

```bash
cargo install msync
```

কেৱল এছিংক্ৰনাছ ইনক্ৰিমেণ্টেল সমন্বয় লাইব্ৰেৰী হিচাপে একীভূত কৰাৰ সময়ত `Cargo.toml` ত ডিফ’ল্ট `cli` ফিচাৰ বন্ধ কৰিব পাৰি (`default-features = false`)।

## ব্যৱহাৰ

স্থান পেৰামিটাৰৰ বিন্যাস সাধাৰণ ডাইৰেক্টৰি সমন্বয় সঁজুলিসমূহৰ সৈতে একে। প্ৰথমবাৰ SSH ৰ জৰিয়তে নিয়ন্ত্ৰণ চেনেল স্থাপন কৰাৰ পিছত স্বয়ংক্ৰিয়ভাৱে নেটৱৰ্ক-পাঞ্চিং আৰু সমান্তৰাল প্ৰেৰণ সম্পন্ন কৰে:

```bash
# স্থানীয় ডাইৰেক্টৰি দূৰৱৰ্তী প্ৰান্তলৈ পুশ কৰক
msync -avz ./src user@host:/srv/assets

# ইনক্ৰিমেণ্টেল পৰিকল্পনা পূৰ্বদৰ্শন কৰক আৰু লগ আৰু অস্থায়ী ফাইল বাদ দিয়ক
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# দূৰৱৰ্তী প্ৰান্তৰ পৰা স্থানীয় ডাইৰেক্টৰিলৈ পুল কৰক
msync -avz user@host:/srv/assets ./dst
```

ডাইৰেক্ট-কানেকচন মোডে দূৰৱৰ্তী প্ৰান্তত বহু-প’ৰ্ট UDP ৰ ওপৰত শুনি থাকে; ক্লায়েণ্টে কেৱল এটা প্ৰৱেশ ঠিকনা দিলেই হয়, হেণ্ডশেক পৰ্যায়ত স্বয়ংক্ৰিয়ভাৱে সকলো প’ৰ্টলৈ সম্প্ৰসাৰিত হয়:

```bash
# দূৰৱৰ্তী প্ৰান্তত শুনি থাকক; :0 ছিষ্টেমে প’ৰ্ট বিতৰণ কৰে আৰু ছেছনসমূহৰ মাজত স্থিৰ ৰাখে
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# পুশ, পুল বা দ্বিমুখী সমন্বয় কৰক
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# স্থানীয় যন্ত্ৰৰ NAT প্ৰকাৰ আৰু ডুয়েল-ষ্টেক/অভাৰলে নেটৱৰ্কৰ প্ৰাৰ্থী ঠিকনা অন্বেষণ কৰক
msync probe
msync probe --json
```

### এম্বেডেড লাইব্ৰেৰী

```rust
//! এটা থ্ৰেডযুক্ত `hio` ৰানটাইমত `StandaloneSecretAuth`, `bind_listener`, `serve_conn` আৰু `run_pull` ব্যৱহাৰ কৰি স্থানীয় লুপবেক পুল সমন্বয় কৰাৰ উদাহৰণ।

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

## সুৰক্ষা

ডাইৰেক্ট UDP/TCP মোডত শ্বেয়াৰ্ড সিক্ৰেট প্ৰদান কৰাটো বাধ্যতামূলক (`--secret` বা `--secret-file`); সেয়া অনুপস্থিত হ’লে পোনপটীয়াকৈ ত্ৰুটি দেখুৱাই বন্ধ হৈ যায়, অন্তৰ্নিহিত ডিফ’ল্ট মানলৈ আৰু ঘূৰি নাযায়। কেৱল স্থানীয় পৰীক্ষাৰ বাবে `--insecure-dev-secret` ব্যৱহাৰ কৰিব পাৰি। লাইব্ৰেৰী কলত `SyncConfig::session_key` সেট নকৰিলে সতৰ্কবাণী দিয়ে আৰু প্ৰকাশ্য ডেভেলপমেণ্ট সিক্ৰেট ব্যৱহাৰ কৰে; প্ৰডাকচন পৰিৱেশত ইয়াক স্পষ্টভাৱে পাছ কৰাটো বাধ্যতামূলক।

ডেটা প্লেনে ছেছন সিক্ৰেটৰ পৰা দিশ-নিৰ্ভৰশীল AES-256-GCM এনক্ৰিপচন উৎপন্ন কৰে, প্ৰতিটো পেকেটৰ পৰীক্ষা আৰু ৰিপ্লে সুৰক্ষা প্ৰদান কৰে; বিকৃত বা ভুৱা নিয়ন্ত্ৰণ ফ্ৰেম এনক্ৰিপচন-মুক্ত কৰাৰ পৰ্যায়তেই প্ৰত্যাখ্যান কৰা হয়। `Debug` আউটপুটত সিক্ৰেটসমূহ ডি-চেন্সিটাইজ কৰা হয় আৰু মুক্ত কৰাৰ সময়ত শূন্য কৰি দিয়া হয়।

ডিস্কত লিখা পথৰ বিশ্লেষণ সমন্বয় ৰুট ডাইৰেক্টৰিৰ ফাইল ডেস্ক্ৰিপ্টৰক এংকৰ হিচাপে ব্যৱহাৰ কৰে: Linux ত `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)` ক প্ৰাধান্য দিয়া হয়, বাকী Unix ত পৰ্যায়ক্ৰমে `O_NOFOLLOW` পৰীক্ষা কৰা হয়, যাতে চিম্বলিক লিংকৰ জৰিয়তে পথৰ সীমা অতিক্ৰম কৰিব নোৱাৰে। পৰীক্ষা আৰু ইয়াৰ পিছত পথ অনুসৰি ফাইল খোলাৰ মাজত এতিয়াও সমান্তৰাল প্ৰতিস্থাপনৰ সময়-উইণ্ড’ থাকে; TOCTOU সম্পূৰ্ণৰূপে দূৰ কৰিবলৈ ডিস্কত লিখা-পঢ়াক সম্পূৰ্ণ fd-আধাৰিত অপাৰেচনলৈ সলনি কৰিব লাগিব, যিটো পৰৱৰ্তী পৰিৱৰ্তনৰ বিষয়।

## অৱস্থা কেছ

সমন্বয় ৰুট ডাইৰেক্টৰিৰ তলত থকা `.msync/` ত খণ্ড সূচী আৰু সমন্বয় বেছলাইন সংৰক্ষণ কৰা হয়, যাতে অপৰিৱৰ্তিত ফাইলসমূহ বাদ দিব পাৰি। অৱস্থা ফাইলৰ শেষত 16 বাইটৰ ভেৰিফিকেচন থাকে; লিখাৰ পিছত ইয়াক সমন্বয় কৰি ডিস্কত ফ্লাছ কৰা হয় আৰু পিতৃ ডাইৰেক্টৰি ৰিফ্ৰেছ কৰা হয়। বিদ্যুৎ বিচ্ছেদ বা কটা-ভঙা কেছ লোড কৰাৰ সময়ত পৰিত্যাগ কৰা হয় আৰু প্ৰথমবাৰৰ সমন্বয় অনুসৰি পুনৰ নিৰ্মাণ কৰা হয়।

একে ডাইৰেক্টৰিত একে সময়তে কেৱল এটা ৰাইট ছেছন অনুমোদিত: `.msync/state.lock` টো `File::try_lock` ৰ জৰিয়তে দখল কৰা হয়, দ্বিতীয় ৰাইটাৰে পোনপটীয়াকৈ ত্ৰুটি পায়। ড্ৰাই-ৰান মোডত এই ডাইৰেক্টৰিটো সৃষ্টি কৰা নহয়।

## পেৰামিটাৰ

### সাধাৰণ পেৰামিটাৰ

- `-a`, `--archive`: আৰ্কাইভ সমন্বয় প্ৰিছেট, সামঞ্জস্যতা মোড চিহ্ন, ডাইৰেক্টৰি ৰিকাৰ্ছন সক্ৰিয় কৰে।
- `-r`, `--recursive`: ডাইৰেক্টৰি ৰিকাৰ্ছিভভাৱে স্কেন কৰক (ডিফ’ল্টত সক্ৰিয়)।
- `-z`: `zstd` ট্ৰান্সমিছন কম্প্ৰেছন প্ৰিছেট সক্ৰিয় কৰক।
- `-v`, `--verbose`: ট্ৰান্সমিছন পৰিসংখ্যাৰ বিশদ আউটপুট দিয়ক।
- `-q`, `--quiet`: ত্ৰুটিৰ বাহিৰৰ আউটপুট দমন কৰক।
- `-P`, `--progress`: ট্ৰান্সমিছনৰ অগ্ৰগতি টেলিমেট্ৰি আউটপুট দিয়ক।
- `-n`, `--dry-run`: সমন্বয় পৰিকল্পনা ড্ৰাই-ৰান কৰক; ডিস্কত কোনো ফাইল লিখা বা মচা নহয়।
- `--stall-timeout <SECS>`: নিৰ্দিষ্ট ছেকেণ্ডৰ অধিক সময় কোনো ইনক্ৰিমেণ্টেল বাইট উপস্থিত নহ’লে বা ডিস্কত লিখা নহ’লে প্ৰক্ৰিয়া বন্ধ কৰক (ডিফ’ল্ট `60`, `0`-এ নিষ্ক্ৰিয় কৰে)।
- `--exclude <PATTERN>`: ৱাইল্ডকাৰ্ড পেটাৰ্ন অনুসৰি পথ বাদ দিয়ক, একাধিকবাৰ নিৰ্দেশ কৰিব পাৰি।
- `--subdir <PATH>`: সমন্বয়ৰ পৰিসৰ সাপেক্ষ উপডাইৰেক্টৰিৰ ভিতৰত সীমিত কৰক।
- `--no-gitignore`: `.gitignore` পঢ়া নহয়।
- `--ignore-file <PATH>`: কাষ্টম উপেক্ষা নিয়মৰ ফাইল নিৰ্দিষ্ট কৰক।
- `--delete`: প্ৰতিপক্ষলৈ মচাৰ অপাৰেচন সমন্বয় কৰক।
- `--conflict <POLICY>`: সংঘাত নিষ্পত্তি, `newest` (ডিফ’ল্ট) বা `keep-both` বাছনি কৰিব পাৰি।
- `--watch`: ফাইল ছিষ্টেমৰ পৰিৱৰ্তন নিৰন্তৰ নিৰীক্ষণ কৰি ইনক্ৰিমেণ্টেলভাৱে সমন্বয় কৰক।

### ট্ৰান্সমিছন আৰু সংযোগ

- `-p`, `--ssh-port <PORT>`: SSH সংযোগৰ প’ৰ্ট অতিক্ৰম কৰি নিৰ্দিষ্ট কৰক।
- `-i`, `--identity <KEY_PATH>`: SSH ব্যক্তিগত কী নিৰ্দিষ্ট কৰক, একাধিকবাৰ নিৰ্দেশ কৰিব পাৰি।
- `--remote-bin <BIN>`: দূৰৱৰ্তী প্ৰান্তত চলা `msync` ৰ পথ, ডিফ’ল্ট `msync`।
- `--strict-host-key <POLICY>`: SSH হোষ্ট কী নীতি, `accept-new` (ডিফ’ল্ট), `strict`, `insecure` বাছনি কৰিব পাৰি।
- `--tcp-only`: UDP নেটৱৰ্ক-পাঞ্চিং বাদ দিয়ক, SSH ৰ সমন্বয়ৰ জৰিয়তে [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) বহু-পথ TCP সংযোজন সক্ৰিয় কৰক।
- `--ports <N>`: সংযোজিত সমান্তৰাল UDP প’ৰ্টৰ সংখ্যা, পৰিসৰ `1..=8`, ডিফ’ল্ট `4`।
- `--tcp-conns <N>`: TCP ফেইলবেক বা `--tcp-only` ৰ অধীনত সমান্তৰাল TCP সংযোগৰ সংখ্যা, পৰিসৰ `1..=6`, ডিফ’ল্ট `3`, এটা যাদৃচ্ছিক শুনা প’ৰ্ট ভাগ কৰি লয়।
- `--workers <N>`: গণনা থ্ৰেডৰ সংখ্যা, `0` য়ে স্বয়ংক্ৰিয়ভাৱে বণ্টন কৰে।
- `--no-pin`: CPU কোৰ-অ্যাফিনিটি বন্ধ কৰক।
- `--cc <MODE>`：কনজেষ্টন কণ্ট্ৰোল মোড, বাছনি কৰিব পাৰি `highspeed`（ডিফল্ট）、`smooth`、`balanced`।
- `--compress <LEVEL>`：`zstd` লেভেল, বাছনি কৰিব পাৰি `auto`（ডিফল্ট）、`off`、`ultrafast`、`superfast`、`fastest`、`fast`、`balanced`、`strong`、`high`।

### প্ৰমাণীকৰণ আৰু আউটপুট

- `--secret <TEXT>`：প্ৰত্যক্ষ সংযোগ মোডৰ শেযাৰড কী।
- `--secret-ro`：কেৱল-পঢ়া অনুমতিৰে প্ৰমাণীকৰণ।
- `--secret-file <PATH>`：ফাইলৰ পৰা শেযাৰড কী পঢ়া।
- `--insecure-dev-secret`：ভিত্তিগত ডেভেলপমেণ্ট কী অনুমোদন কৰা, কেৱল স্থানীয় পৰীক্ষাৰ বাবে।
- `--json`：JSON ৰূপত ট্ৰেন্সমিচন টেলিমেট্ৰি আউটপুট কৰা।
- `-V`, `--version`：সংস্কৰণৰ তথ্য দেখুওৱা।

### উপ-কমাণ্ড

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`：ডাইৰেক্টৰী লিছেন কৰা; `--once`-ৰ অৰ্থ `--max-sessions 1`-ৰ সমতুল্য।
- `push <SRC> <PEER> [REMOTE_SUBDIR]`：ডাইৰেক্টৰী বা এক ফাইল পুশ কৰা।
- `pull <PEER> <DST> [REMOTE_SUBDIR]`：স্থানীয় ডাইৰেক্টৰীলৈ পুল কৰা।
- `sync <LOCAL_DIR> <PEER>`：দ্বিমুখী সিংক কৰা।
- `probe`：স্থানীয় NAT আৰু ইণ্টাৰফেছ প্ৰ'ফাইল আউটপুট কৰা, `--json`-ৰ সৈতে ব্যৱহাৰ কৰিব পাৰি।

## কাৰ্যক্ষমতা মূল্যায়নৰ বিৱৰণ

${ ./bench/pairwise.md }

${ ./bench/local.md }

> একক-মেচিন Criterion মাইক্ৰ'বেঞ্চমাৰ্ক（macOS arm64）：64 MiB মিশ্ৰিত লোডৰ এক-পৰা FastCDC + BLAKE3 প্ৰায় 966 MiB/s; ১ লাখটা ফ্লেট ইণ্ডেক্স ইনছাৰ্ট প্ৰায় 21.1 ms（4.7 M টা/s)।

${ ./bench/detail.md }
