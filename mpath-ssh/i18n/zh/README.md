# 远程控制面传输客户端

基于 `compio` 完成式异步驱动直接实现 SSHv2 协议栈，不依赖外部 `ssh` 子进程或 `tokio`，即可在远端拉起服务端并通过标准输入输出传递 [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) 控制信令。

支持 `curve25519-sha256` 密钥交换、`chacha20-poly1305@openssh.com` / `aes256-gcm@openssh.com` / `aes128-gcm@openssh.com` 认证加密、OpenSSH 配置与 `known_hosts` 主机校验，以及 `ssh-agent`、密钥文件与密码认证。

## 使用与接口

```rust
//! Demonstrates parsing a remote SSH destination, resolving OpenSSH config rules,
//! quoting remote server commands, and constructing `SshControlBootstrap`.

use mpath_ssh::{
  HostKeyPolicy, RemoteSpec, SshAuthConfig, SshControlBootstrap, SshTarget, parse_remote_spec,
  parse_ssh_config, shell_quote,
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

  let remote_cmd = format!(
    "{} --server --dir {}",
    shell_quote("msync"),
    shell_quote(&path)
  );
  let bootstrap = SshControlBootstrap::new(
    target,
    SshAuthConfig::default(),
    "msync".into(),
    remote_cmd,
  );
  println!(
    "target={} remote_cmd={}",
    bootstrap.target.hostname, bootstrap.remote_cmd
  );
  aok::OK
}
```

### `parse_remote_spec` / `SshTarget`

解析 `user@host:path`、`[ipv6]:path` 与 `ssh://` 远端路径格式，并结合 `~/.ssh/config` 与命令行覆盖参数生成连接目标。

### `SshClient` / `SshExecChannel`

建立异步传输握手、执行公钥或密码认证，在单条连接上打开远端执行通道并按字节窗口双向读写标准流。

### `SshControlBootstrap` / `SshControlChannel`

客户端实现 `ControlBootstrap`，执行远端指令并等待 `MPCTL1\n` 前导帧；未安装目标二进制（退出码 `127`）时返回提示错误。

### `StdioControlChannel`

服务端实现 `ControlChannel`，基于标准输入输出管道收发带 4 字节大端长度前缀的 [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) 控制消息。

### `HostKeyPolicy`

控制 `~/.ssh/known_hosts` 验签行为，支持严格匹配（`Strict`）、首次信任写入（`AcceptNew`）与跳过验证（`Insecure`）。
