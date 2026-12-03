# Camada de adaptação de transmissão multipath baseada em hio

`mpath-hio` conecta a sessão sans-I/O do [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) ao runtime [hio](https://atomgit.com/net3/hio).

Uma tarefa de reactor detém o estado da sessão; várias tarefas de envio/recepção dirigem os links subjacentes; chamadores entre threads se comunicam com o reactor por meio de handles de shard delimitados. Este crate apenas adapta: pool de páginas zero-copy, carreadores UDP/TCP, multiplexação de portas compartilhadas e host de perfuração; não reimplementa o runtime nem a agenda do hio.

## Comparação de desempenho

${ ./bench/overview.md }

## Uso e interface

```rust
//! Demonstra a criação de uma sessão multipath UDP de duplo link no runtime hio e a transmissão de um stream.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // O servidor vincula dois links UDP na porta 0; a porta só é efetivamente ocupada após o accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // O cliente vincula dois links no mesmo endereço e estabelece dois caminhos simétricos usando o endereço real do servidor
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Abre um stream ordenado de alta velocidade; após o envio, fecha a direção de escrita com FIN
    let stream = client
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    client
      .handle()
      .send(stream, Bytes::from_static(b"hello mpath-hio"), true)
      .await?;

    let chunk = server
      .handle()
      .recv()
      .await
      .ok_or_else(|| io::Error::other("no chunk"))?;
    println!("Recebeu {} bytes", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Código completo em [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` e `LocalSlabPool`

`SlabPage` é uma página reutilizável vinda de uma arena local por thread; `SLAB_CAP` é 2 KiB. Ela implementa `mpath_link::OwnedBuf` e usa um cursor de cabeçalho para registrar o espaço reservado:

- `clear` / `copy_from` / `try_copy_from`: reescreve o conteúdo reutilizando o mesmo bloco de memória.
- `reserve_head` / `advance` / `unadvance`: adiciona e remove cabeçalho in-place no link, sem deslocar a carga útil.
- `prepare_for_rx` / `prepare_len`: organiza o comprimento e o intervalo gravável antes da recepção.

`LocalSlabPool::new(prealloc)` pré-aloca a arena, `take` obtém a página padrão, `take_for(cap)` obtém a menor página capaz de acomodar `cap`, `SlabPage` é devolvida imediatamente ao pool com `Drop`, e `trim_idle_rss` devolve as páginas físicas ao sistema quando ocioso.

### Carreadores UDP e TCP

`HioUdpLink` encapsula um socket UDP otimizado e implementa `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: socket único ou pool de portas sequencial.
- `bind_reuse_port`: permite que workers multicore compartilhem a mesma porta, deixando o kernel distribuir por fluxo.
- Na construção, detecta GSO e `UDP_GRO` do Linux; `with_mtu` sobrepõe o MTU de caminho anunciado.
- `set_ttl` define TTL IPv4 ou saltos IPv6; `set_ecn` alterna a marcação ECN de saída.

`TcpLink` fornece um fluxo confiável com enquadramento `[u16_be comprimento | carga útil]`, declara `LinkCaps::RELIABLE_STREAM` e, através de um cabeçalho reservado de 2 bytes e de `hio::buf::ByteBufMut`, suporta envio e receção de enquadramentos sem cópia (disponibiliza ainda `recv_frame_bytes_mut` para extrair diretamente enquadramentos `BytesMut` controláveis). `connect` estabelece a ligação, `connect_reuse` e `sim_open_reuse` suportam a abertura simultânea de TCP, `TcpListener::bind` e `accept` aceitam ligações. `TcpError` e `TcpResult` agregam os erros.

### `HioMpConn` e `HioMpListener`

`HioMpConn` é um handle de conexão de sessão única; o reactor subjacente continua executando até o fechamento:

- `connect(link_li, peer_addr_li, cfg)`: o cliente faz dial; os caminhos são estabelecidos em pares por `(link, peer_addr)`.
- `listen(link_li, cfg)`: o servidor cria a sessão nos links já vinculados.
- `from_punched(role, path_li, cfg)`: usa diretamente o `PunchedPath` obtido pela perfuração, mantendo correspondência local-remota um a um.
- `handle()`: obtém o `&MpShardHandle` do worker cross-core.
- `local_addr_li()`: endereço de vínculo do link subjacente.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: adiciona caminhos a quente em uma sessão em execução.
- `path_delivered_li()` / `path_rx_byte_li()`: acumula bytes acked / RX por caminho.
- `telemetry()`: handle de leitura de telemetria não possessivo.
- `into_handle()`: consome o handle e extrai o `MpShardHandle` para movimentação entre threads.

`HioMpListener::plan(addr, port_cnt, cfg)` apenas registra o plano de vínculo; no `accept`, as portas são vinculadas dentro do runtime hio e retorna um `HioMpConn<HioUdpLink>` do servidor; `plan_addr_li` permite reutilizar um endereço especificado.

### Handle de sessão compartilhada `MpSessionHandle`

Tanto `HioMpConn` quanto `MuxSessionHandle` reutilizam `MpSessionHandle` via `Deref`; os métodos de stream, datagrama, handshake e estatísticas são implementados apenas uma vez:

- `open_stream` / `send` / `recv`: stream confiável.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: datagrama não confiável.
- `close`: fechamento gracioso.
- `wait_established` / `is_established`: aguarda ou consulta a conclusão do handshake.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: estatísticas e snapshot de caminho.
- `handle()`: obtém o `MpShardHandle`.

### `MpShardHandle`

Handle delimitado entre a coroutine cross-core e o reactor; suporta `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, envio/recepção de datagramas e `close`. Evita levar o estado de sessão `Rc<RefCell<_>>` para fora da thread do reactor.

### `HioMpMux` e `MuxSessionHandle`

`HioMpMux` reutiliza uma porta UDP compartilhada e uma porta TCP de escuta, organizadas por ID de sessão ofuscada:

- `new(udp_li, tcp_listener_li)`: inicia o multiplexador de thread única.
- `register(key, cfg)`: registra a sessão com `ObfsKey` e retorna `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: anexa um carreador de roaming ou fallback a uma sessão existente.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: consultas do plano de gerenciamento.
- `send_punch`: emite um pacote de sondagem de perfuração ofuscado pelo socket UDP compartilhado.
- `dial_mux_tcp`: faz dial à porta TCP de escuta compartilhada da parte remota e completa a autenticação.

`MuxSessionHandle` é o handle de sessão única registrado dentro de `HioMpMux`:

- `session_id()`: número da sessão registrada.
- `path_cnt()`: número atual de caminhos registrados pelo multiplexador.
- Os demais métodos de stream, datagrama, handshake e estatísticas reutilizam `MpSessionHandle` via `Deref`.

`mux_driver_cfg`, `mux_runtime_builder` e `tcp_rx_cap` fornecem a configuração recomendada para o servidor.

### Host de perfuração

`HioPunchHost` implementa `PunchHost` de [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), fornecendo vínculo UDP, pool de portas, TCP simultaneous open, sono e relógio, permitindo que estratégias de perfuração executem diretamente em sockets reais.

`ObfsPunchHost::new(key, dir_client)` adiciona uma camada de [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) por cima, permitindo que todas as estratégias de perfuração funcionem transparentemente em links ofuscados; `new_aead256` usa uma chave AES-256-GCM direcional.

### Crates relacionados

- [hio](https://atomgit.com/net3/hio): runtime assíncrono de conclusão e socket subjacentes.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): máquina de estados do protocolo multipath.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstração de link e trait de buffer.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): ofuscação e encapsulamento AEAD.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): estratégias e coordenação de perfuração.

## Detalhes da avaliação de desempenho

${ ./bench/detail.md }
