use std::mem::take;

use crate::{
  Error, Result,
  config::{SshConfigRule, SshTarget, parse_jump_spec},
};

/// Hard cap on the total number of `ProxyJump` hops expanded for one connection.
pub(crate) const MAX_JUMP_HOP: usize = 8;

/// Expands `target.proxy_jump_li` (including nested `~/.ssh/config` `ProxyJump` rules) into a
/// flat first-hop-to-last-hop chain using an explicit work stack, never recursive futures.
pub(super) fn build_jump_chain(
  target: &SshTarget,
  rule_li: &[SshConfigRule],
) -> Result<Vec<SshTarget>> {
  let mut pending = vec![(target.clone(), 0usize)];
  let mut chain = Vec::new();
  while let Some((mut cur, depth)) = pending.pop() {
    if cur.proxy_jump_li.is_empty() {
      chain.push(cur);
      continue;
    }
    if depth >= MAX_JUMP_HOP || chain.len() + pending.len() + cur.proxy_jump_li.len() > MAX_JUMP_HOP
    {
      return Err(Error::Config(format!(
        "ssh ProxyJump chain exceeded {MAX_JUMP_HOP} hops"
      )));
    }
    let jump_li = take(&mut cur.proxy_jump_li);
    let policy = cur.host_key_policy;
    pending.push((cur, depth));
    for hop_spec in jump_li.into_iter().rev() {
      let (h_user, h_host, h_port) = parse_jump_spec(&hop_spec);
      if h_host.is_empty() {
        return Err(Error::Config(format!(
          "invalid ssh ProxyJump hop '{hop_spec}'"
        )));
      }
      let hop_target = SshTarget::resolve_with_rules(
        &h_host,
        h_user.as_deref(),
        h_port,
        None,
        Some(policy),
        rule_li,
      );
      pending.push((hop_target, depth + 1));
    }
  }
  Ok(chain)
}

/// Expands a `ProxyJump` chain from explicit config rules (test harness entry point).
#[cfg(feature = "test-util")]
pub fn expand_proxy_jump_chain(
  target: &SshTarget,
  rule_li: &[SshConfigRule],
) -> Result<Vec<SshTarget>> {
  build_jump_chain(target, rule_li)
}
