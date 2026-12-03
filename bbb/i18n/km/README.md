# ឧបក្សីបណ្តាញខ្សោល ពហុកម្មវិធី ច្រើនផ្លូវ

`bbb` គឺជាឧបក្សីបណ្តាញខ្សោលពហុកម្មវិធីសម្រាប់ប្រតិកម្ម និងឧបករណ៍រត់បញ្ជាមួយជួរ។ វាប្រើ [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) ដើម្បីបញ្ចប់ការដឹកនាំផ្ទៃគ្រប់គ្រង SSH និងដំណើរការ session ចំហៀងដោយស្វ័យប្រវត្តិ, តាមរយៈ [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) ព្យាយាម UDP hole-punching និងការរួបរួម TCP រួមបញ្ចូលគ្នា តាម 4 ឆ្លាំង (IPv4/IPv6 បណ្តាញចំហ, បណ្តាញបាំង, និង LAN), ដោយ [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) ផ្តល់ការសម្របសម្រួលស្ថានភាព, ការចម្លងរចនាបថ cursor ឆ្លងផ្ទាល់ និងការរំពឹងសញ្ញាសំឡេងក្នុងក្នុង។

session ទាំងអស់ចែករកាយ port pool របស់ daemon ខាងក្រោយតែមួយ។ បន្ទាប់ពីប្តូររវាង Wi-Fi និងបណ្តាញ cellular ឬការផ្អែតបណ្តាញបណ្តោះអាសន្ន វាស្តារ-hole-punching ឡើងវិញ និងស្តារ session ដើមដោយស្វ័យប្រវត្តិ ដោយមិនចាំបាច់ចាកចេញពីឧបក្សីចំហៀង ឬបើកឡើងវិញ `tmux`។

## ការធៀបសមត្ថភាព

${ ./bench/overview.md }

## ការដំឡើង

បើក `bbb` លើទាំងសងខាងព្រមជាមួយគ្នា។ អាច build ពី repo នេះ រួចកំណត់ការចែករកាយតាម `~/.config/action` ឬ compile ក្នុងក្នុងផ្ទាល់៖

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## ការប្រើប្រាស់

វិធីសាស្ត្ររបស់ការចូលប្រតិកម្ម និងបញ្ជាមួយជួរ ដូច `ssh` ដែរ; នៅពេលជួប TTY និងបញ្ជាចំហៀង វាកំណត់ PTY ឬ skip ដោយស្វ័យប្រវត្តិ តាមការចរចារបស់ SSH។

```bash
# ចូលឧបក្សីចំហៀងដោយប្រតិកម្ម
bbb user@host

# ដំណើរការបញ្ជាមួយជួរនៅចំហៀង (មិនកំណត់ PTY)
bbb user@host ls -la

# បង្ខំកំណត់ PTY ដើម្បីចូលកម្មវិធីប្រតិកម្មចំហៀង
bbb -t user@host tmux attach

# ភ្ជាប់ផ្ទាល់ច្រមុះ daemon និង UUID session ដែលបានដឹង ដោយមិនតាម SSH
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# រច្ចាង daemon ចំហៀង (ធ្វើបន្ទាប់ពី upgrade bbb ចំហៀង)
bbb --restart user@host

# រច្ចាងតែ daemon ក្នុងក្នុង
bbb --restart

# មើលស្ថានភាពដំណើរការ bbb, ការភ្ជាប់ និង-hole-punching ក្នុងក្នុង
bbb --status

# មើលស្ថានភាពម៉ាស៊ីនចំហៀងផងដែរ (ទាញ snapshot មួយដងតាម SSH)
bbb --status user@host

# ទិន្នន័យដែលម៉ាស៊ីនអានបាន
bbb --status --json
```

នៅពេល protocol ដឹកនាំរវាង client និង `bbb` ចំហៀងមិនដូចគ្នា វានឹងបង្ហាញកំហុស version មិនដូចគ្នាជានិច្ចនៅដំណាក់កាលដឹកនាំ ដោយមិនសម្ងាស fallback។ បន្ទាប់ពី upgrade binary ទាំងសងខាង ប្រើ `bbb --restart user@host` ដើម្បីឱ្យ daemon ចំហៀងប្តូរមកប្រើ binary ថ្មី; ការរច្ចាងនឹងបញ្ចប់ session ដែលកំពុងរត់លើ daemon នោះ។

### គោលលក្ខណ៍ជួរបញ្ជា

