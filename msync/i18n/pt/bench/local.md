### Loopback local

A ligação de loopback não tem latência de rede nem perda de pacotes, sendo usada para observar o protocolo, o hash e a sobrecarga do disco. A máquina de teste é um Apple M2 Max (12 núcleos, 64 GiB), com macOS 27.0.1; o `msync` é executado em loopback UDP de quatro portas com `serve` e `sync`, enquanto o `rsync 3.5.2` realiza a cópia de diretórios locais. Cada grupo é executado alternadamente 5 vezes, adotando-se a mediana; antes e depois da transferência, é feita a verificação completa via SHA-256, e os logs de depuração são desativados.

Para a sincronização incremental, o `rsync` usa `--no-whole-file --modify-window=-1`, evitando que alterações de subsegundo sejam ignoradas devido à granularidade padrão de um segundo no tempo de modificação; o `rsync` usa `--delete`, e o `msync` usa `--no-gitignore` para alinhar-se ao `rsync` na sincronização completa do diretório.

Sincronização completa:

| Cenário | Nº de arquivos | Volume de dados | msync | rsync -a | Razão de tempo |
| :------------- | -----: | -------: | ------: | -------: | -----: |
| Carga mista de arquivo único | 1002 | 1153 MiB | 1227 ms | 1645 ms | 1.34x |
| Arquivos pequenos | 5000 | 9.6 MiB | 788 ms | 808 ms | 1.03x |
| Repositório de código-fonte | 3009 | 62.5 MiB | 632 ms | 683 ms | 1.08x |
| Origem crate | 8227 | 425 MiB | 2682 ms | 2383 ms | 0.89x |

Memória de pico:

| Cenário | msync | rsync |
| :------------- | ------: | ------: |
| Carga mista de arquivo único | 568 MiB | 9.2 MiB |
| Arquivos pequenos | 26 MiB | 9.3 MiB |
| Repositório de código-fonte | 74 MiB | 10 MiB |
| Origem crate | 85 MiB | 23 MiB |

Sincronização incremental, alterando 4 KiB no maior arquivo; no cenário de arquivo único, altera-se adicionalmente 1 MiB:

| Cenário | Volume da alteração | msync | rsync -a | Razão de tempo |
| :------------- | ------------: | ------: | -------: | -----: |
| Carga mista de arquivo único | 1 MiB + 4 KiB | 1131 ms | 927 ms | 0.82x |
| Repositório de código-fonte | 4 KiB | 78 ms | 129 ms | 1.65x |
| Origem crate | 4 KiB | 72 ms | 199 ms | 2.76x |

No cenário de transferência completa de um único arquivo, a taxa de transferência estável do `msync` é de cerca de 539 MiB, enquanto o `rsync` transfere os 1153 MiB originais; textos comprimíveis são significativamente reduzidos após o zstd, enquanto blocos aleatórios não comprimíveis mantêm praticamente o tamanho original. Nos cenários incrementais, o `msync` transfere apenas resumos de blocos e blocos alterados, variando de 24 a 62 KiB, reutilizando localmente os blocos restantes a partir dos arquivos antigos.

Com a largura de banda do loopback suficiente e latência próxima de zero, a reconstrução incremental local do `rsync` já é suficientemente rápida; por isso, no cenário incremental de arquivo único, o `msync` é mais lento que o `rsync`. Em ligações públicas, o gargalo da sincronização incremental é a latência de ida e volta, e não o disco local; nesse caso, a transferência por blocos e a reutilização local do `msync` são mais vantajosas, conforme mostram os dados reais de ligação pública da seção anterior.

A memória de pico do `msync` é maior que a do `rsync`, principalmente devido ao pool de páginas de recepção do `hio` e à janela de dados em trânsito do `mpath`. Atualmente, a memória é reservada com base no pico; futuramente, poderá ser ajustada de acordo com a MTU do caminho e os bytes em trânsito.

Reprodução:

```sh
./msync/bench/rsync_bench.py --runs 5 \
  --corpus repo=/var/tmp/msync-real/repo \
  --corpus crates=/var/tmp/msync-real/registry
```
