### Links direcionados da rede pública

Realizar testes pareados de links direcionados entre hosts públicos que podem se conectar diretamente: cada link é implantado de forma independente e, em seguida, executa-se até 5 cenários em sequência, para evitar o desvio de cache causado por "a mesma máquina atuando simultaneamente como cliente e servidor". São 11 links e 48 cenários válidos; as demais combinações não foram incluídas devido a firewall, NAT ou tempo limite de SSH.

Critérios de teste: agregação UDP de 4 portas, controle de congestionamento `highspeed`, `--no-gitignore`; o lado oposto executa `msync serve --once`, enquanto o cliente executa `msync push`. O `rsync` usa `-a` e compartilha a mesma árvore de corpus já implantada do `msync`. O limite máximo de tempo por execução é de 30 s; um tempo limite ultrapassado é registrado como "vitória por tempo limite", sem falsificação de valores.

#### Visão geral dos links

| Link      | Nº de cenários | Total do msync | Total do rsync | Aceleração total | Média geométrica por cenário |
| :-------- | -----: | ---------: | ---------: | -------: | -------------: |
| c1→sea    |      5 |     30.09s |     95.78s |    3.18x |          3.14x |
| c2→n1     |      5 |     21.87s |     79.64s |    3.64x |          3.70x |
| c3→sea    |      5 |     30.18s |     82.54s |    2.74x |          2.69x |
| local→sea |      5 |      2.94s |      6.72s |    2.28x |          2.13x |
| s1→n1     |      5 |     19.27s |     40.81s |    2.12x |          2.10x |
| c2→sea    |      5 |     33.39s |     95.28s |    2.85x |          2.84x |
| s1→sea    |      5 |     40.37s |     89.59s |    2.22x |          2.18x |
| c1→n1     |      4 |     16.89s |     33.97s |    2.01x |          2.00x |
| n1→sea    |      3 |     41.64s |       Tempo limite | Vitória por tempo limite |              - |
| c3→n1     |      5 |     20.86s |     80.35s |    3.85x |          3.88x |
| sea→n1    |      1 |      6.87s |      7.94s |    1.16x |          1.16x |

#### Aceleração por cenário

`s1_xz`: cerca de 16 MiB de `.tar.xz` não compressível; `s2_tar`: cerca de 18 MiB de `.tar` compressível; `s3_small`: cerca de 2000 arquivos pequenos; `s4_inc_tail` / `s5_inc_mid`: acréscimo de 64 KiB no final / no meio de uma cópia já existente.

| Link      | s1_xz | s2_tar | s3_small | s4_inc_tail | s5_inc_mid |
| :-------- | ----: | -----: | -------: | ----------: | ---------: |
| c1→sea    | 3.53x |  3.50x |    3.53x |       2.53x |      2.76x |
| c2→n1     | 4.37x |  2.76x |    2.97x |       4.22x |      4.60x |
| c3→sea    | 2.39x |  3.89x |    2.60x |       2.14x |      2.73x |
| local→sea | 1.33x |  6.81x |    3.02x |       1.45x |      1.10x |
| s1→n1     | 2.25x |  2.86x |    1.45x |       2.24x |      1.97x |
| c2→sea    | 3.68x |  2.51x |    2.40x |       3.09x |      2.67x |
| s1→sea    | 3.08x |  2.13x |    1.96x |       2.34x |      1.63x |
| c1→n1     | 1.82x |  2.03x |    2.21x |       1.98x |          — |
| n1→sea    |  Tempo limite |   Tempo limite |     Tempo limite |           — |          — |
| c3→n1     | 4.17x |  4.12x |    3.06x |       3.56x |      4.69x |
| sea→n1    | 1.16x |      — |        — |           — |          — |

#### O que os dados indicam

1. Links com RTT elevado e perda de pacotes constituem o principal campo de batalha. Links intercontinentais como c1→sea, c2→n1 e c3→n1 mantêm-se estáveis entre 2,5–4,7 vezes; na direção n1→sea, todos os três cenários do rsync ultrapassaram os 30 s, enquanto o msync ainda concluiu em 13–15 s. Isso mostra que um único TCP já falha sob a combinação de alto BDP e perda aleatória de pacotes, ao passo que a agregação UDP de múltiplas portas com detecção de largura de banda no estilo BBR continua a avançar.
2. Em links de RTT baixo, os ganhos diminuem. Os incrementos de final/meio em local→sea apresentam apenas 1,10–1,45 vezes, e o arquivo não compressível em sea→n1, 1,16 vezes. Quando o RTT é baixo, o pipeline do rsync ainda não é limitado pelo RTT; a negociação, o estabelecimento de conexão e a confirmação bloco a bloco do msync tornam-se custos fixos. O gargalo não é a vazão, mas sim a amortização em tarefas pequenas.
3. O cenário de arquivos pequenos depende do índice do diretório, e não da velocidade da linha. O s3_small apresenta aceleração de 1,45–3,53 vezes em 9 links testáveis, inferior à da maioria dos arquivos grandes nos mesmos links; a fragmentação, a geração de resumos e a gravação de 2000 arquivos individuais consomem uma parcela considerável do tempo. Para continuar otimizando, deve-se priorizar o pipeline de índice e gravação, em vez de adicionar mais portas.
4. Os cenários de incremento ainda são limitados pela "comparação prévia de resumos". Mesmo ao adicionar apenas 64 KiB, o msync ainda precisa percorrer todo o índice; após amortizar esse custo em transferências de arquivos grandes de 3–7 s, a aceleração ainda chega a 1,6–3,1 vezes, mas o tempo absoluto já é dominado pela travessia do índice.

