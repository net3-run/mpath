# Kitufe cha Mtandao Dhaifu cha Njia Nyingi kwa Mifumo Tole

`bbb` ni chombo cha kitufe shirikishi cha mtandao dhaifu kwa mifumo tole na utekelezaji wa amri moja-mstari. Inatumia [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) kufunga mwelekeo wa udhibiti wa SSH na kuandaa kiungo cha mbali kwayo; kupitia [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) wakati mmoja hufanya majaribu ya hole-punching ya UDP kupitia njia nne (intaneti ya umma IPv4 / IPv6, mtandao wa kufichua na LAN) pamoja na muunganisho wa pamoja wa TCP; [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) inatoa usawazishaji hali, kupitisha mtindo wa kurasa, na utabiri wa vitufe vya ndani.

Visingi vyote vinashiriki kikundi kimmoja cha port za msingi wa kuzungusha. Baada ya kubadilisha kati ya Wi-Fi na mtandao wa seli au ukutikishaji wa muda mfupi wa mtandao, inageuza hole-punching kwayo na kurejesha kiungo cha awali, bila kuhitaji kutoka kwenye kitufe cha mbali au kusegesha tena `tmux`.

## Uwiano wa Utendaji

${ ./bench/overview.md }

## Usakinishaji

Mpange `bbb` kwa upande wote pamoja. Unaweza kuzunguka kutoka kwenye hifadhi hii kisha kugawa kulingana na `~/.config/action`, au kusadili moja kwa moja mahali pa ndani:

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## Matumizi

Sintaks ya kuingia kwa shirikishi na amri moja-mstari ni sawa na `ssh`; pale TTY na amri ya mbali zinapokutana, PTY huawashwa au kutoroshwa kiotomatiki kulingana na mawiano ya SSH.

```bash
# Kuingia kwa shirikishi kwenye kitufe cha mbali
bbb user@host

# Kutekeleza amri moja-mstari ya mbali (PTY haiawashwi)
bbb user@host ls -la

# Kuawashwa kwa pendekezo PTY kuingia programu shirikishi ya mbali
bbb -t user@host tmux attach

# Kuungana moja kwa moja kwenye port ya msingi na UUID ya kiungo iliyojulikana bila SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# Kuzindua tena msingi wa kuzungusha wa mbali (tekeleza baada ya kupandisha bbb ya mbali)
bbb --restart user@host

# Kuzindua tena msingi wa kuzungusha wa kompyuta hii pekee
bbb --restart

# Kuangalia hali ya mchakato wa bbb, muunganisho na hole-punching ya kompyuta hii
bbb --status

# Kuangalia pia hali ya mwenyeji wa mbali (kupitia SSH kukamua picha moja)
bbb --status user@host

# Tokeo linalosomwa na kompyuta
bbb --status --json
```

Ukiwepo tofauti ya protokoli ya kufunga kati ya mteja na `bbb` ya mbali, tofauti ya toleo itaonyeshwa mara moja wakati wa kufunga, isingepunguzwa kimya. Baada ya kupandisha binari ya upande wote, tumia `bbb --restart user@host` kufanya msingi wa kuzungusha wa mbali kutumia binari mpya; uzinduzi mpya utaisha visingi vilivyoendesha kwenye msingi huo.

### Vipengele vya Mstari wa Amri

