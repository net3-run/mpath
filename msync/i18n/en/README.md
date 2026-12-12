# Multi-Path Incremental File Synchronization

`msync` is an incremental synchronization CLI tool designed for high-latency, lossy, and cross-network directory distribution; it can also be used as an embedded library.

It establishes a control channel via [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) and automatically spawns the receiver on the remote side, performing concurrent hole-punching transfer over four channels across dual-stack public and overlay networks; if hole-punching fails, it falls back to [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) multiplexed TCP aggregation and uses DPLPMTUD to adaptively probe path MTU.

The data plane uses FastCDC content-defined chunking, range digest comparison, zero-RTT incremental direct push, and zero-copy `Bytes` frame streams, with adaptive `zstd` passthrough at true wire speed. The directory index is a flat sorted table with prefix digests; large-file chunking, BLAKE3 root hashing, and chunk digests are all completed within a single disk-read pass.

## Performance Comparison

${ ./bench/overview.md }

## Installation

Both the client and the remote receiver must have `msync` installed. If the remote end lacks it, the CLI returns exit code `127` with an installation hint:

```bash
cargo install msync
```

When integrating solely as an asynchronous incremental sync library, you can disable the default `cli` feature in `Cargo.toml` (`default-features = false`).

## Usage

Positional argument syntax is consistent with common directory sync tools. After the initial control channel is established over SSH, hole-punching and concurrent transfer complete automatically:

```bash
# Push local directory to remote
msync -avz ./src user@host:/srv/assets

# Preview the incremental plan and exclude logs and temp files
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# Pull from remote to local directory
msync -avz user@host:/srv/assets ./dst
```

In direct-connect mode, the remote listens on multiple UDP ports; the client only needs one entry address, and the handshake phase automatically expands to all ports:

```bash
# Remote listener; :0 has the OS assign a port, fixed across sessions
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# Push, pull, or bidirectional sync
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# Probe local NAT type and dual-stack/overlay candidate addresses
msync probe
msync probe --json
```

### Embedded Library

```rust
//! Demonstrates local loopback pull sync in a single-threaded `hio` runtime using `StandaloneSecretAuth`, `bind_listener`, `serve_conn`, and `run_pull`.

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

## Security

Direct UDP/TCP mode requires a shared secret (`--secret` or `--secret-file`); if missing, the tool exits with an error rather than falling back to a built-in default. `--insecure-dev-secret` is for local testing only. If a library call omits `SyncConfig::session_key`, it will warn and use the public development key; production environments must pass one explicitly.

The data plane derives directional AES-256-GCM encryption from the session key, with per-packet authentication and replay protection; tampered or forged control frames are rejected at the decryption stage. Keys are redacted in `Debug` output and zeroed on deallocation.

On-disk path resolution is anchored to the sync root directory's file descriptor: Linux prefers `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`, while other Unix systems validate each level with `O_NOFOLLOW` to block symlink escapes. A concurrent replacement window remains between validation and subsequent path-based opens; fully eliminating TOCTOU requires converting all on-disk I/O to fd-relative operations—a follow-up task.

## State Cache

The `.msync/` directory under the sync root stores the chunk index and sync baseline to skip unchanged files. State files carry a 16-byte checksum trailer; after writing, the file is fsynced and the parent directory is refreshed. A cache corrupted by power loss or truncation is discarded on load and rebuilt as a first sync.

Only one write session per directory is allowed at a time: `.msync/state.lock` is acquired via `File::try_lock`, and a second writer receives an immediate error. Dry-run mode does not create this directory.

## Options

### General Options

- `-a`, `--archive`: Archive sync preset, compatibility-mode flag, enables directory recursion.
- `-r`, `--recursive`: Recursively scan directories (enabled by default).
- `-z`: Enable the `zstd` transport compression preset.
- `-v`, `--verbose`: Print transfer statistics in detail.
- `-q`, `--quiet`: Suppress all output except errors.
- `-P`, `--progress`: Emit transfer progress telemetry.
- `-n`, `--dry-run`: Rehearse the sync plan without writing or deleting files on disk.
- `--stall-timeout <SECS>`: Abort if no incremental bytes arrive or are flushed to disk within the specified seconds (default `60`; `0` disables).
- `--exclude <PATTERN>`: Exclude paths by wildcard pattern; may be repeated.
- `--subdir <PATH>`: Restrict the sync scope to a relative subdirectory.
- `--no-gitignore`: Do not read `.gitignore`.
- `--ignore-file <PATH>`: Specify a custom ignore-rules file.
- `--delete`: Propagate deletions to the peer.
- `--conflict <POLICY>`: Conflict resolution policy, either `newest` (default) or `keep-both`.
- `--watch`: Continuously monitor filesystem changes and sync incrementally.

### Transport & Connection

- `-p`, `--ssh-port <PORT>`: Override the SSH connection port.
- `-i`, `--identity <KEY_PATH>`: Specify an SSH private key; may be repeated.
- `--remote-bin <BIN>`: Path to `msync` on the remote side; defaults to `msync`.
- `--strict-host-key <POLICY>`: SSH host-key policy, one of `accept-new` (default), `strict`, or `insecure`.
- `--tcp-only`: Skip UDP hole-punching; enable [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) multiplexed TCP aggregation coordinated over SSH.
- `--ports <N>`: Number of concurrent UDP ports for aggregation, range `1..=8`, default `4`.
- `--tcp-conns <N>`: Number of concurrent TCP connections for TCP fallback or `--tcp-only`, range `1..=6`, default `3`, sharing a single random listen port.
- `--workers <N>`: Number of compute threads; `0` means auto-allocate.
- `--no-pin`: Disable CPU core-pinning affinity.
- `--cc <MODE>`: Congestion-control mode, one of `highspeed` (default), `smooth`, or `balanced`.
- `--compress <LEVEL>`: `zstd` level, one of `auto` (default), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`.

### Authentication & Output

- `--secret <TEXT>`: Shared secret for direct-connect mode.
- `--secret-ro`: Authenticate with read-only permission.
- `--secret-file <PATH>`: Read the shared secret from a file.
- `--insecure-dev-secret`: Allow the built-in development key; local testing only.
- `--json`: Emit transfer telemetry as JSON.
- `-V`, `--version`: Display version information.

### Subcommands

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: Listen on a directory; `--once` is equivalent to `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: Push a directory or single file.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: Pull to a local directory.
- `sync <LOCAL_DIR> <PEER>`: Bidirectional sync.
- `probe`: Print the local NAT and interface profile; can be combined with `--json`.

## Performance Benchmark Details

${ ./bench/pairwise.md }

${ ./bench/local.md }

> Single-machine Criterion micro-benchmarks (macOS arm64): 64 MiB mixed payload, single-pass FastCDC + BLAKE3 at ~966 MiB/s; 100k flat-index inserts in ~21.1 ms (4.7 M entries/s).

${ ./bench/detail.md }
