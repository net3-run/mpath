# انتقال صفحهٔ کنترل از راه دور

`mpath-ssh` پشتهٔ پروتکل SSHv2 را مستقیماً روی زمان‌اجرای ناهمگام `hio` پیاده‌سازی می‌کند و به زیرفرایند خارجی `ssh` یا `tokio` وابسته نیست. این امکان را فراهم می‌کند که سرویس‌دهنده در سرِ دور راه‌اندازی شود و سیگنال‌های کنترلی [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) از طریق ورودی و خروجی استاندارد منتقل شوند.

از تبادل کلید `curve25519-sha256`، رمزگذاری احراز هویت‌شدهٔ `chacha20-poly1305@openssh.com`، `aes256-gcm@openssh.com` و `aes128-gcm@openssh.com`، پیکربندی OpenSSH و اعتبارسنجی میزبان‌های `known_hosts`، همچنین `ssh-agent`، فایل‌های کلید و احراز هویت با رمز عبور پشتیبانی می‌کند.

## استفاده و رابط‌ها

```rust
//! نمایش نحوهٔ تجزیهٔ هدف دور، خواندن قواعد پیکربندی OpenSSH، فرار دادن دستورات دور و اولیه‌سازی `SshTarget`.

use mpath_ssh::{
  HostKeyPolicy, RemoteSpec, SshAuthConfig, SshTarget, parse_remote_spec, parse_ssh_config,
  shell_quote,
};

fn main() -> aok::Result<()> {
  let spec = parse_remote_spec("deploy@edge.example.com:/data/assets");
  let RemoteSpec::Remote {
    user,
    host,
    port,
    path,
  } = spec
  else {
    return Err(aok::anyhow!("expected remote SSH spec"));
  };

  let config_txt = "\
Host edge.example.com
  HostName 203.0.113.10
  User ops
  Port 2222
  StrictHostKeyChecking accept-new
";
  let rule_li = parse_ssh_config(config_txt);
  let target = SshTarget::resolve_with_rules(
    &host,
    user.as_deref(),
    port,
    None,
    Some(HostKeyPolicy::AcceptNew),
    &rule_li,
  );
  assert_eq!(target.user, "deploy");
  assert_eq!(target.hostname, "203.0.113.10");
  assert_eq!(target.port, 2222);

  let _auth = SshAuthConfig::default();
  let remote_cmd = format!(
    "{} --server --dir {}",
    shell_quote("msync"),
    shell_quote(&path)
  );
  println!("target={} remote_cmd={}", target.hostname, remote_cmd);
  aok::OK
}
```

### تجزیهٔ هدف دور

`parse_remote_spec` فرمت‌های `user@host:path`، `[ipv6]:path` و `ssh://` را تجزیه می‌کند. `SshTarget` با ترکیب `~/.ssh/config` (شامل `ProxyJump` و `RequestTTY`) و پارامترهای جایگزین‌کنندهٔ خط فرمان، هدف نهایی اتصال را تولید می‌کند.

### کلاینت SSH و کانال اجرا

`SshClient` با استفاده از جریان TCP ناهمگام `hio` مراحل دست‌دادن انتقال را انجام می‌دهد و از فایل‌های کلید، `ssh-agent` یا احراز هویت با رمز عبور پشتیبانی می‌کند (خروجی `Debug` مربوط به `SshAuthConfig` به‌طور کامل حساس‌سازی‌شده است و هنگام نابودی نشست، مواد کلیدی AEAD، `Poly1305` و `PadRng` صفر می‌شوند).

`SshExecChannel` روی یک اتصال منفرد، کانال اجرای دور را باز می‌کند و جریان‌های استاندارد را به‌صورت دوسویه و بر اساس پنجرهٔ بایتی می‌خواند و می‌نویسد؛ از `ProxyJump` تکرارشونده و چندمرحله‌ای (با حداکثر عمق 8) و نیز چرخش فعالانهٔ کلید KEX از سوی کلاینت بر اساس تعداد بایت‌های منتقل‌شده یا مدت‌زمان پشتیبانی می‌کند. در حالت strict-KEX، شمارنده بازنشانی می‌شود و وظایف منتظر بیدار می‌شوند. فعال‌سازی ویژگی `test-util` امکان صدور نمونهٔ آزمایشی قابل‌بازتولید `MockSshServer` را فراهم می‌کند.

### کانال کنترلی

- `SshControlChannel`: روی یک `SshExecChannel` احراز‌شده، `ControlChannel` ایجاد می‌کند، فریم پیش‌روندهٔ `MPCTL1\n` را می‌خواند و پیام‌های کنترلی [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) با پیش‌افزودن طول را ارسال و دریافت می‌کند؛ اگر فایل اجرایی در سرِ دور وجود نداشته باشد (کد خروجی 127)، خطای حاوی دستورالعمل نصب بازگردانده می‌شود.
- `StdioControlChannel`: پیاده‌سازی سمت سرویس‌دهنده است که بر اساس لوله‌های ورودی و خروجی استاندارد، پیام‌های کنترلی [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) با پیش‌افزودن طول 4 بایتی بزرگ‌اندازه را ارسال و دریافت می‌کند.

### سیاست کلید میزبان

`HostKeyPolicy` رفتار اعتبارسنجی امضای `~/.ssh/known_hosts` را کنترل می‌کند: `Strict` تطبیق دقیق را الزامی می‌کند، `AcceptNew` در اولین تماس اعتماد می‌کند و آن را می‌نویسد و `Insecure` اعتبارسنجی را نادیده می‌گیرد.
