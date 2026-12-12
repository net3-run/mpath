# Coordenação de NAT traversal independente do tempo de execução

`mpath-punch` é responsável por estabelecer a comunicação entre dois caminhos após o NAT: troca os tipos de NAT e os endereços candidatos de ambos os lados, seleciona uma política de conexão direta, cone, simétrica ou relay e, após uma sondagem bem-sucedida, entrega o link diretamente à sessão; quando o UDP não está disponível, também pode alternar para o TCP para abertura simultânea.

O crate em si não interage com sockets nem com o relógio; todo o I/O é feito por meio de `PunchHost` e toda a sinalização é injetada por meio de `PunchSignal`. Assim, a mesma política pode ser executada no tempo de execução real `hio` do [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ou no simulador determinístico [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Uso e interface

```rust
//! Demonstra a seleção da política de NAT traversal com base nos tipos de NAT de ambos os lados e a verificação dos pacotes de sondagem.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // NATs do tipo cone usam previsão de porta do lado simétrico contra NATs simétricos previsíveis
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // O pacote de sondagem tem tamanho fixo de 32 bytes e inclui magic e verificação CRC32
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // O par responde com seu próprio nonce em um Pong
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

O código completo está em [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Seleção de política

`select_punch_method(local, remote)` converte os `NatType` de ambos os lados em `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) e, em seguida, consulta a tabela de decisão para obter o `PunchMethod`:

- `Direct`: ambos estão em rede pública; conexão direta.
- `Cone`: um dos lados é do tipo open ou ambos são do tipo cone.
- `SymToCone`: combinação de cone e simétrico.
- `BothEasySym`: ambos são NATs simétricos com passo previsível.
- `TcpSimOpen`: o chamador seleciona separadamente um `TcpPuncher` quando o caminho UDP não está disponível; a tabela de decisão não o retorna.
- `RelayOnly`: um dos lados é desconhecido ou hard-simétrico; somente relay é possível.

### `PunchProfile` e endereços candidatos

`PunchProfile` contém `nat`, o passo de previsão `stride`, um `nonce` para resolução de conflitos e até `MAX_CANDIDATE_CNT` `Candidate`. Cada `Candidate` é composto por `LinkAddr`, prioridade e um indicador de endereço refletido. Implementa `Encode` / `Decode` e pode ser inserido diretamente no payload de mensagens de controle.

### `PunchPacket`

O pacote de sondagem tem tamanho fixo de 32 bytes; após magic e a versão, vêm, em sequência, `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce` e `seq`, com 4 bytes finais para CRC32.

- `ping(session_token, sender_nonce, seq)` gera uma sondagem.
- `pong(local_nonce)` gera uma resposta.
- `encode_to(buf)` grava e retorna o comprimento.
- `decode_verify(pkt)` verifica o comprimento, magic, versão e CRC32.

### `PunchCoordinator`

Fluxo completo de uma coordenação de NAT traversal:

- `negotiate(signal, local, req_id)` troca `PunchProfile`, determina o `GlareRole` com base no tamanho do `nonce` e retorna o profile remoto, o método selecionado e o papel.
- `run_strategy(peer_key, role, ctx, strategy)` executa a política sob proteção de backoff, blacklist e mutex de NAT traversal simétrico, retornando `Vec<PunchedPath>`.

`resolve_glare` realiza a resolução de forma determinística. `PunchBackoff` aplica backoff exponencial conforme o número de falhas, `PunchBlacklist` bloqueia temporariamente o par após falhas consecutivas e `SymPunchLock` garante que apenas uma operação pesada de NAT traversal simétrico seja executada por vez.

### Políticas integradas

- `ConePuncher`: após trocar os endereços candidatos, envia sondagens em ambas as direções; adequado para NATs do tipo cone.
- `SymPuncher`: `sym_to_cone()` é usado para cone contra simétrico, e `both_easy_sym()` para ambos os lados com NAT simétrico previsível; internamente, usa `PortSpray` para realizar disparos nas portas previstas.
- `TcpPuncher`: reutiliza a mesma porta local para realizar abertura simultânea via TCP e validar a conexão.

Todas implementam `PunchStrategy` e fornecem `method`, `signal_range`, `initiate` e `respond`, que são chamadas por `PunchCoordinator`.

### `PunchHost` e `PunchSignal`

`PunchHost` abstrai I/O e relógio: aloca/libera buffers, vincula UDP, vincula um pool de portas, realiza abertura simultânea via TCP, suspende a execução, obtém a hora atual, lida com endereços refletidos e configura TTL. As implementações reais estão em `HioPunchHost` e `ObfsPunchHost` de `mpath-hio`; a implementação simulada está em `SimPunchHost`.

`PunchSignal` exige apenas o envio e o recebimento de `ControlMsg`. `CtlPunchSignal` pode adaptar qualquer `mpath_ctl::ControlChannel` a um canal de sinalização.

### Crates relacionados

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): tipos de NAT e passos.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): mensagens de controle e canais de sinalização.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstrações de link e endereço.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Hospedeiro de socket real.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：Hospedeiro determinístico e simulação de NAT.