- `-t`, `--tty`: បង្ខំកំណត់ pseudo-terminal ទោះបីបានកំណត់បញ្ជាចំហៀងក៏ដោយ។
- `-T`, `--no-tty`: បិទការកំណត់ pseudo-terminal មិនអាចប្រើជាមួយ `-t` បានទេ។
- `-p`, `--port <PORT>`: ជំនួស port SSH ចំហៀង។
- `-i`, `--identity <PATH>`: កំណត់ផ្លូវ private key SSH។
- `--ssh-host-key <POLICY>`: គោលការណ៍សូនីម៉ាស៊ីន SSH, ជ្រើសរើស `strict`, `accept-new` (លំនាំដើម), `no`។
- `--remote-bin <BIN>`: ឈ្មោះកម្មវិធីដែលដំណើរការបាន `bbb` ដែលដឹកនាំតាម SSH នៅចំហៀង, លំនាំដើម `bbb`។
- `--predict <MODE>`: ការរំពឹង echo ក្នុងក្នុង, ជ្រើសរើស `always` (លំនាំដើម), `adaptive`, `never`, `experimental`។
- `--ports <N>`: ចំនួន port UDP ដែលកំណត់ដំណើរការផ្លាស់ប្តូរក្នុងមួយ address family, កម្រិត `1..=8`, លំនាំដើម `4`។
- `--tcp-only`: បិទ UDP hole-punching ប្រើផ្លូវ TCP រួមផ្ទាល់។
- `--timeout <SEC>`: វិនាទីនៃការកត់ PTY session ចំហៀងក្រោយពេលមិនមាន heartbeat ឬ packet ណាមួយទាក់ទងគ្នា, លំនាំដើម `86400`, `0` មិនកត់។
- `--daemon-idle <SEC>`: វិនាទីដែល daemon ចាកចេញ និងដក socket ក្រោយពេល session ចុះសូន្យ, លំនាំដើម `60`, `0` រត់រវល់។
- `--sock <PATH>`: ជំនួសផ្លូវ Unix socket របស់ daemon កម្រិត user ក្នុងក្នុង។
- `--restart`: រច្ចាង daemon កម្រិត user; ដាក់ `[user@]host` ពេល រច្ចាងម៉ាស៊ីននោះតាម SSH, មិនដាក់ពេល រច្ចាងម៉ាស៊ីនក្នុងក្នុង។
- `--direct <ADDR>`: ភ្ជាប់ផ្ទាល់ទៅ endpoint UDP/TCP របស់ daemon កំពុងរត់ ដោយមិនតាម SSH។
- `--uuid <HEX>`: session key 32-bit hex ប្រើជាមួយ `--direct`។
- `--status`: បង្ហាញស្ថានភាព daemon និង session ក្នុងក្នុង; ដាក់ `[user@]host` ពេល បង្ហាញស្ថានភាពចំហៀងផងដែរ។
- `--json`: បង្ហាញលទ្ធផល `--status` ឬ `--ls` ជា JSON។
- `--daemon`: បើកដោយច្បាស់លាស់ជា daemon ខាងក្រោយចែករំបើក port។
- `--serve-session`: ដំណើរការការដឹកនាំ frame `MPCTL1` តាម standard input/output ដាក់ session មួយដងឱ្យ daemon កម្រិត user គ្រប់គ្រង។
- `--ls`: បង្ហាញបញ្ជី session ដែលរស់នៅក្នុង daemon កម្រិត user ក្នុងក្នុង។
- `--attach <ID>`: ភ្ជាប់ឡើងវិញ PTY របស់ session ដែលរស់នៅក្នុងក្នុង, និងសម្របសម្រួលរូបភាពពេញអេក្រង់ពី frame 0; ក្នុង TTY អាចប្រើ `Ctrl-^ d` រក្សា session ចំហៀង និង detach, `Ctrl-^ .` ផ្អាក។
- `--kill <ID>`: បញ្ចប់ session ដែលរស់ដោយកំណត់ session ID hex 32-bit។

### ការមើលស្ថានភាព

`bbb --status` អាន snapshot ដែលមាន version ដែលរៀងរាល់ដំណើរការមួយបានសរសេរទៅកាតាលុំប្រតិបត្តិ, លំនាំដើម `<socket 目录>/bbb-stat/<pid>.stat>`, ធ្វើ refresh រាល់វិនាទីមួយ, និងដកចោលក្រោយពេលដំណើរការចាកចេញ ឬផ្អែត 30 វិនាទី។ ដូច្នេះ៖

- `--status` និង daemon មិនមានសារ IPC ថ្មី ដូច្នេះមិនមានការភ្ជាប់ version protocol ទេ;
- អាចអានស្ថានភាពបាន មិនថា daemon ខកខានរត់ ឬមុនពេលបណ្តាញស្តារឡើងវិញនោះទេ;
- ទំហំ snapshot មានដែនកំណត់ថេរ, បញ្ជីផ្លូវច្រើនបំផុត 32 ប្រឆេត, មិនធំឡើងតាមចំនួនផ្លូវដោយលីនេអ៊ែរ។

ទិន្នន័យចែកជា 3 ផ្នែក៖ `daemon` បង្ហាញបញ្ជី port ដែលកំពុងកត់សម្លេង, ចំនួន session និងគោលការណ៍ចាកចេញពេលអ៊ីដឺល; `client` បង្ហាញម្ខាងម្ខាង, រយៈពេល session, ដំណាក់កាល, rtt/ការបាត់បង់, ចំនួនផ្ញើ/ទទួលសរុប និងចំនួនផ្លូវ; `paths` បង្ហាញតាម slot ប្រភេទ lane, ស្ថានភាព, rtt, ការបាត់បង់, ជានិច្ច, កំពុងផ្ញើ, ចំនួនផ្ញើ/ទទួលសរុប និង address ខ្លួន/ម្ខាងម្ខាង។ ក្នុងឧបក្សីពណ៌តាមស្ថានភាព, មិនមែនឧបក្សី ឬ `--json` ពេល បង្ហាញអត្ថបទសាមញ្ញ ឬ JSON។

