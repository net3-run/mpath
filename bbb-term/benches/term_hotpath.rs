use std::{
  hint::black_box,
  time::{Duration, Instant},
};

use bbb_term::{
  DictEncoder, PredictMode, PredictionEngine, Screen, SspClient, SspHost, VtParser,
  decode_apply_diff, encode_diff_into, encode_diff_to_vec, render_ansi,
};
use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use mpath_codec::{Reader, Writer};

fn build_mixed_ansi_sample() -> Vec<u8> {
  let mut out = Vec::with_capacity(256 * 1024);
  for i in 0..4000u32 {
    out.extend_from_slice(
      format!("\x1b[38;2;120;200;255m[{i:05}]\x1b[0m status=ok 中文日志 payload=0xdeadbeef\r\n")
        .as_bytes(),
    );
  }
  out
}

fn build_plain_sample(line: &str) -> Vec<u8> {
  let mut out = Vec::with_capacity(line.len() * 4000);
  for _ in 0..4000 {
    out.extend_from_slice(line.as_bytes());
    out.extend_from_slice(b"\r\n");
  }
  out
}

/// Wide-glyph-heavy traffic: CJK ideographs interleaved with short ASCII words, enough to cross
/// the 200-column autowrap many times per line.
fn build_cjk_mixed_sample() -> Vec<u8> {
  build_plain_sample("中文日志 abc 终端同步 中文 宽字符 渲染 ok 中文日志")
}

/// The same RGB colour sequence repeated on every line, separated by a reset, which is what a
/// TUI redraw produces and what the repeated-SGR fast path targets.
fn build_repeated_sgr_sample() -> Vec<u8> {
  build_plain_sample("\x1b[38;2;120;200;255mstatus ok payload 0xdeadbeef\x1b[0m")
}

/// 4000 distinct full-width lines: every line scrolls a row out, so the copy-on-write and row
/// recycling paths see a new row each time instead of replaying one cached template.
fn build_scroll_flood_sample() -> Vec<u8> {
  let mut out = Vec::with_capacity(4000 * 64);
  for line in 0..4000u32 {
    out.extend_from_slice(
      format!(
        "line {line:05} 中文日志 payload={:08x}\r\n",
        line.wrapping_mul(2_654_435_761)
      )
      .as_bytes(),
    );
  }
  out
}

fn bench_parse(c: &mut Criterion, name: &str, sample: &[u8]) {
  let mut grp = c.benchmark_group("vt_parse");
  grp.throughput(Throughput::Bytes(sample.len() as u64));
  grp.bench_function(name, |b| {
    let mut parser = VtParser::new();
    let mut screen = Screen::new(200, 60);
    let mut reply = Vec::new();
    b.iter(|| {
      reply.clear();
      parser.feed(black_box(sample), &mut screen, &mut reply);
      black_box(screen.gen_ctr);
    });
  });
  grp.finish();
}

