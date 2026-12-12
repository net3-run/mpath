# การซิงโครไนซ์ไฟล์แบบเพิ่มส่วนผ่านหลายเส้นทาง

`msync` เป็นเครื่องมือบรรทัดคำสั่งสำหรับซิงโครไนซ์แบบเพิ่มส่วนที่ออกแบบมาเพื่อสภาพแวดล้อมที่มีความหน่วงสูง การสูญเสียแพ็กเก็ตแบบสุ่ม และการเผยแพร่ไดเรกทอรีข้ามเครือข่าย สามารถใช้เป็นไลบรารีที่ฝังในตัวได้เช่นกัน

สร้างช่องควบคุมผ่าน [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) และเริ่มต้นตัวรับปลายทางโดยอัตโนมัติ ส่งข้อมูลผ่านช่องทางสี่ช่องทางพร้อมกันทั้งบน dual-stack public network และ overlay network หากการเจาะทะลุล้มเหลว จะเปลี่ยนไปใช้การรวมหลายเส้นทาง TCP ของ [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) และใช้ DPLPMTUD ตรวจจับค่า MTU ของเส้นทางแบบปรับเองอัตโนมัติ

ด้านข้อมูลใช้ FastCDC content chunking, การเปรียบเทียบ range digest, การส่งส่วนเพิ่มแบบ zero RTT ตรง และสตรีมเฟรม `Bytes` แบบ zero-copy พร้อมปรับตัว `zstd` pass-through ตามความเร็วสายจริง ดัชนีไดเรกทอรีเป็นตารางเรียงลำดับแบบ flat พร้อม prefix digest การ chunking ไฟล์ขนาดใหญ่ BLAKE3 root hash และ chunk digest ล้วนทำเสร็จในขั้นตอนอ่านดิสก์ครั้งเดียว

## การเปรียบเทียบประสิทธิภาพ

${ ./bench/overview.md }

## การติดตั้ง

ไคลเอนต์และตัวรับปลายทางต้องติดตั้ง `msync` พร้อมกัน เมื่อปลายทางยังไม่ได้ติดตั้ง คำสั่งจะคืน exit code `127` พร้อมคำแนะนำการติดตั้ง:

```bash
cargo install msync
```

เมื่อรวมเป็นเพียงไลบรารีซิงก์ส่วนเพิ่มแบบ async สามารถปิดฟีเจอร์ `cli` เริ่มต้นใน `Cargo.toml` ได้ (`default-features = false`)

## การใช้งาน

ไวยากรณ์ positional argument สอดคล้องกับเครื่องมือซิงก์ไดเรกทอรีทั่วไป หลังจากสร้าง control channel ผ่าน SSH ครั้งแรกแล้ว จะทำ hole-punching และส่งข้อมูลแบบ parallel โดยอัตโนมัติ:

```bash
# ผลักไดเรกทอรีภายในไปยังปลายทาง
msync -avz ./src user@host:/srv/assets

# ดูตัวอย่างแผนส่วนเพิ่มและยกเว้นไฟล์ log กับไฟล์ชั่วคราว
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# ดึงจากปลายทางมายังไดเรกทอรีภายใน
msync -avz user@host:/srv/assets ./dst
```

โหมดเชื่อมต่อตรงจะ listen UDP หลายพอร์ตที่ปลายทาง ไคลเอนต์ต้องการเพียง ingress address เดียว ช่วง handshake จะขยายไปยังทุกพอร์ตโดยอัตโนมัติ:

```bash
# Listen ที่ปลายทาง; :0 ให้ระบบ assign พอร์ตและตรึงไว้ระหว่าง session
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# ผลัก ดึง หรือซิงก์สองทาง
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# ตรวจหา NAT type ของเครื่องและ candidate address สำหรับ dual-stack/overlay
msync probe
msync probe --json
```

### ไลบรารีแบบ embed

