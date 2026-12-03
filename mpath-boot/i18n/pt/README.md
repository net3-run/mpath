# Perfuração NAT dual-stack e bootstrap multipath

`mpath-boot` abstrai o fluxo de estabelecimento de conexão de aplicações multipath em uma camada de bootstrap independente: reflexão STUN, hole punching concorrente em quatro canais entre rede pública e rede de sobreposição/rede interna, corrida UDP, abertura simultânea de TCP e roaming com troca de porta após queda de rede, compartilhado por [msync](https://atomgit.com/net3/mpath/tree/main/msync) e [bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

Na camada inferior, usa [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) e [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

O cliente faz fallback concorrente conforme a RFC 8305: 200 ms após o início do hole punching UDP, disca simultaneamente todos os candidatos TCP; o primeiro a ter sucesso vence; quando o UDP está bloqueado, não espera mais o término de toda a janela de hole punching. O perfil de candidatos primeiro varre as interfaces locais; sem IPv6 público ou ULA, pula o STUN v6.

## Uso e interfaces

```rust
//! Demonstra a construção de uma visão de porta compartilhada, perfil de candidatos dual-stack e transportadores em texto claro/ofuscados.

use std::net::{IpAddr, Ipv4Addr};

use hio::Runtime;
use mpath_boot::{
  BootPortSpec, CLIENT_GLARE_NONCE, ObfsCarrier, PlainCarrier, SharedBootPool, extract_tcp_addr_li,
  extract_udp_addr_li,
};
use mpath_obfs::ObfsKey;

fn main() -> aok::Result<()> {
  let rt = Runtime::new()?;
  rt.block_on(async {
    // Agrega as portas UDP das quatro lanes compartilhadas e a porta de escuta TCP
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // Constrói o perfil de candidatos de hole punching para o IP visível ao par e extrai as listas de endereços UDP/TCP
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // Transportador em texto claro ou ofuscado, de configuração zero, para uso posterior no estabelecimento da conexão
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Transportadores de transmissão

- `PlainCarrier`: usa diretamente o transporte UDP/TCP em texto claro do `HioLink`.
- `ObfsCarrier`: aplica `ObfsLink` a cada subcaminho UDP/TCP, adaptando-se à demultiplexação de portas compartilhadas.
- `AeadCarrier`: transportador AES-256-GCM direcional; os dois conjuntos de agendamento de chaves são expandidos apenas uma vez e compartilhados via `Rc` entre todos os sockets de hole punching.

### Pool de portas e perfil de candidatos

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: vincula canais concorrentes v4/v6 da rede pública e da rede de sobreposição, e conclui a reflexão STUN.
- `SharedBootPool`: armazena em cache os mapeamentos STUN do daemon, a visão das interfaces de rede locais e as portas de escuta; `fetch_refresh` / `apply_refresh` oferecem atualização incremental em segundo plano sem locks.
- Mapeamento de portas no gateway: detecta o gateway padrão na inicialização, solicita concessões UDP/TCP conforme NAT-PMP (RFC 6886) / PCP (RFC 6887), renova em segundo plano de acordo com o tempo de concessão e libera no destrutor. Cada solicitação tem timeout curto; sem gateway ou em ambiente de CI, o bootstrap não é bloqueado.

### Estabelecimento de conexão, reuso e roaming

- `boot_client_p2p` / `boot_server_p2p`: estabelecimento de conexão ponto a ponto dual-stack de sessão única e agregação a quente de hole punching em segundo plano.
- `boot_mux_client` / `mux_daemon_spray`: estabelecimento de conexão ofuscado multissessão na porta compartilhada do daemon, spray colaborativo em NAT simétrico e abertura simultânea de TCP (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: após a troca de rede, sonda e migra sessões multipath existentes usando a nova porta UDP.