fn bench_term(c: &mut Criterion) {
  let sample = build_mixed_ansi_sample();
  let ascii = build_plain_sample("abcdefghijklmnop");
  let cjk = build_plain_sample("中文日志中文日志");

  bench_parse(c, "pure_ascii_200x60", &ascii);
  bench_parse(c, "pure_cjk_200x60", &cjk);
  bench_parse(c, "cjk_mixed_200x60", &build_cjk_mixed_sample());
  bench_parse(c, "repeated_sgr_200x60", &build_repeated_sgr_sample());
  bench_parse(
    c,
    "scroll_flood_4000_lines_200x60",
    &build_scroll_flood_sample(),
  );

  let mut parse_grp = c.benchmark_group("vt_parse");
  parse_grp.throughput(Throughput::Bytes(sample.len() as u64));
  parse_grp.bench_function("mixed_ansi_utf8_200x60", |b| {
    let mut parser = VtParser::new();
    let mut screen = Screen::new(200, 60);
    let mut reply = Vec::new();
    b.iter(|| {
      reply.clear();
      parser.feed(black_box(&sample), &mut screen, &mut reply);
      black_box(screen.gen_ctr);
    });
  });
  // `SspHost` keeps the previously sent screen alive while a frame is in flight, and those row
  // handles are exactly what the scroll recycling has to skip, so measure that state too.
  parse_grp.bench_function("mixed_ansi_utf8_snapshot_held_200x60", |b| {
    let mut parser = VtParser::new();
    let mut screen = Screen::new(200, 60);
    let mut reply = Vec::new();
    b.iter(|| {
      reply.clear();
      let snapshot = screen.clone();
      parser.feed(black_box(&sample), &mut screen, &mut reply);
      black_box(&snapshot);
      black_box(screen.gen_ctr);
    });
  });
  parse_grp.finish();

  let mut parser = VtParser::new();
  let mut s1 = Screen::new(200, 60);
  let mut s2 = Screen::new(200, 60);
  let mut reply = Vec::new();
  parser.feed(&sample[..4096], &mut s1, &mut reply);
  parser.feed(&sample[..8192], &mut s2, &mut reply);

  // Steady-state cases: typing one cell and scrolling one prompt row in. These are what the
  // renderer pays per received frame, and they must not degrade into a row re-encode.
  let mut one_cell = s1.clone();
  parser.feed(b"\x1b[10;10H@", &mut one_cell, &mut reply);
  let mut scrolled = s1.clone();
  parser.feed(
    b"scroll one\r\nscroll two\r\nscroll three\r\n",
    &mut scrolled,
    &mut reply,
  );

  let mut frame_grp = c.benchmark_group("diff_and_render");
  frame_grp.bench_function("diff_encode_200x60", |b| {
    let mut wire = Vec::with_capacity(4096);
    b.iter(|| {
      let _ = encode_diff_to_vec(Some(&s1), &s2, &mut wire);
      black_box(wire.len());
    });
  });
  // The exact production pair, but writing through a caller-owned `Writer` so the encoder's
  // streaming path is measured without the grow-on-`BufferFull` helper around it.
  frame_grp.bench_function("diff_encode_into_200x60", |b| {
    let mut buf = [0u8; 8192];
    b.iter(|| {
      let mut writer = Writer::new(&mut buf);
      encode_diff_into(Some(&s1), &s2, &mut writer).expect("encode diff");
      black_box(writer.position());
    });
  });
  frame_grp.bench_function("diff_roundtrip_200x60", |b| {
    let mut wire = Vec::with_capacity(4096);
    let mut target = s1.clone();
    b.iter(|| {
      let _ = encode_diff_to_vec(Some(&s1), &s2, &mut wire);
      target = s1.clone();
      decode_apply_diff(&mut target, &mut Reader::new(&wire)).expect("decode");
      black_box(target.cursor.col);
    });
  });
  frame_grp.bench_function("diff_decode_200x60", |b| {
    let mut wire = Vec::with_capacity(4096);
    let _ = encode_diff_to_vec(Some(&s1), &s2, &mut wire);
    let mut target = Screen::new(200, 60);
    b.iter(|| {
      target = s1.clone();
      decode_apply_diff(&mut target, &mut Reader::new(&wire)).expect("decode");
      black_box(target.cursor.col);
    });
  });
  frame_grp.bench_function("render_ansi_200x60", |b| {
    let mut out = Vec::with_capacity(4096);
    b.iter(|| {
      out.clear();
      render_ansi(Some(&s1), &s2, &mut out);
      black_box(out.len());
    });
  });
  frame_grp.bench_function("diff_encode_one_cell_200x60", |b| {
    let mut wire = Vec::with_capacity(4096);
    b.iter(|| {
      let _ = encode_diff_to_vec(Some(&s1), &one_cell, &mut wire);
      black_box(wire.len());
    });
  });
  frame_grp.bench_function("render_ansi_one_cell_200x60", |b| {
    let mut out = Vec::with_capacity(4096);
    b.iter(|| {
      out.clear();
      render_ansi(Some(&s1), &one_cell, &mut out);
      black_box(out.len());
    });
  });
  frame_grp.bench_function("diff_encode_scroll_200x60", |b| {
    let mut wire = Vec::with_capacity(4096);
    b.iter(|| {
      let _ = encode_diff_to_vec(Some(&s1), &scrolled, &mut wire);
      black_box(wire.len());
    });
  });
  frame_grp.bench_function("render_ansi_scroll_200x60", |b| {
    let mut out = Vec::with_capacity(4096);
    b.iter(|| {
      out.clear();
      render_ansi(Some(&s1), &scrolled, &mut out);
      black_box(out.len());
    });
  });
  frame_grp.finish();

  let mut pred_grp = c.benchmark_group("predict");
  pred_grp.bench_function("on_user_key", |b| {
    let mut pred = PredictionEngine::new(PredictMode::Always);
    let now = Instant::now();
    let mut seq = 1u64;
    b.iter(|| {
      seq = seq.wrapping_add(1);
      if seq % 32 == 0 {
        pred.reset();
      }
      pred.on_user_bytes(b"a", &s2, seq, now);
    });
  });
  pred_grp.finish();

  bench_frame_dict(c);
  bench_ssp_fragment_reassembly(c);
}

