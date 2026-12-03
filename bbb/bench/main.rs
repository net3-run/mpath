mod base;

use std::{
  cell::Cell,
  env,
  error::Error as StdError,
  hint::black_box,
  net::{IpAddr, Ipv4Addr, SocketAddr},
  rc::Rc,
  time::Instant,
};

use base::{
  Aes128GcmCodec, ObfsCodec, bench_median_ns, host_meta, latency_stats_us, mix_hash,
  run_codec_bench,
};
use bbb::client::{connect_direct_test_conn, roam_client_new_udp};
use bbb_term::{
  PredictMode, PredictionEngine, Screen, VtParser, decode_apply_diff, encode_diff_to_vec,
  render_ansi,
};
use bytes::Bytes;
use hio::{Runtime, spawn_local, sync::Notify};
use log::{LevelFilter, set_max_level};
use mpath_codec::Reader;
use mpath_core::MpConfig;
use mpath_hio::{HioMpMux, HioUdpLink};
use mpath_obfs::ObfsKey;
use sonic_rs::json;

struct BenchOpt {
  json: bool,
  quick: bool,
}

fn parse_opt() -> BenchOpt {
  let mut json = false;
  let mut quick = false;
  for arg in env::args().skip(1) {
    match arg.as_str() {
      "--json" => json = true,
      "--quick" => quick = true,
      _ => {}
    }
  }
  BenchOpt { json, quick }
}

fn build_mixed_ansi_sample() -> Vec<u8> {
  let mut out = Vec::with_capacity(256 * 1024);
  for i in 0..4000u32 {
    let line =
      format!("\x1b[38;2;120;200;255m[{i:05}]\x1b[0m status=ok 中文日志 payload=0xdeadbeef\r\n");
    out.extend_from_slice(line.as_bytes());
  }
  out
}

fn hash_screen(acc: u64, screen: &Screen) -> u64 {
  let mut h = mix_hash(
    acc,
    &[screen.cols as u8, screen.rows as u8, screen.cursor_style],
  );
  for row in screen.active_row_iter() {
    for cell in &row.cell_li {
      let style = screen.style_of(cell);
      let mut buf = [0u8; 15];
      buf[..4].copy_from_slice(&(cell.ch as u32).to_be_bytes());
      buf[4..8].copy_from_slice(&style.fg.to_be_bytes());
      buf[8..12].copy_from_slice(&style.bg.to_be_bytes());
      buf[12..14].copy_from_slice(&cell.attr.to_be_bytes());
      buf[14] = cell.width();
      h = mix_hash(h, &buf);
    }
  }
  h
}

struct CodecRow {
  size: usize,
  obfs_ns: f64,
  obfs_mib_s: f64,
  aead_ns: f64,
  aead_mib_s: f64,
}

fn bench_obfs(quick: bool) -> (Vec<CodecRow>, u64) {
  let uuid = [0x5Au8; 16];
  let mut obfs = ObfsCodec::new(uuid);
  let mut aead = Aes128GcmCodec::new(uuid);
  let round_cnt = if quick { 3 } else { 7 };
  let mut parity = 0x1234_5678_9ABC_DEF0_u64;
  let mut row_li = Vec::with_capacity(3);

  for size in [64usize, 512, 1400] {
    let iter_cnt = match (quick, size) {
      (true, 64) => 20_000,
      (true, 512) => 8_000,
      (true, _) => 4_000,
      (false, 64) => 100_000,
      (false, 512) => 40_000,
      (false, _) => 20_000,
    };
    let (obfs_ns, obfs_mib_s, p1) = run_codec_bench(&mut obfs, size, round_cnt, iter_cnt);
    let (aead_ns, aead_mib_s, p2) = run_codec_bench(&mut aead, size, round_cnt, iter_cnt);
    parity = mix_hash(parity, &p1.to_be_bytes());
    parity = mix_hash(parity, &p2.to_be_bytes());
    row_li.push(CodecRow {
      size,
      obfs_ns,
      obfs_mib_s,
      aead_ns,
      aead_mib_s,
    });
  }
  (row_li, parity)
}