- `-t`, `--tty`: Hata ukipokea amri ya mbali, PTY inawashwa kwa pendekezo.
- `-T`, `--no-tty`: Hujikingi awaji wa PTY; haiwezi kutumika pamoja na `-t`.
- `-p`, `--port <PORT>`: Kubadilisha port ya SSH ya mbali.
- `-i`, `--identity <PATH>`: Kuchagua njia ya kiingira cha SSH.
- `--ssh-host-key <POLICY>`: Kanuni ya kiingira cha mwenyeji wa SSH; chaguo ni `strict`, `accept-new` (chaguo-msingi), `no`.
- `--remote-bin <BIN>`: Jina la binari ya `bbb` inayotumwa mbali kupitia SSH; chaguo-msingi `bbb`.
- `--predict <MODE>`: Utabiri wa maoni ya ndani; chaguo ni `always` (chaguo-msingi), `adaptive`, `never`, `experimental`.
- `--ports <N>`: Idadi ya port za UDP zinazowakishwa pamoja kwa kila jambo la anwani; uwimbo `1..=8`, chaguo-msingi `4`.
- `--tcp-only`: Hujikingi hole-punching ya UDP; tumia njia ya pamoja ya TCP moja kwa moja.
- `--timeout <SEC>`: Sekunde za kutoka kwa PTY ya kiungo cha mbali baada ya miti ya maisha sifuri na vifaa sifuri vya mawasiliano; chaguo-msingi `86400`, `0` hautoka.
- `--daemon-idle <SEC>`: Sekunde msingi wa kuzungusha hutoka na kupoteza soketi baada ya idadi ya visingi kufikia sifuri; chaguo-msingi `60`, `0` hupumzika.
- `--sock <PATH>`: Kubadilisha njia ya soketi ya Unix ya msingi wa kuzungusha wa kiwango cha mtumiaji wa kompyuta hii.
- `--restart`: Kuzindua tena msingi wa kuzungusha wa kiwango cha mtumiaji; ukipokea `[user@]host` hususumu mwenyeji huyo kupitia SSH, isingepokea hususumu kompyuta hii.
- `--direct <ADDR>`: Bila SSH, ungeuzia moja kwa moja kwenye ncha za UDP/TCP za msingi wa kuzungusha unaoendesha.
- `--uuid <HEX>`: Futa-helasi la 32 la kiungo kinachotumika pamoja na `--direct`.
- `--status`: Kutolea hali ya msingi wa kuzungusha na visingi vya kompyuta hii; ukipokea `[user@]host` hutoa pia hali ya mbali.
- `--json`: Kutolea matokeo ya `--status` au `--ls` kwa JSON.
- `--daemon`: Kuanza kwa wazi kwa hali ya msingi wa kuzungusha wa kiwango cha pamoja wa port za ndani.
- `--serve-session`: Kutekeleza kufunga kwa mfululizo wa `MPCTL1` kupitia kuingia na kutoka msingi, kukabidhi kiungo kimoja kwa msingi wa kuzungusha wa kiwango cha mtumiaji.
- `--ls`: Kueleza visingi vyenye uhai kwenye msingi wa kuzungusha wa kiwango cha mtumiaji wa kompyuta hii.
- `--attach <ID>`: Kuungana tena kwenye PTY ya kiungo chenye uhai cha kompyuta hii, na kuzidisha picha ya skrini nzima kutoka mfuta 0; kwenye TTY unaweza kutumia `Ctrl-^ d` kuacha kiungo cha mbali na kutenganishwa, `Ctrl-^ .` kutengwa.
- `--kill <ID>`: Kuisha kiungo chenye uhai chenye ID ya futa-helasi la 32.

### Kuangalia Hali

`bbb --status` hufika picha za kufungua zinazowekwa na kila mchakato kwenye direktori ya uendeshaji; chaguo-msingi `<socket 目录>/bbb-stat/<pid>.stat`, hukaririwa kila sekunde, mchakato unapozimishwa au kutowasiliana kwa sekunde 30 hufutwa. Kwa hivyo:

- `--status` na msingi wa kuzungusha hawana mawasiliano mapya ya IPC, hivyo hakuna tofauti ya toleo la protokoli;
- msingi wa kuzungusha unapokosa uhai au kabla ya mtandao kurejeshwa bado unaweza kusoma hali;
- ukubwa wa picha una mipaka thabiti, orodha ya njia hai zaidi ya 32, haitandukani kimstari kulingana na idadi ya njia.

Tokeo linagawanywa katika sehemu tatu: `daemon` huleza port zinazosikilizwa, idadi ya visingi na kanuni ya kutoka kwa ushukikivu; `client` huleza upande mwingine, muda wa kiungo, awamu, rtt/upotezi, jumla ya kupokea/kutuma na idadi ya njia; `paths` kulingana na nafasi huleza aina ya lane, hali, rtt, upotezi, dirisha, mwenendo, jumla ya kupokea/kutuma na anwani ya upande huu/upande mwingine. Kwenye kitufe hupigwa rangi kulingana na hali; isingekitufe au `--json` hutoa maandishi safi au JSON.

