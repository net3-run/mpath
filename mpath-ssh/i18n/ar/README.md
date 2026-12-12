# نقل واجهة التحكم عن بُعد

يطبّق `mpath-ssh` مباشرةً مكدس بروتوكول SSHv2 على بيئة التشغيل غير المتزامنة `hio`، من دون الاعتماد على أي عملية فرعية خارجية لـ `ssh` أو على `tokio`. ويمكنه تشغيل الخادم عن بُعد، ثم تمرير إشارات التحكم الخاصة بـ [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) عبر الإدخال والإخراج القياسيين.

يدعم تبادل المفاتيح باستخدام `curve25519-sha256`، والتشفير المصادق عليه باستخدام `chacha20-poly1305@openssh.com` و`aes256-gcm@openssh.com` و`aes128-gcm@openssh.com`، والتحقق من تكوين OpenSSH ومضيفات `known_hosts`، فضلًا عن `ssh-agent` وملفات المفاتيح والمصادقة بكلمة المرور.

## الاستخدام والواجهات

```rust
//! يوضّح هذا المثال تحليل الهدف البعيد، وقراءة قواعد تكوين OpenSSH، وتهريب الأوامر البعيدة، وتهيئة `SshTarget`.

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

### تحليل الهدف البعيد

يحلّل `parse_remote_spec` الصيغ `user@host:path` و`[ipv6]:path` و`ssh://`. ويجمع `SshTarget` بين إعدادات `~/.ssh/config` (بما فيها `ProxyJump` و`RequestTTY`) والمعلمات التي تحددها سطر الأوامر، لإنتاج هدف الاتصال النهائي.

### عميل SSH وقناة التنفيذ

يُتمّ `SshClient` مصافحة النقل باستخدام تدفق TCP غير متزامن قائم على `hio`، ويدعم المصادقة بملف مفتاح أو `ssh-agent` أو كلمة المرور (يُخفي مخرجات `Debug` الخاصة بـ `SshAuthConfig` كل البيانات الحساسة بالكامل، ويصفّر عند إنهاء الجلسة مواد مفاتيح AEAD و`Poly1305` و`PadRng`).

يفتح `SshExecChannel` قناة تنفيذ بعيدة على اتصال واحد، ويقرأ التدفقات القياسية ويكتب فيها في الاتجاهين وفق نوافذ بايتية؛ ويدعم القفزات المتعددة المتتالية عبر `ProxyJump` (بحد أقصى للعمق يبلغ 8)، بالإضافة إلى تبديل مفاتيح KEX بشكل استباقي من العميل عند بلوغ حد معين من بايتات النقل أو مدته. وفي وضع strict-KEX، يُعيد تعيين التسلسل ويوقظ المهام المنتظرة. وعند تفعيل ميزة `test-util`، يمكن تصدير بديل اختبار قابل لإعادة الاستخدام باسم `MockSshServer`.

### قناة التحكم

- `SshControlChannel`: تنشئ `ControlChannel` على `SshExecChannel` جرى التحقق من هويته، وتقرأ إطار البداية `MPCTL1\n`، وترسل وتستقبل رسائل تحكم من [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) تسبقها قيمة تحدد طولها؛ وعندما يفتقر الطرف البعيد إلى الملف القابل للتنفيذ، تُرجع خطأً يتضمن تعليمات التثبيت (رمز الخروج 127).
- `StdioControlChannel`: تطبيق جانبي الخادم، يعتمد على أنابيب الإدخال والإخراج القياسيين لإرسال واستقبال رسائل تحكم من [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) تسبقها قيمة من 4 بايتات بنظام الترتيب الكبير.

### سياسة مفاتيح المضيف

تتحكم `HostKeyPolicy` في سلوك التحقق من التوقيعات في `~/.ssh/known_hosts`: تلتزم `Strict` بالمطابقة الصارمة، وتثق `AcceptNew` بالمفتاح عند أول استخدام وتكتبه، بينما تتجاوز `Insecure` التحقق بالكامل.