/// SSP fragment fan-out and reassembly: one full-width TUI frame is split into 280 B datagrams,
/// delivered last-fragment-first (the worst order for a single-slot assembler), and applied.
fn bench_ssp_fragment_reassembly(c: &mut Criterion) {
  const DGRAM_PAYLOAD: usize = 280;
  let mut host = SspHost::new(200, 60);
  let mut cli = SspClient::new(200, 60);
  let t0 = Instant::now();
  let mut chunk = Vec::with_capacity(4096);
  for row in 0..40u32 {
    chunk.extend_from_slice(
      format!(
        "\x1b[1;32mworker\x1b[0m row {row:02} payload={:08x} 中文日志 tail\r\n",
        row.wrapping_mul(2_654_435_761)
      )
      .as_bytes(),
    );
  }
  let mut round = 0u64;
  let mut grp = c.benchmark_group("ssp_frag");
  grp.throughput(Throughput::Bytes(chunk.len() as u64));
  grp.bench_function("reassembly_reversed_280b", |b| {
    let mut frag_li = Vec::with_capacity(64);
    b.iter(|| {
      round = round.wrapping_add(1);
      let now = t0 + Duration::from_millis(round.wrapping_mul(20));
      host.push_pty_bytes(&chunk, now);
      host.poll_frame_into(&mut frag_li, now, DGRAM_PAYLOAD, true, 0);
      let mut updated = None;
      for pkt in frag_li.iter().rev() {
        updated = cli
          .on_wire_fragment(pkt)
          .expect("reassemble fragment")
          .or(updated);
      }
      black_box(updated.is_some());
    });
  });
  grp.finish();
}

/// Builds the stream of raw diff payloads a TUI repaint loop produces: every row changes by a
/// couple of digits, so plain zstd re-encodes almost the same text on every frame.
fn build_diff_page_li() -> Vec<Vec<u8>> {
  let mut parser = VtParser::new();
  let mut screen = Screen::new(100, 30);
  let mut reply = Vec::new();
  let mut page_li = Vec::new();
  let mut prev = screen.clone();
  for round in 0..40u32 {
    let mut chunk = Vec::new();
    chunk.extend_from_slice(b"\x1b[2J\x1b[H");
    for line in 0..20 {
      chunk.extend_from_slice(
        format!(
          "\x1b[1;32mworker\x1b[0m task {line:02} step {round:03} status=ok payload=0xdeadbeef 中文日志 tail\r\n"
        )
        .as_bytes(),
      );
    }
    parser.feed(&chunk, &mut screen, &mut reply);
    let mut wire = Vec::with_capacity(8192);
    let _ = encode_diff_to_vec(Some(&prev), &screen, &mut wire);
    page_li.push(wire);
    prev = screen.clone();
  }
  page_li
}

fn bench_frame_dict(c: &mut Criterion) {
  let page_li = build_diff_page_li();
  // Report the dictionary's measured effect on this stream: total plain zstd bytes against total
  // dictionary bytes once the first few frames trained and enabled it.
  let mut enc = DictEncoder::new();
  let mut plain_total = 0usize;
  let mut dict_total = 0usize;
  let mut used = 0usize;
  let mut plain = Vec::with_capacity(8192);
  let mut dict = Vec::with_capacity(8192);
  for page in &page_li {
    plain_total += enc.plain_into(page, &mut plain);
    if enc.observe(page) && enc.compress_into(page, &mut dict) {
      dict_total += dict.len();
      used += 1;
    } else {
      dict_total += plain.len();
    }
  }
  println!(
    "ssp_dict: {} frames, plain {} B, with dict {} B, dict used on {} frames, saving {:.1}%",
    page_li.len(),
    plain_total,
    dict_total,
    used,
    100.0 * (1.0 - dict_total as f64 / plain_total as f64)
  );

  let mut grp = c.benchmark_group("ssp_dict");
  grp.throughput(Throughput::Bytes(
    page_li.iter().map(|p| p.len() as u64).sum::<u64>(),
  ));
  grp.bench_function("encode_diff_pages", |b| {
    let mut enc = DictEncoder::new();
    let mut out = Vec::with_capacity(8192);
    b.iter(|| {
      for page in &page_li {
        if enc.observe(page) {
          let _ = enc.compress_into(page, &mut out);
          black_box(out.len());
        }
      }
    });
  });
  grp.finish();
}

criterion_group!(benches, bench_term);
criterion_main!(benches);