### Kurejesha Mtandao Dhaifu

Kurejesha huwaziwa kwayo, hahitaji usanidi. Mteja unapokimya kwa 600 ms huamua kuwa umejichanganya; kurejesha kwa mpanga ufuatao:

1. Kutumia anwani ya mwisho iliyojulikana kufanya hole-punching tena (UDP, bajeti ya sekunde 2.5);
2. Wakati huo huo kuungana moja kwa moja kwenye port ya pamoja ya TCP ya upande mwingine; aliyefanikiwa kwanza anashinda;
3. Ikiwa zote zimeshindwa, kufunga tena kupitia SSH: kuandaa mbali `--serve-session`, kubadilisha taarifa za hole-punching mpya za pande zote, upanga wa huduma kufanya hole-punching tena kwenye anwani mpya ya mteja, na kuongeza njia mpya kwenye kiungo kimoja la mpath (UUID haibadiliki, PTY ya mbali na hali ya mtiririko huachwa).

Msingi wa kudharau umeamuliwa na mawimbi anayopokea mteja. Ili kuzuia visingi visivyo na shughuli kuvuwaji kwa kosa, msingi wa kuzungusha unapumzika unatumwa mara moja kwa sekende usawazishaji hali (PTY) au mitambo ya miti miwili (exec), na majibu mara moja kwa kila miti ya mteja; tu ikiwa upande wote haoni kitu huingia kwenye urejeshe. Hatua ya 3 inategemea TCP ya kutoka ya kawaida ya SSH kujadiliana tena anwani za mwafrika; upanga wa huduma kwa `CreateSession` ya UUID moja ni idempotent, hufanya hole-punching tu, haiandai kiungo tena. Bajeti ya jumla ya urejeshe mmoja ni sekunde 60; baada ya kushindwa, kjaribu tena kwa sekunde 2/3/5/8/10.

Ikiwa kiungo cha upanga wa huduma halipo tena (mfano `--timeout` ya mbali imetisha au msingi wa kuzungusha umezinduliwa tena), kufunga tena kwaendeshwa kiungo kipya; `conv_id` ya njia ya zamani haitafungani, urejeshaji unashindwa; wakati huo tumia `bbb --restart user@host` kusafisha kisha kuungana tena.

Vichujio vya utambuzi (siwezi kuwasa kwa matumizi ya kawaida): `BBB_ROAM_TEST_SEC=<sek>` inatekeleza urejeshe mmoja wa pendekezo kiungo kimfika sekunde hiyo; `BBB_ROAM_TEST_SSH_ONLY=1` huondoa hatua mbili za kwanza, hutumia SSH tu kufunga tena.

### Msingi wa Kuzungusha na Usalama

- Baada ya kurekebisha direktori ya soketi, kuhakiki mwiliki na haki za `0700`; soketi yenyewe ni `0600`.
- Kabla ya mfuta wa kwanza, kutumia `SO_PEERCRED` (Linux) / `getpeereid` (macOS) kuzuia mteja wa UID tofauti.
- Msingi wa kuzungusha hukabiliwa tu soketi za kale ambazo zinafuga na `--sock` ya mstari wa amri na njia yenyewe kwa usahihi, na upande mwingine umewimbia au haujajibu.
- Linux inatumia `pidfd_open` + `pidfd_send_signal`; Unix nyingine huzungusha tena kimya kwenye nyuma, kutoa TOCTOU inayokutokana na upitishaji wa PID.
- Ingiza PTY, exec stdin (Unix) na kurasa la tokeo la msingi wa kuzungusha zote zina mipaka ya 4 MiB ya kurudisha; kuzuia kukamata au kuumiza kompyuta nzima.

## Maelezo ya Utathmini wa Utendaji

${ ./bench/detail.md }
