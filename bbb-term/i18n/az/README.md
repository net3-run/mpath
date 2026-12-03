# Terminalın vəziyyət maşını, vəziyyət sinxronizasiyası və lokal proqnoz

`bbb-term` sıfır işləmə yükü, xarici I/O-suz terminal mühərrikidir; VT500/xterm/OSC parserləri, ekran fərqi alqoritmi, vəziyyət sinxronizasiyası protokolu (SSP) və adaptiv düymə proqnozlaşdırmasından ibarətdir; sıxışdırma kodlaması üçün [autozstd](https://crates.io/crates/autozstd) və [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) istifadə olunur.

Server terminal çıxışını şəbəkə vəziyyətinə təhlil edir, yalnız ekran fərqi snapshot-larını ötürür; müştəri paket itkisi, roaming və ya yüksək gecikmə şəbəkələrində belə yekdil ekrana toplanmağı başağınır.

## Performans

${ ./bench/overview.md }

## İstifadə və interfeys

```rust
//! `SspHost`, `SspClient`-ə parça sinxronizasiyası, ekran fərqi və lokal giriş proqnozu nümunəsi.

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

  // Müştəri düymə basmalarını növbəyə qoyur və dərhal lokal ekran qatında adaptiv proqnoz əks etdirir
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // Uzaq PTY simvolları əks etdirir, SSP sıxışdırılmış vəziyyət parçalarını paketləyir
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Müştəri vəziyyət parçalarını yenidən qurur və təsdiqlənmiş lokal proqnozlari toplayır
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

  // İndikativ vəziyyət çərçivəsini kodlayır və lokal oxunmada bərpa edir, sonra terminalı yeniləmək üçün ANSI nəzarət ardıcıllığı yaradır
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

### Terminal təhlili və ekran şəbəkəsi

- `VtParser::feed`: ASCII davamlı çap olunan segmentləri və CSI / OSC / SGR / DECRQM / Kitty klaviatura protokolu / `DECSCUSR` kursor tərzi ardıcıllıqlarını skan edərək `Screen`-i yeniləyir; DEC tab bloku xarakter qrupu, `IRM` əlavə rejimi, fərdi tab mövqeləri, avara sahəsindəki `CUU`/`CUD` sərhəd sıxması, eləcə də `?5` tərs, `?1007` alternativ ekran, `?1048` kursor yadda saxlama kimi rejimləri işləyir.
- `Screen`: əsas və ehtiyat bufforları ilə avara sahəsini idarə edir; hər `Cell` sabit 8 baytdır, rənglər ekrana ortaq `StyleTable`-də saxlanılır; 200×60 ekran ~96 KiB təşkil edir.
- Glyph qrupları: birləşdirilmiş fonetik simvollar, `U+200D` sıfır enli bağlantı, `U+FE0F` variant seçicisi və region bayraqları təhlil, fərq ölçüsü və ANSI renderinqdə tam qorunur; saf mətn sətirləri üçün əlavə yadday ayrılmır.

### Vəziyyət fərqi və terminal ardıcıllığı renderinqi

- `encode_diff_to_vec` / `decode_apply_diff`: sətir səviyyəsində çirkli sahələr və minimal avara göstərişi ilə indikativ çərçivə kodlaşdırma/skodlaşdırma.
- `render_ansi`: birbaşa `Vec<u8>`-ə yazılır; yalnız minimal kursor mövqeləşdirmə, rəng dəyişmə, lokal silmə və təkrar simvol `REP` ardıcıllığı çıxarılır; `DECSCNM` tərs və `?1007` alternativ ekran rejim dəyişiklikləri xarici terminala sinxronlaşdırılır.

### Vəziyyət sinxronizasiyası protokolu və giriş proqnozu

- `SspHost` / `SspClient`: 8 ms birləşmə pəncərəsi, xəst sürətindən gerilən yenidən ötürmə çərçivə parçaları, təsdiq toplanması və terminal ölçüsü sinxronizasiyası təmin edir; `DEC 2026` sinxron çıxış müddətində tam çərçivələr birləşdirilir, çərçivə itkisindən sonra əvvəlcə təsdiqlənmiş snapshot-dan yenidən göndərilir.
- `PredictionEngine`: `Adaptive`, `Always`, `Never`, `Experimental` dörd rejimini dəstəkləyir. Sətir daxilində əlavə və backspace kursor sonrasındakı mətni ümumi sağa və ya sola sürüşdürür; enli simvollar və glyph qruplarının olduğu sətirlər örtük rejiminə düşür. Yeni simvollar sol tərəfdəki hüceyrənin tərzi ilə davam edir, server təsdiq etdikdən sonra həqiqi tərz yayılır. Uyğunsuzluq yalnız həmin proqnoz nəsli və daha gec nəsilləri ləğv edir; parol qutusu kimi əks etməmə sahələrində heç vaxt təsdiqlənmir; təsdiqdən əvvəl proqnoz qapanmır (hysteresis), uzun müddət təsdiqlənmədikdə alt xəttxətlə donu göstərir. `StatusBanner` yenidən qoşulma və zəif şəbəkə bildir pərçələrini render edə bilir.

## Performans qiymətləndirməsinin ətraflı məlumatları

${ ./bench/detail.md }