```rust
//! สาธิตการใช้ `StandaloneSecretAuth`, `bind_listener`, `serve_conn` และ `run_pull` เพื่อซิงก์ดึงข้อมูลแบบ loopback ภายใน runtime `hio` single-thread

use std::{
  env::temp_dir,
  fs,
  net::SocketAddr,
  path::PathBuf,
  process,
  time::{SystemTime, UNIX_EPOCH},
};

use hio::{Runtime, spawn_local};
use msync::{SeedPolicy, StandaloneSecretAuth, SyncConfig, bind_listener, run_pull, serve_conn};

fn make_temp_dir(tag: &str) -> aok::Result<PathBuf> {
  let nanos = SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map_or(0, |d| d.as_nanos());
  let path = temp_dir().join(format!("msync-example-{tag}-{}-{nanos}", process::id()));
  fs::create_dir_all(&path)?;
  Ok(path)
}

fn main() -> aok::Result<()> {
  let srv_dir = make_temp_dir("srv")?;
  let cli_dir = make_temp_dir("cli")?;
  fs::write(srv_dir.join("hello.txt"), b"msync standalone sync\n")?;

  let mut srv_cfg = SyncConfig::new(srv_dir.clone());
  srv_cfg.pin_cpu = false;
  srv_cfg.seed_policy = SeedPolicy::Public;
  let srv_auth = StandaloneSecretAuth::with_node_seed(b"demo-secret", b"server-node");

  let mut cli_cfg = SyncConfig::new(cli_dir.clone());
  cli_cfg.pin_cpu = false;
  let cli_auth = StandaloneSecretAuth::with_node_seed(b"demo-secret", b"client-node");

  let cli_dir_chk = cli_dir.clone();
  Runtime::new()?.block_on(async move {
    let listen: SocketAddr = "127.0.0.1:0".parse()?;
    let listener = bind_listener(listen, &srv_cfg).await?;
    let peer_addr_li = listener.local_addr_li();

    let srv_task = spawn_local(async move { serve_conn(listener, srv_cfg, srv_auth).await });
    let cli_stats = run_pull(peer_addr_li, cli_cfg, cli_auth).await?;
    let _srv_stats = srv_task
      .await
      .map_err(|_| aok::anyhow!("server task panicked"))??;

    let synced = fs::read_to_string(cli_dir_chk.join("hello.txt"))?;
    assert_eq!(synced, "msync standalone sync\n");
    println!(
      "synced {} bytes over {} ports",
      cli_stats.logical_bytes, cli_stats.ports_used
    );
    aok::OK
  })?;

  let _ = fs::remove_dir_all(srv_dir);
  let _ = fs::remove_dir_all(cli_dir);
  Ok(())
}
```

## ความปลอดภัย

โหมด UDP/TCP เชื่อมต่อตรงต้องระบุ shared secret (`--secret` หรือ `--secret-file`) หากไม่มีจะ error ออกทันที ไม่ fallback ไปใช้ค่า default ในตัวอีก ใช้ `--insecure-dev-secret` สำหรับการทดสอบภายในเครื่องเท่านั้น หากเรียกไลบรารีโดยไม่ได้ตั้ง `SyncConfig::session_key` จะ warning และใช้ dev secret ที่เปิดเผย ส่วน production ต้องส่งคีย์เข้ามาอย่างชัดเจน

ด้านข้อมูล derive การเข้ารหัส AES-256-GCM แบบ directional จาก session key พร้อม packet-level verification และ replay protection control frame ที่ถูกแก้ไขหรือปลอมแปลงจะถูกปฏิเสธตั้งแต่ขั้นตอนถอดรหัส คีย์จะถูก mask ใน output ของ `Debug` และ zero-out เมื่อ release

การ resolve เส้นทางลงดิสก์ใช้ fd ของไดเรกทอรีรากซิงค์เป็น anchor: Linux ให้ priority กับ `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)` ส่วน Unix อื่น ๆ ตรวจสอบทีละระดับด้วย `O_NOFOLLOW` เพื่อป้องกัน symlink escape ระหว่างการตรวจสอบกับการเปิดไฟล์ตามเส้นทางในภายหลังยังคงมี concurrent replacement window อยู่ การกำจัด TOCTOU ให้หมดต้องเปลี่ยนการอ่าน/เขียนลงดิสก์ให้เป็น fd-relative operations ทั้งหมด ซึ่งเป็นรายการปรับปรุงในภายหลัง

## State cache

`.msync/` ภายใต้ไดเรกทอรีรากซิงค์จะเก็บ chunk index และ sync baseline สำหรับข้ามไฟล์ที่ไม่ได้เปลี่ยนแปลง ไฟล์ state มี checksum tail ขนาด 16 ไบต์ หลังเขียนจะ sync ลงดิสก์และ refresh ไดเรกทอรีหลัก; cache ที่ไฟดับหรือถูก truncate จะถูกทิ้งเมื่อ load และ build ใหม่ตาม sync ครั้งแรก

ไดเรกทอรีเดียวกันอนุญาตให้มี write session ได้เพียง session เดียว: `.msync/state.lock` จะถูก claim โดย `File::try_lock` ผู้เขียนคนที่สองจะ error ทันที โหมด dry-run จะไม่สร้างไดเรกทอรีนี้

## พารามิเตอร์

### พารามิเตอร์ทั่วไป

