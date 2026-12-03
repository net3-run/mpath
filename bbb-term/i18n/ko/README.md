# 터미널 상태 기계, 상태 동기화 및 로컬 예측

`bbb-term`은 런타임과 외부 I/O가 없는 터미널 엔진으로, VT500/xterm/OSC 파서, 화면 차분 알고리즘, 상태 동기화 프로토콜(SSP), 적응형 키 입력 예측으로 구성되며 [autozstd](https://crates.io/crates/autozstd)와 [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)을 사용해 압축 인코딩을 수행한다.

서버는 터미널 출력을 그리드 상태로 파싱해 화면 차분 스냅샷만 전송하며, 클라이언트는 패킷 손실, 로밍 또는 고지연 네트워크에서도 일관된 화면으로 수렴할 수 있다.

## 성능

${ ./bench/overview.md }

## 사용법 및 인터페이스

```rust
//! `SspHost`, `SspClient`로의 분할 동기화, 화면 차분 및 로컬 입력 예측을 시연한다.

use std::time::{Duration, Instant};

use bbb_term::{
  PredictMode, PredictionEngine, Screen, SspClient, SspHost, decode_apply_diff, encode_diff_to_vec,
  render_ansi,
};
use mpath_codec::Reader;

fn main() -> aok::Result<()> {
  let start = Instant::now();
  let mut host = SspHost::new(80, 24);
  let mut client = SspClient::new(80, 24);
  let mut pred = PredictionEngine::new(PredictMode::Adaptive);
  pred.update_srtt(Duration::from_millis(60));

  // 클라이언트가 키 입력을 큐에 넣고 로컬 화면 계층에서 즉시 적응형 예측 에코를 수행한다
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // 원격 PTY가 문자를 에코하고 SSP 압축 상태 조각을 패키징한다
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // 클라이언트가 상태 조각을 재조립하고 확정된 로컬 예측을 수렴시킨다
  let mut latest_ack = 0;
  for pkt in frag_li {
    if let Some(upd) = client.on_wire_fragment(&pkt)? {
      latest_ack = upd.echo_ack;
    }
  }
  pred.cull(
    client.screen(),
    latest_ack,
    start + Duration::from_millis(30),
  );

  // 증분 상태 프레임을 인코딩해 로컬에서 재생한 다음 ANSI 제어 시퀀스를 생성해 터미널을 갱신한다
  let mut wire = Vec::new();
  encode_diff_to_vec(Some(&prev), client.screen(), &mut wire)?;
  let mut synced = prev.clone();
  decode_apply_diff(&mut synced, &mut Reader::new(&wire))?;

  let mut ansi = Vec::new();
  render_ansi(Some(&prev), &synced, &mut ansi);
  assert!(!ansi.is_empty());
  Ok(())
}
```

### 터미널 파싱 및 화면 그리드

- `VtParser::feed`: ASCII 연속 인쇄 가능 구간과 CSI / OSC / SGR / DECRQM / Kitty 키보드 프로토콜 / `DECSCUSR` 커서 스타일 시퀀스를 스캔해 `Screen`을 업데이트한다. DEC 특수 그래픽 문자 집합, `IRM` 삽입 모드, 사용자 정의 탭 정지 위치, 스크롤 영역 내 `CUU`/`CUD` 경계 클램핑과 `?5` 반전 표시, `?1007` 대체 스크롤, `?1048` 커서 저장 등의 모드를 처리한다.
- `Screen`: 기본/대체 버퍼와 스크롤 영역을 관리한다. 각 `Cell`은 8바이트로 고정되며 색상은 화면 단위로 공유되는 `StyleTable`에 저장되고, 200×60 화면은 약 96 KiB를 차지한다.
- 자소 클러스터: 결합 다이아크리틱, `U+200D` 폭 없는 결합자, `U+FE0F` 변형 선택자와 지역 깃발이 파싱, 차분 및 ANSI 렌더링 과정에서 온전하게 유지되며, 순수 텍스트 행에는 추가 메모리를 할당하지 않는다.

### 상태 차분 및 터미널 시퀀스 렌더링

- `encode_diff_to_vec` / `decode_apply_diff`: 행 단위 더티 영역과 최소 스크롤 힌트를 사용한 증분 프레임 인코딩/디코딩.
- `render_ansi`: `Vec<u8>`에 직접 쓰며 최소한의 커서 위치 지정, 색상 전환, 부분 지우기 및 반복 문자 `REP` 시퀀스만 출력한다. `DECSCNM` 반전 표시와 `?1007` 대체 스크롤은 모드 변경에 따라 외부 터미널에 동기화된다.

### 상태 동기화 프로토콜 및 입력 예측

- `SspHost` / `SspClient`: 8 ms 병합 윈도, 회선 속도에 따라 백오프 재전송하는 프레임 분할, 확인 기반 수렴 및 터미널 크기 동기화를 제공한다. `DEC 2026` 동기화 출력 중에는 전체 프레임을 집계하고, 프레임 손실 후에는 확인된 스냅샷에서 우선 재전송한다.
- `PredictionEngine`: `Adaptive`, `Always`, `Never`, `Experimental`의 네 가지 모드를 지원한다. 줄 내 삽입과 백스페이스는 커서 뒤의 텍스트를 통째로 오른쪽 또는 왼쪽으로 이동시키며, 넓은 문자와 자소 클러스터가 있는 줄은 덮어쓰기 방식으로 폴백한다. 새 문자는 왼쪽 셀의 스타일을 상속하고 서버에서 확인한 후 실제 스타일을 전파한다. 불일치가 발생하면 해당 예측 세대와 그 이후 세대만 무효화하며, 비밀번호 입력란처럼 에코가 없는 상황에서는 예측을 확정하지 않는다. 확정 전에는 예측을 끄지 않고(히스테리시스), 장시간 확정되지 않으면 밑줄로 지연을 표시한다. `StatusBanner`는 재연결 및 약한 네트워크 안내 표시줄을 렌더링할 수 있다.

## 성능 벤치마크 세부 내역

${ ./bench/detail.md }
