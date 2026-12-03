use std::{fs, path::PathBuf};

use aok::{OK, Void};
use mpath_ssh::{HostKeyPolicy, RemoteSpec, RequestTty, SshTarget, parse_remote_spec};

use crate::common::temp_path;

#[test]
fn config_and_remote_spec_parsing() -> Void {
  assert_eq!(
    parse_remote_spec("alice@198.51.100.2:/srv/data"),
    RemoteSpec::Remote {
      user: Some("alice".into()),
      host: "198.51.100.2".into(),
      port: None,
      path: "/srv/data".into(),
    }
  );
  assert_eq!(
    parse_remote_spec("[2001:db8::1]:~/backups"),
    RemoteSpec::Remote {
      user: None,
      host: "2001:db8::1".into(),
      port: None,
      path: "~/backups".into(),
    }
  );
  assert!(matches!(
    parse_remote_spec("./local/dir"),
    RemoteSpec::Local(_)
  ));
  assert!(matches!(
    parse_remote_spec("C:\\work\\file"),
    RemoteSpec::Local(_)
  ));

  let rule_li = mpath_ssh::parse_ssh_config(
    r#"
User global_user
Host sea* !sea-bad
  HostName 39.99.138.87
  User deploy
  Port 2222
  StrictHostKeyChecking accept-new
  RequestTTY yes
Host tty-force
  RequestTTY force
Host tty-no
  RequestTTY no
Match host * exec "true"
  StrictHostKeyChecking no
  User poisoned
"#,
  );
  let t1 = SshTarget::resolve_with_rules("sea-1", None, None, None, None, &rule_li);
  assert_eq!(t1.hostname, "39.99.138.87");
  assert_eq!(t1.user, "deploy");
  assert_eq!(t1.port, 2222);
  assert_eq!(t1.host_key_policy, HostKeyPolicy::AcceptNew);
  assert_eq!(t1.request_tty, RequestTty::Yes);
  let t2 = SshTarget::resolve_with_rules("sea-bad", Some("z"), None, None, None, &rule_li);
  assert_eq!(t2.hostname, "sea-bad");
  assert_eq!(t2.user, "z");
  assert_eq!(t2.port, 22);
  assert_eq!(t2.request_tty, RequestTty::Auto);
  let t_force = SshTarget::resolve_with_rules("tty-force", None, None, None, None, &rule_li);
  assert_eq!(t_force.request_tty, RequestTty::Force);
  let t_no = SshTarget::resolve_with_rules("tty-no", None, None, None, None, &rule_li);
  assert_eq!(t_no.request_tty, RequestTty::No);
  let t3 = SshTarget::resolve_with_rules("other.host", None, None, None, None, &rule_li);
  assert_eq!(t3.user, "global_user");
  assert!(t3.proxy_jump_li.is_empty());

  // Verify recursive Include expansion, first-match-wins precedence, and ProxyJump parsing.
  let cfg_dir = temp_path("ssh-include");
  let sub_dir = cfg_dir.join("ssh");
  fs::create_dir_all(&sub_dir)?;
  fs::write(
    sub_dir.join("hosts"),
    "Host sea\n  HostName 39.99.138.87\n  User root\nHost 6t\n  HostName 100.102.111.50\n  ProxyJump n1\nHost jump2\n  HostName 10.0.0.5\n  ProxyJump u1@bastion1:2222, [2001:db8::9]:2200\n",
  )?;
  let main_cfg = format!("Include {}/*\nHost *\n  User fallback\n", sub_dir.display());
  let inc_rule_li = mpath_ssh::parse_ssh_config_in_dir(&main_cfg, Some(&cfg_dir));
  let t_6t = SshTarget::resolve_with_rules("6t", None, None, None, None, &inc_rule_li);
  assert_eq!(t_6t.hostname, "100.102.111.50");
  assert_eq!(t_6t.user, "fallback");
  assert_eq!(t_6t.proxy_jump_li, vec!["n1".to_string()]);
  let t_j2 = SshTarget::resolve_with_rules("jump2", None, None, None, None, &inc_rule_li);
  assert_eq!(
    t_j2.proxy_jump_li,
    vec![
      "u1@bastion1:2222".to_string(),
      "[2001:db8::9]:2200".to_string()
    ]
  );
  assert_eq!(
    mpath_ssh::parse_jump_spec("u1@bastion1:2222"),
    (Some("u1".to_string()), "bastion1".to_string(), Some(2222))
  );
  assert_eq!(
    mpath_ssh::parse_jump_spec("[2001:db8::9]:2200"),
    (None, "2001:db8::9".to_string(), Some(2200))
  );
  let _ = fs::remove_dir_all(&cfg_dir);
  OK
}

