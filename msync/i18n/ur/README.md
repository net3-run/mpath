# کثیر مساری اضافاتی فائل ہم آہنگی

`msync` اعلیٰ تاخیر، اتفاقی پیکیج نقصان اور کراس نیٹ ورک ڈائریکٹری تقسیم کے لیے اضافاتی ہم آہنگی کا کمانڈ لائن ٹول ہے، جسے انبڈڈ لائبریری کے طور پر بھی استعمال کیا جا سکتا ہے۔

یہ [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) کے ذریعے کنٹرول چینل قائم کرتا ہے اور ریموٹ پر خودکار طور پر رسیور شروع کرتا ہے، پھر ڈوئل اسٹیک پبلک نیٹ اور اوورلے نیٹ کے چار چینلوں پر بیک وقت ٹنلنگ کے ذریعے ٹرانسفر کرتا ہے؛ ٹنلنگ ناکام ہونے پر [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) کے ملٹی ٹکسی TCP ایگریگیشن پر واپس آتا ہے اور DPLPMTUD کے ذریعے پاتھ MTU کی موافقت سے جانچ کرتا ہے۔

ڈیٹا پلیین میں FastCDC موادی بلاکنگ، رینج سمٹری موازنہ، زیرو RTT اضافاتی براہِ راست پش اور زیرو کاپی `Bytes` فریم اسٹریم استعمال ہوتے ہیں، حقیقی لائن اسپڈ کے مطابق `zstd` کو شفاف طور پر فعال کیا جاتا ہے۔ ڈائریکٹری انڈیکس فلیٹ سورت شدہ جدول اور پریفکس سمٹری پر مشتمل ہے؛ بڑی فائلوں کی بلاکنگ، BLAKE3 روٹ ہیش اور بلاک سمٹری سبھی ایک ہی ڈسک ریڈ میں مکمل ہوتے ہیں۔

## کارکردگی کا موازنہ

${ ./bench/overview.md }

## انسٹالیشن

کلائنٹ اور ریموٹ رسیور دونوں پر `msync` انسٹال ہونا ضروری ہے۔ ریموٹ پر انسٹال نہ ہونے کی صورت میں کمانڈ لائن ایکزٹ کوڈ `127` اور انسٹالیشن کی ہدایات واپس کرتی ہے:

```bash
cargo install msync
```

اگر اسے صرف ایسنگنوس اضافاتی ہم آہنگی لائبریری کے طور پر ضم کیا جائے تو `Cargo.toml` میں ڈیفالٹ `cli` فیچر غیر فعال کیا جا سکتا ہے (`default-features = false`)۔

## استعمال

پوزیشنل پیرامیٹرز کا نحی عام ڈائریکٹری ہم آہنگی ٹولز جیسا ہے۔ پہلی بار SSH کے ذریعے کنٹرول چینل قائم ہونے کے بعد ٹنلنگ اور بیک وقت ٹرانسفر خودکار طور پر مکمل ہوتے ہیں:

```bash
# مقامی ڈائریکٹری کو ریموٹ پر پش کریں
msync -avz ./src user@host:/srv/assets

# اضافاتی منصوبے کا پیش منظر دیکھیں اور لاگس و تھری فائلوں کو خارج کریں
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# ریموٹ سے مقامی ڈائریکٹری میں پُل کریں
msync -avz user@host:/srv/assets ./dst
```

ڈائریکٹ کنیکٹ موڈ میں ریموٹ متعدد UDP پورٹس پر سننے کے لیے تیار رہتا ہے؛ کلائنٹ کو صرف ایک انٹری ایڈریس درکار ہوتا ہے اور ہینڈشیک مرحلے میں خودکار طور پر تمام پورٹس تک پھیلاؤ ہوتا ہے:

```bash
# ریموٹ سننے والا؛ :0 سے سسٹم پورٹ مختص کرتا ہے اور سیشنز کے درمیان مستقل رکھتا ہے
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# پش، پُل یا دو طرفہ ہم آہنگی کریں
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# مقامی NAT کی قسم اور ڈوئل اسٹک/اوورلے نیٹ کے امیدوار ایڈریس تلاش کریں
msync probe
msync probe --json
```

### انبڈڈ لائبریری