- `-a`, `--archive`: preset ซิงก์แบบ archive, marker โหมดเข้ากันได้, เปิด directory recursion
- `-r`, `--recursive`: สแกนไดเรกทอรีแบบ recursive (เปิดโดย default)
- `-z`: เปิด preset การบีบอัดการส่งด้วย `zstd`
- `-v`, `--verbose`: แสดงรายละเอียดสถิติการส่ง
- `-q`, `--quiet`: กด output ที่ไม่ใช่ error
- `-P`, `--progress`: แสดงข้อมูล progress ของการส่ง (telemetry)
- `-n`, `--dry-run`: dry-run แผนซิงค์ ไม่เขียนหรือลบไฟล์บนดิสก์
- `--stall-timeout <SECS>`: หากไม่มี byte ส่วนเพิ่มมาถึงหรือลงดิสก์เกินจำนวนวินาทีที่ระบุจะ abort (default `60`, `0` ปิดใช้งาน)
- `--exclude <PATTERN>`: exclude เส้นทางตาม wildcard pattern ระบุซ้ำได้
- `--subdir <PATH>`: จำกัดขอบเขตซิงค์ให้อยู่ภายใน subdir ที่ระบุ (relative)
- `--no-gitignore`: ไม่อ่าน `.gitignore`
- `--ignore-file <PATH>`: ระบุไฟล์กฎ ignore ที่กำหนดเอง
- `--delete`: ซิงก์การลบไปยังฝั่งตรงข้าม
- `--conflict <POLICY>`: นโยบายจัดการความขัดแย้ง เลือกได้ `newest` (default) หรือ `keep-both`
- `--watch`: monitor การเปลี่ยนแปลงของ filesystem อย่างต่อเนื่องและซิงก์ส่วนเพิ่ม

### การส่งข้อมูลและการเชื่อมต่อ

- `-p`, `--ssh-port <PORT>`: override พอร์ตการเชื่อมต่อ SSH
- `-i`, `--identity <KEY_PATH>`: ระบุ SSH private key ระบุซ้ำได้
- `--remote-bin <BIN>`: เส้นทาง `msync` ที่รันที่ปลายทาง default คือ `msync`
- `--strict-host-key <POLICY>`: นโยบาย host key ของ SSH เลือกได้ `accept-new` (default), `strict`, `insecure`
- `--tcp-only`: ข้าม UDP hole-punching และใช้ [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) multi-path TCP aggregation ผ่านการประสานด้วย SSH
- `--ports <N>`: จำนวนพอร์ต UDP แบบ concurrent สำหรับ aggregation ขอบเขต `1..=8` default `4`
- `--tcp-conns <N>`: จำนวน TCP connection แบบ concurrent เมื่อ TCP fallback หรือใช้ `--tcp-only` ขอบเขต `1..=6` default `3` ใช้ random listening port เดียวร่วมกัน
- `--workers <N>`: จำนวน thread สำหรับ computation `0` หมายถึง auto-assign
- `--no-pin`: ปิด CPU pinning affinity
- `--cc <MODE>`: โหมดควบคุมความแออัด ตัวเลือกคือ `highspeed` (ค่าเริ่มต้น), `smooth`, `balanced`.
- `--compress <LEVEL>`: ระดับ `zstd` ตัวเลือกคือ `auto` (ค่าเริ่มต้น), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`.

### การยืนยันตัวตนและผลลัพธ์

- `--secret <TEXT>`: คีย์ที่ใช้ร่วมกันสำหรับโหมดเชื่อมต่อโดยตรง.
- `--secret-ro`: ยืนยันตัวตนด้วยสิทธิ์อ่านอย่างเดียว.
- `--secret-file <PATH>`: อ่านคีย์ที่ใช้ร่วมกันจากไฟล์.
- `--insecure-dev-secret`: อนุญาตให้ใช้คีย์สำหรับนักพัฒนาที่มีมาให้ในตัว ใช้สำหรับทดสอบภายในเครื่องเท่านั้น.
- `--json`: แสดงข้อมูลเมตริกการถ่ายโอนในรูปแบบ JSON.
- `-V`, `--version`: แสดงข้อมูลเวอร์ชัน.

### คำสั่งย่อย

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: รับฟังบนไดเรกทอรี; `--once` เทียบเท่ากับ `--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: ดันไดเรกทอรีหรือไฟล์เดียว.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: ดึงข้อมูลมาสู่ไดเรกทอรีภายในเครื่อง.
- `sync <LOCAL_DIR> <PEER>`: ซิงค์แบบสองทิศทาง.
- `probe`: แสดงข้อมูลลักษณะ NAT และอินเทอร์เฟซของเครื่อง สามารถใช้ร่วมกับ `--json` ได้.

## รายละเอียดการประเมินประสิทธิภาพ

${ ./bench/pairwise.md }

${ ./bench/local.md }

> ไมโครเบนช์มาร์ก Criterion แบบเครื่องเดียว (macOS arm64): โหลดผสม 64 MiB ผ่าน FastCDC + BLAKE3 รอบเดียว ได้ประมาณ 966 MiB/s; การแทรกดัชนีแบบแบน 100,000 รายการ ใช้เวลาประมาณ 21.1 ms (4.7 M รายการ/s).

${ ./bench/detail.md }
