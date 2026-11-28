use std::{hint::black_box, time::Instant};

use bbb_term::{
  PredictMode, PredictionEngine, Screen, VtParser, decode_apply_diff, encode_diff_to_vec,
  render_ansi,
};
use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use mpath_codec::Reader;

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
}

criterion_group!(benches, bench_term);
criterion_main!(benches);