```rust
//! سنگل تھریڈ `hio` رن ٹائم میں `StandaloneSecretAuth`، `bind_listener`، `serve_conn` اور `run_pull` کے ذریعے مقامی لوپ بیک پُل ہم آہنگی کا مظاہرہ۔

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

## حفاظت

ڈائریکٹ UDP/TCP موڈ میں اشتراکی کلید لازماً فراہم کرنی ہوگی (`--secret` یا `--secret-file`)؛ موجود نہ ہونے پر فوراً ایرر کے ساتھ بند ہو جاتا ہے اور بلٹ اِن ڈیفالٹ پر واپسی نہیں ہوتی۔ صرف مقامی ٹیسٹنگ کے لیے `--insecure-dev-secret` استعمال کیا جا سکتا ہے۔ اگر لائبریری کال میں `SyncConfig::session_key` سیٹ نہ ہو تو انتباہ آئے گا اور عوامی ڈویلپمنٹ کلید استعمال ہوگی؛ پروڈکشن میں اسے صراحتاً پاس کرنا لازمی ہے۔

ڈیٹا پلیین کو سیشن کلید سے اخذ کردہ سمتی AES-256-GCM انکرپشن سے محفوظ رکھا جاتا ہے، ہر پیکیج کی تصدیق اور ری پلے سے حفاظت کی جاتی ہے؛ تبدیل شدہ یا جعلی کنٹرول فریم کو ڈیکرپشن مرحلے میں ہی مسترد کر دیا جاتا ہے۔ کلید `Debug` آؤٹ پٹ میں سنسٹائز کی جاتی ہے اور ریلیز پر صفر کر دی جاتی ہے۔

ڈسک پر پاتھ کی تشریح ہم آہنگی روٹ ڈائریکٹری کے فائل ڈسکریپٹر کو حوالہ بناتی ہے: Linux ترجیحًا `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)` استعمال کرتا ہے، جبکہ دیگر Unix سسٹمز مرحلہ وار `O_NOFOLLOW` کے ذریعے تصدیق کرتے ہیں تاکہ سِمبولک لنکس کے ذریعے باہر نکلنے کو روکا جا سکے۔ تصدیق اور بعد میں پاتھ کے مطابق فائل کھولنے کے درمیان اب بھی بیک وقت تبدیلی کا وقفہ موجود ہے؛ TOCTOU کو مکمل طور پر ختم کرنے کے لیے ڈسک رائٹ اور ریڈ کو مکمل fd ریلیٹو آپریشنز میں تبدیل کرنا ضروری ہے، جو مستقبل کی ترمیم کا مرحلہ ہے۔

## اسٹیٹ کیش

ہم آہنگی روٹ ڈائریکٹری میں `.msync/` بلاک انڈیکس اور ہم آہنگی بیس لائن محفوظ کرتا ہے تاکہ غیر تبدیل شدہ فائلوں کو چھوڑا جا سکے۔ اسٹیٹ فائل کے آخر میں 16 بائٹ چیک سم ہوتا ہے؛ تحریر کے بعد فائل کو ڈسک پر فلش کیا جاتا ہے اور پیرنٹ ڈائریکٹری ریفریش ہوتی ہے؛ بجلی منقطع ہونے یا فائل کٹ جانے پر کیش لوڈ پر خارج کر دیا جاتا ہے اور پہلی ہم آہنگی کے مطابق دوبارہ بنایا جاتا ہے۔

ایک ہی ڈائریکٹری میں بیک وقت صرف ایک رائٹ سیشن کی اجازت ہے: `.msync/state.lock` کو `File::try_lock` سے قبضہ کیا جاتا ہے، دوسرا رائٹر فوراً ایرر دیتا ہے۔ ڈرائِ موڈ میں یہ ڈائریکٹری بنائی نہیں جاتی۔

## پیرامیٹرز

### عمومی پیرامیٹرز

- `-a`, `--archive`: آرکائیو ہم آہنگی کا پیشگی سیٹ، کمپٹیبلٹی موڈ مارکر، ڈائریکٹری ریکورشن فعال کرتا ہے۔
- `-r`, `--recursive`: ڈائریکٹری کو ریکورس طریقے سے اسکین کریں (ڈیفالٹ: فعال)۔
- `-z`: `zstd` ٹرانسفر کمپریشن پیشگی سیٹ فعال کریں۔
- `-v`, `--verbose`: ٹرانسفر کے تفصیلی اعدادوشمار آؤٹ پٹ کریں۔
- `-q`, `--quiet`: غیر ایرر آؤٹ پٹ دبا دیں۔
- `-P`, `--progress`: ٹرانسفر کی پیش رفت کی ٹیلی میٹری آؤٹ پٹ کریں۔
- `-n`, `--dry-run`: ہم آہنگی منصوبے کی مشق کریں، ڈسک پر کوئی فائل نہ لکھیں اور نہ حذف کریں۔
- `--stall-timeout <SECS>`: اگر مقررہ سیکنڈز تک کوئی اضافاتی بائٹس نہ ملیں یا ڈسک پر تحریر نہ ہو تو عملیات منسوخ کر دیں (ڈیفالٹ `60`، `0` سے غیر فعال)۔
- `--exclude <PATTERN>`: وائلڈ کارڈ پیٹرن کے مطابق پاتھز خارج کریں، کئی بار مقرر کیا جا سکتا ہے۔
- `--subdir <PATH>`: ہم آہنگی کا دائرہ نسبتی سب ڈائریکٹری تک محدود کریں۔
- `--no-gitignore`: `.gitignore` نہ پڑھیں۔
- `--ignore-file <PATH>`: اپنی مرضی کی نظراندازی قواعد کی فائل مقرر کریں۔
- `--delete`: ریموٹ سائیڈ پر ڈیلیشن آپریشنز بھی ہم آہنگ کریں۔
- `--conflict <POLICY>`: تصادم کا فیصلہ، اختیارات `newest` (ڈیفالٹ) یا `keep-both`۔
- `--watch`: فائل سسٹم کی تبدیلیوں کو مسلسل مانیٹر کریں اور اضافاتی ہم آہنگی کریں۔

### ٹرانسفر اور کنیکشن

- `-p`, `--ssh-port <PORT>`: SSH کنیکشن پورٹ اوور رائٹ کریں۔
- `-i`, `--identity <KEY_PATH>`: SSH پرائیویٹ کی مقرر کریں، کئی بار مقرر کیا جا سکتا ہے۔
- `--remote-bin <BIN>`: ریموٹ پر چلنے والے `msync` کا پاتھ، ڈیفالٹ `msync`۔
- `--strict-host-key <POLICY>`: SSH ہوسٹ کی پالیسی، اختیارات `accept-new` (ڈیفالٹ)، `strict`، `insecure`۔
- `--tcp-only`: UDP ٹنلنگ چھوڑیں اور SSH کے ذریعے [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ملٹی ٹکسی TCP ایگریگیشن فعال کریں۔
- `--ports <N>`: ایگریگیشن کے بیک وقت UDP پورٹس کی تعداد، حد `1..=8`، ڈیفالٹ `4`۔
- `--tcp-conns <N>`: TCP فیل بیک یا `--tcp-only` کے تحت بیک وقت TCP کنیکشنز کی تعداد، حد `1..=6`، ڈیفالٹ `3`، سب ایک بے ترتیب لسننگ پورٹ استعمال کرتے ہیں۔
- `--workers <N>`: کمپیوٹیشن تھریڈز کی تعداد، `0` سے خودکار تخصیص۔
- `--no-pin`: CPU کور افینٹی غیر فعال کریں۔
- `--cc <MODE>`：زچکنگ کنٹرول کا موڈ؛ دستیاب: `highspeed` (ڈیفالٹ)، `smooth`، `balanced`۔
- `--compress <LEVEL>`：`zstd` کی سطح؛ دستیاب: `auto` (ڈیفالٹ)، `off`، `ultrafast`، `superfast`، `fastest`، `fast`، `balanced`، `strong`، `high`۔

### تصدیق اور آؤٹ پٹ

- `--secret <TEXT>`：براہِ راست کنکشن موڈ کے لیے مشترکہ کلید۔
- `--secret-ro`：صرف پڑھنے کی اجازت سے تصدیق۔
- `--secret-file <PATH>`：فائل سے مشترکہ کلید پڑھیں۔
- `--insecure-dev-secret`：اندرونی ڈیولپمنٹ کلید کی اجازت؛ صرف مقامی ٹیسٹنگ کے لیے۔
- `--json`：ٹرانسمیشن ٹیلی میٹری کو JSON فارمیٹ میں آؤٹ پٹ کریں۔
- `-V`، `--version`：ورژن کی معلومات دکھائیں۔

### سب کمانڈز

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`：ڈائریکٹری پر لسن کریں؛ `--once` کا مطلب `--max-sessions 1` کے برابر ہے۔
- `push <SRC> <PEER> [REMOTE_SUBDIR]`：ڈائریکٹری یا ایک فائل پش کریں۔
- `pull <PEER> <DST> [REMOTE_SUBDIR]`：مقامی ڈائریکٹری میں پُل کریں۔
- `sync <LOCAL_DIR> <PEER>`：دو طرفہ سنکرائزیشن۔
- `probe`：مقامی NAT اور انٹرفیس پروفائل آؤٹ پٹ کریں؛ `--json` کے ساتھ بھی استعمال ہو سکتا ہے۔

## کارکردگی کے جائزے کی تفصیلات

${ ./bench/pairwise.md }

${ ./bench/local.md }

> سنگل مشین پر Criterion مائیکرو بینچمارک (macOS arm64): 64 MiB مکسڈ لوڈ میں ایک پَس FastCDC + BLAKE3 تقریباً 966 MiB/s؛ 100,000 فلیٹ انڈیکس انٹریز کی داخلہ تقریباً 21.1 ms (4.7 M انٹریز/سیکنڈ)۔

${ ./bench/detail.md }
