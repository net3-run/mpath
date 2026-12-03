# Teirminal lìonra-lag ioma-shlighe eadar-phlatafarmaideach

`bbb` is teirminal eadar-ghnìomhach lìonra-lag ioma-phlatafarmaideach agus inneal-rùithe òrdugh aon-shreath. Bid e a' cleachdadh [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) airson bootstrap aghaidh smachd SSH a chrìochnachadh agus seiseanan ciùil a thogail gu fèin-ghluasadach, a' feuchainn tro [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) gu co-thuiteamach ri buan-puncadh UDP air ceithir shlighean (IPv4 / IPv6 pùbailgeach, lìonra eagraichte is LAN) agus cruinneachadh TCP roinneil, le [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) a' toirt seachad co-chur stàitis, tro-chur stoidhle cuarsaich agus ro-mheas briogaid ionadail.

Bid gach seisean a' roinn an aon phòca port còrr-saoranach sa chùl. Nuair a dh'atharraicheas e eadar Wi-Fi is lìonra cealla no ma thèid an lìonra a ghearrachadh airson ùine, ath-nuaisealas buan-puncadh agus thèid an t-seisean tùr a thilleadh gu fèin-ghluasadach, gun feum a dhol a-mach as an teirminal ciùil no ath-luchdachadh `tmux`.

## Coimeas coileana

${ ./bench/overview.md }

## Stàladh

Ruith `bbb` air gach ceann aig an aon àm. Faodar a sgaoileadh a rèir còd `~/.config/action` às deidh a thogail san stòr seo, no a chompiladh gu ionadail:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Cleachdadh

Tha sintseas loga-inn eadar-ghnìomhach agus òrdugh aon-shreath co-ionann ri `ssh`; nuair a gheibhear TTY is òrdugh ciùil, atharraich no leum PTY gu fèin-ghluasadach a rèir cuimseachadh SSH.

```bash
# Loga-inn eadar-ghnìomhach teirminal ciùil
bbb user@host

# Òrdugh aon-shreath ciùil (gun PTY)
bbb user@host ls -la

# For far PTY thairis air prògram ciùil eadar-ghnìomhach
bbb -t user@host tmux attach

# Ceangal dìreach ris a' phort còrr-saoranach is UUID seisean aithnichte, gun SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Ath-thòisich am pròiseas còrr-saoranach ciùil (rùith às deidh bbb ciùil a leasachadh)
bbb --restart user@host

# Ath-thòisich am pròiseas còrr-saoranach ionadail a-mhàin
bbb --restart

# Seall pròiseas bbb ionadail, ceangal agus stàid buan-puncadh
bbb --status

# Seall stàid an làrach ciùil aig an aon àm (dùn aon dhòthainn tro SSH)
bbb --status user@host

# Toradh leughail airson innealan
bbb --status --json
```

Ma tha a' chonaltradh-boot eadar an cille is `bbb` ciùil mì-chomharrach, thèid mì-chomharrachaidh tionndaidh a chur an cèill gu dìreach san ìre-boot, gun tuiteam gu cìs. Às deidh an dà dhìreach a leasachadh, cleachd `bbb --restart user@host` gus am pròiseas còrr-saoranach ciùil a chur air a' chàball ùr; nì ath-thòiseachadh crìoch a' bhrath fadalach san phròiseas còrr-saoranach sin.

### Paramaidean loidhne-òrdugh