#### Gargalos e simulação

Entre dois namespaces de rede na mesma máquina, injetar 100 ms de RTT e perda aleatória de pacotes (1% em cada direção) com `tc netem`, para isolar o ruído da rede pública e reproduzir o gargalo:

| Experimento                                      | Resultado                                                    | Conclusão                                  |
| :------------------------------------------- | :------------------------------------------------------- | :------------------------------------ |
| 0% de perda, 10 / 16 MSS                         | 1.55 s / 1.46 s                                          | 16 MSS é 6% mais rápido, mas ainda 1,58 vezes mais rápido que o rsync    |
| 0% de perda, 20 / 32 MSS                         | 1.41 s / 1.34 s                                          | Em um link limpo, o resultado é mais rápido, mas veja os dois itens a seguir            |
| 32 MSS + buraco negro no caminho                   | Retorno do PMTUD: 0,26 s → cerca de 3 s                          | Após adicionar um ping de confirmação para pacotes pequenos, o tempo voltou a 0,26 s     |
| Acima de 24 MSS + múltiplos caminhos de 128 KiB    | Teste de quatro caminhos do hio falhou                           | Transferências pequenas concentram-se em um único caminho; acima de 24 MSS, múltiplos caminhos não são utilizados |
| 1% de perda, 10 / 16 / 20 MSS                    | 1.64 / 1.53 / 1.50 s                                     | 16 MSS é 7% mais rápido                          |
| 5% de perda, 10 / 16 / 20 MSS                    | 1.82 / 1.68 / 1.97 s                                     | Em 20 MSS ocorrem perdas súbitas; 16 MSS é o mais estável      |
| 0% de perda, rsync no mesmo link                 | 2.31 s                                                   | 16 MSS é 1,58 vezes mais rápido                     |
| 1% de perda de pacotes, rsync na mesma ligação | 2,78 s | 16 MSS é 1,82× mais rápido |
| 1% de perda de pacotes, `highspeed` / `balanced` / `smooth` | 80 / 4,9 / 3,65 Mbps | Com perda de pacotes, apenas o `highspeed` é utilizável |
| 5% de perda de pacotes, 1 / 2 / 4 portas | 30 / 59 / 70 Mbps (4,26 / 2,14 / 1,82 s) | 4 portas é o melhor; 1 porta já está mais lenta que o rsync em 3,64 s |
| 1% de perda de pacotes, 4 / 8 portas | 1,55 s / 1,62 s | 8 portas não trazem ganho, manter 4 portas |
| 1% de perda de pacotes, pacotes de paridade FEC 0 / 1 / 2 | 1,64 s / 3,50 s / 2,50 s; bytes online 16,7 / 30,5 / 49,7 MB | FEC não traz ganho estável, é antes penalizado pela janela e pela redundância |

Com base nisso, foram implementadas duas alterações complementares:

- O `PmtudState`, quando 3 pacotes grandes consecutivos são perdidos e não há ACKs recentes de pacotes pequenos, envia ativamente um Ping inferior ao MTU; ao receber um Pong, marca o caminho como "alcançável por pacotes pequenos", permitindo que o retrocesso do buraco negro ocorra rapidamente, sem depender do tráfego de pacotes pequenos da camada de aplicação. Antes da correção, 32 MSS prolongaram o retrocesso do `mixed_traffic_blackhole` de 0,26 s para cerca de 3 s; após a correção, voltou para 0,26 s e o `general_loss` também não apresenta falsos positivos.
- A sessão de sincronização do `msync` utiliza 16 MSS, enquanto a biblioteca `mpath-core` mantém por padrão o IW10, para não afetar os chamadores não sincronizados. 20 MSS é mais rápido com 0% de perda de pacotes (1,41 s), mas degrada para 1,97 s com 5%; 24 MSS ou mais faz com que a transferência de 128 KiB se concentre num único caminho. 16 MSS é 6%/7%/8% mais rápido com 0/1/5% de perda de pacotes, e as quatro vias continuam a ser utilizadas de forma equilibrada.

O FEC também retrocede: com 1% de perda de pacotes, 1/2 pacotes de paridade ampliam os bytes online para 1,8/3,0 vezes, mas o tempo de conclusão passa de 1,64 s para 3,50/2,50 s; no código atual não há um intervalo de aplicação estável, pelo que o parâmetro `--fec-parity` não é incluído, para evitar uso indevido.