struct TermMetric {
  sample_byte_cnt: usize,
  vt_parse_us: f64,
  vt_parse_mib_s: f64,
  diff_us: f64,
  diff_apply_us: f64,
  render_ansi_us: f64,
  predict_ns: f64,
  parity: u64,
}

fn bench_term(quick: bool) -> TermMetric {
  let sample = build_mixed_ansi_sample();
  let round_cnt = if quick { 3 } else { 7 };
  let parse_iter_cnt = if quick { 2 } else { 6 };

  let mut parser = VtParser::new();
  let mut screen = Screen::new(200, 60);
  let mut reply = Vec::with_capacity(128);
  let vt_parse_ns = bench_median_ns(round_cnt, parse_iter_cnt, || {
    reply.clear();
    parser.feed(black_box(&sample), &mut screen, &mut reply);
    black_box(screen.gen_ctr);
  });

  // Deterministic parse screen for parity verification.
  let mut p_det = VtParser::new();
  let mut s1 = Screen::new(200, 60);
  let mut s2 = Screen::new(200, 60);
  let mut rep_det = Vec::new();
  p_det.feed(&sample[..4096], &mut s1, &mut rep_det);
  p_det.feed(&sample[..8192], &mut s2, &mut rep_det);

  let diff_iter_cnt = if quick { 500 } else { 2000 };
  let mut wire_out = Vec::with_capacity(4096);
  let diff_ns = bench_median_ns(round_cnt, diff_iter_cnt, || {
    let _ = encode_diff_to_vec(Some(&s1), &s2, &mut wire_out);
    black_box(wire_out.len());
  });

  // The receive side of the same pair, so the bench never measures a dead code path.
  let diff_apply_iter_cnt = if quick { 200 } else { 1000 };
  let mut apply_target = Screen::new(200, 60);
  let diff_apply_ns = bench_median_ns(round_cnt, diff_apply_iter_cnt, || {
    apply_target = s1.clone();
    if decode_apply_diff(&mut apply_target, &mut Reader::new(&wire_out)).is_ok() {
      black_box(apply_target.cursor.col);
    }
  });

  let render_iter_cnt = if quick { 500 } else { 2000 };
  let mut ansi_out = Vec::with_capacity(4096);
  let render_ns = bench_median_ns(round_cnt, render_iter_cnt, || {
    ansi_out.clear();
    render_ansi(Some(&s1), &s2, &mut ansi_out);
    black_box(ansi_out.len());
  });

  let pred_iter_cnt = if quick { 10_000 } else { 50_000 };
  let mut pred = PredictionEngine::new(PredictMode::Always);
  let fixed_now = Instant::now();
  let mut seq = 1u64;
  let predict_ns = bench_median_ns(round_cnt, pred_iter_cnt, || {
    seq = seq.wrapping_add(1);
    if seq.is_multiple_of(32) {
      pred.reset();
    }
    pred.on_user_bytes(b"a", &s2, seq, fixed_now);
  });

  let mut wire_sample = Vec::new();
  let _ = encode_diff_to_vec(Some(&s1), &s2, &mut wire_sample);
  let mut render_sample = Vec::new();
  render_ansi(Some(&s1), &s2, &mut render_sample);

  let mut parity = hash_screen(0x5445_524D_u64, &s2);
  parity = mix_hash(parity, &(wire_sample.len() as u64).to_be_bytes());
  parity = mix_hash(parity, &wire_sample);
  parity = mix_hash(parity, &render_sample);

  let vt_parse_us = vt_parse_ns / 1_000.0;
  let vt_parse_mib_s = if vt_parse_ns > 0.0 {
    (sample.len() as f64 / (1024.0 * 1024.0)) / (vt_parse_ns * 1e-9)
  } else {
    0.0
  };

  TermMetric {
    sample_byte_cnt: sample.len(),
    vt_parse_us,
    vt_parse_mib_s,
    diff_us: diff_ns / 1_000.0,
    diff_apply_us: diff_apply_ns / 1_000.0,
    render_ansi_us: render_ns / 1_000.0,
    predict_ns,
    parity,
  }
}

