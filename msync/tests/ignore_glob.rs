//! Zero-regex glob and gitignore precedence regressions.

use std::slice;

use msync::test_support::{Gitignore, chain_ignored, eval_chain, path_match, seg_match};

fn gi(base: &str, line_li: &[&str]) -> Gitignore {
  let owned: Vec<String> = line_li.iter().map(|s| (*s).to_owned()).collect();
  Gitignore::from_line_li(base, &owned)
}

#[test]
fn glob_star_and_double_star() {
  assert!(seg_match(b"*.log", b"debug.log"));
  assert!(!seg_match(b"*.log", b"debug.txt"));
  assert!(seg_match(b"a*b*c", b"axbyc"));
  assert!(seg_match(b"a?c", b"abc"));
  assert!(!seg_match(b"a?c", b"ac"));
  assert!(seg_match(b"[ab]x", b"ax"));
  assert!(seg_match(b"[!ab]x", b"cx"));
  assert!(seg_match(b"[a-c]x", b"bx"));
  let all = || vec![b"**".to_vec()];
  let p = |p: &[&str]| p.iter().map(|s| s.as_bytes().to_vec()).collect::<Vec<_>>();
  assert!(path_match(&all(), &[b"a", b"b"]));
  assert!(!path_match(&all(), &[]));
  assert!(path_match(&p(&["a", "**", "b"]), &[b"a", b"b"]));
  assert!(path_match(&p(&["a", "**"]), &[b"a", b"b"]));
  assert!(!path_match(&p(&["a", "**"]), &[b"a"]));
  // Many `**` segments must terminate; the recursive split would blow up.
  let many = vec![b"**".to_vec(); 40];
  assert!(path_match(&many, &[b"x"]));
  assert!(!path_match(&many, &[]));
  // An unclosed class is a literal `[`.
  assert!(seg_match(b"foo[bar", b"foo[bar"));
  assert!(!seg_match(b"foo[bar", b"fooXbar"));
}

#[test]
fn last_matching_rule_wins_across_files() {
  let root = gi("", &["*.log", "ignored_dir/"]);
  let sub = gi("sub", &["!important.log"]);
  let chain = [root, sub];
  assert!(eval_chain(&chain, "sub/debug.log", false));
  assert!(!eval_chain(&chain, "sub/important.log", false));
  assert!(eval_chain(&chain, "ignored_dir", true));
  // A nested negation cannot re-include a file under an excluded directory.
  assert!(chain_ignored(&chain, "ignored_dir/a.txt", false));
}

#[test]
fn anchored_and_build_negation() {
  let rule_li = gi("", &["build/*", "!build/release.bin", "node_modules/"]);
  assert!(!eval_chain(
    slice::from_ref(&rule_li),
    "build/release.bin",
    false
  ));
  assert!(eval_chain(slice::from_ref(&rule_li), "build/tmp.o", false));
  assert!(!eval_chain(slice::from_ref(&rule_li), "build", true));
  let nm = gi("", &["node_modules/"]);
  assert!(eval_chain(&[nm], "node_modules", true));
  assert!(!eval_chain(
    &[gi("", &["node_modules/"])],
    "node_modules",
    false
  ));
}
