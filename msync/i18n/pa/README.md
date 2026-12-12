# ਮਲਟੀ-ਪਾਥ ਵਾਧਾਵੀ ਫਾਈਲ ਸਿੰਕ

`msync` ਉੱਚ ਡਿਲੇ, ਰੈਂਡਮ ਪੈਕਟ ਲਾਓਸ ਅਤੇ ਕ੍ਰੌਸ-ਨੈੱਟਵਰਕ ਡਾਇਰੈਕਟਰੀ ਵੰਡ ਲਈ ਨਿਸ਼ਭਿਤ ਵਾਧਾਵੀ ਸਿੰਕ ਕਮਾਂਡ-ਲਾਈਨ ਟੂਲ ਹੈ, ਜਿਸਨੂੰ ਇੰਕਸ਼ੀਡ ਲਾਇਬ੍ਰੇਰੀ ਵਜੋਂ ਵੀ ਵਰਤਿਆ ਜਾ ਸਕਦਾ ਹੈ।

ਇਹ [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) ਰਾਹੀਂ ਕੰਟਰੋਲ ਚੈਨਲ ਬਣਾਉਂਦਾ ਹੈ ਅਤੇ ਰਿਮੋਟ 'ਤੇ ਰਿਸੀਵਰ ਆਪਣੇ-ਆਪ ਸਟਾਰਟ ਕਰਦਾ ਹੈ; ਡੂਅਲ-ਸਟੈਕ ਪਬਲਿਕ ਨੈੱਟਵਰਕ ਅਤੇ ਓਵਰਕੁੱਫਰ ਨੈੱਟਵਰਕ ਦੇ ਚਾਰ ਚੈਨਲ ਰਾਹੀਂ ਪਾਰਲਲ ਹੋਲ ਪੰਚਿੰਗ ਟ੍ਰਾਂਸਫਰ ਕਰਦਾ ਹੈ; ਹੋਲ ਪੰਚਿੰਗ ਫੇਲ੍ਹ ਹੋਣ 'ਤੇ [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ਮਲਟੀ-ਪਾਥ TCP ਅਗਰੀਗੇਸ਼ਨ 'ਤੇ ਬੈਕਫਾਲ ਕਰਦਾ ਹੈ, ਅਤੇ DPLPMTUD ਨਾਲ ਪਾਥ MTU ਆਟੋ-ਡਿਟੈਕਸ਼ਨ ਕਰਦਾ ਹੈ।

ਡਾਟਾ ਪਲੇਨ FastCDC ਕਾਂਟੈਂਟ ਚੰਕਿੰਗ, ਰੇਂਜ਼ ਸਮਾਰੀ ਟੱਬਿੰਗ, ਜ਼ੀਰੋ RTT ਇੰਕ੍ਰੀਮੈਂਟਲ ਸਿਰਕਟ ਪੁਸ਼ ਅਤੇ ਜ਼ੀਰੋ-ਕਾਪੀ `Bytes` ਫ੍ਰੇਮ ਸਟ੍ਰੀਮ ਵਰਤਦਾ ਹੈ, ਅਸਲ ਲਾਈਨ-ਰੇਟ 'ਤੇ ਆਟੋ-ਐਡਪਟਿਵ `zstd` ਪੈਸ-ਥਰੂ ਕਰਦਾ ਹੈ। ਡਾਇਰੈਕਟਰੀ ਇੰਡੈਕਸ ਫਲੈਟ ਸੋਰਟੇਡ ਟੇਬਲ ਪਲੱਸ ਪ੍ਰੀਫਿਕਸ ਸਮਾਰੀ ਹੈ; ਬੱਡੀ ਫਾਈਲ ਚੰਕਿੰਗ, BLAKE3 ਰੂਟ ਹੈਸ਼ ਅਤੇ ਚੰਕ ਸਮਾਰੀਆਂ ਸਾਰੀਆਂ ਇੱਕ ਹੀ ਡਿਸਕ ਰਿਡ ਪਾਸ ਵਿੱਚ ਪੂਰੀਆਂ ਹੁੰਦੀਆਂ ਹਨ।

## ਪ੍ਰਿਫਾਰਮੈਂਸ ਤੁਲਨਾ

${ ./bench/overview.md }

## ਇੰਸਟਾਲੇਸ਼ਨ

ਕਲਾਈਂਟ ਅਤੇ ਰਿਮੋਟ ਰਿਸੀਵਰ ਦੋਵਾਂ 'ਤੇ `msync` ਇੰਸਟਾਲਡ ਹੋਣਾ ਜ਼ਰੂਰੀ ਹੈ। ਰਿਮੋਟ 'ਤੇ ਇੰਸਟਾਲ ਨਾ ਹੋਣ 'ਤੇ, ਕਮਾਂਡ-ਲਾਈਨ `127` ਐਕਸਿਟ ਕੋਡ ਅਤੇ ਇੰਸਟਾਲੇਸ਼ਨ ਪ੍ਰੋਮਪਟ ਰਿਟਰਨ ਕਰਦਾ ਹੈ:

```bash
cargo install msync
```

ਸਿਰਫ਼ ਐਸਿੰਕਰਨਸੀਸ ਇੰਕ੍ਰੀਮੈਂਟਲ ਸਿੰਕ ਲਾਇਬ੍ਰੇਰੀ ਵਜੋਂ ਇੰਟੀਗ੍ਰੇਟ ਕਰਨ 'ਤੇ, `Cargo.toml` ਵਿੱਚ ਡੀਫੌਲਟ `cli` ਫੀਚਰ ਬੰਦ ਕੀਤਾ ਜਾ ਸਕਦਾ ਹੈ (`default-features = false`)।

## ਵਰਤੋਂ

ਪੋਜ਼ੀਸ਼ਨਲ ਆਰਗੁਮੈਂਟ ਸਿੰਟੈਕਸ ਸਧਾਰਨ ਡਾਇਰੈਕਟਰੀ ਸਿੰਕ ਟੂਲਾਂ ਨਾਲ ਮਿਲਦਾ-ਜੁਲਦਾ ਹੈ। ਪਹਿਲੀ ਵਾਰ SSH ਰਾਹੀਂ ਕੰਟਰੋਲ ਚੈਨਲ ਬਣਨ 'ਤੇ, ਆਪਣੇ-ਆਪ ਹੋਲ ਪੰਚਿੰਗ ਅਤੇ ਪਾਰਲਲ ਟ੍ਰਾਂਸਫਰ ਪੂਰਾ ਕੀਤਾ ਜਾਂਦਾ ਹੈ:

```bash
# ਲੋਕਲ ਡਾਇਰੈਕਟਰੀ ਨੂੰ ਰਿਮੋਟ 'ਤੇ ਪੁਸ਼ ਕਰੋ
msync -avz ./src user@host:/srv/assets

# ਇੰਕ੍ਰੀਮੈਂਟਲ ਪਲੈਨ ਦੀ ਪ੍ਰੀਵਿਊ ਕਰੋ, ਲੌਗ ਅਤੇ ਟੈਂਪ ਫਾਈਲਾਂ ਹਟਾਓ
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# ਰਿਮੋਟ ਤੋਂ ਲੋਕਲ ਡਾਇਰੈਕਟਰੀ ਵਿੱਚ ਪੁੱਲ ਕਰੋ
msync -avz user@host:/srv/assets ./dst
```

ਡਾਇਰੈਕਟ ਮੋਡ ਵਿੱਚ ਰਿਮੋਟ ਬਹੁ-ਪੋਰਟ UDP 'ਤੇ ਲਿਸਟਨ ਕਰਦਾ ਹੈ, ਕਲਾਈਂਟ 'ਤੇ ਸਿਰਫ਼ ਇੱਕ ਇੰਟਰੀ ਪੋਆਇੰਟ ਐਡਰੈਸਸ ਦੀ ਲੋੜ ਹੈ, ਹੈਂਡਸ਼ੇਕ ਧਾਪ ਵਿੱਚ ਆਪਣੇ-ਆਪ ਸਾਰੀਆਂ ਪੋਰਟਾਂ ਤੱਕ ਵਿਸਤਾਰ ਕਰਦਾ ਹੈ:

```bash
# ਰਿਮੋਟ ਲਿਸਟਨ; :0 ਨੂੰ ਸਿਸਟਮ ਆਟੋ-ਅਸਾਈਨ ਕਰਦਾ ਹੈ ਅਤੇ ਸੈਸ਼ਨਾਂ ਵਿਚਕਾਰ ਫਿਕਸੇਡ ਰਹਿੰਦਾ ਹੈ
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# ਪੁਸ਼, ਪੁੱਲ ਜਾਂ ਦੋ-ਦਿਸ਼ਾਵੀਂ ਸਿੰਕ
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# ਲੋਕਲ NAT ਟਾਈਪ ਅਤੇ ਡੂਅਲ-ਸਟੈਕ/ਓਵਰਕੁੱਫਰ ਕੈਂਡੀਡੇਟ ਐਡਰੈਸਾਂ ਦੀ ਖੋਜ
msync probe
msync probe --json
```

### ਐਮਬੈਡ ਲਾਇਬ੍ਰੇਰੀ

```rust
//! ਇਹ ਦਿਖਾਉਂਦਾ ਹੈ ਕਿ ਇੱਕ-ਥ੍ਰੈਡ `hio` ਰਨਟਾਈਮ ਵਿੱਚ `StandaloneSecretAuth`, `bind_listener`, `serve_conn` ਅਤੇ `run_pull` ਨਾਲ ਲੋਕਲ ਲੂਪਬੈਕ ਪੁੱਲ ਸਿੰਕ ਕਿਵੇਂ ਕੀਤਾ ਜਾਂਦਾ ਹੈ।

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

## ਸੁਰੱਖਿਆ

ਡਾਇਰੈਕਟ UDP/TCP ਮੋਡ ਵਿੱਚ ਸ਼ੇਅਰਡ ਕੀ ਪ੍ਰੋਵਾਈਡ ਕਰਨਾ ਜ਼ਰੂਰੀ ਹੈ (`--secret` ਜਾਂ `--secret-file`); ਮੌਜੂਦ ਨਾ ਹੋਣ 'ਤੇ ਸਿੱਧਾ ਐਰਰ ਐਕਸਿਟ ਹੁੰਦਾ ਹੈ, ਡੀਫੌਲਟ 'ਤੇ ਬੈਕਫਾਲ ਨਹੀਂ। ਸਿਰਫ਼ ਲੋਕਲ ਟੈਸਟਿੰਗ ਲਈ `--insecure-dev-secret` ਵਰਤਿਆ ਜਾ ਸਕਦਾ ਹੈ। ਲਾਇਬ੍ਰੇਰੀ ਕਾਲ ਵਿੱਚ ਜੇ `SyncConfig::session_key` ਸੈੱਟ ਨਾ ਹੋਵੇ ਤਾਂ ਵਾਰਨਿੰਗ ਆਉਂਦੀ ਹੈ ਅਤੇ ਪਬਲਿਕ ਡਿਵੈਲਪਮੈਂਟ ਕੀ ਵਰਤਿਆ ਜਾਂਦਾ ਹੈ; ਪ੍ਰੋਡਕਸ਼ਨ ਵਿੱਚ ਹਮੇਸ਼ਾ ਸਪਸ਼ਟ ਤੌਰ 'ਤੇ ਪਾਸ ਕਰਨਾ ਜ਼ਰੂਰੀ ਹੈ।

ਡਾਟਾ ਪਲੇਨ ਸੈਸ਼ਨ ਕੀ ਤੋਂ ਡੈਰਾਈਵਡ ਦਿਸ਼ਾ-ਗਤ AES-256-GCM ਇੰਕ੍ਰਿਪਸ਼ਨ ਵਰਤਦਾ ਹੈ, ਪੈਕੇਟ-ਬਾਈ-ਪੈਕੇਟ ਵਿਅਰਿਫਿਕੇਸ਼ਨ ਅਤੇ ਰੀਪਲੇਅ ਪ੍ਰੋਟੈਕਸ਼ਨ; ਤਾਮਾਦ ਜਾਂ ਜਾਅਲੀ ਕੰਟਰੋਲ ਫ੍ਰੇਮ ਡੀਕ੍ਰਿਪਸ਼ਨ ਧਾਪ ਵਿੱਚੀ ਰਿਜੈਕਟ ਹੋ ਜਾਂਦੇ ਹਨ। ਕੀਆਂ `Debug` ਔਪਟਪੁੱਟ ਵਿੱਚ ਮੈਸਕ ਕੀਤਾ ਜਾਂਦਾ ਹੈ, ਫ੍ਰੀ ਕਰਦੇ ਵੇਲੇ ਜ਼ੀਰੋ ਕੀਤਾ ਜਾਂਦਾ ਹੈ।

ਡਿਸਕ-ਵਾਈਤ ਪਾਥ ਰੈਜ਼ਲੂਸ਼ਨ ਸਿੰਕ ਰੂਟ ਡਾਇਰੈਕਟਰੀ ਦੇ ਫਾਈਲ ਡੈਸਕ੍ਰਿਪਟਰ ਨੂੰ ਐਂਕਰ ਵਜੋਂ ਵਰਤਦਾ ਹੈ: Linux 'ਤੇ `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)` ਪਹਿਲਾਂ, ਬਾਕੀ Unix 'ਤੇ ਲੈਵਲ-ਬਾਈ-ਲੈਵਲ `O_NOFOLLOW` ਵੈਲੀਡੇਸ਼ਨ, ਸਿਮਬੌਲਿਕ ਲਿੰਕ ਫਾਰਿਗ ਦਾ ਰੋਕ। ਵੈਲੀਡੇਸ਼ਨ ਅਤੇ ਬਾਅਦ ਦਾ ਪਾਥ-ਬਾਈ-ਪਾਥ ਓਪਨ ਵਿਚਕਾਰ ਆਪਟਨੈੱਲ ਰੀਪਲੇਸਮੈਂਟ ਵਿੰਡੋ ਬਣਾਇਆ ਰਹਿੰਦਾ ਹੈ; TOCTOU ਨੂੰ ਪੂਰੀ ਤਰ੍ਹਾ ਹਟਾਉਣ ਲਈ ਡਿਸਕ ਰਾਈਡ/ਰਿਡ ਨੂੰ ਫੁੱਲ fd-ਰਿਲੇਟਿਵ ਓਪਰੇਸ਼ਨ ਕਰਨਾ ਪਵੇਗਾ, ਇਹ ਅਗਲੀ ਰਿਵਰਾਇਟ ਐਕਸ਼ਨ ਹੈ।

## ਸਟੇਟ ਕੈਸ਼

ਸਿੰਕ ਰੂਟ ਡਾਇਰੈਕਟਰੀ ਹੇਠ `.msync/` ਚੰਕ ਇੰਡੈਕਸ ਅਤੇ ਸਿੰਕ ਬੇਸਲਾਈਨ ਸੰਭਾਲਦਾ ਹੈ, ਜਿਸ ਨਾਲ ਬਦਲੇ ਨਾ ਹੋਏ ਫਾਈਲਾਂ ਨੂੰ ਹਟਾਇਆ ਜਾਂਦਾ ਹੈ। ਸਟੇਟ ਫਾਈਲ ਵਿੱਚ 16 ਬਾਈਟ ਵੈਲੀਡੇਸ਼ਨ ਟੇਲ ਹੁੰਦਾ ਹੈ; ਲੇਖਨ ਕਰਨ 'ਤੇ ਸਿੰਕ ਡਿਸਕ-ਵਾਈਤ ਅਤੇ ਪਰੰਟ ਡਾਇਰੈਕਟਰੀ ਫਲੈਸ਼ ਹੁੰਦਾ ਹੈ; ਪਾਅਰ ਲੌਸ ਜਾਂ ਟ੍ਰੰਕੇਟ ਕੀਤੇ ਕੈਸ਼ ਲੋਡ ਕਰਦੇ ਵੇਲੇ ਖ਼ਾਰਿਜ ਕੀਤੇ ਜਾਂਦੇ ਹਨ, ਪਹਿਲੀ ਸਿੰਕ ਵਰਗਾ ਰਿਬਿਲਡ ਕੀਤਾ ਜਾਂਦਾ ਹੈ।

ਇੱਕੋ ਡਾਇਰੈਕਟਰੀ ਵਿੱਚ ਇੱਕੋ ਸਮੇਂ ਸਿਰਫ਼ ਇੱਕ ਰਾਈਡਿੰਗ ਸੈਸ਼ਨ ਆਜ਼ਾਦ ਹੈ: `.msync/state.lock` `File::try_lock` ਨਾਲ ਐਕਸਕਲੂਸ਼ਿਵ ਕਰੀਦਾ ਹੈ, ਦੂਜਾ ਰਾਈਡਰ ਸਿੱਧਾ ਐਰਰ ਪਾਉਂਦਾ ਹੈ। ਡ੍ਰਾਈ-ਰਨ ਮੋਡ ਇਹ ਡਾਇਰੈਕਟਰੀ ਨਹੀਂ ਬਣਾਉਂਦਾ।

## ਪੈਰਾਮੀਟਰ

### ਜਨਰਲ ਪੈਰਾਮੀਟਰ

- `-a`, `--archive`：ਆਰਕਾਈਵ ਸਿੰਕ ਪ੍ਰੀਸੈੱਟ, ਕੰਪਾਟੀਬਲਿਟੀ ਮੋਡ ਮਾਰਕਰ, ਡਾਇਰੈਕਟਰੀ ਰੀਕੁਰਸ਼ਨ ਐਨੇਬਲ।
- `-r`, `--recursive`：ਡਾਇਰੈਕਟਰੀ ਰੀਕੁਰਸਿਵ ਸਕੈਨ (ਡੀਫੌਲਟ ਐਨੇਬਲਡ)।
- `-z`：`zstd` ਟ੍ਰਾਂਸਫਰ ਕੰਪ੍ਰੈਸ਼ਨ ਪ੍ਰੀਸੈੱਟ ਐਨੇਬਲ।
- `-v`, `--verbose`：ਟ੍ਰਾਂਸਫਰ ਸਟੈਟਿਸਟਿਕਸ ਵਿਸਥਾਰ ਔਪਟਪੁੱਟ।
- `-q`, `--quiet`：ਗੈਰ-ਐਰਰ ਔਪਟਪੁੱਟ ਦਬਾਓ।
- `-P`, `--progress`：ਟ੍ਰਾਂਸਫਰ ਪ੍ਰੋਗਰੈਸ ਟੀਲੀਮੈਟਰੀ ਔਪਟਪੁੱਟ।
- `-n`, `--dry-run`：ਸਿੰਕ ਪਲੈਨ ਦੀ ਡ੍ਰਾਈ-ਰਨ, ਡਿਸਕ ਫਾਈਲਾਂ ਨਾ ਲੇਖੋ ਜਾਂ ਡਿਲੀਟ ਕਰੋ।
- `--stall-timeout <SECS>`：ਨਿਰਧਾਰਿਤ ਸਕੰਡਾਂ ਤੋਂ ਜ਼ਿਆਦਾ ਕੋਈ ਇੰਕ੍ਰੀਮੈਂਟਲ ਬਾਈਟ ਨਾ ਆਉਣ ਜਾਂ ਡਿਸਕ-ਵਾਈਤ ਨਾ ਹੋਣ 'ਤੇ ਅਵੋਰਟ ਕਰੋ (ਡੀਫੌਲਟ `60`, `0` ਡਿਸੇਬਲ)।
- `--exclude <PATTERN>`：ਵਾਈਲਡਕਾਰਡ ਪੈਟਰਨ ਨਾਲ ਪਾਥ ਐਕਸਕਲੂਡ, ਬਾਰ-ਬਾਰ ਡਿਸਾਈਨ ਕਰ ਸਕਦੇ ਹੋ।
- `--subdir <PATH>`：ਸਿੰਕ ਸਕੋਪ ਨੂੰ ਰਿਲੇਟਿਵ ਸਬ-ਡਾਇਰੈਕਟਰੀ ਤੱਕ ਸੀਮਿਤ ਕਰੋ।
- `--no-gitignore`：`.gitignore` ਨਾ ਪੜ੍ਹੋ।
- `--ignore-file <PATH>`：ਕਸਟਮ ਇਗਨੋਰ ਰੂਲ ਫਾਈਲ ਨਿਰਧਾਰਤ ਕਰੋ।
- `--delete`：ਕੰਟਰਾ-ਸਾਈਡ ਨੂੰ ਡਿਲੀਸ਼ਨ ਓਪਰੇਸ਼ਨ ਸਿੰਕ ਕਰੋ।
- `--conflict <POLICY>`：ਕਨਫਲਿਕਟ ਰਿਜ਼ੋਲੂਸ਼ਨ, ਚੋਣ `newest` (ਡੀਫੌਲਟ) ਜਾਂ `keep-both`।
- `--watch`：ਫਾਈਲ ਸਿਸਟਮ ਬਦਲਾਅ ਦੀ ਲਗਾਤਾਰ ਨਿਗਰਾਨੀ ਕਰੋ ਅਤੇ ਇੰਕ੍ਰੀਮੈਂਟਲ ਸਿੰਕ ਕਰੋ।

### ਟ੍ਰਾਂਸਫਰ ਅਤੇ ਕਨੈਕਸ਼ਨ

- `-p`, `--ssh-port <PORT>`：SSH ਕਨੈਕਸ਼ਨ ਪੋਰਟ ਓਵਰਰਾਈਡ।
- `-i`, `--identity <KEY_PATH>`：SSH ਪ੍ਰਾਈਵੇਟ ਕੀ ਨਿਰਧਾਰਤ ਕਰੋ, ਬਾਰ-ਬਾਰ ਡਿਸਾਈਨ ਕਰ ਸਕਦੇ ਹੋ।
- `--remote-bin <BIN>`：ਰਿਮੋਟ 'ਤੇ ਚਲਣ ਵਾਲੇ `msync` ਦਾ ਪਾਥ, ਡੀਫੌਲਟ `msync`।
- `--strict-host-key <POLICY>`：SSH ਹੋਸਟ ਕੀ ਪੋਲਿਸੀ, ਚੋਣ `accept-new` (ਡੀਫੌਲਟ), `strict`, `insecure`।
- `--tcp-only`：UDP ਹੋਲ ਪੰਚਿੰਗ ਸਕਿਪ, SSH ਰਾਹੀਂ ਕੋਰਡੀਨੇਟ ਕਰਕੇ [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ਮਲਟੀ-ਪਾਥ TCP ਅਗਰੀਗੇਸ਼ਨ ਐਨੇਬਲ।
- `--ports <N>`：ਅਗਰੀਗੇਟ ਪਾਰਲਲ UDP ਪੋਰਟਾਂ ਦੀ ਗਿਣਤੀ, ਰੇਂਜ਼ `1..=8`, ਡੀਫੌਲਟ `4`।
- `--tcp-conns <N>`：TCP ਬੈਕਫਾਲ ਜਾਂ `--tcp-only` ਹੇਠ ਪਾਰਲਲ TCP ਕਨੈਕਸ਼ਨਾਂ ਦੀ ਗਿਣਤੀ, ਰੇਂਜ਼ `1..=6`, ਡੀਫੌਲਟ `3`, ਇੱਕੋ ਰੈਂਡਮ ਲਿਸਟਨਿੰਗ ਪੋਰਟ ਸਾਂਝਾ।
- `--workers <N>`：ਕੰਪਿਊਟ ਥ੍ਰੈਡਾਂ ਦੀ ਗਿਣਤੀ, `0` ਆਟੋ-ਅਸਾਈਨ।
- `--no-pin`：CPU ਪਿੰਨਿੰਗ ਅਫਿਨੀਟੀ ਡਿਸੇਬਲ।
- `--cc <MODE>` : ਕੰਜੈਸ਼ਨ ਕੰਟਰੋਲ ਮੋਡ, ਚੋਣਯੋਗ `highspeed` (ਡਿਫੌਲਟ), `smooth`, `balanced`।
- `--compress <LEVEL>` : `zstd` ਪੱਧਰ, ਚੋਣਯੋਗ `auto` (ਡਿਫੌਲਟ), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`।