struct MuxMetric {
  mux_pkt_cnt: usize,
  mux_kpps: f64,
  mux_us_per_pkt: f64,
  rtt_p50_us: f64,
  rtt_p95_us: f64,
  roam_switch_us: f64,
}

fn bench_mux_loopback(quick: bool) -> Result<MuxMetric, Box<dyn StdError>> {
  let rt = Runtime::new()?;
  rt.block_on(async {
    let srv_udp = HioUdpLink::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))?;
    let srv_addr = srv_udp
      .local()
      .to_socket_addr()
      .map_err(|e| format!("missing srv addr: {e}"))?;
    let mux = HioMpMux::new(vec![srv_udp], Vec::new())?;

    let sess_cnt = 4usize;
    let pkt_per_sess = if quick { 128 } else { 512 };
    let mut cli_li = Vec::with_capacity(sess_cnt);
    let mut key_li = Vec::with_capacity(sess_cnt);

    for idx in 0..sess_cnt {
      let key = ObfsKey::from_uuid([0x20 + idx as u8; 16]);
      let srv_handle = mux.register(key, MpConfig::default())?;
      spawn_local(async move {
        while let Some(pkt) = srv_handle.recv_datagram().await {
          if srv_handle.send_datagram(pkt).await.is_err() {
            break;
          }
        }
      })
      .detach();
      let cli = connect_direct_test_conn(srv_addr, key).await?;
      cli_li.push(Rc::new(cli));
      key_li.push(key);
    }

    let payload = Bytes::from(vec![0xCDu8; 256]);
    let done_notify = Rc::new(Notify::new());
    let done_cnt = Rc::new(Cell::new(0usize));
    let t_blast = Instant::now();

    for cli in &cli_li {
      let cli_c = Rc::clone(cli);
      let pay_c = payload.clone();
      let done_c = Rc::clone(&done_cnt);
      let notify_c = Rc::clone(&done_notify);
      spawn_local(async move {
        for _ in 0..pkt_per_sess {
          let _ = cli_c.send_datagram(pay_c.clone()).await;
          let _ = cli_c.recv_datagram().await;
        }
        done_c.set(done_c.get() + 1);
        notify_c.notify_one();
      })
      .detach();
    }

    while done_cnt.get() < sess_cnt {
      done_notify.notified().await;
    }
    let blast_elapsed = t_blast.elapsed();
    let total_pkt_cnt = sess_cnt * pkt_per_sess;
    let mux_us_per_pkt = (blast_elapsed.as_secs_f64() * 1_000_000.0) / total_pkt_cnt as f64;
    let mux_kpps = if blast_elapsed.as_secs_f64() > 0.0 {
      (total_pkt_cnt as f64 / blast_elapsed.as_secs_f64()) / 1_000.0
    } else {
      0.0
    };

    // Single-session loopback keystroke RTT (median and p95).
    let rtt_round_cnt = if quick { 40 } else { 150 };
    let mut rtt_li = Vec::with_capacity(rtt_round_cnt);
    let rtt_cli = &cli_li[0];
    let ping = Bytes::from_static(&[0x55; 16]);
    for _ in 0..rtt_round_cnt {
      let t0 = Instant::now();
      rtt_cli.send_datagram(ping.clone()).await?;
      let _ = rtt_cli.recv_datagram().await;
      rtt_li.push(t0.elapsed());
    }
    let (rtt_p50_us, rtt_p95_us) = latency_stats_us(&rtt_li);

    // UDP port roaming switchover latency until first echo returns on new socket.
    let t_roam = Instant::now();
    let _new_port = roam_client_new_udp(rtt_cli, srv_addr, key_li[0])?;
    rtt_cli
      .send_datagram(Bytes::from_static(&[0x77; 16]))
      .await?;
    let _ = rtt_cli.recv_datagram().await;
    let roam_switch_us = t_roam.elapsed().as_secs_f64() * 1_000_000.0;

    for cli in cli_li {
      let _ = cli.close().await;
    }
    drop(mux);

    Ok(MuxMetric {
      mux_pkt_cnt: total_pkt_cnt,
      mux_kpps,
      mux_us_per_pkt,
      rtt_p50_us,
      rtt_p95_us,
      roam_switch_us,
    })
  })
}

