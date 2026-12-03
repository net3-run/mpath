use std::{
  cell::RefCell,
  fs,
  path::{Path, PathBuf},
  rc::Rc,
  time::SystemTime,
};

use hio::spawn_blocking;

use super::{SshConfigRule, home_dir, parse::parse_ssh_config_inner};

/// Loaded rules plus the mtimes of every file consulted while reading them.
type SshConfigLoad = (Vec<(PathBuf, Option<SystemTime>)>, Vec<SshConfigRule>);

/// Cached home path and the default identity files discovered under it.
type IdentityCacheEntry = (PathBuf, Rc<Vec<PathBuf>>);

struct CachedSshConfig {
  cfg_path: PathBuf,
  stamp_li: Vec<(PathBuf, Option<SystemTime>)>,
  rule_li: Rc<Vec<SshConfigRule>>,
}

thread_local! {
  static SSH_CFG_CACHE: RefCell<Option<CachedSshConfig>> = const { RefCell::new(None) };
}

fn read_mtime(path: &Path) -> Option<SystemTime> {
  fs::metadata(path).ok().and_then(|m| m.modified().ok())
}

fn stamp_li_fresh(stamp_li: &[(PathBuf, Option<SystemTime>)]) -> bool {
  !stamp_li.is_empty() && stamp_li.iter().all(|(p, mt)| read_mtime(p) == *mt)
}

fn load_ssh_config_with_stamp(ssh_dir: &Path, path: &Path) -> SshConfigLoad {
  match fs::read_to_string(path) {
    Ok(txt) => {
      let key_path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
      let mut visited = vec![key_path];
      let rule_li = parse_ssh_config_inner(&txt, Some(ssh_dir), 0, &mut visited);
      let mut stamp_li = Vec::with_capacity(visited.len() + 1);
      stamp_li.push((path.to_path_buf(), read_mtime(path)));
      for p in visited {
        if p != path {
          let mt = read_mtime(&p);
          stamp_li.push((p, mt));
        }
      }
      (stamp_li, rule_li)
    }
    Err(_) => (vec![(path.to_path_buf(), None)], Vec::new()),
  }
}

pub(super) fn load_ssh_config_cached() -> Rc<Vec<SshConfigRule>> {
  let Some(home) = home_dir() else {
    return Rc::new(Vec::new());
  };
  let ssh_dir = home.join(".ssh");
  let path = ssh_dir.join("config");
  if let Some(hit) = SSH_CFG_CACHE.with(|cell| {
    let borrow = cell.borrow();
    let cached = borrow.as_ref()?;
    (cached.cfg_path == path && stamp_li_fresh(&cached.stamp_li))
      .then(|| Rc::clone(&cached.rule_li))
  }) {
    return hit;
  }
  let (stamp_li, rule_li) = load_ssh_config_with_stamp(&ssh_dir, &path);
  let rc = Rc::new(rule_li);
  SSH_CFG_CACHE.with(|cell| {
    *cell.borrow_mut() = Some(CachedSshConfig {
      cfg_path: path,
      stamp_li,
      rule_li: Rc::clone(&rc),
    });
  });
  rc
}

pub(crate) async fn load_ssh_config_cached_async() -> Rc<Vec<SshConfigRule>> {
  let Some(home) = home_dir() else {
    return Rc::new(Vec::new());
  };
  let ssh_dir = home.join(".ssh");
  let path = ssh_dir.join("config");
  let cached_pair = SSH_CFG_CACHE.with(|cell| {
    let borrow = cell.borrow();
    borrow
      .as_ref()
      .filter(|c| c.cfg_path == path)
      .map(|c| (c.stamp_li.clone(), Rc::clone(&c.rule_li)))
  });
  let check_path = path.clone();
  let (cached_stamp_li, cached_rule) = match &cached_pair {
    Some((stamp_li, rule_li)) => (Some(stamp_li.clone()), Some(Rc::clone(rule_li))),
    None => (None, None),
  };
  let loaded = spawn_blocking(move || {
    if let Some(stamp_li) = cached_stamp_li
      && stamp_li_fresh(&stamp_li)
    {
      return None;
    }
    Some(load_ssh_config_with_stamp(&ssh_dir, &check_path))
  })
  .await;

  match loaded {
    Ok(Some((stamp_li, rule_li))) => {
      let rc = Rc::new(rule_li);
      SSH_CFG_CACHE.with(|cell| {
        *cell.borrow_mut() = Some(CachedSshConfig {
          cfg_path: path,
          stamp_li,
          rule_li: Rc::clone(&rc),
        });
      });
      rc
    }
    Ok(None) => cached_rule.unwrap_or_else(|| Rc::new(Vec::new())),
    // The blocking pool can fail transiently; stale rules are better than silently dropping a
    // host's configuration.
    Err(_) => cached_rule.unwrap_or_else(|| Rc::new(Vec::new())),
  }
}

/// Loads rules from `~/.ssh/config` (recursively expanding `Include` files) if readable.
#[must_use]
pub fn load_ssh_config() -> Vec<SshConfigRule> {
  (*load_ssh_config_cached()).clone()
}

thread_local! {
  static DEFAULT_IDENTITY_CACHE: RefCell<Option<IdentityCacheEntry>> = const { RefCell::new(None) };
}

/// Cached list of the default OpenSSH identity files present for `home`.
pub(super) fn default_identity_li(home: &Path) -> Rc<Vec<PathBuf>> {
  DEFAULT_IDENTITY_CACHE.with(|cell| {
    let mut slot = cell.borrow_mut();
    if let Some((cached_home, li)) = slot.as_ref()
      && cached_home == home
    {
      return Rc::clone(li);
    }
    let li = Rc::new(
      ["id_ed25519", "id_ecdsa", "id_rsa"]
        .into_iter()
        .map(|name| home.join(".ssh").join(name))
        .filter(|path| path.is_file())
        .collect::<Vec<_>>(),
    );
    *slot = Some((home.to_path_buf(), Rc::clone(&li)));
    li
  })
}
