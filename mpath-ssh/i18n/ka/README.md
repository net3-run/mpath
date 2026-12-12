# შორეული მართვის ზედაპირის გადაცემა

`mpath-ssh` პირდაპირ ახორციელებს SSHv2 პროტოკოლის სტეკს `hio`-ის ასინქრონულ რუნტაიმზე, გარე `ssh` ქვეპროცესისა თუ `tokio`-ის გარეშე. მას შეუძლია შორეულ მხარეს სერვერის გაშვება და სტანდარტული შეყვანისა და გამოსვლის მეშვეობით [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl)-ის საკონტროლო სიგნალების გადაცემა.

მხარს უჭერს `curve25519-sha256` საკვანძო გაცვლას, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` და `aes128-gcm@openssh.com` ავთენტიფიცირებულ დაშიფვრას, OpenSSH-ის კონფიგურაციასა და `known_hosts`-ის მასპინძლის შემოწმებას, ასევე `ssh-agent`-ს, საკვანძო ფაილებსა და პაროლით ავთენტიფიკაციას.

## გამოყენება და ინტერფეისები

```rust
//! შორეული მიზნის გაშლის, OpenSSH-ის კონფიგურაციის წესების წაკითხვის, შორეული ბრძანებების ესკეიპისა და `SshTarget`-ის ინიციალიზაციის დემონსტრაცია.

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

### შორეული მიზნის გაშლა

`parse_remote_spec` აშლის `user@host:path`, `[ipv6]:path` და `ssh://` ფორმებს. `SshTarget` აერთიანებს `~/.ssh/config`-ს (რომელიც მოიცავს `ProxyJump`-სა და `RequestTTY`-ს) და კომანდის სტრიქონიდან მოწოდებულ გადაფარვის პარამეტრებს, რათა შექმნას საბოლოო საკონტაქტო მიზანი.

### SSH კლიენტი და შესრულების არხი

`SshClient` `hio`-ის ასინქრონულ TCP ნაკადზე ახორციელებს გადაცემის ხელსაქმეს და მხარს უჭერს საკვანძო ფაილით, `ssh-agent`-ით ან პაროლით ავთენტიფიკაციას (`SshAuthConfig`-ის `Debug` გამოსახვა სრულად ანონიმიზირებულია; სესიის განადგურებისას ნულდება AEAD-, `Poly1305`-ისა და `PadRng`-ის საკვანძო მასალები).

`SshExecChannel` ერთ კავშირზე შორეული შესრულების არხს ხსნის და ბაიტური ფანჯრით ორმხრივად კითხულობსა და წერს სტანდარტულ ნაკადებს; მხარს უჭერს იტერაციულ მრავალქანჯრიან `ProxyJump`-ს (ღრმის ზედა ზღვარი 8) და გადაცემული ბაიტების ან დროის მიხედვით კლიენტის მხრიდან აქტიური KEX საკვანძო ცვლის გასაქტვივებლად; strict-KEX რეჟიმში ნომრები ნულოვანდება და მოლოდინში მყოფი ამოცანები იღვიძება. `test-util` ფუნქციონალის გააქტიურებით შესაძლებელია ხელმომწვავი `MockSshServer` ტესტური სუბსტიტუტის ექსპორტი.

### კონტროლის არხი

- `SshControlChannel`: ავტორიზებულ `SshExecChannel`-ზე `ControlChannel`-ს ადგენს, კითხულობს `MPCTL1\n` წინამძღოლ ჩარჩოს და იღებს-გზავნის სიგრძის პრეფიქსით აღნიშნულ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) კონტროლის შეტყობინებებს; თუ შორეულ მხარეს შესრულებადი ფაილი არ არის (გამოსვლის კოდი 127), აბრუნებს ინსტალაციის მითითების შეცდომას.
- `StdioControlChannel`: სერვერის მხრივ განხორციელება, რომელიც სტანდარტული შეყვანისა და გამოსვლის მიმართულებით იღებს-გზავნის 4-ბაიტიანი დიდი-ბოლოის სიგრძის პრეფიქსით აღნიშნულ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) კონტროლის შეტყობინებებს.

### მასპინძლის საკვანძო პოლიტიკა

`HostKeyPolicy` აკონტროლებს `~/.ssh/known_hosts`-ის ხელმოწერის შემოწმების ქცევას: `Strict` — მკაცრი შესაბამისობა, `AcceptNew` — პირველადი ნდობა და ჩაწერა, `Insecure` — შემოწმების გამოტოვება.
