# Cross-Platform Multipath Terminal for Weak Networks

`bbb` is a cross-platform interactive terminal and single-line command execution tool for weak networks. It uses [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) to bootstrap the SSH control plane and automatically launch the remote session, [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) to simultaneously attempt four-channel UDP hole punching across public IPv4 / IPv6, overlay networks, and LAN, as well as shared TCP aggregation, and [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) to provide state synchronization, cursor-style passthrough, and local keystroke prediction.

All sessions share the same background daemon port pool. After switching between Wi-Fi and cellular networks or experiencing a temporary outage, it automatically re-punches holes and restores the original session, without exiting the remote terminal or reloading `tmux`.

## Performance Comparison

${ ./bench/overview.md }

## Installation

Run `bbb` on both ends. You can build it in this repository and distribute it according to the `~/.config/action` configuration, or compile it locally:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Usage

The syntax for interactive login and single-line commands is identical to `ssh`; when a TTY and remote command are involved, a PTY is automatically allocated or skipped according to SSH conventions.

```bash
# Log in interactively to a remote terminal
bbb user@host

# Execute a single-line remote command (no PTY allocated)
bbb user@host ls -la

# Force PTY allocation to enter a remote interactive program
bbb -t user@host tmux attach

# Connect directly to a known daemon port and session UUID without SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Restart the remote daemon (run after upgrading remote bbb)
bbb --restart user@host

# Restart only the local daemon
bbb --restart

# View local bbb processes, connections, and hole-punching status
bbb --status

# Also view remote host status (fetch a one-time snapshot over SSH)
bbb --status user@host

# Machine-readable output
bbb --status --json
```

If the client and remote `bbb` use incompatible bootstrap protocols, a version mismatch is reported directly during bootstrapping, with no silent downgrade. After upgrading the binaries on both ends, use `bbb --restart user@host` to make the remote daemon switch to the new binary; restarting terminates sessions currently running on that daemon.

### Command-Line Options

- `-t`, `--tty`: Force pseudo-terminal allocation even when a remote command is specified.
- `-T`, `--no-tty`: Disable pseudo-terminal allocation; cannot be combined with `-t`.
- `-p`, `--port <PORT>`: Override the remote SSH port.
- `-i`, `--identity <PATH>`: Specify the SSH private key path.
- `--ssh-host-key <POLICY>`: SSH host key policy; options are `strict`, `accept-new` (default), and `no`.
- `--remote-bin <BIN>`: Name of the `bbb` executable launched remotely over SSH; defaults to `bbb`.
- `--predict <MODE>`: Local echo prediction; options are `always` (default), `adaptive`, `never`, and `experimental`.
- `--ports <N>`: Number of UDP ports bound concurrently per address family, in the range `1..=8`; defaults to `4`.
- `--tcp-only`: Disable UDP hole punching and use the shared TCP channel directly.
- `--timeout <SEC>`: Number of seconds with neither heartbeats nor data packets before the remote session PTY is reclaimed; defaults to `86400`, and `0` disables reclamation.
- `--daemon-idle <SEC>`: Number of seconds after the session count reaches zero before the daemon exits and removes its socket; defaults to `60`, and `0` keeps it running indefinitely.
- `--sock <PATH>`: Override the Unix socket path for the local per-user daemon.
- `--restart`: Restart the per-user daemon; with `[user@]host`, restart that host over SSH; without it, restart the local machine.
- `--direct <ADDR>`: Connect directly to a running daemon's UDP/TCP endpoint without SSH.
- `--uuid <HEX>`: A 32-character hexadecimal session key for use with `--direct`.
- `--status`: Output local daemon and session status; with `[user@]host`, also output remote status.
- `--json`: Output `--status` or `--ls` results as JSON.
- `--daemon`: Explicitly start in background shared-port daemon mode.
- `--serve-session`: Perform `MPCTL1` frame bootstrapping over standard input/output and hand a single session over to the per-user daemon.
- `--ls`: List live sessions in the local per-user daemon.
- `--attach <ID>`: Reattach to the PTY of a live local session and synchronize the full screen from frame 0; in a TTY, use `Ctrl-^ d` to detach while keeping the remote session alive, or `Ctrl-^ .` to disconnect.
- `--kill <ID>`: Terminate the live session with the specified 32-character hexadecimal session ID.

### Viewing Status

`bbb --status` reads versioned snapshots written by each process into the runtime directory, by default `<socket 目录>/bbb-stat/<pid>.stat`, refreshed every second and cleaned up 30 seconds after the process exits or loses contact. Therefore:

- No new IPC messages are added between `--status` and the daemon, so there is no protocol-version coupling;
- Status remains readable while the daemon is hung or before the network recovers;
- Snapshot size has a fixed upper bound, and the path table holds at most 32 entries, so it does not grow linearly with the number of paths.

The output has three sections: `daemon` lists listening ports, session count, and idle-exit policy; `client` lists the peer, session duration, phase, RTT/loss, cumulative send/receive totals, and path count; `paths` lists, by slot, lane type, status, RTT, loss, window, in-flight data, cumulative send/receive totals, and local/peer addresses. Output is colorized by status in a terminal; when not in a terminal or when `--json` is used, plain text or JSON is emitted.

### Recovery Under Weak Network Conditions

Recovery is enabled by default and requires no configuration. The client declares a loss of contact after 600 ms of silence and recovers in the following order:

1. Re-punch holes using the most recently known candidate addresses (UDP, 2.5-second budget);
2. At the same time, connect directly to the peer's shared TCP port; whichever succeeds first wins;
3. If both fail, bootstrap again over SSH: launch `--serve-session` on the remote side, exchange both peers' latest hole-punching profiles, have the server re-punch holes toward the client's new address, and hot-add the new link to the same mpath session (UUID unchanged, remote PTY and stream state preserved).

Loss of contact is determined by packets received by the client. To prevent idle sessions from being misclassified, the daemon forcibly sends a status synchronization (PTY) or a 2-byte heartbeat (exec) every second while idle, and immediately replies to every client heartbeat; recovery begins only when both directions are truly silent. Step 3 uses SSH—an ordinary outbound TCP connection—to renegotiate candidate addresses. The server's `CreateSession` is idempotent for the same uuid: it only re-punches holes and does not recreate the session. The total budget for a single recovery is 60 seconds; after failure, retries use backoff delays of 2/3/5/8/10 seconds.

If the server-side session no longer exists (for example, because the remote `--timeout` expired or the daemon restarted), re-bootstrapping creates a new session, the old link's `conv_id` no longer matches, and recovery fails; in this case, clean up with `bbb --restart user@host` and reconnect.

Diagnostic switches (do not set during normal use): `BBB_ROAM_TEST_SEC=<seconds>` forces a recovery when the session reaches that number of seconds; `BBB_ROAM_TEST_SSH_ONLY=1` skips the first two steps and only re-bootstraps over SSH.

### Daemon and Security

- After canonicalization, the socket directory is checked for ownership and `0700` permissions; the socket itself is `0600`.
- Before the first packet, clients with a different UID are rejected using `SO_PEERCRED` (Linux) / `getpeereid` (macOS).
- The daemon takes over stale sockets only when the command-line `--sock` exactly matches its own path and the peer has exited or is unresponsive.
- Linux uses `pidfd_open` + `pidfd_send_signal`; on other Unix systems, identity is reverified in the background, eliminating TOCTOU issues caused by PID reuse.
- PTY input, exec stdin (Unix), and daemon output queues all have a 4 MiB backpressure limit to avoid blocking or overwhelming the entire machine.

## Benchmark Details

${ ./bench/detail.md }