### ਪ੍ਰਮਾਣਿਕਰਨ ਅਤੇ ਆਉਟਪੁੱਟ

- `--secret <TEXT>` : ਸਿੱਧੇ ਕਨੈਕਸ਼ਨ ਮੋਡ ਲਈ ਸਾਂਝੀ ਚਾਬੀ।
- `--secret-ro` : ਸਿਰਫ਼ ਪੜ੍ਹਨ ਦੀ ਇਜਾਜ਼ਤ ਨਾਲ ਪ੍ਰਮਾਣਿਕਰਨ।
- `--secret-file <PATH>` : ਫਾਈਲ ਤੋਂ ਸਾਂਝੀ ਚਾਬੀ ਪੜ੍ਹੋ।
- `--insecure-dev-secret` : ਅੰਦਰੂਨੀ ਵਿਕਾਸ ਚਾਬੀਆਂ ਦੀ ਇਜਾਜ਼ਤ, ਸਿਰਫ਼ ਲੋਕਲ ਟੈਸਟਿੰਗ ਲਈ।
- `--json` : ਟ੍ਰਾਂਸਮਿਸ਼ਨ ਟੈਲੀਮੈਟਰੀ ਨੂੰ JSON ਵਿੱਚ ਆਉਟਪੁੱਟ ਕਰੋ।
- `-V`, `--version` : ਵਰਜਨ ਜਾਣਕਾਰੀ ਦਿਖਾਓ।

