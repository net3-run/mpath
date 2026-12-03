# 다중 소스 DoH 재귀 이름 해석

`mpath-doh`는 [hio](https://atomgit.com/net3/hio) 단일 코어 완료 기반 비동기 런타임 위에서 RFC 8484 DoH 리졸버를 구현합니다. 시작 시 중국 내(알리바바, 텐센트, 360) 및 해외(Cloudflare, Google, Quad9) 암호화 노드의 부트스트랩 IP가 내장되어 있어, 평문 DNS 없이도 동시 경쟁 방식으로 이름을 해석할 수 있습니다.

남부에서는 적응형 헤징 스케줄링, TTL로 제한된 캐시 및 포이즈닝 필터링을 통해 가용성과 지연 성능을 보장하며, 전체 경로에서 `Arc`, 잠금 또는 원자 연산을 사용하지 않습니다.

## 사용법 및 인터페이스

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // 다중 소스 경쟁 방식 리졸버를 생성하며, 중국 내 및 해외 DoH 노드의 정적 IP를 내장합니다
    let resolver = DohResolver::new(DohCfg::default());
    // AAAA 및 A 레코드를 동시에 조회하고, 오염된 주소나 비공인 주소를 자동으로 필터링합니다
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### 리졸버 생성

`DohResolver::new`는 `DohCfg`에 따라 스레드 로컬 리졸버를 생성합니다. 각 업스트림에는 독립적인 bootstrap IP 허용 목록이 바인딩되며, 기본적으로 중국 내 노드를 우선시하고 통신사별로 그룹화한 뒤 순서를 섞습니다.

### 이름 해석 메서드

`resolve_a`, `resolve_aaaa`, `resolve_txt` 및 `resolve_dual`은 모두 동시 헤징 방식으로 경쟁 조회를 수행합니다. `NxDomain`에 해당하면 권한 있는 부정 응답의 의미를 보존하며, `resolve_dual`은 AAAA 및 A 쿼리를 동시에 별내어 듀얼 스택에서 첫 패킷의 연결 설정 지연을 줄입니다.

### 응답 필터링

`is_sane_dns_ip`는 응답 주소가 전 세계적으로 라우팅 가능한 공인 IP 범위에 속하는지 검증하고, 사설 네트워크 대역, CGNAT(`100.64.0.0/10`), Fake-IP, Teredo 및 일반적인 DNS 포이즈닝 블랙홀 IP를 차단합니다.