#[test]
fn config_kv_and_quoted_comment_edge_cases() -> Void {
  let cfg_dir = temp_path("ssh-kv-quote");
  let sub_dir = cfg_dir.join("conf # d");
  fs::create_dir_all(&sub_dir)?;
  fs::write(
    sub_dir.join("extra.conf"),
    "Host via-inc\n  HostName=10.10.0.5\n",
  )?;

  let txt = format!(
    "\
Include \"{}/extra.conf\" # inline comment
Host kv-edge
  HostName=10.0.0.1
  Port = 2200
  IdentityFile /tmp/a=b/id_ed25519
  IdentityFile \"/tmp/dir#1/key=2\" # trailing comment
",
    sub_dir.display()
  );
  let rule_li = mpath_ssh::parse_ssh_config_in_dir(&txt, Some(&cfg_dir));
  let t = SshTarget::resolve_with_rules("kv-edge", None, None, None, None, &rule_li);
  assert_eq!(t.hostname, "10.0.0.1");
  assert_eq!(t.port, 2200);
  assert_eq!(
    t.identity_li,
    vec![
      PathBuf::from("/tmp/a=b/id_ed25519"),
      PathBuf::from("/tmp/dir#1/key=2"),
    ]
  );
  let t_inc = SshTarget::resolve_with_rules("via-inc", None, None, None, None, &rule_li);
  assert_eq!(t_inc.hostname, "10.10.0.5");

  let _ = fs::remove_dir_all(&cfg_dir);
  OK
}

#[test]
fn config_parser_table() -> Void {
  type KvCase = (
    &'static str,
    Option<&'static str>,
    Option<&'static str>,
    Option<u16>,
    &'static [&'static str],
  );
  // (line, hostname, user, port, identity files)
  let case_li: &[KvCase] = &[
    ("HostName=10.0.0.1", Some("10.0.0.1"), None, None, &[]),
    ("HostName = \"10.0.0.2\"", Some("10.0.0.2"), None, None, &[]),
    ("HostName \"a=b\"", Some("a=b"), None, None, &[]),
    (
      "HostName 10.0.0.3#frag",
      Some("10.0.0.3#frag"),
      None,
      None,
      &[],
    ),
    ("User=a=b", None, Some("a=b"), None, &[]),
    ("User \"a b\"", None, Some("a b"), None, &[]),
    ("User \"a#b\" # tail", None, Some("a#b"), None, &[]),
    ("User=a#b", None, Some("a#b"), None, &[]),
    ("User \"x\" # c", None, Some("x"), None, &[]),
    ("Port = 2200", None, None, Some(2200), &[]),
    ("Port 2222 # comment", None, None, Some(2222), &[]),
    ("IdentityFile=/tmp/a=b", None, None, None, &["/tmp/a=b"]),
    (
      "IdentityFile \"/tmp/a b#c=d\"",
      None,
      None,
      None,
      &["/tmp/a b#c=d"],
    ),
    ("IdentityFile /tmp/key#1", None, None, None, &["/tmp/key#1"]),
    (
      "IdentityFile \"/tmp/a\\\"b#c\"",
      None,
      None,
      None,
      &["/tmp/a\\\"b#c"],
    ),
  ];

  for (line, hostname, user, port, identity_li) in case_li {
    let txt = format!("Host edge\n  {line}\n");
    let rule_li = mpath_ssh::parse_ssh_config_in_dir(&txt, None);
    let rule = rule_li.first().expect("edge rule");
    assert_eq!(rule.hostname.as_deref(), *hostname, "hostname of {line}");
    assert_eq!(rule.user.as_deref(), *user, "user of {line}");
    assert_eq!(rule.port, *port, "port of {line}");
    let got_li = rule
      .identity_li
      .iter()
      .map(|p| p.to_string_lossy().into_owned())
      .collect::<Vec<_>>();
    assert_eq!(got_li, *identity_li, "identity files of {line}");
  }

  // A full-line comment never contributes a directive.
  let rule_li = mpath_ssh::parse_ssh_config_in_dir("# HostName bad\nHost ok\n  User u\n", None);
  assert_eq!(rule_li.first().and_then(|r| r.hostname.as_deref()), None);
  assert_eq!(rule_li.first().and_then(|r| r.user.as_deref()), Some("u"));
  OK
}
