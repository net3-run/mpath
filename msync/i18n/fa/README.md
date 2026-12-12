# همگام‌سازی افزایشی فایل‌ها از چند مسیر

`msync` یک ابزار خط فرمان برای همگام‌سازی افزایشی است که برای تأخیر بالا، از دست رفتن تصادفی بسته‌ها و توزیع دایرکتوری‌ها در شبکه‌های مختلف طراحی شده و می‌تواند به‌عنوان یک کتابخانهٔ تعبیه‌شده نیز استفاده شود.

این ابزار از طریق [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) یک کانال کنترلی ایجاد می‌کند و گیرنده را به‌طور خودکار در سمت راه‌دور راه‌اندازی می‌کند؛ سپس از طریق چهار کانال (دو پشتهٔ عمومی و شبکهٔ پوششی) به‌صورت هم‌زمان برای ایجاد تونل (hole-punching) اقدام می‌کند. در صورت شکست تونل‌سازی، به [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) برای تجمیع چندگانهٔ TCP بازمی‌گردد و با استفاده از DPLPMTUD، MTU مسیر را به‌صورت تطبیقی کشف می‌کند.

لایهٔ داده از FastCDC برای تقسیم محتوا به بلوک، مقایسهٔ خلاصهٔ محدوده، انتقال مستقیم افزایشی با RTT صفر و جریان فریم‌های `Bytes` بدون کپی استفاده می‌کند و با سرعت واقعی خط، انتقال شفاف `zstd` را به‌صورت تطبیقی تنظیم می‌کند. نمایهٔ دایرکتوری از یک جدول مرتب‌شدهٔ تخت به‌همراه خلاصهٔ پیشوند تشکیل شده است؛ تقسیم فایل‌های بزرگ به بلوک، هش ریشهٔ BLAKE3 و خلاصهٔ بلوک‌ها همگی در یک بار خواندن از دیسک انجام می‌شود.

## مقایسهٔ عملکرد

${ ./bench/overview.md }

## نصب

هم کلاینت و هم گیرندهٔ راه‌دور باید `msync` را نصب کرده باشند. اگر در سمت راه‌دور نصب نشده باشد، خط فرمان کد خروجی `127` و پیام راهنمای نصب را بازگرداند:

```bash
cargo install msync
```

اگر فقط به‌عنوان یک کتابخانهٔ همگام‌سازی افزایشی غیرهمزمان یکپارچه شود، می‌توان در `Cargo.toml` ویژگی پیش‌فرض `cli` را غیرفعال کرد (`default-features = false`).

## استفاده

سینتکس پارامترهای موقعیتی با ابزارهای متداول همگام‌سازی دایرکتوری یکسان است. پس از ایجاد کانال کنترلی از طریق SSH، تونل‌سازی و انتقال هم‌زمان به‌طور خودکار انجام می‌شود:

```bash
# ارسال دایرکتوری محلی به سمت راه‌دور
msync -avz ./src user@host:/srv/assets

# پیش‌نمایش برنامهٔ افزایشی و کنار گذاشتن فایل‌های لاگ و موقت
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# دریافت از سمت راه‌دور به دایرکتوری محلی
msync -avz user@host:/srv/assets ./dst
```

در حالت اتصال مستقیم، سمت راه‌دور چندین پورت UDP را گوش می‌دهد و کلاینت فقط به یک آدرس ورودی نیاز دارد؛ در مرحلهٔ دست‌زدن، به‌طور خودکار به تمام پورت‌ها گسترش می‌یابد:

```bash
# گوش‌دادن در سمت راه‌دور؛ :0 توسط سیستم پورتی را تخصیص می‌دهد و آن را در نشست‌های متوالی ثابت نگه می‌دارد
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# ارسال، دریافت یا همگام‌سازی دوطرفه
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# کشف نوع NAT محلی و آدرس‌های نامزد دوطبقاتی/شبکهٔ پوششی
msync probe
msync probe --json
```

### کتابخانهٔ تعبیه‌شده