### ਸਬ-ਕਮਾਂਡ

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>` : ਡਾਇਰੈਕਟਰੀ 'ਤੇ ਲਿਸ਼ਨ ਕਰੋ; `--once` ਮੁੱਲ `--max-sessions 1` ਦੇ ਬਰਾਬਰ ਹੈ।
- `push <SRC> <PEER> [REMOTE_SUBDIR]` : ਡਾਇਰੈਕਟਰੀ ਜਾਂ ਇੱਕ ਫਾਈਲ ਪੁਸ਼ ਕਰੋ।
- `pull <PEER> <DST> [REMOTE_SUBDIR]` : ਲੋਕਲ ਡਾਇਰੈਕਟਰੀ ਵਿੱਚ ਪੱਲ ਕਰੋ।
- `sync <LOCAL_DIR> <PEER>` : ਦੋ-ਤਰਫ਼ਾ ਸਿੰਕ ਕਰੋ।
- `probe` : ਮਸ਼ੀਨ ਦੇ NAT ਅਤੇ ਇੰਟਰਫੇਸ ਪ੍ਰੋਫਾਈਲ ਆਉਟਪੁੱਟ ਕਰੋ, `--json` ਨਾਲ ਵਰਤਿਆ ਜਾ ਸਕਦਾ ਹੈ।

## ਪਰਫਾਰਮੈਂਸ ਮੁਲਾਂਕਣ ਵੇਰਵਾ

${ ./bench/pairwise.md }

${ ./bench/local.md }

> ਇਕੱਲੀ ਮਸ਼ੀਨ 'ਤੇ Criterion ਮਾਈਕ੍ਰੋ-ਬੈਂਚਮਾਰਕ (macOS arm64) : 64 MiB ਮਿਸ਼ਰਤ ਲੋਡ ਦੀ ਇੱਕ ਪਾਸ 'ਤੇ FastCDC + BLAKE3 ਲਗਭਗ 966 MiB/s; 100,000 ਸਮਤਲ ਇੰਡੈਕਸ ਇਨਸਰਸ਼ਨ ਲਗਭਗ 21.1 ms (4.7 M ਪ੍ਰਤੀ ਸਕਿੰਟ)।

${ ./bench/detail.md }
