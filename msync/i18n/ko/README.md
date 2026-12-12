# 다중 경로 증분 파일 동기화

`msync`는 지연 시간이 길고 패킷 손실이 무작위로 발생하며 여러 네트워크 디렉터리에 분산 배포되는 환경을 위한 증분 동기화 명령줄 도구이며, 임베디드 라이브러리로도 사용할 수 있습니다.

[mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh)를 통해 제어 채널을 구축하고 원격지에서 수신 측을 자동으로 실행하며, 듀얼 스택 공용망과 오버레이망의 4개 채널을 통해 동시 펀칭 전송을 수행합니다. 펀칭에 실패하면 [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)의 다중 TCP 집계로 회귀하고, DPLPMTUD를 사용하여 경로 MTU를 적응적으로 탐색합니다.

데이터 평면에서는 FastCDC 콘텐츠 분할, 범위 요약 비교, 0 RTT 증분 직접 전송 및 제로 카피 `Bytes` 프레임 스트림을 사용하며, 실제 라인 속도에 맞춰 `zstd`를 투명하게 전달합니다. 디렉터리 인덱스는 평탄 정렬 테이블과 접두사 요약으로 구성되며, 대용량 파일 분할, BLAKE3 루트 해시 및 분할 요약은 모두 한 번의 디스크 읽기 내에서 완료됩니다.

## 성능 비교

${ ./bench/overview.md }

## 설치

클라이언트와 원격 수신기 모두 `msync`를 설치해야 합니다. 원격지에 설치되지 않은 경우 명령줄은 종료 코드 `127`과 설치 안내를 반환합니다.

```bash
cargo install msync
```

비동기 증분 동기화 라이브러리로만 통합하는 경우 `Cargo.toml`에서 기본 `cli` 기능을 비활성화할 수 있습니다(`default-features = false`).

## 사용법

위치 매개변수 구문은 일반적인 디렉터리 동기화 도구와 동일합니다. SSH를 통해 제어 채널을 처음 구축한 후에는 자동으로 펀칭 및 동시 전송이 완료됩니다.

```bash
# 로컬 디렉터리를 원격지로 푸시
msync -avz ./src user@host:/srv/assets

# 증분 계획 미리보기 및 로그·임시 파일 제외
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# 원격지에서 로컬 디렉터리로 가져오기
msync -avz user@host:/srv/assets ./dst
```

직접 연결 모드는 원격지에서 여러 UDP 포트를 리스닝하며, 클라이언트는 하나의 진입 주소만 제공하면 됩니다. 핸드셰이크 단계에서 자동으로 모든 포트로 확장됩니다.

```bash
# 원격지 리스닝; :0은 시스템이 포트를 할당하고 세션 간에 고정
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# 푸시, 가져오기 또는 양방향 동기화
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# 로컬 NAT 유형 및 듀얼 스택/오버레이망 후보 주소 탐색
msync probe
msync probe --json
```

### 임베디드 라이브러리

