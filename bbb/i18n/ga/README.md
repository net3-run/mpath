# Deasc iolrach tras-ardán ar idirghlact lag

Is é `bbb` deasc idirghníomhach tras-ardán ar idirghlact lag agus uirlis chur chun feidhme ordair aon-llíne. Úsáidann sé [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) chun an t-úirlis rialaithe SSH a bhreabhadh ar an tseirbhísí agus seisiúin i mbuair a bhaint amach go huathoimiúil; trí [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) déanann sé iarracht aonfhrithiúil ar phointí UDP ceithre-théimhe ar IPv4 / IPv6 poiblik, ar an idirghlact forsháite agus ar an LAN, chomh maith le comhghaolú TCP comhroinnte; agus soláthraíonn [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) comhsync staid, treoschur stíl an chursóir agus réamh-mheasúnú eochracha áitiúla.

Roinneann gach seisiún pool port an daemon cúltaca chéanna. Tar éh aistrí idir Wi-Fi agus an glan cilleach nó éirí as an idirghlact, athbhuailtear na pollaí go huathoimiúil agus athchuirtear an seisiún bhunaidh, gan gá an deasc i mbuair a fhágáil nó `tmux` a athlódáil.

## Comparáid feidhme

${ ./bench/overview.md }

## Suiteáil

Rithear `bbb` ar an dá dheis ag an am céanna. Is féidir é a thógáil sa repó seoi agus é a dháileadh de réir shonraíochta `~/.config/action`, nó é a chompíláil go háitiúil go díreach:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Úsáid

Tá sintéacs logáil isteach idirghníomhach agus ordair aon-llíne an ceann céanna le `ssh`; nuair a bhuaileann tú TTY agus ordair i mbuair, roghnaítear nó riarctar PTY go huathoimiúil de réir ghaolra SSH.

```bash
# Logáil isteach idirghníomhach chuig deasc i mbuair
bbb user@host

# Cur chun feidhme ordair aon-llíne i mbuair (gan PTY a dhán)
bbb user@host ls -la

# Dán PTY go gorfach chun clár idirghníomhach i mbuair a iontráil
bbb -t user@host tmux attach

# Ceangal díreach le port daemon ar a aithnítear agus UUID seisiúin gan SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Athraon an daemon i mbuair (rith é tar éh bbb a uasghrádú i mbuair)
bbb --restart user@host

# Athraon an daemon áitiúil amháin
bbb --restart

# Féach staid phróisis bbb áitiúil, ceangaltáin agus bualadh pollaí
bbb --status

# Féach staid an chúil i mbuair freisin (tóg snáipshotal amháin trí SSH)
bbb --status user@host

# Aschairn inléite ar mhaiscín
bbb --status --json
```

Nuair nach bhfuil an prótacal bootstrapping ar an tseirbhísí agus an `bbb` i mbuair comhoibritheach, déanfar an mí-ionsúnú a shloinneadh go díreach le linn an chéim bootstrapping, seachas é a íonfhrithiú go ciúin. Tar éh na dántairí ar an dá dheis a uasghrádú, úsáid `bbb --restart user@host` chun an daemon i mbuair a ligean an binéir nua a ghlacadh; críochnóidh an athráithe seisiúin atá ag rith ar an daemon sin.

### Paraiméid líne ordair

