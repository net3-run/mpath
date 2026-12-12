# مزامنة الملفات التزايدية عبر مسارات متعددة

`msync` هي أداة سطر أوامر للمزامنة التزايدية موجهة للبيئات ذات زمن الاستجابة العالي وفقدان الحزم العشوائي وتوزيع الأدلة عبر الشبكات، كما يمكن استخدامها كمكتبة مدمجة.

تُنشئ القناة التحكمية عبر [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) وتُشغّل الطرف المستقبِل تلقائيًا على الجهاز البعيد، ثم تنفذ اختراقًا متزامنًا عبر أربع قنوات باستخدام الشبكة العامة ثنائية البروتوكول والشبكة المغطاة؛ وعند فشل الاختراق، تعود إلى تجميع TCP متعدد المسارات عبر [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)، وتستخدم DPLPMTUD لاستكشاف MTU الخاص بالمسار بشكل تكيفي.

يعتمد مستوى البيانات على تقطيع المحتوى عبر FastCDC ومقارنة الملخّصات النطاقية والدفع التزايدي المباشر بصفر RTT وتدفق إطارات `Bytes` بدون نسخ، مع تمرير `zstd` متكيف تلقائيًا وفق السرعة الفعلية للخط. وفهرس الدليل جدول مسطّح مرتَّب مع ملخّصات بادئة، ويتمّ إنجاز تقطيع الملفات الكبيرة وهاش الجذر BLAKE3 وملخّصات الأجزاء كلها خلال مرّة واحدة من قراءة القرص.

## مقارنة الأداء

${ ./bench/overview.md }

## التثبيت

يجب تثبيت `msync` على كلٍّ من العميل وجهاز الاستقبال البعيد في الوقت نفسه. عند غيابه على الطرف البعيد، يُرجِع سطر الأوامر رمز خروج `127` مع رسالة تذكير بالتثبيت:

```bash
cargo install msync
```

عند دمجه كمكتبة مزامنة تزايدية غير متزامنة فقط، يمكن تعطيل ميزة `cli` الافتراضية في `Cargo.toml` (`default-features = false`).

## الاستخدام

تتوافق صيغة معاملات الموقع مع أدوات مزامنة الدلائل الشائعة. وبعد إنشاء قناة التحكّم عبر SSH للمرّة الأولى، تُنجَز عملية اختراق NAT والنقل المتوازى تلقائيًا:

```bash
# دفع الدليل المحلي إلى الطرف البعيد
msync -avz ./src user@host:/srv/assets

# معاينة الخطة التزايدية واستبعاد ملفات السجلّ والملفات المؤقّتة
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# السحب من الطرف البعيد إلى الدليل المحلي
msync -avz user@host:/srv/assets ./dst
```

يستمع الوضع المباشر على الطرف البعيد إلى منافذ UDP متعدّدة، ولا يحتاج العميل سوى عنوان دخول واحد، إذ يتمّ التوسّع تلقائيًا إلى جميع المنافذ خلال مرحلة المصافحة:

```bash
# الاستماع البعيد؛ :0 يُوَسِّمُه النظام كمنفذ ويُثبِّته بين الجلسات
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# الدفع أو السحب أو المزامنة ثنائية الاتجاه
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# استكشاف نوع NAT المحلي والعناوين المرشَّحة للبروتوكولات المزدوجة/شبكات التغطية
msync probe
msync probe --json
```

### المكتبة المضمَّنة