```rust
//! نمونه‌ای از انجام همگام‌سازی دریافتی حلقه‌ای محلی در یک زمان‌رسان `hio` تک‌رشته‌ای با استفاده از `StandaloneSecretAuth`، `bind_listener`، `serve_conn` و `run_pull`.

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

## امنیت

حالت‌های UDP/TCP اتصال مستقیم حتماً باید کلید اشتراکی (`--secret` یا `--secret-file`) ارائه دهند؛ در صورت فقدان، مستقیماً با خطا متوقف می‌شوند و دیگر به مقدار پیش‌فرض داخلی بازمی‌گردند. فقط برای آزمایش‌های محلی می‌توان از `--insecure-dev-secret` استفاده کرد. اگر فراخوانی کتابخانه `SyncConfig::session_key` را تنظیم نکند، هشدار صادر می‌شود و کلید توسعهٔ عمومی استفاده خواهد شد؛ در محیط‌های تولید باید به‌صراحت ارائه شود.

لایهٔ داده با استفاده از کلید نشست، رمزگذاری جهت‌دار AES-256-GCM را به‌دست می‌آورد؛ هر بسته به‌صورت جداگانه بررسی و از تکرار آن جلوگیری می‌شود. فریم‌های کنترلی دست‌کاری‌شده یا جعلی در مرحلهٔ رمزگشایی رد می‌شوند. کلیدها در خروجی `Debug` ماسکه می‌شوند و پس از آزادسازی صفر می‌شوند.

تجزیهٔ مسیر ذخیره‌سازی روی دیسک، از دسکتیپتور فایل دایرکتوری ریشهٔ همگام‌سازی به‌عنوان نقطهٔ مرجع استفاده می‌کند: در Linux ابتدا `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)` ترجیح داده می‌شود و در سایر سیستم‌های Unix، با `O_NOFOLLOW` در هر سطح بررسی انجام می‌شود تا از فرار از طریق لینک‌های نمادین جلوگیری شود. بااین‌حال، همچنان میان انجام بررسی و بازکردن فایل بر اساس مسیر، یک بازهٔ هم‌زمانی برای جایگزینی وجود دارد. برای حذف کامل مشکل TOCTOU، باید عملیات خواندن و نوشتن روی دیسک به‌طور کامل به عملیات نسبی با fd تبدیل شوند؛ این مورد یک بهبود در آینده است.

## کش وضعیت

پوشهٔ `.msync/` واقع در دایرکتوری ریشهٔ همگام‌سازی، نمایهٔ بلوک‌ها و خط پایهٔ همگام‌سازی را ذخیره می‌کند تا فایل‌های تغییرنکرده نادیده گرفته شوند. فایل‌های وضعیت دارای یک دم 16 بایتی هستند؛ پس از نوشتن، روی دیسک همگام‌سازی و دایرکتوری پدر به‌روزرسانی می‌شود. کش‌های آسیب‌دیده یا ناقص در هنگام بارگذاری دور انداخته می‌شوند و وضعیت از نو، مطابق با اولین همگام‌سازی ساخته می‌شود.

در یک دایرکتوری، فقط یک نشست نوشتن مجاز است: `.msync/state.lock` با `File::try_lock` به‌صورت رقابتی قفل می‌شود و نویسندهٔ دوم بلافاصله با خطا مواجه می‌شود. حالت شبیه‌سازی این پوشه را ایجاد نمی‌کند.

## پارامترها

### پارامترهای عمومی

- `-a`, `--archive`: تنظیم پیش‌فرض همگام‌سازی آرشیوی؛ نشانگر سازگاری که بازگشت به دایرکتوری‌ها را فعال می‌کند.
- `-r`, `--recursive`: اسکن بازگشتی دایرکتوری‌ها (به‌صورت پیش‌فرض فعال است).
- `-z`: فعال‌سازی تنظیم پیش‌فرض فشرده‌سازی انتقال `zstd`.
- `-v`, `--verbose`: نمایش جزئیات آماری انتقال.
- `-q`, `--quiet`: پنهان‌کردن خروجی‌های غیرخطا.
- `-P`, `--progress`: نمایش پایش پیشرفت انتقال.
- `-n`, `--dry-run`: شبیه‌سازی برنامهٔ همگام‌سازی بدون نوشتن یا حذف فایل‌های دیسک.
- `--stall-timeout <SECS>`: اگر طی تعداد ثانیهٔ مشخص هیچ بایت افزایشی دریافت یا روی دیسک نوشته نشود، عملیات متوقف می‌شود (مقدار پیش‌فرض `60` و `0` آن را غیرفعال می‌کند).
- `--exclude <PATTERN>`: کنار گذاشتن مسیرها بر اساس الگوی جایگزین‌گذاری؛ می‌توان این گزینه را چندین بار مشخص کرد.
- `--subdir <PATH>`: محدودکردن دامنهٔ همگام‌سازی به یک زیردایرکتوری نسبی.
- `--no-gitignore`: نخواندن `.gitignore`.
- `--ignore-file <PATH>`: مشخص‌کردن فایل دلخواه قواعد نادیده‌گیری.
- `--delete`: همگام‌سازی عملیات حذف به سمت طرف مقابل.
- `--conflict <POLICY>`: سیاست حل تعارض؛ گزینه‌های `newest` (پیش‌فرض) یا `keep-both` در دسترس‌اند.
- `--watch`: نظارت مستمر بر تغییرات سیستم فایل و انجام همگام‌سازی افزایشی.

### انتقال و اتصال

- `-p`, `--ssh-port <PORT>`: جایگزین‌کردن پورت اتصال SSH.
- `-i`, `--identity <KEY_PATH>`: مشخص‌کردن کلید خصوصی SSH؛ می‌توان این گزینه را چندین بار تکرار کرد.
- `--remote-bin <BIN>`: مسیر `msync` در سمت راه‌دور؛ مقدار پیش‌فرض `msync` است.
- `--strict-host-key <POLICY>`: سیاست کلید میزبان SSH؛ گزینه‌های `accept-new` (پیش‌فرض)، `strict` و `insecure` در دسترس‌اند.
- `--tcp-only`: نادیده‌گرفتن تونل‌سازی UDP و فعال‌سازی تجمیع چندگانهٔ TCP در [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) با هماهنگی از طریق SSH.
- `--ports <N>`: تعداد پورت‌های UDP هم‌زمان برای تجمیع؛ دامنهٔ `1..=8` و مقدار پیش‌فرض `4`.
- `--tcp-conns <N>`: تعداد اتصالات TCP هم‌زمان در حالت بازگشت به TCP یا `--tcp-only`؛ دامنهٔ `1..=6` و مقدار پیش‌فرض `3`، که همگی از یک پورت گوش‌دهی تصادفی مشترک استفاده می‌کنند.
- `--workers <N>`: تعداد رشته‌های محاسباتی؛ `0` به معنای تخصیص خودکار است.
- `--no-pin`: غیرفعال‌کردن تخصیص رشته‌ها به هسته‌های CPU.
- `--cc <MODE>`: حالت کنترل ازدحام؛ مقادیر مجاز `highspeed` (پیش‌فرض)، `smooth` و `balanced` هستند.
- `--compress <LEVEL>`: سطح `zstd`؛ مقادیر مجاز `auto` (پیش‌فرض)، `off`، `ultrafast`، `superfast`، `fastest`، `fast`، `balanced`، `strong` و `high` هستند.

### احراز هویت و خروجی

- `--secret <TEXT>`: کلید مشترک در حالت اتصال مستقیم.
- `--secret-ro`: احراز هویت با دسترسی فقط‌خواندن.
- `--secret-file <PATH>`: خواندن کلید مشترک از فایل.
- `--insecure-dev-secret`: مجوز استفاده از کلیدهای توسعه‌ای داخلی؛ صرفاً برای تست محلی.
- `--json`: نمایش تله‌متری انتقال به‌صورت JSON.
- `-V`, `--version`: نمایش اطلاعات نسخه.

### دستورات فرعی

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: نظارت بر دایرکتوری؛ `--once` معادل `--max-sessions 1` است.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: ارسال دایرکتوری یا یک فایل.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: دریافت به دایرکتوری محلی.
- `sync <LOCAL_DIR> <PEER>`: همگام‌سازی دوطرفه.
- `probe`: نمایش مشخصات NAT و رابط‌های محلی؛ قابل استفاده همراه با `--json`.

## جزئیات ارزیابی عملکرد

${ ./bench/pairwise.md }

${ ./bench/local.md }

> آزمون میکروبنچمارک Criterion روی یک دستگاه (macOS arm64): یک گذر بار ترکیبی 64 MiB شامل FastCDC + BLAKE3 حدود 966 MiB/s؛ درج ۱۰۰ هزار رکورد نمایه تخت حدود 21.1 ms (4.7 میلیون رکورد بر ثانیه).

${ ./bench/detail.md }