- `-t`, `--tty`: Dán terminal bhreathúil go gorfach fiú nuair a shonntaítear ordair i mbuair.
- `-T`, `--no-tty`: Díchumsaigh dáileáil terminal breathúil, ní féidir é a úsáid in aice le `-t`.
- `-p`, `--port <PORT>`: Cuir os cionn port SSH i mbuair.
- `-i`, `--identity <PATH>`: Sonraigh slí eochracha príobáideacha SSH.
- `--ssh-host-key <POLICY>`: Polasaí eochracha hóst SSH, roghanna: `strict`, `accept-new` (réamhshocraithe), `no`.
- `--remote-bin <BIN>`: Ainm an chinn féin `bbb` a threoláiltear trí SSH i mbuair, réamhshocraithe `bbb`.
- `--predict <MODE>`: Réamh-mheasúnú écho áitiúil, roghanna: `always` (réamhshocraithe), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Líon na mportaí UDP a cheanglaítear ag an am céanna in aghaidh an teaghlaigh seoláidh, raon `1..=8`, réamhshocraithe `4`.
- `--tcp-only`: Díchumsaigh bualadh pollaí UDP, úsáid an tsioltar TCP comhroinnte go díreach.
- `--timeout <SEC>`: Soicindí gan croíráta ná gan pacáiste sular ghabhtar PTY an seisiúin i mbuair ar ais, réamhshocraithe `86400`, `0` gan ghabháil ar ais.
- `--daemon-idle <SEC>`: Soicindí tar éh líon na seisiún a shroicheadh nialas sular imíonn an daemon agus sular bhaintear na soicéid, réamhshocraithe `60`, `0` seasmhach.
- `--sock <PATH>`: Cuir os cionn slí soicéad Unix an daemon úsáideoir-áitiúil.
- `--restart`: Athraon an daemon úsáideoir-áitiúil; le `[user@]host` athraonann an hóst sin trí SSH, gan é athraonann an daemon áitiúil.
- `--direct <ADDR>`: Gan SSH, ceanglaigh go díreach le pointe deiridh UDP/TCP an daemon atá ag rith.
- `--uuid <HEX>`: Eochair sheisiúin heicseadaiméadaigh 32-bit a úsáidtear le `--direct`.
- `--status`: Ascair staid an daemon agus na seisiún áitiúil; le `[user@]host` scairtear staid i mbuair freisin.
- `--json`: Ascair toradh `--status` nó `--ls` i JSON.
- `--daemon`: Toscaigh go soiléir i mód daemon cúltaca port comhroinnte.
- `--serve-session`: Rith bootstrapping frámae `MPCTL1` trí stdin/stdout, seol seisiún amháin chuig an daemon úsáideoir-áitiúil.
- `--ls`: Liosta seisiúin bheo sa daemon úsáideoir-áitiúil.
- `--attach <ID>`: Athcheangail le PTY seisiún bheo áitiúil, agus comhcheangail lánscáileán ón bhfráma 0; i nTTY is féidir `Ctrl-^ d` a úsáid chun an seisiún i mbuair a choinneáil agus a dhícheangal, agus `Ctrl-^ .` chun é a bhriseadh.
- `--kill <ID>`: Críochnaigh seisiún beo an ID seisiúin heicseadaiméadaigh 32-bit a shonntaítear.

### Féachaint ar staid

`bbb --status` léann snáipsióil leabhartha a scríobhann gach próiseas sa chomhchaighnín rith, réamhshocraithe `<socket 目录>/bbb-stat/<pid>.stat`, nuashonraithe gach soicind, glanadh tar éh don phróiseas imeacht nó 30 soicind gan teagmhas. Mar sin:

- níl teachtaireachtaí IPC nua ag `--status` leis an daemon, mar sin níl comhcheangal leabhar na prótacail ann;
- is féidir staid a léamh fós roimh sheasamh an daemon nó athchomhghaolú an idirghlact;
- tá srian uachtarach seasta ar mhéid na snáipsióile, liosta slíthe go hiomlán 32 iontráil, ní mhéadaíonn sí go huasmhíniúil de réir líon na dslíthe.

Scaoilear i dtrí eanglach: `daemon` liosta na mportaí éisteachta, líon na seisiún agus polasaí imirthe fuaime; `client` liosta an chomhpháirtí, fad na seisiúin, céim, rtt/caillteanas, cumhachtaí seolta/tugtha ar ais agus líon na dslíthe; `paths` liosta de réir na sliotair cineál an láine, staid, rtt, caillteanas, fuinneog, sa pháirt, cumhachtaí seolta/tugtha ar ais agus seoladh áitiúil/comhpháirtí. Dathóidh an deasc de réir staid, aschuirneán nó `--json` scaoiltear téacs plaide nó JSON.

