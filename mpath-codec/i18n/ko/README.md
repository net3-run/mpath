# 경량 바이너리 인코딩/디코딩

`mpath-codec`는 전송 프로토콜에 대한 수작업 작성의 빅엔디안 인코딩/디코딩 원어를 제공합니다: 고정 길이 정수, 표준 LEB128 가변 길이 정수, RFC 9000 QUIC 2비트 접두 가변 길이 정수, 그리고 제로코피 슬라이싱이 가능한 `Reader`.

`Encode` / `Decode` 트레이트를 통해 사용자 정의 타입을 연결하며, 직렬화 프레임워크에 의존하지 않고 중간 버퍼를 할당하지 않습니다.

## 사용 및 인터페이스

```rust
//! Writer/Reader 왕복 인코딩/디코딩 및 QUIC 가변 길이 정수 데모.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // 표준 LEB128 가변 길이 정수와 문자열 쓰기
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // 동일한 버퍼에서 제로코피로 읽기
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // RFC 9000 QUIC 2비트 접두 가변 길이 정수
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` 및 `Decode`

`Encode::encode(&self, w: &mut Writer)`는 호출자 버퍼에 쓰며, `Decode::decode(&mut Reader)`는 슬라이스에서 읽습니다.

고정 길이 정수, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` 및 2-튜플에 이미 구현되어 있습니다. 바이트 문자열과 문자열 앞에는 LEB128 길이가 접두되며, `Option`은 `0` / `1`으로 표시하고, 정수는 모두 빅엔디안입니다.

`decode_exact`는 슬라이스 전체를 디코딩하고 꼬리 바이트를 거부합니다. `bytes` 특성을 활성화하면 `Bytes`를 추가로 지원합니다.

### `Writer` 및 `Reader`

`Writer::new(&mut [u8])`은 고정 버퍼에서 쓰며, 범위를 벗어나면 `BufferFull`을 반환합니다. `position` / `rewind`는 뒷채움 또는 재쓰기에 사용되고, `fill_u32_be`는 예약된 위치에 길이를 후서할 수 있습니다. `finish`는 쓰인 슬라이스를 반환합니다.

`Reader::new(&[u8])`으로 제로코피 읽기. `take(n)`는 차용 슬라이스를 반환하고, `take_rest`는 나머지 부분을 가져오며, `array::<N>()`은 고정 길이 배열을 복사하고, `skip`은 위치를 앞으로 이동시킵니다. `position` / `remaining` / `is_empty`는 경계 판단에 사용됩니다.

### 가변 길이 정수

`varint::encoded_len`은 LEB128 바이트 수를 계산합니다. `Writer::varint`와 `Reader::varint`는 각각 쓰기와 읽기를 담당하며, 디코딩은 비최단 인코딩을 거부합니다.

`varint::encode_quic` / `decode_quic`는 RFC 9000의 2비트 길이 접두 형식을 처리하고, `quic_len`은 필요한 바이트 수(1, 2, 4 또는 8)를 반환하며, `QUIC_MAX`는 최대값입니다.

### 유틸리티 함수

- `encode_vec` / `decode_vec`: 제한 없는 접두 벡터 인코딩/디코딩; 디코딩 용량은 나머지 바이트 수로 제약됩니다.
- `encode_slice` / `decode_vec_bounded`: 명시적 상한이 필요한 경우, 디코딩은 `max_len`과 나머지 바이트 수 모두로 제약됩니다.
- `encode_to_vec`: 새로 할당된 버퍼에 쓰며, `BufferFull`을 만나면 자동으로 배증합니다.
- `encode_u32_framed`: 한 번에 `[u32_be 길이 | 페이로드]`로 씁니다.
- `encode_vec_uninit`: 초기화되지 않은 용량에 직접 쓰며, 영 초기화를 피합니다.