- `-t`, `--tty`: For far atharrachadh PTY eadhon nuair a tha òrdugh ciùil air a shònrachadh.
- `-T`, `--no-tty`: Cuir an cur às air atharrachadh PTY, chan urrainn a chleachdadh còmhla ri `-t`.
- `-p`, `--port <PORT>`: Cuir an àite port SSH ciùil.
- `-i`, `--identity <PATH>`: Sònraich slighe eucalraidh phrìobhaideach SSH.
- `--ssh-host-key <POLICY>`: Poileasaidh eucalraidh làrach SSH, faodar `strict`, `accept-new` (àbhaisteach), `no`.
- `--remote-bin <BIN>`: Ainm a' chàball-rùithe `bbb` a thèid a thogail tro SSH air an taobh ciùil, àbhaisteach `bbb`.
- `--predict <MODE>`: Ro-mheas eileachd ionadail, faodar `always` (àbhaisteach), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Àireamh port UDP air an ceangal gu co-phàirteach gach teaghlach seòlaidh, raon `1..=8`, àbhaisteach `4`.
- `--tcp-only`: Cuir an cur às air buan-puncadh UDP, cleachd slighe TCP roinneil gu dìreach.
- `--timeout <SEC>`: Muirdean ron chùl-fhàs PTY seisean ciùil às deidh ùine gèar is pacaidean dàta niallach, àbhaisteach `86400`, `0` gun chùl-fhàs.
- `--daemon-idle <SEC>`: Muirdean ron a dh'fhalbh am pròiseas còrr-saoranach agus na socketan nuair a thig àireamh nan seiseanan gu niallach, àbhaisteach `60`, `0` seasmhach.
- `--sock <PATH>`: Cuir an àite slighe socket Unix a' phròiseis còrr-saoranach ìre-ghnìomhaiche ionadail.
- `--restart`: Ath-thòisich am pròiseas còrr-saoranach ìre-ghnìomhaiche; le `[user@]host` ath-thòisich an làrach sin tro SSH, gun `[user@]host` ath-thòisich an t-eileamaid ionadail.
- `--direct <ADDR>`: Ceangail gu dìreach ri deagh-uididhean UDP/TCP a' phròiseis còrr-saoranach a tha a' ruith, gun SSH.
- `--uuid <HEX>`: Eucalraidh seisean 32-dìleab dec-àireamhan a chleachdar le `--direct`.
- `--status`: Toraidh stàid a' phròiseis còrr-saoranach is seiseanan ionadail; le `[user@]host` toraidh stàid ciùil cuideachd.
- `--json`: Toraidh toradh `--status` no `--ls` ann an JSON.
- `--daemon`: Tòisich gu soilleir san mhodh pròiseis còrr-saoranach port roinneil sa chùl.
- `--serve-session`: Rùith bootstrap frèam `MPCTL1` tro shreath-a-steach/sreath-a-mhach stannardach, cuir seisean aon-ùine air am pròiseas còrr-saoranach ìre-ghnìomhaiche.
- `--ls`: Liosta seiseanan beò san phròiseas còrr-saoranach ìre-ghnìomhaiche ionadail.
- `--attach <ID>`: Ceangail a-rithist ri PTY seisean beò ionadail, agus co-chuir dealbh làn-sgrion bho frèam 0; ann an TTY, faodar `Ctrl-^ d` a chleachdadh gus an seisean ciùil a chumail agus a sgaradh, `Ctrl-^ .` gus a bhriseadh.
- `--kill <ID>`: Crìochnaich seisean beò leis an ID 32-dìleab dec-àireamhan a chaidh a shònrachadh.

### Sealltain stàid

`bbb --status` leughaidh snàthaibh version a sgrìobhaidh gach pròiseas san eadar-lìn-obrach, àbhaisteach `<socket 目录>/bbb-stat/<pid>.stat`, ùrachadh gach diogan, glanadh às deidh 30 diogan nuair a dh'fhalbh an pròiseas no nuair a thèid a chall. Mar sin:

- Gun phacaidean IPC ùr eadar `--status` is am pròiseas còrr-saoranach, chan eil co-cheangal tionndaidh-conaltradh ann;
- Faodar stàid a leughadh fhathast ro dhorcha a' phròiseis còrr-saoranach no ath-ghlacadh a' lìonra;
- Tha suim shuidhichte aig meud an snàthaibh, iomraidh slighean nas motha na 32, chan eil e a' fàs gu linear leis àireamh nan slighean.

Tha an toradh air a roinn ann an trì earrainn: `daemon` liosta portan nasgaidh, àireamh seiseanan is poileasaidh fàilligeadh saor; `client` liosta taobh eile, fad seisean, ìre, rtt/call, iomlan fhuasglaidh/siubhal agus àireamh slighean; `paths` a rèir slot liosta seòrsa lane, stàid, rtt, call, uinneag, sa bhad, iomlan fhuasglaidh/siubhal agus seòlaidhean taobh/taobh eile. Ann an teirminal, dath a rèir stàid; gun theirminal no `--json`, toradh teacsa glan no JSON.