### ការស្តារបណ្តាញខ្សោល

ការស្តារបើកលំនាំដើម មិនចាំបាច់កំណត់ឡើយ។ ពេល client អង្គុយស្ងាត់ 600 ms ចាត់ទុកថាផ្អែត ហើយស្តារតាមលំដាប់ដូចខាងក្រោម៖

1. hole-punching ឡើងវិញដោយប្រើ address candidate ថ្មីបំផុតដែលបានដឹង (UDP, កម្រិតពេល 2.5 វិនាទី);
2. ភ្ជាប់ផ្ទាល់ទៅ port TCP រួមរបស់ម្ខាងម្ខាងជាមួយគ្នា, អ្នកជោគជ័យមុនឈ្នះ;
3. បើទាំងពីរខុស បង្តាញឡើងវិញតាម SSH: ដឹកនាំ `--serve-session` ចំហៀង, ប្តូរសំបុត្រា-hole-punching ថ្មីបំផុតរវាងទាំងពីរ, server hole-punching ទៅ address ថ្មីរបស់ client, ហើយ hot-join ផ្លូវថ្មីចូល mpath session តែមួយ (uuid មិនផ្លាស់ប្តូរ, PTY ចំហៀង និងស្ថានភាព stream រក្សាទុក)។

មូលដ្ឋានកំណត់ផ្អែតផ្អែកលើសារដែល client បានទទួល។ ដើម្បីវេទនីមួយ session អ៊ីដឺលត្រូវបានវាយតម្លៃខុស, daemon រាល់វិនាទីពេលអ៊ីដឺល បង្ខំផ្ញើ status sync (PTY) ឬ heartbeat 2 byte (exec) ម្តង និងឆ្លើយ heartbeat របស់ client ភ្លាមៗ; តែពេលពិតជាទាំងពីរស្ងាត់ទើបចូលការស្តារ។ ជំហានទី 3 ពឹងផ្អែក SSH ជា TCP ចេញធម្មតា ដើម្បីដកខ្លឹមសា address candidate ឡើងវិញ, server ទទួល `CreateSession` ដដែលសម្រាប់ uuid ដូចគ្នា, តែ hole-punching ឡើងវិញ, មិនសាង session ឡើងវិញ។ កម្រិតពេលសរុបសម្រាប់ការស្តារម្តងមួយ 60 វិនាទី, បរាជ័យពេល វាយតម្លៃឡើងវិញតាម 2/3/5/8/10 វិនាទី។

ពេល session របស់ server មិនមាន nữaទេ (ឧ. `--timeout` ចំហៀងបានដល់កំណត់ ឬ daemon បានរច្ចាង), ការដឹកនាំឡើងវិញនឹងបង្កើត session ថ្មី, `conv_id` របស់ផ្លូវចាស់មិនត្រូវគ្នា nữa, ការស្តារខុស; ពេលនោះប្រើ `bbb --restart user@host` ជម្រះរួចភ្ជាប់ឡើងវិញ។

បិទ/បើក diagnostic (កុំកំណត់ពេលប្រើធម្មតា)៖ `BBB_ROAM_TEST_SEC=<វិនាទី>` បង្ខំធ្វើការស្តារម្តងពេល session ដល់វិនាទីនោះ; `BBB_ROAM_TEST_SSH_ONLY=1` រំលងពីរជំហានមុន រត់តែ SSH ដឹកនាំឡើងវិញ។

### Daemon និងសុវត្ថិភាព

- បន្ទាប់ពី normalize កាតាលុក socket ពិនិត្យមើល owner និងពិសោធនភាព `0700`, ខ្លួន socket ជា `0600`។
- មុន packet ដំបូង បង់គាំង client ដែល UID ខុស តាម `SO_PEERCRED` (Linux) / `getpeereid` (macOS)។
- daemon តែមួយគត់ចេញទទួល stale socket ដែលដូចគ្នាបេះផុលជាមួយ `--sock` ក្នុងជួរបញ្ជា និងផ្លូវខ្លួន, ហើយម្ខាងម្ខាងបានចាកចេញ ឬមិនឆ្លើយឡើយ។
- Linux ប្រើ `pidfd_open` + `pidfd_send_signal`, Unix ផ្សេងទៀត verify វត្ថុសិទ្ធិឡើងវិញក្នុងខាងក្រោយ, បំបិទ TOCTOU ដោយ PID ត្រូវបានប្រើឡើងវិញ។
- input PTY, exec stdin (Unix) និង queue output របស់ daemon ទាំងអស់កំណត់ backpressure 4 MiB, ដើម្បីកុំឱ្យ block ឬទាញម៉ាស៊ីនទាំងមូល។

## លម្អិតការវាយតម្លៃសមត្ថភាព

${ ./bench/detail.md }