### Athchóiriú ar idirghlact lag

Tá athchóiriú cumasaithe go réamhshocraithe, gan gá a fhíordhú. Nuair a bhíonn an tseirbhísí ciúin ar feadh 600 ms, cinntear é a chailliúint, athchóireáiltear i seicheamh an chéanna:

1. athbhuail pollaí leis an seoladh iarrachta is déanaí a aithnítear (UDP, budhéis 2.5 soicind);
2. ar an am céanna, ceanglaigh go díreach le port TCP comhroinnte an chomhpháirtí, buaíonn an t-éirí is fearr;
3. má theip ar an dá cheann, athbheartú trí SSH: bailíonn an daemon i mbuair `--serve-session`, máilleanar na profílí bualadh pollaí is déanaí ón dá thaobh, athbhuail an tseirbhísí pollaí chuig seoladh nua an tseirbhísigh, agus cuirtear an nasc nua go teolaigh leis an seisiún mpath céanna (uuid gan athrú, PTY i mbuair agus staid an sreafa caomhtaithe).

Is iad na pacáistí a ghlacann an tseirbhísí an bhonn chun cailliúint a chinneadh. Chun seisiúin fhuaimheacha a mheas go mícheart a sheachaint, ligeann an daemon comhsync staid (PTY) nó croíráta 2 bhiyt (exec) gach soicind nuair atá sé fúsa, agus freagraíonn sé láithreach ar gach croíráta ón gseirbhísí; ní téann sé isteach sa chathú ach nuair a bhíonn ciúin dhá-threoíoch fíor ann. Baineann céim 3 le ceannlár TCP amach amháin SSH chun seoltaí iarracha a athdháileadh, is éiríonn `CreateSession` an tsheirbhísigh do uuid céanna, athbhuileann sé pollaí amháin, ní athbhunaíonn sé an seisiún. Budhéis iomlán cathú amháin 60 soicind, tar éh theip athiarracht le backoff 2/3/5/8/10 soicind.

Nuair nach bhfuil seisiún an tsheirbhísigh ann a thuas (m.sh. tar éh `--timeout` i mbuair nó athráithe an daemon), cruthóidh an t-athbheartú seisiún nua, ní mheaitseálfaidh `conv_id` an nasc sheana a thuas, teipfidh ar an gcathú; úsáid `bbb --restart user@host` anseo chun glanadh a dhéanamh agus anois athcheangal.

Sos luach deighnóis (ná socraigh í i n-úsáid ghnáth): `BBB_ROAM_TEST_SEC=<soicind>` cuireann sé cathú ar feadh chéanna go gorfach ag an soicind sin den seisiún; `BBB_ROAM_TEST_SSH_ONLY=1` caithheann sé an dá chéad chéim, ní dhéanann sé ach athbheartú SSH.

### Daemon agus cosaint

- Nórmáltaíonn an catalog soicéad ansin seachtaíonn sé an t-úinéir agus ceada `0700`, an soicéad féin ar `0600`.
- Roimh an chéad phacáiste, ghearrtaíonn clianta neamh-UID chéanna le `SO_PEERCRED` (Linux) / `getpeereid` (macOS).
- Glacann an daemon le soicéid shaobhach a mheaitseáil go beacht le `--sock` ar an líne ordair agus a slí féin, agus a d'fhág an comhpháirtí nó nach bhfuil freagairt aige.
- Úsáidtear `pidfd_open` + `pidfd_send_signal` ar Linux, athseachtaíonn Unix eile aitheantas sa chúlra, ag díothú TOCTOU ó athúsáid PID.
- Tá srian choinníollaithe 4 MiB ar ionráit PTY, stdin exec (Unix) agus ciúin aschairn an daemon, ag seachaint blocáil nó an maiseán ar fad a threapáil.

## Sonraí measúnaithe feidhme

${ ./bench/detail.md }