### Ath-ghlacadh lìonra-lag

Tha ath-ghlacadh air a chur air àbhaisteach, gun chòd air. Ma tha an cille cìs airson 600 ms, mheas e gun eagal, ath-ghlacadh a rèir an òrdugh a leanas:

1. Buan-puncadh a-rithist leis an àireamh-luchd an-còrr-chiùil aithnichte (UDP, buidseit 2.5 diogan);
2. Ceangail gu dìreach ri port TCP roinneil an taobh eile aig an aon àm, buannaicheas an tè as motha;
3. Ma thèid a h-uile càil air falbh, ath-boot tro SSH: tog `--serve-session` ciùil, cèid ris na foillseachaidhean buan-puncadh as ùire bho gach taobh, bidh an seirbheiseach a' buan-puncadh a-rithist gu seòladh ùr a' chill, agus cuireadh an slighe ùr gu teòthachd san aon sheisean mpath (uuid neo-atharrachail, PTY ciùil is stàid sreath còmhla).

Tha buaidh an cill a gheibh eucalraidh a' comharrachadh a' phàrtaidh eile. Gus seiseanan saor a sheachnadh a bhith mì-mhac, bidh am pròiseas còrr-saoranach a' cur a-mach gu for-airteach co-chur stàitis (PTY) no 2 byte gèar gach diogan nuair a tha e saor, agus freagairt sa bhad air gach gèar a' chill; chan eil ath-ghlacadh ach nuair a tha dà thaobh cìs. Tha an ceum 3 an urra ris a' bhuilg a-mach TCP àbhaisteach SSH airson seòlaidhean-luchd a chomharrachadh a-rithist, tha `CreateSession` an aon uuid co-ionann air an seirbheiseach, ath-bhuan-puncadh a-mhàin, gun ath-thogail seisean. Buidseit iomlan 60 diogan airson aon ath-ghlacadh, às deidh fàilligeadh ath-obrachadh le 2/3/5/8/10 diogan.

Nuair nach eil seisean an seirbheis ann tuilleadh (me `--timeout` ciùil thar no ath-thòiseachadh a' phròiseis còrr-saoranach), nì ath-boot seisean ùr, chan eil `conv_id` na slighe òire seo a' freagairt tuilleadh, thèid ath-ghlacadh air falbh; cleachd `bbb --restart user@host` gus fàgail a ghlanadh agus a cheangal a-rithist.

Switches deuchainn (na còd ann an cleachdadh àbhaisteach): `BBB_ROAM_TEST_SEC=<muid>` ath-ghlacadh for-airteach aig an àireamh-muid sin san seisean; `BBB_ROAM_TEST_SSH_ONLY=1` leum an dà chuid cheum 1 is 2, dìreach SSH ath-boot.

### Còrr-saoranach is tèarainteachd

- Às deidh eadar-lìn-socket a chur air an t-seòrsa, dearbhaich an seilbh is cead `0700`, is an socket fhèin `0600`.
- Ro an t-siubhal-ciùil, gineich cillean le UID eile le `SO_PEERCRED` (Linux) / `getpeereid` (macOS).
- Bidh am pròiseas còrr-saoranach a' gabhail thairis air socketan gnàth a-mhàin nuair a tha `--sock` loidhne-òrdugh a' freagairt gu mionaideach ris an slighe fhèin, is an taobh eile air falbh no gun fhreagairt.
- Air Linux, cleachd `pidfd_open` + `pidfd_send_signal`; air Unix eile, ath-dhearbhaich an aith-neachd sa chùl, a' toirt air falbh TOCTOU bho ath-chleachdadh PID.
- Tha àrd-ìre 4 MiB air ionnradh PTY, stdin exec (Unix) is còdagh toraidh a' phròiseis còrr-saoranach, gus casg a chur air casg no an t-siostam gu lèir a bhriseadh.

## Mion-sgrùdadh deuchainn coileana

${ ./bench/detail.md }
