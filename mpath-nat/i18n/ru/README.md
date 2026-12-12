# Классификация поведения NAT и кодирование/декодирование STUN

`mpath-nat` — библиотека для определения типа NAT без ввода-вывода: систематизирует адреса отображения, полученные в ходе STUN-зондирования, в 9 типов поведения NAT и на основе смещения порта определяет, является ли симметричный NAT предсказуемым и можно ли напрямую пробить туннель.

Тот же crate также предоставляет кодирование/декодирование пакетов привязки STUN по RFC 5389, разбор пакетов отображения портов NAT-PMP и PCP, а также EWMA и расчёт задержки с хеджированием для повторного использования при параллельных зондированиях.

## Использование и интерфейс

```rust
//! Демонстрация кодирования/декодирования пакетов привязки STUN и классификации поведения NAT.

use std::{error::Error, net::SocketAddr};

use mpath_nat::{NatClassifier, NatProbeInput, NatType, StunReq, StunResp};

fn main() -> Result<(), Box<dyn Error>> {
  let tx_id = [7u8; 12];
  let req = StunReq {
    tx_id,
    change_ip: true,
    change_port: false,
    add_fingerprint: true,
  };

  // Кодирование запроса и обратное чтение для проверки соответствия FINGERPRINT и полей
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Формирование ответа с адресом отображения и его декодирование
  let mapped: SocketAddr = "203.0.113.10:41000".parse()?;
  let resp = StunResp {
    tx_id,
    mapped: Some(mapped),
    other: None,
    add_fingerprint: true,
  };
  let rlen = resp.encode_to(&mut raw)?;
  let got = StunResp::decode_from(&raw[..rlen])?;
  assert_eq!(got.mapped, Some(mapped));

  // Определение поведения NAT по наблюдаемым результатам: отображение не изменилось и не получен ответ со сменой IP/порта
  let report = NatClassifier::classify(&NatProbeInput {
    local_addr: Some("192.168.1.2:5000".parse()?),
    mapped_primary: Some(mapped),
    mapped_other: Some(mapped),
    ..Default::default()
  });
  println!("{:?} stride={}", report.nat, report.stride);
  assert_eq!(report.nat, NatType::PortRestricted);
  Ok(())
}
```

Полный код см. в [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Перечисление из 9 значений, соответствующее RFC 5780 и симметричному NAT с предсказуемым шагом:

- `OpenInternet`: локальный публичный адрес совпадает с адресом отображения.
- `NoPat`: публичный IP, но порт переписан в режиме 1:1.
- `FullCone`, `Restricted`, `PortRestricted`: конусные NAT с отображением, не зависящим от конечной точки; различаются условиями фильтрации входящих пакетов.
- `Symmetric`: порт отображения меняется в зависимости от целевого адреса, смещение непредсказуемо.
- `SymUdpFirewall`: пропускает пакеты только к тем целям, для которых уже есть исходящая запись; само отображение не меняется в зависимости от цели.
- `SymmetricEasyInc`, `SymmetricEasyDec`: порт увеличивается или уменьшается на фиксированный шаг, что позволяет предсказывать его и использовать для распыления портов.

Вспомогательные методы определения: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Для сериализации используются `as_u8` / `from_u8`, реализованы `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` принимает все исходные наблюдения одного зондирования:

- `local_addr`: локальный привязанный адрес.
- `mapped_primary`: внешний адрес, сообщаемый основной STUN-точкой.
- `mapped_other`: отображение, полученное при запросе ко второй STUN-точке с того же локального сокета.
- `mapped_stun_li`: несколько независимых отображений STUN, записанных в порядке запросов.
- `recv_change_ip_port`, `recv_change_port`: поступили ли пакеты ответа со сменой IP/порта или только порта по RFC 5780.
- `port_sample_li`: порты отображения, полученные при последовательных привязках, используются для вывода шага.

`NatClassifier::classify(&input)` возвращает `NatReport { nat, mapped, stride }`. `stride` — выведенный шаг порта; если вывести его невозможно, значение равно 0.

### Пакеты STUN

`StunReq` представляет Binding Request; его поля — 12-байтовый `tx_id`, `change_ip`, `change_port` и `add_fingerprint`. Метод `encode_to(&mut buf)` записывает пакет и возвращает его длину, а `decode_from(pkt)` проверяет magic cookie и FINGERPRINT. `StunResp` содержит два необязательных адреса конечных точек — `mapped` и `other`; интерфейсы кодирования и декодирования те же.

### Отображение портов

- `MapRequest` + `MapProtocol`: `encode_natpmp` формирует запрос NAT-PMP, `encode_pcp` — запрос PCP.
- `decode_natpmp_map` / `decode_pcp_map`: разбирают ответ и возвращают `MapLease` или `PcpMapResponse`.
- `renew_after_sec`: возвращает время продления на основе срока аренды.

### Оценка задержки

`EwmaRtt` с помощью `record_ok(rtt_us)` накапливает успешные выборки (alpha = 1/4), `record_fail(now_ns)` применяет экспоненциальное отступление и переводит состояние в период охлаждения, а `in_cooldown` проверяет, находится ли система всё ещё в охлаждении.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` берёт p75 значения RTT, умножает на 1,5 и ограничивает заданным диапазоном; используется как задержка с хеджированием для параллельных запросов. При отсутствии выборок возвращается `fallback`.

### Связанные crate

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): бинарное чтение/запись и `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): выбирает стратегию пробития на основе результатов классификации.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): симулирует шлюз NAT с 9 состояниями.
