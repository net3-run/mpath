# Máquina de estados do terminal, sincronização de estado e predição local

`bbb-term` é um motor de terminal com zero runtime e sem I/O externo, composto por um parser VT500/xterm/OSC, um algoritmo de diferença de tela, um protocolo de sincronização de estado (SSP) e uma predição adaptativa de teclas, utilizando [autozstd](https://crates.io/crates/autozstd) e [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) para compressão e codificação.

O servidor interpreta a saída do terminal como um estado de grade e transmite apenas snapshots de diferença de tela; o cliente consegue convergir para uma tela consistente mesmo em cenários de perda de pacotes, roaming ou alta latência.

## Desempenho

${ ./bench/overview.md }

## Uso e interface

```rust
//! Demonstra `SspHost`, sincronização por chunks em `SspClient`, diferença de tela e predição local de entrada.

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

  // O cliente enfileira teclas e executa imediatamente predição adaptativa de eco na camada de tela local
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // O PTY remoto ecoa os caracteres e empacota chunks de estado SSP comprimidos
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // O cliente reassemble os chunks de estado e converge as predições locais confirmadas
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

  // Codifica frames de estado incrementais e replay localmente, depois gera sequências de controle ANSI para atualizar o terminal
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

### Análise de terminal e grade de tela

- `VtParser::feed`: varre segmentos contíguos de caracteres imprimíveis em ASCII e sequências CSI / OSC / SGR / DECRQM / protocolo de teclado Kitty / `DECSCUSR` de estilo de cursor, atualizando `Screen`; trata conjuntos de caracteres de tab DEC, modo de inserção `IRM`, posições de tab personalizadas, limitação de `CUU`/`CUD` dentro da região de rolagem, além de modos como `?5` vídeo reverso, `?1007` buffer alternativo e `?1048` salvamento de cursor.
- `Screen`: mantém buffers primário e secundário e região de rolagem; cada `Cell` ocupa 8 bytes fixos, as cores são armazenadas em uma `StyleTable` compartilhada por tela; uma tela de 200×60 ocupa aproximadamente 96 KiB.
- Clusters de grafemas: diacríticos combinantes, `U+200D` zero-width joiner, `U+FE0F` seletor de variação e bandeiras regionais permanecem íntegros durante a análise, a diferenciação e a renderização ANSI; linhas de texto puro não alocam memória extra.

### Diferença de estado e renderização de sequências de terminal

- `encode_diff_to_vec` / `decode_apply_diff`: codificação e decodificação de frames incrementais com zonas sujas por linha e dica mínima de rolagem.
- `render_ansi`: escreve diretamente em `Vec<u8>`, emitindo apenas posicionamento mínimo de cursor, troca de cor, apagar local e sequência `REP` de repetição de caracteres; `DECSCNM` vídeo reverso e `?1007` buffer alternativo são sincronizados ao terminal externo quando o modo muda.

### Protocolo de sincronização de estado e predição de entrada

- `SspHost` / `SspClient`: oferecem janela de mesclagem de 8 ms, chunks de frame com retransmissão em backoff por velocidade de linha, convergência por ack e sincronização de tamanho de terminal; durante a saída síncrona `DEC 2026`, frames inteiros são agregados; em caso de perda, a prioridade é retransmitir a partir do snapshot confirmado.
- `PredictionEngine`: suporta quatro modos: `Adaptive`, `Always`, `Never` e `Experimental`. Inserção e backspace em linha deslocam todo o texto após o cursor para a direita ou para a esquerda; linhas com caracteres largos ou clusters de grafemas degeneram para sobrescritura; o novo character herda o estilo da célula à esquerda, e o estilo real só é propagado após confirmação do servidor. Um descompasso invalida apenas a geração preditiva correspondente e as posteriores; cenários sem eco, como campos de senha, nunca são confirmados. A predição não é desligada antes da confirmação (histerese); em caso de confirmação tardia prolongada, um sublinhado indica a latência. `StatusBanner` pode renderizar faixas de aviso de reconexão e rede fraca.

## Detalhes de benchmark de desempenho

${ ./bench/detail.md }
