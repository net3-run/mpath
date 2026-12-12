# মাল্টিপ্যাথ ইনক্রিমেন্টাল ফাইল সিঙ্ক

`msync` উচ্চ লেটেন্সি, র‍্যান্ডম প্যাকট লস এবং ক্রস-নেটওয়ার্ক ডিরেক্টরি বিতরণের জন্য ইনক্রিমেন্টাল সিঙ্ক কমান্ড-লাইন টুল, একই সাথে এমবেড্ডেড লাইব্রেরি হিসেবেও ব্যবহারযোগ্য।

এটি [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh)-এর মাধ্যমে কন্ট্রোল চ্যানেল স্থাপন করে এবং রিমোট প্রান্তে রিসিভার স্বয়ংক্রিয়ভাবে চালু করে; ডুয়াল-স্ট্যাক পাবলিক নেট ও ওভারলে নেটের চারটি চ্যানেলে সমান্তরাল NAT হোলপাঞ্চিং ট্রান্সফার চলে; হোলপাঞ্চিং ব্যর্থ হলে [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) মাল্টিপল TCP অ্যাগ্রিগেশনে ফলব্যাক করে এবং DPLPMTUD দ্বারা প্যাথ MTU অ্যাডাপটিভলি ডিটেক্ট করে।

ডেটা প্লেনে FastCDC কনটেন্ট-বেজড চাঙ্কিং, রেঞ্জ ডিজাসটে কম্পারিজন, জিরো RTT ইনক্রিমেন্টাল ডাইরেক্ট পুশ এবং জিরো-কপি `Bytes` ফ্রেম স্ট্রিম ব্যবহৃত হয়; রিয়েল লাইন-স্পিড অনুযায়ী অ্যাডাপটিভ `zstd` পাস-থ্রু চালু থাকে। ডিরেক্টরি ইনডেক্স হলো ফ্ল্যাট সর্টড টেবল সাথে প্রিফিক্স ডিজাসটে; বড় ফাইলের চাঙ্কিং, BLAKE3 রুট হ্যাশ এবং চাঙ্ক ডিজাসটে সব একই ডিস্ক-রিড পাসে সম্পন্ন হয়।

## পারফরম্যান্স তুলনা

${ ./bench/overview.md }

## ইনস্টলেশন

ক্লায়েন্ট এবং রিমোট রিসিভার উভয়েতেই `msync` ইনস্টল করা আবশ্যক। রিমটে ইনস্টল না থাকলে কমান্ড-লাইন exit code `127` এবং ইনস্টলেশন নির্দেশনা রিটার্ন করে:

```bash
cargo install msync
```

শুধু অ্যাসিনক্রোনাস ইনক্রিমেন্টাল সিঙ্ক লাইব্রেরি হিসেবে ইন্টিগ্রেট করার ক্ষেত্রে `Cargo.toml`-এ ডিফল্ট `cli` ফিচার বন্ধ করা যায় (`default-features = false`)।

## ব্যবহার

পজিশনাল আর্গুমেন্ট সিনট্যাক্স সাধারণ ডিরেক্টরি সিঙ্ক টুলের সাথে সামঞ্জস্যপূর্ণ। প্রথমবার SSH-এর মাধ্যমে কন্ট্রোল চ্যানেল স্থাপনের পর স্বয়ংক্রিয়ভাবে NATহোলপাঞ্চিং ও সমান্তরাল ট্রান্সফার সম্পন্ন হয়:

```bash
# লোকাল ডিরেক্টরি রিমটে পুশ
msync -avz ./src user@host:/srv/assets

# ইনক্রিমেন্টাল প্ল্যান প্রিভিউ এবং লগ ও টেম্পোরারি ফাইল এক্সক্লুড
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# রিমোট থেকে লোকাল ডিরেক্টরিতে পুল
msync -avz user@host:/srv/assets ./dst
```

ডাইরেক্ট-কানেকশন মোডে রিমটে মাল্টি-পোর্ট UDP লিসেন করা হয়, ক্লায়েন্টকে শুধু একটি এন্ট্রি-পয়েন্ট ঠিকানা দরকার; হ্যান্ডশেক স্টেজে স্বয়ংক্রিয়ভাবে সব পোর্টে সম্প্রসারিত হয়:

```bash
# রিমোট লিসেনিং; `:0` সিস্টেম দ্বারা পোর্ট অ্যালোকেট এবং সেশনের মধ্যে ফিক্সড থাকে
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# পুশ, পুল বা দুই-দিকে সিঙ্ক
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# লোকাল NAT টাইপ এবং ডুয়াল-স্ট্যাক/ওভারলে নেট ক্যান্ডিডেট ঠিকানা ডিটেক্ট
msync probe
msync probe --json
```

### এমবেড্ডেড লাইব্রেরি