```rust
//! يعرض استخدام `StandaloneSecretAuth` و`bind_listener` و`serve_conn` و`run_pull` لإجراء مزامنة سحب عبر حلقة محليّة في بيئة تشغيل `hio` أحاديّة الخيط.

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

## الأمان

يجب توفير مفتاح مشترك في وضعي UDP/TCP المباشرَين (`--secret` أو `--secret-file`)، وعند غيابه يُخطئ البرنامج وينتهي مباشرةً دون الرجوع إلى القيمة الافتراضية المدمجة. يُسمح باستخدام `--insecure-dev-secret` للاختبارات المحليّة فقط. وإذا لم يُعيَّن `SyncConfig::session_key` في استدعاء المكتبة، سيصدر تحذير ويُستخدم مفتاح تطوير عامّ؛ وفي بيئات الإنتاج يجب تمرير المفتاح صراحةً.

يشتقّ مستوى البيانات تشفير AES-256-GCM موجه من مفتاح الجلسة، مع تحقّق لكلّ حزمة وحماية من إعادة التشغيل، وتُرفَض إطارات التحكّم المُدخَلة أو المزوّرة في مرحلة فكّ التشفير. وتُستَرَّ المفاتيح في مخرجات `Debug` وتُصفَّر عند تحريرها.

يعتمد تحليل مسارات الكتابة على القرص على مُوصِف ملف الدليل الجذري للمزامنة كنقطة ارتكاز: تفضّل Linux استخدام `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`، بينما تتحقق أنظمة Unix الأخرى تدريجيًا عبر `O_NOFOLLOW` لمنع تسرّب الروابط الرمزية. وتظلّ هناك نافذة استبدال متوازٍ بين مرحلة التحقق والفتح اللاحق حسب المسار؛ ولإزالة TOCTOU جذريًا يجب تحويل عمليات القراءة والكتابة على القرص إلى عمليات نسبية بالكامل عبر المُوصِّفات، وهذا من بنود التحسين المستقبلي.

## ذاكرة الحالة المؤقّتة

يحفظ الدليل `.msync/` تحت الدليل الجذري للمزامنة فهرس الأجزاء وخطّ أساس المزامنة، لتخطّي الملفات غير المتغيّرة. تحمل ملفات الحالة ذيل تحقّق بحجم 16 بايت، وبعد الكتابة تُزامَن مع القرص ويُحدَّث الدليل الأب؛ وتُهمَل الذاكرة المؤقّتة التي أُفقِدَت بسبب انقطاع التيار أو القصّ عند التحميل، وتُعاد بنائها من أول مزامنة.

يُسمح بجلسة كتابة واحدة فقط لكلّ دليل في أيّ لحظة: يستحوذ `.msync/state.lock` على القفل عبر `File::try_lock`، ويواجه ثاني كاتب خطأً مباشرًا. ولا يُنشَأ هذا الدليل في وضع التمرين.

## المعاملات

### المعاملات العامّة

- `-a`, `--archive`: إعداد مزامنة الأرشيف، علامة وضع التوافق، تُفعِّل تكرار الدلائل.
- `-r`, `--recursive`: مسح الدلائل بشكل تكراري (مفعّل افتراضيًا).
- `-z`: تفعيل إعداد ضغط النقل عبر `zstd`.
- `-v`, `--verbose`: إظهار تفاصيل إحصاءات النقل.
- `-q`, `--quiet`: كبح المخرجات غير المرتبطة بالأخطاء.
- `-P`, `--progress`: إظهار قياسات تقدّم النقل.
- `-n`, `--dry-run`: تمرين خطة المزامنة دون كتابة أو حذف ملفات على القرص.
- `--stall-timeout <SECS>`: إنهاء العملية إذا لم تصل بايتات تزايدية أو تُلجَ على القرص خلال الثواني المحدّدة (افتراضيًا `60`، و`0` يُعطِّلها).
- `--exclude <PATTERN>`: استبعاد المسارات حسب نمط البدائل، يمكن إقراره مرارًا.
- `--subdir <PATH>`: حصر نطاق المزامنة في دليل فرعي نسبي.
- `--no-gitignore`: عدم قراءة `.gitignore`.
- `--ignore-file <PATH>`: تحديد ملف قواعد التجاهل مخصّص.
- `--delete`: مزامنة عمليات الحذف إلى الطرف المقابل.
- `--conflict <POLICY>`: حسم التعارض، الخيارات `newest` (افتراضي) أو `keep-both`.
- `--watch`: الاستماع المستمرّ لتغيّرات نظام الملفات مع المزامنة التزايدية.

### النقل والاتصال

- `-p`, `--ssh-port <PORT>`: تجاوز منفذ اتصال SSH.
- `-i`, `--identity <KEY_PATH>`: تحديد مفتاح SSH الخاص، يمكن إقراره مرارًا.
- `--remote-bin <BIN>`: مسار `msync` على الطرف البعيد، الافتراضي `msync`.
- `--strict-host-key <POLICY>`: سياسة مفتاح مضيف SSH، الخيارات `accept-new` (افتراضي) أو `strict` أو `insecure`.
- `--tcp-only`: تخطّي اختراق NAT عبر UDP، وتفعيل تجميع مسارات TCP متعدّدة عبر [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) بالتنسيق عبر SSH.
- `--ports <N>`: عدد منافذ UDP المتوازية للتجميع، المدى `1..=8`، الافتراضي `4`.
- `--tcp-conns <N>`: عدد اتصالات TCP المتوازية عند تراجع TCP أو مع `--tcp-only`، المدى `1..=6`، الافتراضي `3`، بمشاركة منفذ استماع عشوائي واحد.
- `--workers <N>`: عدد خيوط الحساب، و`0` يعني التخصيص التلقائي.
- `--no-pin`: تعطيل ربط النوى (CPU affinity).
- `--cc <MODE>`: وضع التحكم في الازدحام، الخيارات المتاحة `highspeed` (الافتراضي)، `smooth`، `balanced`.
- `--compress <LEVEL>`: مستوى ضغط `zstd`، الخيارات المتاحة `auto` (الافتراضي)، `off`، `ultrafast`، `superfast`، `fastest`، `fast`، `balanced`، `strong`، `high`.

### المصادقة والإخراج

- `--secret <TEXT>`: المفتاح المشترك في وضع الاتصال المباشر.
- `--secret-ro`: المصادقة بصلاحيات القراءة فقط.
- `--secret-file <PATH>`: قراءة المفتاح المشترك من ملف.
- `--insecure-dev-secret`: السماح بمفاتيح التطوير المدمجة، مخصص للاختبارات المحلية فقط.
- `--json`: إخراج بيانات القياس عن بُعد للنقل بصيغة JSON.
- `-V`, `--version`: عرض معلومات الإصدار.

### الأوامر الفرعية

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: الاستماع إلى الدليل؛ الخيار `--once` يعادل `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: دفع دليل أو ملف فردي.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: سحب إلى الدليل المحلي.
- `sync <LOCAL_DIR> <PEER>`: مزامنة ثنائية الاتجاه.
- `probe`: إخراج صورة NAT والواجهات المحلية، يمكن استخدامه مع `--json`.

## تفاصيل تقييم الأداء

${ ./bench/pairwise.md }

${ ./bench/local.md }

> اختبار معياري دقيق باستخدام Criterion على جهاز منفرد (macOS arm64): معالجة دفعة واحدة بحجم 64 MiB من البيانات المختلطة باستخدام FastCDC + BLAKE3 تصل إلى حوالي 966 MiB/s؛ إدراج 100 ألف فهرس مسطح يستغرق حوالي 21.1 ms (4.7 M إدخال/ثانية).

${ ./bench/detail.md }