fn round2(val: f64) -> f64 {
  (val * 100.0).round() / 100.0
}

#[expect(
  clippy::too_many_arguments,
  reason = "bench report needs every metric row and host descriptor"
)]
fn format_json(
  os: &str,
  arch: &str,
  cpu: &str,
  obfs_li: &[CodecRow],
  obfs_parity: u64,
  term: &TermMetric,
  mux: &MuxMetric,
) -> String {
  let obfs_val_li: Vec<_> = obfs_li
    .iter()
    .map(|row| {
      json!({
        "size": row.size,
        "obfs_ns": round2(row.obfs_ns),
        "obfs_mib_s": round2(row.obfs_mib_s),
        "aead_ns": round2(row.aead_ns),
        "aead_mib_s": round2(row.aead_mib_s),
      })
    })
    .collect();
  let doc = json!({
    "host": {
      "os": os,
      "arch": arch,
      "cpu": cpu,
    },
    "parity": {
      "obfs_hex": format!("{obfs_parity:016x}"),
      "term_hex": format!("{:016x}", term.parity),
    },
    "obfs": obfs_val_li,
    "term": {
      "sample_bytes": term.sample_byte_cnt,
      "vt_parse_us": round2(term.vt_parse_us),
      "vt_parse_mib_s": round2(term.vt_parse_mib_s),
      "diff_us": round2(term.diff_us),
      "diff_apply_us": round2(term.diff_apply_us),
      "render_ansi_us": round2(term.render_ansi_us),
      "predict_ns": round2(term.predict_ns),
    },
    "mux": {
      "mux_pkts": mux.mux_pkt_cnt,
      "mux_kpps": round2(mux.mux_kpps),
      "mux_us_per_pkt": round2(mux.mux_us_per_pkt),
      "rtt_p50_us": round2(mux.rtt_p50_us),
      "rtt_p95_us": round2(mux.rtt_p95_us),
      "roam_switch_us": round2(mux.roam_switch_us),
    },
  });
  let mut out = sonic_rs::to_string(&doc).unwrap_or_else(|_| "{}".to_owned());
  out.push('\n');
  out
}

fn main() {
  let opt = parse_opt();
  if opt.json {
    set_max_level(LevelFilter::Off);
  } else {
    log_init::init();
  }

  let (os, arch, cpu) = host_meta();
  let (obfs_li, obfs_parity) = bench_obfs(opt.quick);
  let term = bench_term(opt.quick);
  let mux = bench_mux_loopback(opt.quick).expect("mux loopback bench");

  if opt.json {
    print!(
      "{}",
      format_json(os, arch, &cpu, &obfs_li, obfs_parity, &term, &mux)
    );
  } else {
    println!("host: {os}/{arch} ({cpu})");
    println!("parity: obfs={obfs_parity:016x} term={:016x}", term.parity);
    for row in &obfs_li {
      println!(
        "obfs {:>4}B: ihash={:>8.1} ns ({:>7.1} MiB/s)  aes128gcm={:>8.1} ns ({:>7.1} MiB/s)",
        row.size, row.obfs_ns, row.obfs_mib_s, row.aead_ns, row.aead_mib_s
      );
    }
    println!(
      "term: vt_parse={:.2} us ({:.1} MiB/s) diff={:.2} us diff_apply={:.2} us render_ansi={:.2} us predict={:.1} ns",
      term.vt_parse_us,
      term.vt_parse_mib_s,
      term.diff_us,
      term.diff_apply_us,
      term.render_ansi_us,
      term.predict_ns
    );
    println!(
      "mux: 4sess={:.2} Kpps ({:.2} us/pkt) rtt_p50={:.2} us rtt_p95={:.2} us roam={:.2} us",
      mux.mux_kpps, mux.mux_us_per_pkt, mux.rtt_p50_us, mux.rtt_p95_us, mux.roam_switch_us
    );
  }
}