```rust
//! সিঙ্গেল-থ্রেশড `hio` রানটাইমে `StandaloneSecretAuth`, `bind_listener`, `serve_conn` এবং `run_pull` ব্যবহার করে লোকাল লুপব্যাক পুল সিঙ্কের ডেমো।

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

## নিরাপত্তা

ডাইরেক্ট UDP/TCP মোডে শেয়ার্ড সিক্রিট (`--secret` অথবা `--secret-file`) প্রদান বাধ্যতামূলক; অনুপস্থিত থাকলে সরাসরি এরর ও exit হয়, বিল্ট-ইন ডিফল্টে আর ফলব্যাক করা হয় না। শুধুমাত্র লোকাল টেস্টের জন্য `--insecure-dev-secret` ব্যবহারযোগ্য। লাইব্রেরি কলে `SyncConfig::session_key` সেট না থাকলে ওয়ার্নিং দেওয়া হয় এবং পাবলিক ডেভ সিক্রিট ব্যবহৃত হয়; প্রোডাকশন পরিবেশে এক্সপ্লিসিটলি পাস করা আবশ্যক।

ডেটা প্লেন সেশন সিক্রিট থেকে ডিরেকশনাল AES-256-GCM এনক্রিপশন ডারাইভ করে; প্যাকট-লেভেল ভ্যালিডেশন এবং রিপ্লে প্রোটেকশন থাকে। ট্যাম্পারড বা ফরজড কন্ট্রোল ফ্রেম ডিক্রিপশন স্টেজেই রিজোক্ট হয়। সিক্রিট `Debug` আউটপুটে মাস্ক করা থাকে, রিলিজের সময় জিরো করা হয়।

ডিস্ক-রাইথ প্যাথ রেজোলিউশন সিঙ্ক রুট ডিরেক্টরির ফাইল ডেস্ক্রিপ্টরকে অ্যাংকর হিসেবে ধরে: Linux-এ প্রাধান্যে `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`, বাকি Unix-এ লেভেল-বাই-লেভেল `O_NOFOLLOW` ভ্যালিডেশন, সিম্বলিক লিংক এস্কেপ প্রতিরোধ করে। ভ্যালিডেশন এবং পরবর্তী প্যাথ-বেজড ওপেনের মধ্যে কনকারেন্ট রিপ্লেসমেন্ট উইন্ডো থাকে; TOCTOU সম্পূর্ণরূপে দূর করতে ডিস্ক-রাইথ রিড-রাইটকে পূর্ণাঙ্গ fd-রিলেটিভ অপারেশনে রূপান্তর করতে হবে, যা ভবিষ্যত রিফ্যাক্টরিং আইটেম।

## স্টেট ক্যাশ

সিঙ্ক রুট ডিরেক্টরির নিচে `.msync/` চাঙ্ক ইনডেক্স এবং সিঙ্ক বাজলাইন সংরক্ষণ করে, যা অপরিবর্তিত ফাইল স্কিপ করতে ব্যবহৃত হয়। স্টেট ফাইলে 16 বাইট চেকসাম টেল আছে; রাইটের পর ডিস্কে ফ্লাশ এবং প্যারেন্ট ডিরেক্টরি রিফ্রেশ করা হয়। পাওয়ার লস বা ট্রাংকেটেড ক্যাশ লোডের সময় ডিসকার্ড হয়, প্রথম সিঙ্কের মতো পুনর্গঠিত হয়।

একই ডিরেক্টরিতে একই সময়ে শুধুমাত্র একটি রাইটিং সেশন অনুমোদিত: `.msync/state.lock` `File::try_lock` দ্বারা অ্যাকোয়ার্ড হয়, দ্বিতীয় রাইটার সরাসরি এরর দেয়। ড্রাই-রান মোডে এই ডিরেক্টরি তৈরি করা হয় না।

## প্যারামিটার

### সাধারণ প্যারামিটার

- `-a`, `--archive`: আর্কাইভ সিঙ্ক প্রিসেট, কম্প্যাটিবিলিটি মোড মার্কার, ডিরেক্টরি রিকার্সশন চালু।
- `-r`, `--recursive`: ডিরেক্টরি রিকার্সিভ স্ক্যান (ডিফল্টভাবে চালু)।
- `-z`: `zstd` ট্রান্সফার কমপ্রেশন প্রিসেট চালু।
- `-v`, `--verbose`: ট্রান্সফার পরিসংখ্যান বিস্তারিত আউটপুট।
- `-q`, `--quiet`: এররের বাইরের আউটপুট দমন।
- `-P`, `--progress`: ট্রান্সফার প্রগ্রেস টেলিমেট্রি আউটপুট।
- `-n`, `--dry-run`: সিঙ্ক প্ল্যান ড্রাই-রান, ডিস্ক ফাইলে রাইট বা ডিলিট করা হয় না।
- `--stall-timeout <SECS>`: নির্ধারিত সেকেন্ডে ইনক্রিমেন্টাল বাইট পৌঁছানো বা ডিস্কে রাইট না হলে সিঙ্ক বাতিল (ডিফল্ট `60`, `0` ডিসেবল)।
- `--exclude <PATTERN>`: ওয়াইল্ডকার্ড প্যাটার্ন অনুযায়ী প্যাথ এক্সক্লুড, বারবার নির্দিষ্ট করা যায়।
- `--subdir <PATH>`: সিঙ্ক স্কোপকে রিলেটিভ সাবডিরেক্টরিতে সীমাবদ্ধ করা।
- `--no-gitignore`: `.gitignore` পড়া হয় না।
- `--ignore-file <PATH>`: কাস্টম ইগনোর রুল ফাইল নির্দিষ্ট করা।
- `--delete`: ডিলিট অপারেশন পিয়ারে সিঙ্ক করা।
- `--conflict <POLICY>`: কনফ্লিক্ট রিসলিউশন, বিকল্প `newest` (ডিফল্ট) অথবা `keep-both`।
- `--watch`: ফাইল সিস্টেম পরিবর্তন ধারাবাহিকভাবে মনিটর করে ইনক্রিমেন্টাল সিঙ্ক।

### ট্রান্সফার ও কানেকশন

- `-p`, `--ssh-port <PORT>`: SSH কানেকশন পোর্ট ওভাররাইড।
- `-i`, `--identity <KEY_PATH>`: SSH প্রাইভেট কী নির্দিষ্ট, বারবার নির্দিষ্ট করা যায়।
- `--remote-bin <BIN>`: রিমটে চালিত `msync`-এর প্যাথ, ডিফল্ট `msync`।
- `--strict-host-key <POLICY>`: SSH হোস্ট কী পলিসি, বিকল্প `accept-new` (ডিফল্ট), `strict`, `insecure`।
- `--tcp-only`: UDP হোলপাঞ্চিং স্কিপ, SSH কোঅর্ডিনেশনে [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) মাল্টিপল TCP অ্যাগ্রিগেশন চালু।
- `--ports <N>`: অ্যাগ্রিগেটেড কনকারেন্ট UDP পোর্ট সংখ্যা, রেঞ্জ `1..=8`, ডিফল্ট `4`।
- `--tcp-conns <N>`: TCP ফলব্যাক বা `--tcp-only`-এর ক্ষেত্রে কনকারেন্ট TCP কানেকশন সংখ্যা, রেঞ্জ `1..=6`, ডিফল্ট `3`, একটি র‍্যান্ডম লিসেন পোর্ট শেয়ার্ড।
- `--workers <N>`: কম্পিউট থ্রেড সংখ্যা, `0` অটো-অ্যাসাইন।
- `--no-pin`: CPU বাইন্ডিং অ্যাফিনিটি বন্ধ।
- `--cc <MODE>`: কনজেশন কন্ট্রোল মোড; উপলব্ধ `highspeed` (ডিফল্ট), `smooth`, `balanced`।
- `--compress <LEVEL>`: `zstd` লেভেল; উপলব্ধ `auto` (ডিফল্ট), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`।

