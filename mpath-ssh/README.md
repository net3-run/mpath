[![license](https://img.shields.io/badge/license-MulanPSL--2.0-blue.svg)](https://license.coscl.org.cn/MulanPSL2)

# 远程控制面传输

`mpath-ssh` 在 `hio` 异步运行时上直接实现 SSHv2 协议栈，不依赖外部 `ssh` 子进程或 `tokio`。它可以在远端拉起服务端，并通过标准输入输出传递 [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) 控制信令。

支持 `curve25519-sha256` 密钥交换，`chacha20-poly1305@openssh.com`、`aes256-gcm@openssh.com` 与 `aes128-gcm@openssh.com` 认证加密，OpenSSH 配置与 `known_hosts` 主机校验，以及 `ssh-agent`、密钥文件和密码认证。

- [使用与接口](#使用与接口)
  - [远端目标解析](#远端目标解析)
  - [SSH 客户端与执行通道](#ssh-客户端与执行通道)
  - [控制通道](#控制通道)
  - [主机密钥策略](#主机密钥策略)

## 使用与接口

```rust
//! 演示解析远端目标、读取 OpenSSH 配置规则、转义远端命令并初始化 `SshTarget`。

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

### 远端目标解析

`parse_remote_spec` 解析 `user@host:path`、`[ipv6]:path` 与 `ssh://` 形式。`SshTarget` 结合 `~/.ssh/config`（含 `ProxyJump` 与 `RequestTTY`）和命令行覆盖参数，生成最终连接目标。

### SSH 客户端与执行通道

`SshClient` 基于 `hio` 异步 TCP 流完成传输握手，支持密钥文件、`ssh-agent` 或密码认证（`SshAuthConfig` 的 `Debug` 输出全量脱敏，会话销毁时清零 AEAD、`Poly1305` 与 `PadRng` 密钥材料）。

`SshExecChannel` 在单条连接上打开远端执行通道，按字节窗口双向读写标准流；支持迭代式多跳 `ProxyJump`（深度上限 8）与按传输字节或时长触发的客户端主动 KEX 密钥轮换，strict-KEX 下序号重置并唤醒等待任务。启用 `test-util` 特性可导出可复用的 `MockSshServer` 测试替身。

### 控制通道

- `SshControlChannel`：在已认证的 `SshExecChannel` 上建立 `ControlChannel`，读取 `MPCTL1\n` 前导帧，收发长度前缀的 [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) 控制消息；远端缺失可执行文件（退出码 127）时返回安装提示错误。
- `StdioControlChannel`：服务端实现，基于标准输入输出管道收发带 4 字节大端长度前缀的 [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) 控制消息。

### 主机密钥策略

`HostKeyPolicy` 控制 `~/.ssh/known_hosts` 的验签行为：`Strict` 严格匹配，`AcceptNew` 首次信任并写入，`Insecure` 跳过验证。