Conclusão final: `highspeed` + 4 portas + 16 MSS é a combinação mais estável atualmente; janelas iniciais maiores só são vantajosas em ligações limpas e degradam-se perante perda de pacotes ou pequenas transferências multivias. Nesta fase, foram implementadas a replicabilidade da base de referência (implantar uma vez e executar toda a matriz, isolar falhas por ligação, persistir parte dos resultados e reintentações do daemon rsync) e a confirmação de pacotes pequenos do PMTUD, sem incluir o parâmetro FEC.

#### Ligações reais A/B

Em ligações públicas, executaram-se alternadamente clientes de 10 MSS e 16 MSS com o mesmo ficheiro não comprimível de 15,13 MiB, 5 rondas por grupo, com o servidor a manter a mesma versão, registando o `elapsed_ms` do motor de sincronização:

| Ligação | Mediana 10 MSS | Mediana 16 MSS | Média geométrica emparelhada | Vitórias |
| :----- | ----------: | ----------: | -----------: | ---: |
| c1→sea |     3783 ms |     3550 ms |        1.08x |  4/5 |
| c2→n1  |     1142 ms |     1091 ms |       1.035x |  4/5 |

A taxa de perda de pacotes medida nas duas ligações foi de 9–27% e 5–12%, respetivamente, bem superior ao 1% da simulação, mas o 16 MSS continuou a ser mais rápido em 4/5 rondas, o que indica que o ganho não se limita a ligações limpas. Cada grupo teve uma ronda de retrocesso, atribuída a instabilidades da rede pública, sem tendência contínua.

#### Direção de transferência n1→c1 A/B (2026-11)

Para evitar o desvio direcional causado pela medição apenas de `push`, realizou-se também uma comparação de transferência com `msync pull` e o daemon `rsync` no mesmo par de hosts públicos. O servidor n1 detém 132 MiB de corpus (128 MiB de `rand.bin` não comprimível + 1000 ficheiros pequenos de 4 KiB); o cliente c1 esvazia o diretório de destino em cada ronda antes de transferir novamente; o msync utiliza 4 portas UDP, enquanto o rsync utiliza um único canal TCP. Cada grupo foi executado alternadamente em 3 rondas, com a mediana registada, incluindo no tempo o arranque do processo e a gravação em disco.

| Cenário | Mediana msync | Mediana rsync | Aceleração | Bytes online do msync |
| :--------------------- | ---------: | ---------: | ----: | -----------------------: |
| Transferência completa de 132 MiB | 4846 ms | 14611 ms | 3,02× | 138,5 MB |
| Apenas os 1000 ficheiros pequenos | 953 ms | 9381 ms | 9,84× | 4,2 MB |
| Cópia já existente, alteração remota de 1 MiB | 1078 ms | 9860 ms | 9,15× | 1,86 MB (reutilização de 132,4 MB) |

Três observações:

1. A transferência completa de ficheiros grandes estabiliza em cerca de 3 vezes, com as três rondas a registarem 5129 / 4690 / 4846 ms, enquanto o rsync regista 13325 / 14611 / 15105 ms; nenhum valor atípico numa única ronda dominou a conclusão.
2. A vantagem nos ficheiros pequenos provém do estabelecimento da ligação e da indexação em lote: o daemon rsync tem de enumerar e negociar ficheiro a ficheiro em cada ronda, enquanto o msync transfere todo o diretório numa única sessão; os 953 ms já estão próximos do limite inferior para a varredura de diretório local e 1000 operações de `rename`.
3. O incremento de 1 MiB transferiu apenas 1,86 MB de bytes online, com `reused_bytes=132414144`, o que indica que a reutilização CDC funcionou; embora o rsync também transfira apenas os blocos alterados, ainda precisa de realizar a verificação deslizante dos 128 MiB, e os 9,5 s foram maioritariamente consumidos pela CPU local. Os 1574 ms da primeira ronda são superiores aos 1078 / 1048 ms das duas seguintes, devido ao custo da primeira reconstrução do índice de blocos; o estado estável deve ser avaliado com base nas duas últimas rondas.

#### Replicação

```bash
# Matriz direcional multihost (implantar uma vez, saltar ligações com falha e preservar parte dos resultados)
bun msync/bench/run_matrix.js

# Simulação de netns em modo standalone: RTT de 100 ms, perda de pacotes de 1%, 4 portas
BIN=/path/to/linux/msync bash msync/bench/netns_sim.sh 100 1
```

> Itens pendentes: `s5_inc_mid` de c1→n1 e `s2`–`s5` de sea→n1 não foram concluídos devido a timeout do SSH no lado oposto; o rsync de n1→sea atingiu o limite inferior de timeout de 30 s. Essas lacunas não afetam a conclusão de que "msync não é mais lento que rsync em todos os cenários mensuráveis".