```rust
//! 단일 스레드 `hio` 런타임에서 `StandaloneSecretAuth`, `bind_listener`, `serve_conn`, `run_pull`을 사용하여 로컬 루프백 가져오기 동기화를 수행하는 예시입니다.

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

## 보안

직접 연결 UDP/TCP 모드는 공유 키(`--secret` 또는 `--secret-file`)를 반드시 제공해야 하며, 누락 시 즉시 오류를 내고 종료됩니다. 내장 기본값으로 회귀하지 않습니다. 로컬 테스트에서만 `--insecure-dev-secret`을 사용할 수 있습니다. 라이브러리 호출 시 `SyncConfig::session_key`가 설정되지 않으면 경고가 표시되고 공개 개발 키가 사용되므로, 운영 환경에서는 반드시 명시적으로 전달해야 합니다.

데이터 평면은 세션 키로부터 방향성 AES-256-GCM 암호화를 파생하여 패킷별로 검증하고 재생 공격을 방지하며, 위조되거나 조작된 제어 프레임은 복호화 단계에서 거부됩니다. 키는 `Debug` 출력에서 마스킹되며, 해제 시 제로화됩니다.

디스크 경로 해석은 동기화 루트 디렉터리의 파일 디스크립터를 기준으로 합니다. Linux에서는 `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`를 우선적으로 사용하고, 기타 Unix에서는 단계적으로 `O_NOFOLLOW`로 검증하여 심볼릭 링크 탈출을 방지합니다. 검증과 이후 경로에 따른 파일 열기 사이에는 여전히 동시 교체 창이 존재하므로, TOCTOU를 완전히 제거하려면 디스크 쓰기 및 읽기를 전체 fd 상대 작업으로 변경해야 하며, 이는 향후 개선 사항입니다.

## 상태 캐시

동기화 루트 디렉터리 아래의 `.msync/`에는 분할 인덱스와 동기화 기준선이 저장되어 변경되지 않은 파일을 건너뛸 수 있습니다. 상태 파일에는 16바이트 검증 트레일러가 포함되며, 작성 후 동기화되어 디스크에 기록되고 부모 디렉터리가 새로고침됩니다. 전원 차단 또는 파일 절단으로 손상된 캐시는 로드 시 폐기되고 첫 동기화 기준으로 재구축됩니다.

동일 디렉터리에서는 한 번에 하나의 쓰기 세션만 허용됩니다. `.msync/state.lock`은 `File::try_lock`으로 선점되며, 두 번째 작성자는 즉시 오류를 발생시킵니다. 시연 모드에서는 이 디렉터리가 생성되지 않습니다.

## 매개변수

### 공통 매개변수

- `-a`, `--archive`: 아카이브 동기화 사전 설정, 호환성 모드 플래그이며 디렉터리 재귀를 활성화합니다.
- `-r`, `--recursive`: 디렉터리 재귀 스캔(기본 활성화).
- `-z`: `zstd` 전송 압축 사전 설정 활성화.
- `-v`, `--verbose`: 전송 통계 상세 정보 출력.
- `-q`, `--quiet`: 오류가 아닌 출력 억제.
- `-P`, `--progress`: 전송 진행률 원격 측정 정보 출력.
- `-n`, `--dry-run`: 동기화 계획 시연, 디스크 파일 쓰기 또는 삭제 없음.
- `--stall-timeout <SECS>`: 증분 바이트가 도착하지 않거나 디스크 기록이 지정된 초를 초과하면 중단(기본 `60`, `0`은 비활성화).
- `--exclude <PATTERN>`: 와일드카드 패턴에 따라 경로 제외, 반복 지정 가능.
- `--subdir <PATH>`: 동기화 범위를 상대 하위 디렉터리로 제한.
- `--no-gitignore`: `.gitignore` 읽지 않음.
- `--ignore-file <PATH>`: 사용자 지정 무시 규칙 파일 지정.
- `--delete`: 상대방에게 삭제 작업 동기화.
- `--conflict <POLICY>`: 충돌 해결 정책, `newest`(기본) 또는 `keep-both` 선택 가능.
- `--watch`: 파일 시스템 변경 사항을 지속적으로 감시하고 증분 동기화.

### 전송 및 연결

- `-p`, `--ssh-port <PORT>`: SSH 연결 포트 덮어쓰기.
- `-i`, `--identity <KEY_PATH>`: SSH 개인 키 지정, 반복 지정 가능.
- `--remote-bin <BIN>`: 원격지에서 실행되는 `msync` 경로, 기본값 `msync`.
- `--strict-host-key <POLICY>`: SSH 호스트 키 정책, `accept-new`(기본), `strict`, `insecure` 선택 가능.
- `--tcp-only`: UDP 펀칭 건너뛰고 SSH를 통해 [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) 다중 TCP 집계를 활성화.
- `--ports <N>`: 집계할 동시 UDP 포트 수, 범위 `1..=8`, 기본값 `4`.
- `--tcp-conns <N>`: TCP 회귀 또는 `--tcp-only` 시의 동시 TCP 연결 수, 범위 `1..=6`, 기본값 `3`, 단일 랜덤 리스닝 포트 공유.
- `--workers <N>`: 계산 스레드 수, `0`은 자동 할당.
- `--no-pin`: CPU 코어 친화성 바인딩 비활성화.
- `--cc <MODE>`: 혼잡 제어 모드. `highspeed`(기본값), `smooth`, `balanced` 중 선택 가능.
- `--compress <LEVEL>`: `zstd` 레벨. `auto`(기본값), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high` 중 선택 가능.

### 인증 및 출력

- `--secret <TEXT>`: 직접 연결 모드의 공유 키.
- `--secret-ro`: 읽기 전용 권한으로 인증.
- `--secret-file <PATH>`: 파일에서 공유 키를 읽기.
- `--insecure-dev-secret`: 내장 개발 키 허용. 로컬 테스트 전용.
- `--json`: 전송 원격 측정 데이터를 JSON 형식으로 출력.
- `-V`, `--version`: 버전 정보 표시.

### 하위 명령

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: 디렉터리 리스닝. `--once`는 `--max-sessions 1`과 동일.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: 디렉터리 또는 단일 파일 푸시.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: 로컬 디렉터리로 풀.
- `sync <LOCAL_DIR> <PEER>`: 양방향 동기화.
- `probe`: 로컬 NAT 및 인터페이스 프로파일 출력. `--json`과 함께 사용 가능.

## 성능 평가 상세

${ ./bench/pairwise.md }

${ ./bench/local.md }

> 단일 기기 Criterion 마이크로 벤치마크(macOS arm64): 64 MiB 혼합 부하 1회 실행 시 FastCDC + BLAKE3 약 966 MiB/s, 10만 개 플랫 인덱스 삽입 약 21.1 ms(4.7 M 건/s).

${ ./bench/detail.md }
