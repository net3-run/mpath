# 원격 제어면 전송

`mpath-ssh`는 `hio` 비동기 런타임 위에서 외부 `ssh` 하위 프로세스나 `tokio`에 의존하지 않고 SSHv2 프로토콜 스택을 직접 구현합니다. 원격지에서 서버를 기동하고 표준 입력/출력을 통해 [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) 제어 시그널을 전달할 수 있습니다.

`curve25519-sha256` 키 교환, `chacha20-poly1305@openssh.com`·`aes256-gcm@openssh.com`·`aes128-gcm@openssh.com` 인증 암호화, OpenSSH 설정 및 `known_hosts` 호스트 검증, 그리고 `ssh-agent`·키 파일·비밀번호 인증을 지원합니다.

## 사용법 및 인터페이스

```rust
//! 원격 대상 파싱, OpenSSH 설정 규칙 읽기, 원격 명령 이스케이프 및 `SshTarget` 초기화를 시연합니다.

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

### 원격 대상 파싱

`parse_remote_spec`는 `user@host:path`·`[ipv6]:path`·`ssh://` 형식을 파싱합니다. `SshTarget`는 `~/.ssh/config`(`ProxyJump` 및 `RequestTTY` 포함)와 명령줄 덮어쓰기 파라미터를 결합하여 최종 연결 대상을 생성합니다.

### SSH 클라이언트 및 실행 채널

`SshClient`는 `hio` 비동기 TCP 스트림을 기반으로 전송 핸드셰이크를 완료하며, 키 파일·`ssh-agent`·비밀번호 인증을 지원합니다(`SshAuthConfig`의 `Debug` 출력은 전체 마스킹되며, 세션이 소거되면 AEAD·`Poly1305`·`PadRng` 키 재료가 모두 제로화됩니다).

`SshExecChannel`은 단일 연결 위에서 원격 실행 채널을 열고 바이트 윈도우에 따라 표준 스트림을 양방향으로 읽고 씁니다. 반복 다중 홉 `ProxyJump`(최대 깊이 8)와 전송 바이트 수 또는 시간 기준의 클라이언트 주도 KEX 키 순환을 지원합니다. strict-KEX 모드에서는 시퀀스 번호를 재설정하고 대기 태스크를 깨웁니다. `test-util` 기능을 활성화하면 재사용 가능한 `MockSshServer` 테스트 스텁을 내보낼 수 있습니다.

### 제어 채널

- `SshControlChannel`: 인증된 `SshExecChannel` 위에서 `ControlChannel`을 생성하고, `MPCTL1\n` 선행 프레임을 읽으며, 길이 접두사가 붙은 [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) 제어 메시지를 송수신합니다. 원격지에 실행 파일이 없어 종료 코드 127이 반환될 경우 설치 안내 오류를 반환합니다.
- `StdioControlChannel`: 서버 측 구현으로, 표준 입력/출력 파이프를 기반으로 4바이트 빅엔디안 길이 접두사가 붙은 [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) 제어 메시지를 송수신합니다.

### 호스트 키 정책

`HostKeyPolicy`는 `~/.ssh/known_hosts`의 서명 검증 동작을 제어합니다: `Strict`는 엄격하게 일치시켜야 하고, `AcceptNew`는 최초 신뢰 시 기록하며, `Insecure`는 검증을 건너뜁니다.