### প্রমাণীকরণ ও আউটপুট

- `--secret <TEXT>`: সরাসরি সংযোগ মোডের শেয়ারড সিক্রেট।
- `--secret-ro`: রিড-অনলি পারমিশনে প্রমাণীকরণ।
- `--secret-file <PATH>`: ফাইল থেকে শেয়ারড সিক্রেট পড়া হয়।
- `--insecure-dev-secret`: অন্তর্নির্ভিত ডেভ সিক্রেট অনুমোদন; শুধুমাত্র স্থানীয় পরীক্ষার জন্য।
- `--json`: ট্রান্সমিশন টেলিমেট্রি JSON ফরম্যাটে আউটপুট।
- `-V`, `--version`: ভার্সন তথ্য দেখায়।

### সাবকমান্ড

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: ডিরেক্টরিতে লিসেন; `--once` মানে `--max-sessions 1`-এর সমতুল্য।
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: ডিরেক্টরি বা একক ফাইল পুশ।
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: স্থানীয় ডিরেক্টরিতে পুল।
- `sync <LOCAL_DIR> <PEER>`: দ্বিমুখী সিঙ্ক।
- `probe`: স্থানীয় NAT ও ইন্টারফেস প্রোফাইল আউটপুট; `--json`-এর সাথে ব্যবহার করা যায়।

## পারফরম্যান্স বেনช์মার্ক বিস্তারিত

${ ./bench/pairwise.md }

${ ./bench/local.md }

> একক মেশিন Criterion মাইক্রো-বেনช์মার্ক (macOS arm64): 64 MiB মিশ্র লোড একবারের FastCDC + BLAKE3 প্রায় 966 MiB/s; ১ লাখ ফ্ল্যাট ইনডেক্স ইনসার্ট প্রায় 21.1 ms (4.7 M/সে)।

${ ./bench/detail.md }
