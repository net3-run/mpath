# Classificação do comportamento de NAT e codificação/decodificação de STUN

`mpath-nat` é uma biblioteca de determinação de NAT sem I/O: organiza os endereços de mapeamento obtidos por sondas STUN em 9 tipos de comportamento de NAT e, com base no desvio de porta, avalia se o NAT simétrico é previsível e se é possível realizar hole punching diretamente.

O mesmo crate também oferece codificação/decodificação de pacotes de binding STUN (RFC 5389), análise de pacotes de mapeamento de porta NAT-PMP e PCP, além de cálculos de EWMA e de atraso de hedge reutilizáveis para sondas simultâneas.

## Uso e interface

```rust
//! Demonstra a codificação/decodificação de pacotes de binding STUN e a classificação do comportamento de NAT.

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

  // Codifica a requisição e lê a resposta, verificando a consistência do FINGERPRINT e dos campos
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Constrói uma resposta contendo o endereço de mapeamento e a decodifica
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

  // Determina o comportamento de NAT com base nas observações: o mapeamento permanece inalterado e nenhuma resposta com mudança de IP/porta foi recebida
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

O código completo está em [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Enumerador com 9 valores, alinhado ao RFC 5780 e aos NATs simétricos com passo previsível:

- `OpenInternet`: o endereço público local e o endereço de mapeamento são idênticos.
- `NoPat`: IP público, mas a porta é reescrita em proporção 1:1.
- `FullCone`, `Restricted` e `PortRestricted`: NATs do tipo cone com mapeamento independente do endpoint; a diferença está nas condições de filtragem de entrada.
- `Symmetric`: a porta de mapeamento varia conforme o endereço de destino, e o desvio não é previsível.
- `SymUdpFirewall`: libera apenas destinos que já possuem registros de saída; o mapeamento em si não varia conforme o destino.
- `SymmetricEasyInc` e `SymmetricEasyDec`: a porta varia por um passo fixo positivo/negativo, sendo previsível e utilizável para port spraying.

Auxiliares de determinação: `is_open`, `is_cone`, `is_easy_sym` e `is_symmetric`. Para serialização, use `as_u8` / `from_u8`, implementando `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` recebe todas as observações brutas de uma sonda:

- `local_addr`: endereço de binding local.
- `mapped_primary`: endereço externo informado pelo endpoint principal do STUN.
- `mapped_other`: mapeamento obtido ao solicitar um segundo endpoint STUN a partir do mesmo socket local.
- `mapped_stun_li`: múltiplos mapeamentos STUN independentes registrados na ordem das consultas.
- `recv_change_ip_port` e `recv_change_port`: indicam se as respostas de mudança de IP/porta do RFC 5780 chegaram.
- `port_sample_li`: portas de mapeamento obtidas por meio de bindings sequenciais, usadas para inferir o passo.

`NatClassifier::classify(&input)` retorna `NatReport { nat, mapped, stride }`. `stride` é o passo de porta inferido; se não for possível inferi-lo, o valor é 0.

### Pacotes STUN

`StunReq` representa um Binding Request; seus campos são `tx_id` de 12 bytes, `change_ip`, `change_port` e `add_fingerprint`. `encode_to(&mut buf)` grava o pacote e retorna seu comprimento, enquanto `decode_from(pkt)` valida o magic cookie e o FINGERPRINT. `StunResp` carrega dois endpoints opcionais, `mapped` e `other`, e possui as mesmas interfaces de codificação/decodificação.

### Mapeamento de porta

- `MapRequest` + `MapProtocol`: `encode_natpmp` gera uma requisição NAT-PMP, e `encode_pcp` gera uma requisição PCP.
- `decode_natpmp_map` / `decode_pcp_map`: analisam a resposta e retornam `MapLease` ou `PcpMapResponse`.
- `renew_after_sec`: calcula o momento da renovação com base no tempo de lease.

### Estimativa de atraso

`EwmaRtt` acumula amostras bem-sucedidas com `record_ok(rtt_us)` (alpha = 1/4), entra em backoff exponencial com `record_fail(now_ns)` e permite verificar se ainda está em cooldown por meio de `in_cooldown`.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` calcula o p75 do RTT multiplicado por 1,5, limitando o resultado ao intervalo especificado; esse valor é usado como atraso de hedge para requisições simultâneas. Se não houver amostras, retorna `fallback`.

### Crates relacionados

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): leitura/escrita binária e `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): seleciona estratégias de hole punching com base nos resultados da classificação.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): simula gateways de NAT com 9 estados.
